//! Drawings made elsewhere, read for a sketch: DXF and SVG, as plain curves.
//!
//! Only what a sketch can hold comes out, in mm. A curve it cannot hold (a
//! piece of an ellipse, a Bézier, a B-spline) becomes an arc where it is one,
//! else a spline through as many of its points as keep it within
//! [`pen::NEAR`].
//! Nothing here does I/O or knows of a part document; the session's tool
//! `import` does ([`crate::session`]).
//!
//! Written from the published formats, no reader's code: Autodesk's *DXF
//! Reference*, and *Scalable Vector Graphics (SVG) 2*, W3C. The window reads the
//! same files by itself (`sketch/files/` of the app), by the same rules.

mod dxf;
mod pen;
mod svg;

pub use pen::{Curve, P2};

/// What a drawing gave.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Linework {
    /// In mm. A DXF has its own origin; an SVG has its upper left corner there,
    /// with y going up.
    pub curves: Vec<Curve>,
    /// The file does not say how long its unit is, and nobody else did: it was
    /// taken for a mm.
    pub unit_guessed: bool,
    /// The furthest a curve is from the one in the file, mm.
    pub off: f64,
    /// What of the file is not in it: `2 texts`, `1 hatch`.
    pub left: Vec<String>,
}

/// What its lengths are to be taken for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sizing {
    /// What a length of one in the file is, mm. Left out: what the file says.
    pub unit: Option<f64>,
    /// Times this.
    pub scale: f64,
}

/// Reads `bytes`, which are a file called `name`.
///
/// # Errors
/// In words for a person: what is wrong with the file, or why it is too much.
pub fn read(name: &str, bytes: &[u8], size: Sizing) -> Result<Linework, String> {
    let kind = name.rsplit_once('.').map(|(_, k)| k.to_ascii_lowercase());
    let text = text(bytes);
    let got = match kind.as_deref() {
        Some("dxf") => dxf::read(&text, size)?,
        Some("svg") => svg::read(&text, size)?,
        _ => return Err("it is neither a .dxf nor an .svg".to_owned()),
    };
    if got.curves.is_empty() {
        return Err(match got.left.is_empty() {
            true => "there is no curve in it".to_owned(),
            false => format!(
                "there is no curve in it that a sketch can take, only {}",
                got.left.join(", ")
            ),
        });
    }
    Ok(got)
}

/// Both formats are UTF-8 by now. An older DXF has the letters of its own code
/// page in texts and names, which are not looked at.
fn text(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(t) => t.trim_start_matches('\u{feff}').to_owned(),
        Err(_) => bytes.iter().map(|b| char::from(*b)).collect(),
    }
}

/// Where the curves are: the least and the greatest of each coordinate.
#[must_use]
pub fn bounds(curves: &[Curve]) -> [P2; 2] {
    let none = [[f64::INFINITY; 2], [f64::NEG_INFINITY; 2]];
    (curves.iter().flat_map(Curve::run)).fold(none, |[low, high], p| {
        [
            [low[0].min(p[0]), low[1].min(p[1])],
            [high[0].max(p[0]), high[1].max(p[1])],
        ]
    })
}

#[cfg(test)]
mod tests;
