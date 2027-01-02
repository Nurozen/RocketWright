//! Files a part is made with, and how they travel. One is a body made by another
//! program: a STEP file as a solid that nothing in the part can change, only
//! cut, join and place. The other is a font that a text is set in.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::{BodyReport, BuildPart, CadError, CadErrorCode, Call, MadeWith};

/// A file that travels in the payload of the request that names it
/// ([`Call::files`]): a STEP file, or a font of a sketch's text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BodyFile {
    /// Of a STEP file, what `{ part = "<id>" }` calls it: no other body and no
    /// part of the project has the same. Of a font, what a text calls it.
    pub id: String,
    /// The BLAKE3 of the file, in hex. A worker keeps what it read by it.
    pub digest: String,
    pub bytes: u64,
}

impl BodyFile {
    #[must_use]
    pub fn new(id: impl Into<String>, file: &[u8]) -> Self {
        BodyFile {
            id: id.into(),
            digest: blake3::hash(file).to_hex().to_string(),
            bytes: file.len() as u64,
        }
    }
}

/// Asks what is in a STEP file, before a part is made with it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReadBody {
    pub file: BodyFile,
}

/// The solids of a STEP file, at their place in it, in mm.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BodyRead {
    /// Each solid, in the order of the file: `name` counts them from 1, `label`
    /// is what the file calls it.
    pub bodies: Vec<BodyReport>,
    /// mm^3, of all of them together.
    pub volume: f64,
    /// mm^2.
    pub area: f64,
    /// Corners of the exact box around all of them.
    pub min: [f64; 3],
    pub max: [f64; 3],
    /// How many faces lie on each kind of surface: `plane`, `cylinder`, `cone`,
    /// `sphere`, `torus`, `bspline`, `other`. They are the file's own surfaces.
    pub surfaces: BTreeMap<String, u32>,
    /// What the file holds that is not in the solids, in words.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

impl MadeWith {
    /// The bodies, then the fonts.
    pub fn files(&self) -> impl Iterator<Item = &BodyFile> {
        self.bodies.iter().chain(&self.fonts)
    }
}

impl Call {
    /// The files that are fonts.
    #[must_use]
    pub fn fonts(&self) -> Vec<&BodyFile> {
        let of_sketch = match self {
            Call::SolveSketch(r) => &r.fonts[..],
            Call::ApplySketchTool(r) => &r.sketch.fonts[..],
            _ => &[],
        };
        (self.parts().into_iter().flat_map(|p| &p.uses.fonts))
            .chain(of_sketch)
            .collect()
    }

    /// Every part it is about.
    fn parts(&self) -> Vec<&BuildPart> {
        match self {
            Call::BuildPart(p) => vec![p],
            Call::MeasurePart(r) => vec![&r.part],
            Call::PickPart(r) => vec![&r.part],
            Call::ExportPart(r) => vec![&r.part],
            Call::CheckPlate(r) => vec![&r.part],
            Call::OutlineFace(r) => vec![&r.part],
            Call::CheckSolids(r) => r.scene.parts.iter().collect(),
            Call::ExportSolids(r) => r.scene.parts.iter().collect(),
            Call::SolveSketch(r) => r.part.iter().map(AsRef::as_ref).collect(),
            Call::ApplySketchTool(r) => r.sketch.part.iter().map(AsRef::as_ref).collect(),
            _ => Vec::new(),
        }
    }

    /// The files this request is about, in the order its payload holds them,
    /// one after another. A file that is named more than once is there once.
    #[must_use]
    pub fn files(&self) -> Vec<&BodyFile> {
        if let Call::ReadBody(r) = self {
            return vec![&r.file];
        }
        let mut out: Vec<&BodyFile> = Vec::new();
        let parts = self.parts().into_iter().flat_map(|p| p.uses.files());
        for f in parts.chain(self.fonts()) {
            if !out.iter().any(|o| o.digest == f.digest) {
                out.push(f);
            }
        }
        out
    }

    /// The files in `payload`, each with what the request says of it.
    ///
    /// # Errors
    /// When the payload is not made of them.
    pub fn split<'a>(&self, payload: &'a [u8]) -> Result<Vec<(&BodyFile, &'a [u8])>, CadError> {
        let bad = |what: String| CadError::new(CadErrorCode::BadRequest, what);
        let mut left = payload;
        let mut out = Vec::new();
        for f in self.files() {
            let n = usize::try_from(f.bytes).unwrap_or(usize::MAX);
            let Some((file, rest)) = left.split_at_checked(n) else {
                let what = format!("the file of `{}` was not sent whole", f.id);
                return Err(bad(what));
            };
            if blake3::hash(file).to_hex().as_str() != f.digest {
                let what = format!("the file sent for `{}` is another one", f.id);
                return Err(bad(what));
            }
            out.push((f, file));
            left = rest;
        }
        if !left.is_empty() {
            let what = format!("{} bytes were sent that nothing names", left.len());
            return Err(bad(what));
        }
        Ok(out)
    }
}
