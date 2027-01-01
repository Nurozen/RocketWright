//! The fonts a text can be set in: the one the kernel carries, and files of the
//! project that came with the request.
//!
//! The kernel would look a font up on the computer it runs on, by its name, by
//! a path, and for a letter that a font does not have. A part must come out the
//! same on every computer, so none of that happens here: the kernel's reader of
//! font files only knows the files it was given ([`keep`]), and a letter that is
//! not in the font is refused before the kernel is asked.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};

pub use rw_part::document::sketch::SHIPPED_FONT;
use solidcraft_kernel::api::Vec2;
use solidcraft_sketch::{
    LinkGeom, TextMetrics, TextStyle, font_data_styled, set_font_file_reader, text_geometry_styled,
};

use crate::fault::Fault;

/// Files by their digests.
type Files = BTreeMap<String, Arc<Vec<u8>>>;

static HELD: Mutex<Files> = Mutex::new(Files::new());

/// How many files are kept besides those of the last request.
const HELD_FILES: usize = 12;

fn held() -> MutexGuard<'static, Files> {
    HELD.lock().unwrap_or_else(|e| e.into_inner())
}

/// Takes in the font files of a request, each with its digest.
pub fn keep<'a>(sent: impl IntoIterator<Item = (&'a str, &'a [u8])>) {
    let mut held = held();
    if held.len() > HELD_FILES {
        held.clear();
    }
    for (digest, file) in sent {
        (held.entry(digest.to_owned())).or_insert_with(|| Arc::new(file.to_vec()));
    }
}

/// What the kernel calls the file with this digest. The ending tells it that it
/// is a file and not a family.
fn file_name(digest: &str) -> String {
    format!("{digest}.ttf")
}

/// Every font file the kernel asks for goes through here.
fn read(path: &Path, most: u64) -> Result<Vec<u8>, String> {
    let digest = path.file_stem().and_then(|s| s.to_str());
    let held = held();
    let file = digest.and_then(|d| held.get(d).filter(|_| path == Path::new(&file_name(d))));
    match file {
        Some(f) if f.len() as u64 <= most => Ok((**f).clone()),
        Some(_) => Err("the file is too large for a font".to_owned()),
        None => Err("it was not sent with the part".to_owned()),
    }
}

/// The outlines of `text`, `height` mm tall from `at` on and turned by `turn`
/// radians. `font` is a font's name as a document has it; `files` has the digest
/// of each font file of the project by that name.
///
/// # Errors
/// That the font is not there, or has not what the text needs.
pub fn outlines(
    font: &str,
    files: &BTreeMap<String, String>,
    text: &str,
    at: Vec2,
    (height, turn): (f64, f64),
    style: &TextStyle,
) -> Result<Vec<LinkGeom>, Fault> {
    set_font_file_reader(read);
    let file = match (font, files.get(font)) {
        (SHIPPED_FONT, _) => None,
        (_, Some(digest)) => Some(file_name(digest)),
        _ => return Err(not_there(font)),
    };
    let file = file.as_deref();
    let plain = font_data_styled(file, false, style.italic).map_err(|_| {
        Fault::input(format!(
            "`{font}` cannot be read as a TrueType or OpenType font"
        ))
    })?;
    let (face, _) = match style.bold {
        false => plain,
        // Where a font has no bold the kernel would fatten its letters.
        true => (font_data_styled(file, true, style.italic).ok())
            .filter(|(face, _)| !face.heavier)
            .ok_or_else(|| Fault {
                hint: Some(
                    "put the font's bold file in the project's lib/fonts folder and name that, or leave `bold` out"
                        .to_owned(),
                ),
                ..Fault::input(format!("`{font}` has no bold letters"))
            })?,
    };
    let metrics = TextMetrics::new(&face, style).map_err(Fault::kernel)?;
    let shown: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    let mut missing = metrics.missing(&shown);
    missing.sort_unstable();
    missing.dedup();
    if !missing.is_empty() {
        let missing: Vec<String> = missing.iter().map(|c| format!("`{c}`")).collect();
        let what = format!("`{font}` has no letter for {}", missing.join(", "));
        return Err(Fault {
            hint: Some(
                "use other letters, or a font file in the project's lib/fonts folder that has them"
                    .to_owned(),
            ),
            ..Fault::input(what)
        });
    }
    text_geometry_styled(file, text, at, height, turn, style, None).map_err(Fault::kernel)
}

fn not_there(font: &str) -> Fault {
    let is_file = font.contains(['/', '\\'])
        || [".ttf", ".otf"]
            .iter()
            .any(|e| font.to_lowercase().ends_with(e));
    let (what, name) = if is_file {
        let name = font.rsplit(['/', '\\']).next().unwrap_or(font);
        (
            format!("the font file `{font}` is not one of the project's"),
            name.to_owned(),
        )
    } else {
        (
            format!(
                "the font `{font}` does not come with RocketWright, and fonts installed on a computer are not used"
            ),
            format!("{font}.ttf"),
        )
    };
    Fault {
        hint: Some(format!(
            "use `{SHIPPED_FONT}`, or put the font's file in the project's lib/fonts folder and name it `lib/fonts/{name}`"
        )),
        ..Fault::input(what)
    }
}
