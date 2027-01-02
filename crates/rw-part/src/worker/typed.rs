//! The rocket's own components as solids: a program any kernel can follow.
//!
//! [`SolidProgram`] is the JSON of `rw_solid::brep::BrepProgram`, field by
//! field, and what every operation means is written there. The types are
//! repeated because neither crate may know the other: this one is in the CAD
//! worker, and `rw-solid` brings its mesh kernel with it. A caller that has a
//! `BrepProgram` turns it into this one through `serde_json`; a test here reads
//! that crate's programs, so the two cannot part unnoticed.

use rw_model::PartFrame;
use serde::{Deserialize, Serialize};

use super::{BodyReport, Named};

/// A point of a wire's plane.
pub type ProgramPoint = [f64; 2];

/// A rigid motion, row by row: `p` goes to `R p + t` with rows `[r0 r1 r2 t]`.
pub type Motion = [[f64; 4]; 3];

/// Leaves everything where it is.
pub const STAY: Motion = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
];

/// The program a worker of this build follows.
pub const PROGRAM_VERSION: u32 = 2;

/// Operations on a stack of wires, faces and solids that leave one solid.
/// Lengths are mm.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SolidProgram {
    /// [`PROGRAM_VERSION`]; another one is refused.
    pub version: u32,
    pub ops: Vec<SolidOp>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SolidOp {
    /// Names what the operations after it belong to.
    Mark {
        node: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        component: Option<String>,
    },
    /// Pushes a closed wire in the plane of `frame`, counter-clockwise seen from
    /// its third axis.
    Wire {
        frame: Motion,
        start: ProgramPoint,
        segs: Vec<ProgramSeg>,
    },
    CircleWire {
        frame: Motion,
        center: ProgramPoint,
        r: f64,
    },
    /// Pops the holes, then the outer wire under them.
    Face {
        holes: u32,
    },
    /// Pops a face and turns it once about the line.
    Revolve {
        origin: [f64; 3],
        dir: [f64; 3],
    },
    /// Pops a face and moves it along `dir`.
    Prism {
        dir: [f64; 3],
    },
    /// Pops wires, the last on top, and joins each to the next by straight
    /// lines.
    Loft {
        sections: u32,
    },
    Transform {
        m: Motion,
    },
    Fuse {
        operands: u32,
    },
    /// Pops the cutters, then what they cut under them.
    Cut {
        cutters: u32,
    },
    Common {
        operands: u32,
    },
    /// Neighbouring faces on one surface become one.
    Unify,
}

/// A piece of a wire, from where the one before it ended.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProgramSeg {
    Line {
        to: ProgramPoint,
    },
    /// The arc through `mid`.
    Arc {
        to: ProgramPoint,
        center: ProgramPoint,
        mid: ProgramPoint,
        radius: f64,
        ccw: bool,
        reversed: bool,
    },
    /// The cubic spline through `fit` at `params`, held within `tol` of the
    /// polyline through all the samples.
    Spline {
        fit: Vec<ProgramPoint>,
        params: Vec<f64>,
        check: Vec<ProgramPoint>,
        check_params: Vec<f64>,
        tol: f64,
        dev: f64,
        /// The wire enters at the last fit point.
        reversed: bool,
    },
}

/// A component of the rocket as solids, in the axes of whoever asks.
///
/// # Its faces
///
/// A face is named by what swept it, so the name stays when a size changes:
///
/// - a turned part: `outer` and `bore`, its largest and its only inner round
///   wall; `inner` for an inner wall that is no cylinder; `band` for an outer
///   one between two others; `fore` and `aft`, its flat ends, by the way the
///   axis runs;
/// - a turned part with shoulders also `fore shoulder` and `aft shoulder` with
///   `fore bore` and `aft bore` in them, and the rings between two walls: `fore
///   step` and `aft step` outside, `fore web` and `aft web` inside;
/// - a plate: `flat_a`, which looks along the way it was swept, and `flat_b`;
///   `wall` for the side of a round one;
/// - a fin: `flat_a` and `flat_b` where its sides are flat, `root` and `tip`.
///   The rest of its edge is `outline`, all of it: which side of it is which
///   does not last;
/// - what a cut or a second body adds: the same under its own name, so
///   `cut/vents-1/bore` is the wall of a hole;
/// - faces that became one: their names with a `+` between.
///
/// Where a shape gives two faces one of these names, or none, nothing may refer
/// to them, and [`Named::exact`] says so.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ComponentShape {
    /// The component's id. References name it.
    pub id: String,
    pub solids: Vec<ComponentSolid>,
}

/// One solid of a component, wherever a copy of it sits.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ComponentSolid {
    /// Tells it from the component's other solids, and goes in front of the
    /// names of its faces; empty for the main one.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    pub program: SolidProgram,
    /// Where each copy sits: from the program's axes to the asker's. The faces
    /// of every copy but the first have its number, `flat_a.2`.
    pub copies: Vec<Motion>,
}

/// Builds a component by itself, to say what it is and where its faces are.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BuildShape {
    pub shape: ComponentShape,
}

/// A component as the kernel built it, in the axes of the request.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShapeBuilt {
    /// One for each copy of each solid, named by the component's id, then
    /// `<id>.2` and on.
    pub bodies: Vec<BodyReport>,
    /// Faces and edges. A reference to an edge names its two faces,
    /// `bore|fore`.
    pub named: Vec<Named>,
    /// The faces a mount can use: flat, or round with an axis, and with a name
    /// that lasts.
    pub frames: Vec<FaceFrame>,
}

/// Where a face is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FaceFrame {
    pub face: String,
    /// A flat face: the middle of its area, z out of the solid, x along the
    /// asker's x axis, or its y axis where z runs along x, squared to z.
    ///
    /// A round one: on the wall where it starts, the least way along its axis,
    /// on the side of the axis the asker's y points to (x where the axis runs
    /// along y); z out of the solid, so towards the axis in a bore; x along the
    /// axis.
    pub frame: PartFrame,
}
