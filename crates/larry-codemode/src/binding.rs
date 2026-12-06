//! The typed surface code mode hands the model: a registry of bindings (name, doc, parameter and
//! return schemas) and the `larry.d.ts` generated from it.
//!
//! One registry is the single source of truth for three things: the host object installed in the
//! sandbox, the `.d.ts` the model reads before writing a script, and the tool description. A binding
//! that is not in the registry cannot be called, and a binding the host does not install cannot be
//! documented.
//!
//! Each binding carries an [`Endpoint`] rather than the closure that serves it, so the declarations
//! do not need a subject directory: `larry.d.ts` is the same text for every subject, and the sandbox
//! binds the endpoints at run time ([`crate::host::LarryHost::global`]). [`crate::api::call`] matches
//! the endpoints exhaustively, so declaring a binding without implementing it does not compile.

/// A type in the generated `.d.ts`.
#[derive(Clone, Debug)]
pub enum Ty {
    /// `string`.
    Str,
    /// `number`.
    Num,
    /// `boolean`.
    Bool,
    /// `void`: a binding with nothing to return.
    Void,
    /// Anything JSON: `unknown` to TypeScript, so the model inspects it rather than trusting it.
    Json,
    /// `T[]`.
    Array(Box<Ty>),
    /// An inline object literal.
    Object(Vec<Field>),
    /// A type the `.d.ts` declares by name (`LarryKbHit`, `LarrySkill`).
    Named(&'static str),
}

/// One field of an object type, or one parameter of a binding.
#[derive(Clone, Debug)]
pub struct Field {
    /// The property or parameter name, as the script writes it.
    pub name: String,
    /// Its type.
    pub ty: Ty,
    /// `name?:` rather than `name:`.
    pub optional: bool,
    /// The doc comment the `.d.ts` shows above it.
    pub doc: Option<String>,
}

/// What a binding promises and what it takes, without how it works.
#[derive(Clone, Debug)]
pub struct Binding {
    /// The namespace in the `larry` object (`skillmap`, `problems`, …), or `""` for a function
    /// called directly on `larry` (`larry.context()`).
    pub namespace: &'static str,
    /// The function name inside the namespace.
    pub name: &'static str,
    /// The doc comment: the model's only documentation, so it says what the call is for.
    pub doc: &'static str,
    /// The parameters, in call order.
    pub params: Vec<Field>,
    /// The return type.
    pub ret: Ty,
}

/// A named type the `.d.ts` declares above the API object.
#[derive(Clone, Debug)]
pub struct Interface {
    /// The TypeScript name.
    pub name: &'static str,
    /// The doc comment above it.
    pub doc: &'static str,
    /// An inline alias (`"a" | "b"`) rather than an object; `fields` is then unused.
    pub alias: Option<&'static str>,
    /// The object's fields, in declaration order.
    pub fields: Vec<Field>,
}

/// The implementation behind a binding. One variant per binding, matched exhaustively in
/// [`crate::api::call`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Endpoint {
    /// `larry.context()`.
    Context,
    /// `larry.skillmap.get(objective?)`.
    SkillmapGet,
    /// `larry.evidence.list(opts?)`.
    EvidenceList,
    /// `larry.evidence.misconceptions(opts?)`.
    EvidenceMisconceptions,
    /// `larry.review.due(opts?)`.
    ReviewDue,
    /// `larry.plan.get(objective?)`.
    PlanGet,
    /// `larry.plan.edit(ops, objective?)`.
    PlanEdit,
    /// `larry.problems.list(opts?)`.
    ProblemsList,
    /// `larry.problems.get(id, opts?)`.
    ProblemsGet,
    /// `larry.problems.add(problem, opts?)`.
    ProblemsAdd,
    /// `larry.graph.add(batch)`.
    GraphAdd,
    /// `larry.graph.query(opts)`.
    GraphQuery,
    /// `larry.lesson.draft(draft)`.
    LessonDraft,
    /// `larry.kb.search(query, opts?)`.
    KbSearch,
    /// `larry.kb.anchors(subskill, opts?)`.
    KbAnchors,
}

/// A binding and the endpoint that serves it.
#[derive(Clone, Debug)]
pub struct Entry {
    /// The declaration the `.d.ts` is generated from.
    pub decl: Binding,
    /// What the sandbox installs under `larry.<namespace>.<name>`.
    pub endpoint: Endpoint,
}

/// Every binding code mode offers, in call order for the generated `.d.ts`.
#[derive(Default)]
pub struct Registry {
    entries: Vec<Entry>,
    interfaces: Vec<Interface>,
}

impl Field {
    /// A required field.
    pub fn new(name: &str, ty: Ty) -> Self {
        Field {
            name: name.to_owned(),
            ty,
            optional: false,
            doc: None,
        }
    }

    /// A field the caller may leave out.
    pub fn optional(mut self) -> Self {
        self.optional = true;
        self
    }

    /// The doc comment shown above it in the `.d.ts`.
    pub fn doc(mut self, doc: &str) -> Self {
        self.doc = Some(doc.to_owned());
        self
    }
}

impl Ty {
    /// An inline object type.
    pub fn obj(fields: impl IntoIterator<Item = Field>) -> Self {
        Ty::Object(fields.into_iter().collect())
    }

    /// An array of `inner`.
    pub fn array(inner: Ty) -> Self {
        Ty::Array(Box::new(inner))
    }

    /// The type as TypeScript source.
    pub fn ts(&self) -> String {
        match self {
            Ty::Str => "string".to_owned(),
            Ty::Num => "number".to_owned(),
            Ty::Bool => "boolean".to_owned(),
            Ty::Void => "void".to_owned(),
            Ty::Json => "unknown".to_owned(),
            Ty::Array(inner) => match **inner {
                Ty::Object(_) => format!("({})[]", inner.ts()),
                _ => format!("{}[]", inner.ts()),
            },
            Ty::Named(name) => (*name).to_owned(),
            Ty::Object(fields) => {
                if fields.is_empty() {
                    return "Record<string, never>".to_owned();
                }
                let parts: Vec<String> = fields
                    .iter()
                    .map(|f| {
                        format!(
                            "{}{}: {}",
                            f.name,
                            if f.optional { "?" } else { "" },
                            f.ty.ts()
                        )
                    })
                    .collect();
                format!("{{ {} }}", parts.join("; "))
            }
        }
    }
}

impl Binding {
    /// A binding with a doc line and parameters.
    pub fn new(
        namespace: &'static str,
        name: &'static str,
        doc: &'static str,
        params: Vec<Field>,
        ret: Ty,
    ) -> Self {
        Binding {
            namespace,
            name,
            doc,
            params,
            ret,
        }
    }
}

impl Interface {
    /// An object type.
    pub fn object(name: &'static str, doc: &'static str, fields: Vec<Field>) -> Self {
        Interface {
            name,
            doc,
            alias: None,
            fields,
        }
    }

    /// A union alias, `"a" | "b"`.
    pub fn alias(name: &'static str, doc: &'static str, alias: &'static str) -> Self {
        Interface {
            name,
            doc,
            alias: Some(alias),
            fields: Vec::new(),
        }
    }
}

impl Registry {
    /// An empty registry.
    pub fn new() -> Self {
        Registry::default()
    }

    /// Declares a named type, before the bindings that use it.
    pub fn interface(&mut self, interface: Interface) {
        self.interfaces.push(interface);
    }

    /// Adds a binding and the endpoint that serves it.
    pub fn bind(&mut self, decl: Binding, endpoint: Endpoint) {
        self.entries.push(Entry { decl, endpoint });
    }

    /// Every binding, in declaration order.
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// How many bindings the API has.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the API is empty, which it never is in practice.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The declared types, for the `.d.ts`.
    pub fn interfaces(&self) -> &[Interface] {
        &self.interfaces
    }

    /// The functions called directly on `larry` rather than through a namespace.
    pub fn root_entries(&self) -> Vec<&Entry> {
        self.entries
            .iter()
            .filter(|entry| entry.decl.namespace.is_empty())
            .collect()
    }

    /// Namespaces in binding order, with their bindings: the shape of the `larry` host object.
    pub fn namespaces(&self) -> Vec<(&'static str, Vec<&Entry>)> {
        let mut out: Vec<(&'static str, Vec<&Entry>)> = Vec::new();
        for entry in self.entries.iter().filter(|entry| !entry.decl.namespace.is_empty()) {
            match out.iter_mut().find(|(ns, _)| *ns == entry.decl.namespace) {
                Some((_, list)) => list.push(entry),
                None => out.push((entry.decl.namespace, vec![entry])),
            }
        }
        out
    }

    /// `larry.d.ts`: the contract a model reads before writing a script.
    pub fn dts(&self) -> String {
        let mut out = String::with_capacity(12 << 10);
        out.push_str(HEADER);
        for interface in &self.interfaces {
            out.push('\n');
            out.push_str(&doc_comment(interface.doc, ""));
            match interface.alias {
                Some(alias) => line(&mut out, format_args!("type {} = {};", interface.name, alias)),
                None => {
                    line(&mut out, format_args!("interface {} {{", interface.name));
                    for field in &interface.fields {
                        if let Some(doc) = &field.doc {
                            out.push_str(&doc_comment(doc, "  "));
                        }
                        line(
                            &mut out,
                            format_args!(
                                "  {}{}: {};",
                                field.name,
                                if field.optional { "?" } else { "" },
                                field.ty.ts()
                            ),
                        );
                    }
                    out.push_str("}\n");
                }
            }
        }
        out.push_str("\n/** The API a code-mode script runs against. */\ndeclare const larry: {\n");
        for entry in self.root_entries() {
            binding_line(&mut out, &entry.decl, "  ");
        }
        for (namespace, entries) in self.namespaces().iter() {
            line(&mut out, format_args!("  {}: {{", namespace));
            for entry in entries {
                binding_line(&mut out, &entry.decl, "    ");
            }
            line(&mut out, format_args!("  }};"));
        }
        out.push_str("};\n");
        out
    }
}

/// One binding's line in the API object: its doc comment, then its signature.
fn binding_line(out: &mut String, decl: &Binding, indent: &str) {
    out.push_str(&doc_comment(decl.doc, indent));
    let params: Vec<String> = decl
        .params
        .iter()
        .map(|p| {
            format!(
                "{}{}: {}",
                p.name,
                if p.optional { "?" } else { "" },
                p.ty.ts()
            )
        })
        .collect();
    line(
        out,
        format_args!(
            "{indent}{}({}): {};",
            decl.name,
            params.join(", "),
            decl.ret.ts()
        ),
    );
}

/// The comment block at the top of `larry.d.ts`: what a script is and what comes back.
pub const HEADER: &str = "\
// larry.d.ts — generated from the binding registry in `crates/larry-codemode/src/decls.rs`.
// Do not edit: change the declarations and regenerate.
//
// Code mode contract
// ------------------
// One script per call, in TypeScript or JavaScript, against the API below. It runs in a sandboxed
// PsychoScript VM: no filesystem, no network, no timers. The only capability it has is these calls.
//
// - Top-level `await` works; the script's final value (or its `return`) is the result.
// - `console.log(...)` lines come back with the result, as logs. Nothing else reaches you, so filter
//   in the script and log only what the learner needs.
// - A binding that refuses an argument throws: uncaught, the run fails with the refusal's kind, its
//   message and the line in your script, plus its suggestions. `try { ... } catch (e)` works, and
//   `e.message` says what to do instead.
// - These are the file-shaped reads and validated writes. Nothing here grades, records evidence,
//   tells the learner something, changes a phase, raises a level, or creates an objective or map:
//   those are direct tools, because they are verdicts the learner sees. A script records nothing
//   about an answer; it reads what the tutor already recorded.
";

/// A doc comment, one line per source line.
fn doc_comment(doc: &str, indent: &str) -> String {
    let mut out = String::new();
    if doc.contains('\n') || doc.len() > 96 {
        line(&mut out, format_args!("{indent}/**"));
        for text in doc.lines() {
            line(&mut out, format_args!("{indent} * {}", text.trim_end()));
        }
        line(&mut out, format_args!("{indent} */"));
    } else {
        line(&mut out, format_args!("{indent}/** {doc} */"));
    }
    out
}

/// Appends one formatted line and its newline. Writing to a `String` cannot fail, so the result is
/// dropped without a `let _`, which the workspace lints refuse.
fn line(out: &mut String, args: std::fmt::Arguments<'_>) {
    std::fmt::Write::write_fmt(out, args).unwrap_or_default();
    out.push('\n');
}
