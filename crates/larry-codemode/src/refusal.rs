//! How a binding refuses: one typed error shape for every call, and the argument reader that
//! produces it.
//!
//! A refusal reaches the script as a thrown `Error` whose *diagnostic* keeps this kind, this message
//! and these suggestions, so an uncaught refusal shows the model which rule it broke and what to
//! write instead. The two kinds are deliberately coarse:
//!
//! - `LarryRule` — the call was understood and refused: an unknown subskill, a cycle in the plan, a
//!   solution that was already committed, an argument of the wrong shape.
//! - `LarryHost` — the library could not be read or written at all (missing file, bad JSON).

use psychoscript::{Failure, HostValue};
use serde_json::Value;

/// A refused call: what rule said no, in words a model can act on.
#[derive(Clone, Debug)]
pub struct Refused {
    /// The diagnostic kind (`LarryRule` or `LarryHost`).
    pub kind: &'static str,
    /// What is wrong, naming the argument and what was expected.
    pub message: String,
    /// What to write instead: the allowed values, the ids that exist, the op that breaks a cycle.
    pub suggestions: Vec<String>,
}

impl Refused {
    /// The call was understood and refused. `context` is the binding as the model called it, so the
    /// message reads like `plan.edit: …` rather than like a bare complaint.
    pub fn rule(origin: &str, message: impl AsRef<str>) -> Self {
        Refused {
            kind: "LarryRule",
            message: format!("{origin}: {}", message.as_ref()),
            suggestions: Vec::new(),
        }
    }

    /// The library could not be read or written.
    pub fn host(origin: &str, message: impl AsRef<str>) -> Self {
        Refused {
            kind: "LarryHost",
            message: format!("{origin}: {}", message.as_ref()),
            suggestions: vec![
                "check that the subject directory is a Larry subject (subject.json) and the file is readable"
                    .to_owned(),
            ],
        }
    }

    /// Adds one suggestion.
    pub fn hint(mut self, hint: impl AsRef<str>) -> Self {
        self.suggestions.push(hint.as_ref().to_owned());
        self
    }

    /// Adds several: the ids that exist, the values that are allowed.
    pub fn hints<S: AsRef<str>>(mut self, hints: impl IntoIterator<Item = S>) -> Self {
        self.suggestions
            .extend(hints.into_iter().map(|hint| hint.as_ref().to_owned()));
        self
    }

    /// The value the script sees thrown, keeping the kind and the suggestions.
    pub fn into_host(self) -> HostValue {
        HostValue::from(Failure::new(self.kind, self.message).suggestions(self.suggestions))
    }
}

impl From<larry_library::Error> for Refused {
    fn from(error: larry_library::Error) -> Self {
        let origin = "larry";
        match &error {
            larry_library::Error::NotFound(_) | larry_library::Error::Invalid(_) => {
                Refused::rule(origin, error.to_string())
            }
            larry_library::Error::Io { .. } | larry_library::Error::Json { .. } => {
                Refused::host(origin, error.to_string())
            }
        }
    }
}

/// One call's arguments, read out of the JSON the sandbox handed over.
///
/// Every getter is total: a missing or wrong-typed field is `None`, and the handler decides whether
/// that is a refusal or a default. `origin` carries the binding's name so a refusal names the call.
pub struct Args {
    origin: String,
    value: Value,
}

impl Args {
    /// The first argument as an object. A binding that takes no arguments passes the empty slice.
    pub fn object(origin: &str, args: &[HostValue]) -> Result<Self, Refused> {
        match args.first() {
            None => Ok(Args {
                origin: origin.to_owned(),
                value: Value::Object(serde_json::Map::new()),
            }),
            Some(argument) => match argument.to_json() {
                Some(value @ Value::Object(_)) => Ok(Args {
                    origin: origin.to_owned(),
                    value,
                }),
                _ => Err(Refused::rule(
                    origin,
                    "the argument must be a plain object of named options, not a function or a bare value",
                )),
            },
        }
    }

    /// The argument at `index` as an object, or an empty one when it is absent: for a binding whose
    /// options object is optional.
    pub fn optional_object(origin: &str, args: &[HostValue], index: usize) -> Result<Self, Refused> {
        match args.get(index) {
            None => Ok(Args {
                origin: origin.to_owned(),
                value: Value::Object(serde_json::Map::new()),
            }),
            Some(HostValue::Null) => Ok(Args {
                origin: origin.to_owned(),
                value: Value::Object(serde_json::Map::new()),
            }),
            Some(_) => {
                let rest = &args[index..];
                Args::object(origin, rest)
            }
        }
    }

    /// The argument at `index` as a trimmed, non-empty string.
    pub fn arg_str(origin: &str, args: &[HostValue], index: usize, name: &str) -> Result<String, Refused> {
        match args.get(index).and_then(HostValue::as_str).map(str::trim) {
            Some(text) if !text.is_empty() => Ok(text.to_owned()),
            _ => Err(Refused::rule(
                origin,
                format!("`{name}` is required, and must be a non-empty string"),
            )),
        }
    }

    /// The argument at `index` as an array of objects.
    pub fn arg_array(
        origin: &str,
        args: &[HostValue],
        index: usize,
        name: &str,
    ) -> Result<Vec<Value>, Refused> {
        match args.get(index).and_then(HostValue::to_json) {
            Some(Value::Array(items)) if items.iter().all(Value::is_object) => Ok(items),
            _ => Err(Refused::rule(
                origin,
                format!("`{name}` must be an array of objects"),
            )),
        }
    }

    /// The binding's own name, for a message.
    pub fn origin(&self) -> &str {
        &self.origin
    }

    /// The raw object, for a handler that reads a nested shape directly.
    pub fn raw(&self) -> &Value {
        &self.value
    }

    /// A field of `self`, when it is a non-empty string.
    pub fn get_str(&self, key: &str) -> Option<String> {
        self.value
            .get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(str::to_owned)
    }

    /// A field the call cannot do without.
    pub fn need_str(&self, key: &str) -> Result<String, Refused> {
        self.get_str(key).ok_or_else(|| {
            Refused::rule(
                &self.origin,
                format!("`{key}` is required, and must be a non-empty string"),
            )
        })
    }

    /// A field the call reads as a count, clamped into `range`. `default` is used when it is absent.
    pub fn get_uint(&self, key: &str, default: usize, range: (usize, usize)) -> usize {
        let raw = self.value.get(key).and_then(Value::as_f64);
        match raw {
            Some(number) if number.is_finite() => {
                let rounded = number.max(0.0) as usize;
                rounded.clamp(range.0.max(1), range.1.max(range.0.max(1)))
            }
            _ => default.clamp(range.0.max(1), range.1.max(range.0.max(1))),
        }
    }

    /// A boolean field with a default.
    pub fn get_flag(&self, key: &str, default: bool) -> bool {
        self.value.get(key).and_then(Value::as_bool).unwrap_or(default)
    }

    /// A field read as a list of non-empty strings; anything else is an empty list.
    pub fn get_strings(&self, key: &str) -> Vec<String> {
        match self.value.get(key) {
            Some(Value::Array(items)) => items
                .iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|text| !text.is_empty())
                .map(str::to_owned)
                .collect(),
            _ => Vec::new(),
        }
    }

    /// A field read as a list of objects. A non-array, or an entry that is not an object, is a
    /// refusal naming the field.
    pub fn get_objects(&self, key: &str) -> Result<Vec<Value>, Refused> {
        match self.value.get(key) {
            None | Some(Value::Null) => Ok(Vec::new()),
            Some(Value::Array(items)) => {
                if items.iter().all(Value::is_object) {
                    Ok(items.clone())
                } else {
                    Err(Refused::rule(
                        &self.origin,
                        format!("every entry of `{key}` must be an object"),
                    ))
                }
            }
            Some(_) => Err(Refused::rule(
                &self.origin,
                format!("`{key}` must be an array of objects"),
            )),
        }
    }

    /// A refusal about this call.
    pub fn refuse(&self, message: impl AsRef<str>) -> Refused {
        Refused::rule(&self.origin, message)
    }
}

/// Reads one field of a nested object as a trimmed, non-empty string.
pub fn field_str(value: &Value, key: &str) -> Option<String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
}

/// Reads one field of a nested object as a list of non-empty strings.
pub fn field_strings(value: &Value, key: &str) -> Vec<String> {
    match value.get(key) {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(Value::as_str)
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(str::to_owned)
            .collect(),
        _ => Vec::new(),
    }
}
