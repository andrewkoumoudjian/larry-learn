//! The typed surface code mode hands the model: a registry of bindings (name, doc, parameter and
//! return schemas) and the `larry.d.ts` generated from it.
//!
//! One registry is the single source of truth for three things: the host object installed in the
//! sandbox, the `.d.ts` the model reads before writing a script, and (in the app) the tool
//! description. A binding that is not in the registry cannot be called, and a binding the host
//! does not install cannot be documented.

use psychoscript::HostFunction;

/// A type in the generated `.d.ts`.
#[derive(Clone, Debug)]
pub enum Ty {
    Str,
    Num,
    Bool,
    Void,
    /// Anything JSON: `unknown` to TypeScript, so the model inspects it rather than trusting it.
    Json,
    Array(Box<Ty>),
    Object(Vec<Field>),
    /// A type the `.d.ts` declares by name (`LarryKbHit`, `EvidenceKind`).
    Named(&'static str),
}

/// One field of an object type, or one parameter of a binding.
#[derive(Clone, Debug)]
pub struct Field {
    pub name: String,
    pub ty: Ty,
    pub optional: bool,
    pub doc: Option<String>,
}

/// What a binding promises and what it takes, without how it works.
#[derive(Clone, Debug)]
pub struct Binding {
    pub namespace: &'static str,
    pub name: &'static str,
    pub doc: &'static str,
    pub params: Vec<Field>,
    pub ret: Ty,
}

/// A named type the `.d.ts` declares above the API object.
#[derive(Clone, Debug)]
pub struct Interface {
    pub name: &'static str,
    pub doc: &'static str,
    /// An inline alias (`"a" | "b"`) rather than an object; `fields` is then unused.
    pub alias: Option<&'static str>,
    pub fields: Vec<Field>,
}

/// A binding and the host function that serves it.
pub struct Entry {
    pub decl: Binding,
    pub func: HostFunction,
}

/// Every binding code mode offers, in call order for the generated `.d.ts`.
#[derive(Default)]
pub struct Registry {
    entries: Vec<Entry>,
    interfaces: Vec<Interface>,
}

impl Field {
    pub fn new(name: &str, ty: Ty) -> Self {
        Field {
            name: name.to_owned(),
            ty,
            optional: false,
            doc: None,
        }
    }

    pub fn optional(mut self) -> Self {
        self.optional = true;
        self
    }

    pub fn doc(mut self, doc: &str) -> Self {
        self.doc = Some(doc.to_owned());
        self
    }
}

impl Ty {
    pub fn obj(fields: impl IntoIterator<Item = Field>) -> Self {
        Ty::Object(fields.into_iter().collect())
    }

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
                    .map(|f| format!("{}{}: {}", f.name, if f.optional { "?" } else { "" }, f.ty.ts()))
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
    pub fn object(name: &'static str, doc: &'static str, fields: Vec<Field>) -> Self {
        Interface {
            name,
            doc,
            alias: None,
            fields,
        }
    }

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
    pub fn new() -> Self {
        Registry::default()
    }

    /// Declares a named type, before the bindings that use it.
    pub fn interface(&mut self, interface: Interface) {
        self.interfaces.push(interface);
    }

    /// Adds a binding and the function that serves it. The name is also the function's `name` in
    /// the sandbox, so a stack trace names what the model called.
    pub fn bind(&mut self, decl: Binding, func: HostFunction) {
        let func = func.named(decl.name).length(decl.params.len() as u8);
        self.entries.push(Entry { decl, func });
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Namespaces in binding order, with their bindings: the shape of the `larry` host object.
    pub fn namespaces(&self) -> Vec<(&'static str, Vec<&Entry>)> {
        let mut out: Vec<(&'static str, Vec<&Entry>)> = Vec::new();
        for entry in &self.entries {
            match out.iter_mut().find(|(ns, _)| *ns == entry.decl.namespace) {
                Some((_, list)) => list.push(entry),
                None => out.push((entry.decl.namespace, vec![entry])),
            }
        }
        out
    }

    /// `larry.d.ts`: the contract a model reads before writing a script.
    pub fn dts(&self) -> String {
        let mut out = String::with_capacity(4096);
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
        for (namespace, entries) in self.namespaces().iter() {
            line(&mut out, format_args!("  {}: {{", namespace));
            for entry in entries {
                let decl = &entry.decl;
                out.push_str(&doc_comment(decl.doc, "    "));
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
                    &mut out,
                    format_args!(
                        "    {}({}): {};",
                        decl.name,
                        params.join(", "),
                        decl.ret.ts()
                    ),
                );
            }
            line(&mut out, format_args!("  }};"));
        }
        out.push_str("};\n");
        out
    }

    /// The sandbox global: one object per namespace, one function per binding.
    pub fn host_object(&self) -> psychoscript::HostValue {
        use psychoscript::HostValue;
        let namespaces: Vec<(String, HostValue)> = self
            .namespaces()
            .into_iter()
            .map(|(namespace, entries)| {
                let functions: Vec<(String, HostValue)> = entries
                    .into_iter()
                    .map(|e| {
                        (
                            e.decl.name.to_owned(),
                            HostValue::Function(e.func.clone()),
                        )
                    })
                    .collect();
                (namespace.to_owned(), HostValue::object(functions))
            })
            .collect();
        HostValue::object(namespaces)
    }
}

/// The comment block at the top of `larry.d.ts`: what a script is and what comes back.
pub const HEADER: &str = "\
// larry.d.ts — generated from the binding registry in `crates/larry-codemode/src/host.rs`.
// Do not edit: change the registry and regenerate.
//
// Code mode contract
// ------------------
// You write one script, in TypeScript or JavaScript, against the API below. It runs in a
// sandboxed PsychoScript VM with no filesystem, no network, no clock and no timers it can
// await: the only things it can reach are these functions.
//
// - Top-level `await` works; the script's final value (or its `return`) is the result.
// - `console.log(...)` lines come back with the result, as logs. Nothing else reaches you, so
//   keep exactly what the learner needs and drop the rest: `hits.slice(0, 3)` costs three hits.
// - A host function that refuses an argument throws; uncaught, the run fails with the
//   function's error kind, its message and the line in your script. `try { ... } catch (e)` is
//   ordinary JavaScript, and `e.message` says what to do instead.
// - Nothing here can raise a skill level, publish a lesson or grade the learner. Those are
//   computed by the host from recorded evidence; a script only records what happened.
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
