//! Why a feature could not be built.

use rw_part::document::Reference;
pub use rw_part::worker::LostReference;
use solidcraft_kernel::{BlendFit, named_blend_fit};

use crate::label::plain;

/// What kind of thing went wrong, for a program to act on. The words are for
/// people.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Code {
    /// A number is missing or outside what the field allows.
    Value,
    /// The feature asks for something that makes no sense as it stands.
    Input,
    /// Something it refers to is gone, or cannot be told apart any more.
    ReferenceLost,
    /// It needs a feature that is switched off or was not built.
    Depends,
    /// The sketch's constraints and dimensions cannot all hold.
    SketchConflict,
    /// The kernel could not make the shape.
    Kernel,
    /// The kernel made a shape that cannot be right.
    NotTrusted,
    /// The kernel said something this adapter does not know to be harmless.
    Warning,
    /// This version cannot do it.
    Unsupported,
}

impl Code {
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Code::Value => "value",
            Code::Input => "input",
            Code::ReferenceLost => "reference_lost",
            Code::Depends => "depends",
            Code::SketchConflict => "sketch_conflict",
            Code::Kernel => "kernel",
            Code::NotTrusted => "not_trusted",
            Code::Warning => "warning",
            Code::Unsupported => "unsupported",
        }
    }
}

/// Why a feature has the status `failed`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fault {
    pub code: Code,
    pub message: String,
    /// What would make it build, when the kernel can say.
    pub hint: Option<String>,
    /// For [`Code::ReferenceLost`]: every one, so that all of them can be
    /// picked again at once.
    pub lost: Vec<LostReference>,
}

impl Fault {
    pub fn new(code: Code, message: impl Into<String>) -> Fault {
        Fault {
            code,
            message: message.into(),
            hint: None,
            lost: Vec::new(),
        }
    }

    pub fn input(message: impl Into<String>) -> Fault {
        Fault::new(Code::Input, message)
    }

    pub fn unsupported(message: impl Into<String>) -> Fault {
        Fault::new(Code::Unsupported, message)
    }

    /// The kernel's own words.
    pub fn kernel(message: impl std::fmt::Display) -> Fault {
        let message = plain(&message.to_string());
        // The kernel says a size only when it built the round or cut at it.
        let hint = match named_blend_fit(&message) {
            Some(BlendFit::Radius(r)) => Some(format!("it builds with a radius of {r} mm")),
            Some(BlendFit::Distance(d)) => Some(format!("it builds with a distance of {d} mm")),
            _ => None,
        };
        Fault {
            hint,
            ..Fault::new(Code::Kernel, message)
        }
    }

    /// One reference lost.
    pub fn lost(r: &Reference, why: impl Into<String>) -> Fault {
        Fault::all_lost(vec![LostReference {
            kind: r.kind,
            name: r.name.clone(),
            label: r.label.clone(),
            why: why.into(),
            candidates: Vec::new(),
        }])
    }

    /// Why the first lost reference is lost.
    pub fn why(&self) -> String {
        self.lost.first().map(|l| l.why.clone()).unwrap_or_default()
    }

    pub fn all_lost(lost: Vec<LostReference>) -> Fault {
        let each: Vec<String> = lost
            .iter()
            .map(|l| {
                let words = match l.label.as_str() {
                    "" => String::new(),
                    label => format!(" ({label})"),
                };
                format!("{} `{}`{words}: {}", l.kind.key(), l.name, l.why)
            })
            .collect();
        Fault {
            code: Code::ReferenceLost,
            message: format!(
                "reference lost, {} missing: {}",
                lost.len(),
                each.join("; ")
            ),
            hint: None,
            lost,
        }
    }
}

impl std::fmt::Display for Fault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

/// Runs `f` on every item and gives all the values, or one fault that names
/// every lost reference; any other fault ends it at once.
pub fn each<T, U>(
    items: impl IntoIterator<Item = T>,
    mut f: impl FnMut(T) -> Result<U, Fault>,
) -> Result<Vec<U>, Fault> {
    let (mut out, mut lost) = (Vec::new(), Vec::new());
    for item in items {
        match f(item) {
            Ok(u) => out.push(u),
            Err(e) if e.code == Code::ReferenceLost => lost.extend(e.lost),
            Err(e) => return Err(e),
        }
    }
    if lost.is_empty() {
        Ok(out)
    } else {
        Err(Fault::all_lost(lost))
    }
}
