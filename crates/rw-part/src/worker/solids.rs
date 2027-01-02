//! Solids where they sit in the rocket: how they meet, whether one fits in a
//! bore, whether a hole is covered, how thin a wall is, and one STEP file of
//! them all.
//!
//! The kernel answers what is asked here or says that it could not and why
//! ([`SolidAnswer::NotChecked`] and the like). Which answer is an error, a
//! warning or nothing to speak of is the checker's to say: no limit of its own
//! is in these numbers.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::{BodyReport, BuildPart, ComponentShape, Motion};

/// The least volume two solids share, in mm³, that is told as a cover of an
/// opening: less is the kernel's rounding, or a rim that is only touched.
pub const COVER_MM3: f64 = 0.01;

/// How much thinner than its hole the pin is that stands for a wire through an
/// opening, in mm, so that it is clear of the hole's own wall.
pub const PIN_GAP_MM: f64 = 0.1;

/// How the worker's words end when a bore is asked about that the solid is not
/// in: there is no room to tell, which is no fault.
pub const NOT_IN_BORE: &str = " is between the bore's ends";

/// How they end when a face is asked about that is the wall of no round hole.
pub const NO_ROUND_HOLE: &str = " is not the wall of a round hole";

/// Custom parts and components, each where it sits. The axes the poses lead to
/// are the caller's to choose, one set for all of them.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct SolidScene {
    /// The custom parts in it, each once for each set of values.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<BuildPart>,
    /// The components in it. A solid places all of one's copies together, so a
    /// component whose copies are to be told apart sends one copy that stays
    /// where it is and is placed once for each.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shapes: Vec<ComponentShape>,
    pub solids: Vec<PlacedSolid>,
}

/// One solid, or a few that go together.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlacedSolid {
    /// What the questions and answers call it, and its name in a STEP file. No
    /// two have the same.
    pub id: String,
    pub of: SolidSource,
    /// From the axes of its source to those of the scene.
    pub pose: Motion,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SolidSource {
    Part {
        /// Its place in [`SolidScene::parts`].
        part: u32,
        /// One body of it; all of them if absent.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        body: Option<String>,
    },
    Shape {
        /// Its place in [`SolidScene::shapes`].
        shape: u32,
    },
}

/// Asks about the solids of a scene.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CheckSolids {
    #[serde(flatten)]
    pub scene: SolidScene,
    pub asks: Vec<SolidAsk>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "ask", rename_all = "snake_case")]
pub enum SolidAsk {
    /// How solids meet. Answered by [`SolidAnswer::Meetings`].
    Meetings {
        /// Which ones; every two of the scene if absent.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pairs: Option<Vec<[String; 2]>>,
    },
    /// How a solid fits in a bore. Answered by [`SolidAnswer::Fit`].
    BoreFit { solid: String, bore: Bore },
    /// Whether anything covers the round holes of a solid. Every other solid of
    /// the scene is looked at, and the solid itself. Answered by
    /// [`SolidAnswer::Openings`].
    Openings {
        solid: String,
        /// The hole this face is the wall of; every round hole if absent.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        face: Option<String>,
        /// How far beyond each end of the hole is to be free, in mm; also as far
        /// into it, or to its middle.
        reach: f64,
    },
    /// The thinnest wall of a solid. Answered by [`SolidAnswer::Wall`].
    ThinnestWall { solid: String },
}

/// The room in a tube: a cylinder between two points of its axis.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Bore {
    pub from: [f64; 3],
    pub to: [f64; 3],
    pub radius: f64,
}

/// One for each ask, in their order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SolidsChecked {
    pub answers: Vec<SolidAnswer>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SolidAnswer {
    /// One for each pair asked about, in its order.
    Meetings(Vec<Meeting>),
    Fit(BoreFit),
    Openings(Vec<Opening>),
    Wall(ThinWall),
    /// The kernel could not say, and why: never to be taken for a pass.
    NotChecked(String),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Meeting {
    pub solids: [String; 2],
    #[serde(flatten)]
    pub how: Meets,
}

/// Two solids where they are.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "how", rename_all = "snake_case")]
pub enum Meets {
    Apart,
    /// They touch and share nothing.
    Contact,
    /// They share this volume, in mm³, about this point.
    Overlap {
        volume: f64,
        at: [f64; 3],
    },
    NotChecked {
        why: String,
    },
}

/// A solid in a bore. What of it is beyond the bore's ends is told by `beyond`
/// and left out of `clearance`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BoreFit {
    /// What is left between the solid and the bore's wall, in mm; below zero, by
    /// how much too far out the solid reaches.
    pub clearance: f64,
    /// The point of the solid that is farthest out.
    pub at: [f64; 3],
    /// How far the solid reaches beyond `from` and beyond `to`.
    pub beyond: [f64; 2],
}

/// A round hole.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Opening {
    /// The faces that are its wall.
    pub faces: Vec<String>,
    pub diameter: f64,
    /// A wire gets through when nothing covers either.
    pub ends: [OpeningEnd; 2],
}

/// Where a hole comes out.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OpeningEnd {
    /// On the hole's axis, as far out as its rim reaches.
    pub at: [f64; 3],
    /// Along the axis, away from the hole.
    pub out: [f64; 3],
    /// What is in the way of a pin that stands in the hole and as far beyond `at`
    /// as was asked. The solid itself, where the hole is blind.
    pub covers: Vec<Cover>,
    /// What could not be checked against it, and why.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub not_checked: Vec<String>,
}

impl OpeningEnd {
    /// `None`: it could not be told.
    #[must_use]
    pub fn covered(&self) -> Option<bool> {
        match (self.covers.is_empty(), self.not_checked.is_empty()) {
            (false, _) => Some(true),
            (true, true) => Some(false),
            (true, false) => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Cover {
    pub solid: String,
    /// What it shares with the pin, in mm³; at least [`COVER_MM3`].
    pub volume: f64,
    /// From the end of the hole to where it begins, in mm.
    pub gap: f64,
}

/// The thinnest place of a solid, and its box.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ThinWall {
    /// In mm: exact between two faces of one wall, and to about 0.02 mm where a
    /// curved face is a wall by itself. A sharp edge or tip is no wall, and a web
    /// where two cuts touch is one of 0 mm.
    pub thickness: f64,
    /// The two points it is measured between, and the faces they are on.
    pub between: [[f64; 3]; 2],
    pub faces: [String; 2],
    /// The box of the solid, in the axes of the scene: for the size of a print,
    /// place it with [`super::STAY`].
    pub min: [f64; 3],
    pub max: [f64; 3],
}

/// Asks for every solid of a scene in one STEP file, where it sits.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExportSolids {
    #[serde(flatten)]
    pub scene: SolidScene,
    /// The name of the file's product.
    pub product: String,
}

/// The file is the reply's payload.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SolidsExported {
    pub bytes: u64,
    /// The bodies in the file, in its order, under the names they have there and
    /// where they are: a solid's id, and for its other bodies `<id>.2` and on.
    pub bodies: Vec<BodyReport>,
    /// Faces by surface type over the whole file, as in
    /// [`super::ExportedPart::faces_by_surface`].
    pub faces_by_surface: BTreeMap<String, u32>,
}
