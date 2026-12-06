//! TypeScript erasure: oxc parses the script as TypeScript and the type-only syntax is blanked out
//! before the VM sees it.
//!
//! PsychoScript rejects TypeScript syntax rather than stripping it (`interpreter-support.md`, "Source
//! and execution model"), so a model that writes `const hits: LarryKbHit[] = ...` needs the types
//! removed first. This is the spike's small version of Rune's own transform, minus ESM and JSX:
//! only the syntax a script against `larry.d.ts` plausibly uses.
//!
//! Erasure blanks the span and keeps its newlines instead of deleting it, so every line and column
//! in a stack trace still points at the line the model wrote. Syntax this does not handle is left in
//! place and fails loudly in the VM, which names the rejected node and its line.

use oxc_allocator::Allocator;
use oxc_ast::ast::{
    ArrowFunctionExpression, CallExpression, CatchParameter, Class, Declaration, FormalParameter,
    Function, VariableDeclarator,
};
use oxc_ast_visit::{Visit, walk};
use oxc_parser::{ParseOptions, Parser};
use oxc_span::{GetSpan, SourceType, Span};
use oxc_syntax::scope::ScopeFlags;

/// Why a script could not be read as TypeScript.
#[derive(Clone, Debug)]
pub struct StripError {
    pub message: String,
    pub line: u32,
    pub column: u32,
}

impl StripError {
    /// The diagnostic as one line, the way a tool reports it.
    pub fn to_line(&self) -> String {
        format!("{}:{}: {}", self.line, self.column, self.message)
    }
}

/// Parses `source` as TypeScript and returns the same program with its types erased. A plain
/// JavaScript program comes back with nothing changed.
pub fn erase_types(source: &str) -> Result<String, StripError> {
    let allocator = Allocator::default();
    let parsed = Parser::new(&allocator, source, SourceType::ts())
        .with_options(ParseOptions {
            allow_return_outside_function: true,
            ..Default::default()
        })
        .parse();
    if let Some(diagnostic) = parsed.diagnostics.first() {
        let (line, column) = match diagnostic.labels.first() {
            Some(label) => line_col(source, label.offset() as usize),
            None => (1, 1),
        };
        return Err(StripError {
            message: diagnostic.message.to_string(),
            line,
            column,
        });
    }
    let mut eraser = Eraser {
        source,
        spans: Vec::new(),
    };
    eraser.visit_program(&parsed.program);
    Ok(eraser.apply())
}

/// 1-based line and column of a byte offset.
fn line_col(source: &str, offset: usize) -> (u32, u32) {
    let upto = offset.min(source.len());
    let mut line = 1;
    let mut line_start = 0;
    for (i, byte) in source.as_bytes()[..upto].iter().enumerate() {
        if *byte == b'\n' {
            line += 1;
            line_start = i + 1;
        }
    }
    (line, (upto - line_start) as u32 + 1)
}

struct Eraser<'s> {
    source: &'s str,
    /// Byte ranges to blank out.
    spans: Vec<(usize, usize)>,
}

impl Eraser<'_> {
    fn erase(&mut self, span: Span) {
        if span.start < span.end {
            self.spans.push((span.start as usize, span.end as usize));
        }
    }

    fn erase_opt(&mut self, span: Option<Span>) {
        if let Some(span) = span {
            self.erase(span);
        }
    }

    fn erase_range(&mut self, start: usize, end: usize) {
        if start < end {
            self.spans.push((start, end));
        }
    }

    /// The program with the collected ranges replaced by spaces (newlines kept).
    fn apply(self) -> String {
        if self.spans.is_empty() {
            return self.source.to_owned();
        }
        let mut bytes = self.source.as_bytes().to_vec();
        let len = bytes.len();
        for (start, end) in self.spans {
            let (start, end) = (start.min(len), end.min(len));
            for byte in &mut bytes[start..end] {
                if *byte != b'\n' {
                    *byte = b' ';
                }
            }
        }
        String::from_utf8(bytes).unwrap_or_else(|_| self.source.to_owned())
    }
}

impl<'a> Visit<'a> for Eraser<'_> {
    /// A declaration that exists only for TypeScript — a type alias, an interface, an enum, a
    /// namespace, a `declare`d module, an import-equals — is blanked whole, so nothing of it reaches
    /// the VM and every line after it keeps its number. The subtree is not walked: what it holds is
    /// types, and blanking a child inside an already-blanked span would change nothing.
    fn visit_declaration(&mut self, it: &Declaration<'a>) {
        match it {
            Declaration::TSTypeAliasDeclaration(_)
            | Declaration::TSInterfaceDeclaration(_)
            | Declaration::TSEnumDeclaration(_)
            | Declaration::TSNamespaceDeclaration(_)
            | Declaration::TSGlobalDeclaration(_)
            | Declaration::TSExternalModuleDeclaration(_)
            | Declaration::TSImportEqualsDeclaration(_) => {
                self.erase(it.span());
            }
            Declaration::VariableDeclaration(decl) => {
                if decl.declare {
                    self.erase(decl.span);
                } else {
                    walk::walk_declaration(self, it);
                }
            }
            Declaration::FunctionDeclaration(function) => {
                if function.body.is_none() || function.declare {
                    self.erase(function.span);
                } else {
                    walk::walk_declaration(self, it);
                }
            }
            _ => walk::walk_declaration(self, it),
        }
    }

    /// Types inside annotations are not walked: nothing they hold needs erasing.
    fn visit_ts_type_annotation(&mut self, _it: &oxc_ast::ast::TSTypeAnnotation<'a>) {}

    fn visit_variable_declarator(&mut self, it: &VariableDeclarator<'a>) {
        self.erase_opt(it.type_annotation.as_ref().map(|a| a.span));
        walk::walk_variable_declarator(self, it);
    }

    fn visit_formal_parameter(&mut self, it: &FormalParameter<'a>) {
        if it.optional {
            let limit = it
                .type_annotation
                .as_ref()
                .map_or(it.span.end, |a| a.span.start) as usize;
            self.erase_char_after(it.pattern.span().end as usize, limit, b'?');
        }
        self.erase_opt(it.type_annotation.as_ref().map(|a| a.span));
        walk::walk_formal_parameter(self, it);
    }

    fn visit_catch_parameter(&mut self, it: &CatchParameter<'a>) {
        self.erase_opt(it.type_annotation.as_ref().map(|a| a.span));
        walk::walk_catch_parameter(self, it);
    }

    fn visit_function(&mut self, it: &Function<'a>, flags: ScopeFlags) {
        self.erase_opt(it.type_parameters.as_ref().map(|t| t.span));
        self.erase_opt(it.return_type.as_ref().map(|t| t.span));
        walk::walk_function(self, it, flags);
    }

    fn visit_arrow_function_expression(&mut self, it: &ArrowFunctionExpression<'a>) {
        self.erase_opt(it.type_parameters.as_ref().map(|t| t.span));
        self.erase_opt(it.return_type.as_ref().map(|t| t.span));
        walk::walk_arrow_function_expression(self, it);
    }

    fn visit_class(&mut self, it: &Class<'a>) {
        self.erase_opt(it.type_parameters.as_ref().map(|t| t.span));
        self.erase_opt(
            it.heritage
                .as_ref()
                .and_then(|h| h.type_arguments.as_ref())
                .map(|t| t.span),
        );
        walk::walk_class(self, it);
    }

    /// `x as T` and `x satisfies T`: the expression stays, the assertion goes.
    fn visit_ts_as_expression(&mut self, it: &oxc_ast::ast::TSAsExpression<'a>) {
        self.erase_range(it.expression.span().end as usize, it.span.end as usize);
        walk::walk_ts_as_expression(self, it);
    }

    fn visit_ts_satisfies_expression(&mut self, it: &oxc_ast::ast::TSSatisfiesExpression<'a>) {
        self.erase_range(it.expression.span().end as usize, it.span.end as usize);
        walk::walk_ts_satisfies_expression(self, it);
    }

    /// `x!`: the non-null assertion goes.
    fn visit_ts_non_null_expression(&mut self, it: &oxc_ast::ast::TSNonNullExpression<'a>) {
        self.erase_range(it.expression.span().end as usize, it.span.end as usize);
        walk::walk_ts_non_null_expression(self, it);
    }

    /// `f<T>(x)`: the type arguments go.
    fn visit_call_expression(&mut self, it: &CallExpression<'a>) {
        self.erase_opt(it.type_arguments.as_ref().map(|t| t.span));
        walk::walk_call_expression(self, it);
    }

    /// `f<T>` on its own: the type arguments go.
    fn visit_ts_instantiation_expression(&mut self, it: &oxc_ast::ast::TSInstantiationExpression<'a>) {
        self.erase_range(it.expression.span().end as usize, it.span.end as usize);
        walk::walk_ts_instantiation_expression(self, it);
    }

    /// `<T>x`: the assertion goes, the expression stays.
    fn visit_ts_type_assertion(&mut self, it: &oxc_ast::ast::TSTypeAssertion<'a>) {
        self.erase_range(it.span.start as usize, it.expression.span().start as usize);
        walk::walk_ts_type_assertion(self, it);
    }
}

impl Eraser<'_> {
    /// Blanks `ch` if it is the first non-space byte between `after` and `limit`.
    fn erase_char_after(&mut self, after: usize, limit: usize, ch: u8) {
        let bytes = self.source.as_bytes();
        let mut i = after;
        while i < limit && i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i < limit && i < bytes.len() && bytes[i] == ch {
            self.erase_range(i, i + 1);
        }
    }
}
