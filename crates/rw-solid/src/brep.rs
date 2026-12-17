//! Lowering a solid tree to a B-rep program: the exact-geometry backend's
//! half that lives in pure Rust (R9.3, R9.8).
//!
//! [`lower`] takes the same tree the mesh backend evaluates, unchanged, so
//! cutters, overshoot and fuse depth are shared (R9.5), and decides
//! everything about the exact surfaces here. The native shim executes the
//! program and decides nothing.
//!
//! # What lowering decides
//!
//! - **Curves stay what they are.** A line lowers to a line edge, an arc to
//!   a circular edge, a full circle to a circle edge. So a revolved line is
//!   a plane, cylinder or cone, a revolved arc a sphere, torus or surface of
//!   revolution of that arc, an extruded line a plane and an extruded arc or
//!   circle a cylinder. Nothing is faceted. [`BrepProgram::primitives`]
//!   names the surface each segment sweeps.
//! - **One spline per sampled segment** (deviation 35). When a segment has
//!   five samples or more, the spline is first fitted through every other
//!   sample (the first and last always), and the samples between are check
//!   points. A shorter segment is fitted through all of its samples and has
//!   no check points. Every sample goes into the program, with its
//!   parameter and the segment's own `max_dev`, so the shim can hold the
//!   spline to the tolerance along its whole length and against the model's
//!   curve, not only at the samples, and refine it where it misses (see
//!   **spline** below). In a loft the fit points
//!   keep the samples' own parameters, which the sections share, so they
//!   share fit points too and each side of a shaped fin is one spline face.
//!   Everywhere else (a revolve, an extrude) they take their chord-length
//!   parameters over all the samples, so the spline runs along the curve at
//!   nearly even speed whatever parameter the curve was sampled in. A
//!   producer puts every jump in curvature at the end of a segment (a
//!   rounded fin's cap and flat are pieces of their own), never inside one:
//!   a cubic through samples on both sides of such a jump strays from the
//!   curve between them.
//! - **Tip to base** (R9.4, F11). In a revolved profile, an arc or spline
//!   with exactly one end on the axis is built from that end outwards,
//!   whichever way the wire runs: its `reversed` flag is set when the wire
//!   reaches the axis at the segment's end. No other segment is reversed.
//! - **Direction.** Every wire runs counter-clockwise seen from its frame's
//!   +Z side, whichever way its contour was drawn. A clockwise contour is
//!   turned round here; the sections of one loft are turned together or not
//!   at all, so segment `k` of one still faces segment `k` of the next.
//! - **Booleans.** A union is one fuse of all its parts followed by a merge
//!   of faces on the same surface, so face counts do not depend on the
//!   order of operations (R9.3). A difference is one cut by all its
//!   cutters; an intersection is one common. A union or intersection of one
//!   part, and a difference with no cutters, lower to that part alone.
//! - **Refusals.** A tree holding an imported mesh is refused: a mesh has no
//!   exact surfaces. A malformed tree is refused with the node named.
//!
//! # The program
//!
//! A [`BrepProgram`] is a flat postfix list for a stack machine. The stack
//! holds wires, faces and solids. Each operation pops its operands and
//! pushes its result; a valid program ends with exactly one solid on the
//! stack ([`BrepProgram::check`]). It names nothing that belongs to one
//! kernel, so another kernel can sit behind the same bytes (R9.8). No pure
//! crate depends on the shim: `rw-project` hands it
//! [`BrepProgram::to_bytes`].
//!
//! # Byte format, version 2
//!
//! A walker can be written from this section alone. Lengths are
//! millimetres; spline parameters have no unit; there are no angles.
//!
//! ## Scalars
//!
//! | name  | bytes | meaning |
//! |-------|-------|---------|
//! | `u32` | 4     | unsigned integer, little-endian |
//! | `f64` | 8     | IEEE 754 binary64, little-endian |
//! | `pt`  | 16    | a point of a wire's plane: `f64 u`, `f64 v` |
//! | `vec` | 24    | a point or a direction in space: `f64 x`, `f64 y`, `f64 z` |
//! | `mat` | 96    | a rigid transform: twelve `f64`, row by row, each row `r0 r1 r2 t`. It maps a point `p` to `R p + t`; `R` is a proper rotation (rows orthonormal to 1e-9, determinant +1) |
//! | `str` | 4 + n | `u32 n`, then `n` bytes of UTF-8 with no terminator |
//!
//! There is no padding and nothing is aligned: read each field by copying
//! its bytes, never by casting a pointer. A lowered program holds only
//! finite numbers.
//!
//! ## File
//!
//! ```text
//!  0  4 bytes  magic: 52 57 42 50 ("RWBP")
//!  4  u32      version: 1
//!  8  u32      number of records, N
//! 12  N records, one per operation, in execution order
//! ```
//!
//! Each record is `u32 code`, `u32 size`, then `size` bytes of payload. The
//! input ends with the last record. A walker refuses, without building
//! anything: another magic or version, an unknown code, segment kind or flag
//! bit, a payload whose size is not what its content needs, input that ends
//! early, and bytes after the last record.
//!
//! ## Operations
//!
//! | code | name | payload | pops | pushes |
//! |------|------|---------|------|--------|
//! | 1  | mark      | `str node`, `u32 has_component` (0 or 1), then `str component` when 1 | nothing | nothing |
//! | 2  | wire      | `mat frame`, `pt start`, `u32 n` (1 or more), then `n` segments | nothing | a closed wire |
//! | 3  | circle    | `mat frame`, `pt center`, `f64 r` | nothing | a closed wire |
//! | 4  | face      | `u32 holes` | `holes` wires, then the outer wire under them | a planar face |
//! | 5  | revolve   | `vec origin`, `vec dir` (unit length) | a face | a solid |
//! | 6  | prism     | `vec dir` (direction times length) | a face | a solid |
//! | 7  | loft      | `u32 sections` (2 or more) | `sections` wires; the last pushed is the last section | a solid |
//! | 8  | transform | `mat m` | a solid | a solid |
//! | 9  | fuse      | `u32 operands` (2 or more) | `operands` solids | a solid |
//! | 10 | cut       | `u32 cutters` (1 or more) | `cutters` solids, then the base under them | a solid |
//! | 11 | common    | `u32 operands` (2 or more) | `operands` solids | a solid |
//! | 12 | unify     | empty | a solid | a solid |
//!
//! - **mark** names the tree node, and the component it came from, that the
//!   records after it belong to, up to the next mark. A failure in one of
//!   them is reported against that node: a walker either keeps the last
//!   mark it read, or reports the index of the record that failed and leaves
//!   the name to [`BrepProgram::blame`]. The first record of a lowered
//!   program is a mark.
//! - **wire**: the point `(u, v)` of the wire is the point
//!   `frame * (u, v, 0)` in space, so the wire lies in the plane through the
//!   frame's origin spanned by its first two columns, and the frame's third
//!   column is the plane's normal, "+Z of the frame". The wire starts at
//!   `start`. Each segment starts where the one before it ended (the current
//!   point) and the last one ends at `start`, with the same bits. The wire
//!   runs counter-clockwise seen from the frame's +Z side.
//! - **circle**: the full circle of radius `r` about `center`, in the plane
//!   of `frame` as for a wire, counter-clockwise seen from the frame's +Z
//!   side, as one closed edge whose one vertex is at `(center.u + r,
//!   center.v)`.
//! - **face**: the planar face bounded outside by the outer wire and inside
//!   by each hole. The outer wire was pushed first, then the holes in order.
//!   All its wires carry the same frame, and the face's normal
//!   is that frame's +Z. Holes arrive counter-clockwise like every other
//!   wire; the walker turns them round if its kernel wants holes clockwise.
//! - **revolve**: the solid the face sweeps in one full turn about the line
//!   through `origin` along `dir`. The face lies in a plane that holds the
//!   axis, on one side of it, and may touch it along an edge or at a point;
//!   an edge on the axis sweeps no surface.
//! - **prism**: the solid the face sweeps when moved by the vector `dir`.
//! - **loft**: the solid through the sections in order. Every section of
//!   one loft has the same segments (count, kinds, arc sense, and for a
//!   spline the same fit count, parameters and flags), or every section is a
//!   circle. Segment `k` of one section is joined to segment `k` of the next
//!   by a ruled surface: straight lines between points of equal parameter.
//!   The first and last sections are capped with planar faces. Sections
//!   between are not smoothed through.
//! - **transform**: the solid moved by `m`.
//! - **fuse**: the union of the operands. They may be disjoint; the result
//!   then holds several solids, and the caller decides whether it expected
//!   that.
//! - **cut**: the base with every cutter removed.
//! - **common**: what all the operands share.
//! - **unify**: the same solid with neighbouring faces that lie on one
//!   surface merged into one face, and neighbouring edges on one curve into
//!   one edge.
//!
//! ## Segments
//!
//! Each segment of a wire record is `u32 kind`, then:
//!
//! | kind | name | fields |
//! |------|------|--------|
//! | 1 | line   | `pt to` |
//! | 2 | arc    | `u32 flags`, `pt to`, `pt center`, `pt mid`, `f64 radius` |
//! | 3 | spline | `u32 flags`, `u32 nf` (2 or more), `u32 nc`, `f64 tol`, `f64 dev`, `nf` × `pt` fit points, `nf` × `f64` parameters, `nc` × `pt` check points, `nc` × `f64` check parameters |
//!
//! - **line**: the straight edge from the current point to `to`.
//! - **arc**: the circular edge from the current point to `to`, passing
//!   through `mid`, the point of the arc half way round between its ends.
//!   Flag bit 0 (`ccw`) is set when the wire travels counter-clockwise about
//!   `center` in the `(u, v)` plane. `center` and `radius` are the circle as
//!   the model states it; the end points may sit up to 1e-5 mm off that
//!   circle (they are rounded to 1e-6 mm), so the edge is built through the
//!   three points, which keeps the wire closed. Flag bit 1 (`reversed`): the
//!   edge's curve is built from `to` through `mid` to the current point, so
//!   its own parameter runs against the wire, and the edge is put in the
//!   wire reversed. Clear, the curve runs with the wire.
//! - **spline**: one edge on the cubic spline (of lower degree when `nf` is
//!   under 4) that passes through each fit point at the parameter with the
//!   same index, with no end tangents given. The parameters increase
//!   strictly; their range is whatever the list holds. The curve runs
//!   from the first fit point to the last. Flag bit 0 (`reversed`) clear:
//!   the first fit point is the current point and the last is where the
//!   segment ends. Set: the last fit point is the current point, the first
//!   is where the segment ends, and the edge is put in the wire reversed.
//!
//!   The fit and check points together are the samples of one curve of the
//!   model, in the order of their parameters, which increase strictly over
//!   all of them: each check point lies strictly between the first and the
//!   last fit point and shares no parameter with a fit point. `dev` (0 or
//!   more) bounds how far the polyline through the samples is from the
//!   model's curve, so a spline within `tol - dev` of that polyline is
//!   within `tol` of the curve. After fitting, the walker measures the
//!   spline:
//!
//!   - each check point may be at most `tol` from the spline;
//!   - at a quarter, a half and three quarters of the way between the
//!     parameters of each two neighbouring samples, the spline may be at
//!     most `tol - dev` from the polyline through the samples (its chords
//!     there and up to two either side);
//!   - in a wire that a revolve sweeps, the spline may not cross to the
//!     other side of the axis from the sample furthest from it.
//!
//!   Where the spline misses anywhere between two neighbouring fit points
//!   with check points between them, the check point half way between
//!   them (the `k / 2`-th of `k`) becomes a fit point too, at its own
//!   parameter, and the spline is fitted again. Where it misses between
//!   two neighbouring fit points with no check point between them, the
//!   middle of their chord, at the middle of their parameters, becomes a
//!   fit point: it is on the polyline, so within `dev` of the curve, and
//!   it holds the spline to the chord where the samples are too sparse
//!   for a cubic. The sections of one loft are refined together, so they
//!   keep the same fit points. The ceiling, where the walker fails with
//!   its spline-fit code, names the marked node and says how far the
//!   spline is from what: `dev` not under `tol` (nothing is left of the
//!   tolerance for the spline), or a miss between two neighbouring fit
//!   points whose chord has already been halved 10 times or whose
//!   parameters have no number between them. The sections of one loft
//!   carry the same check parameters as well as the same parameters.
//!
//! All other flag bits are zero.
//!
//! ## Fixture
//!
//! `tests/brep/all_ops.brep` is the bytes of a program that uses every
//! record and segment kind, with `tests/brep/all_ops.json` the same program
//! as text. `tests/brep.rs` pins both, so a change to the layout fails
//! there and raises [`BREP_VERSION`].

use std::f64::consts::TAU;

use serde::{Deserialize, Serialize};

use rw_geom::det;

use crate::error::{SolidError, SolidErrorKind};
use crate::mesh::sample::ARC_END_TOL_MM;
use crate::tree::{
    Contour2, IDENTITY, LoftSection, Mat34, Node, Op, Point2, Region2, Seg2, apply, contour_box,
    contour_crossing, is_rigid,
};

/// The program format this build writes. The shim refuses any other.
/// Version 2 put every sample of a spline in the program: its check points'
/// parameters and the samples' own deviation.
pub const BREP_VERSION: u32 = 2;

/// The first four bytes of a serialised program.
pub const BREP_MAGIC: [u8; 4] = *b"RWBP";

/// Record codes of the byte format.
pub mod code {
    pub const MARK: u32 = 1;
    pub const WIRE: u32 = 2;
    pub const CIRCLE: u32 = 3;
    pub const FACE: u32 = 4;
    pub const REVOLVE: u32 = 5;
    pub const PRISM: u32 = 6;
    pub const LOFT: u32 = 7;
    pub const TRANSFORM: u32 = 8;
    pub const FUSE: u32 = 9;
    pub const CUT: u32 = 10;
    pub const COMMON: u32 = 11;
    pub const UNIFY: u32 = 12;

    /// Segment kinds inside a wire record.
    pub const SEG_LINE: u32 = 1;
    pub const SEG_ARC: u32 = 2;
    pub const SEG_SPLINE: u32 = 3;

    /// Arc flag: the wire travels counter-clockwise about the centre.
    pub const ARC_CCW: u32 = 1;
    /// Arc flag: the curve is built against the wire.
    pub const ARC_REVERSED: u32 = 2;
    /// Spline flag: the curve is built against the wire.
    pub const SPLINE_REVERSED: u32 = 1;
}

/// How far a transform's rotation may be from exactly rigid, as in the mesh
/// backend.
const RIGID_TOL: f64 = 1.0e-9;

/// How far from the axis of a revolve a point may be, millimetres, and still
/// be on it. Tree lengths are on a 1e-6 mm grid, so a tip is exactly zero.
const AXIS_TOL_MM: f64 = 1.0e-9;

/// Fewest samples a segment needs before every other one becomes a check
/// point. Under this a spline through alternate samples would have fewer
/// than three fit points, which is a straight line.
const MIN_SAMPLES_TO_ALTERNATE: usize = 5;

/// A B-rep build program.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BrepProgram {
    /// [`BREP_VERSION`].
    pub version: u32,
    /// Postfix operations: each pops its operands from a stack and pushes
    /// its result. A valid program leaves exactly one solid.
    pub ops: Vec<BrepOp>,
}

/// One segment of a wire, from the end of the segment before it (the
/// current point).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BrepSeg {
    /// A straight edge to `to`.
    Line { to: Point2 },
    /// A circular edge to `to` through `mid`, the point half way round.
    /// `ccw` is the wire's sense of travel about `center`. `center` and
    /// `radius` are the circle as stated; the edge is built through the
    /// three points. With `reversed` the curve is built from `to` back to
    /// the current point (R9.4).
    Arc {
        to: Point2,
        center: Point2,
        mid: Point2,
        radius: f64,
        ccw: bool,
        reversed: bool,
    },
    /// One spline edge interpolated through `fit` at `params`, running from
    /// the first fit point to the last. `check` are the other samples of
    /// the same curve, at `check_params`; `dev` bounds how far the polyline
    /// through all the samples is from the model's curve. The shim holds
    /// the spline within `tol` of that curve along its whole length,
    /// refining the fit with check points where it misses, and fails with
    /// a typed error only when every sample of a span is a fit point (the
    /// module's **spline** rules). The wire enters at the first fit point,
    /// or with `reversed` at the last (R9.4).
    Spline {
        fit: Vec<Point2>,
        params: Vec<f64>,
        check: Vec<Point2>,
        check_params: Vec<f64>,
        tol: f64,
        dev: f64,
        reversed: bool,
    },
}

/// One operation of a [`BrepProgram`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BrepOp {
    /// Names the tree node (and its component) the following operations
    /// belong to, so a failure can name it.
    Mark {
        node: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        component: Option<String>,
    },
    /// Pushes a closed wire in the plane `frame` (`[u, v]` is
    /// `frame * (u, v, 0)`), from `start` through `segs` back to `start`,
    /// counter-clockwise seen from the frame's +Z side.
    Wire {
        frame: Mat34,
        start: Point2,
        segs: Vec<BrepSeg>,
    },
    /// Pushes a full circle as a closed wire in the plane `frame`.
    CircleWire {
        frame: Mat34,
        center: Point2,
        r: f64,
    },
    /// Pops `holes` wires, then the outer wire under them; pushes the planar
    /// face they bound.
    Face { holes: u32 },
    /// Pops a face; pushes the solid it sweeps in a full turn about the line
    /// through `origin` along `dir`.
    Revolve { origin: [f64; 3], dir: [f64; 3] },
    /// Pops a face; pushes the prism it sweeps along `dir` (direction and
    /// length).
    Prism { dir: [f64; 3] },
    /// Pops `sections` wires (the last pushed is the last section); pushes
    /// the capped ruled solid through them.
    Loft { sections: u32 },
    /// Pops a solid; pushes it moved by the rigid transform `m`.
    Transform { m: Mat34 },
    /// Pops `operands` solids; pushes their union.
    Fuse { operands: u32 },
    /// Pops `cutters` solids, then the base under them; pushes the base with
    /// the cutters removed.
    Cut { cutters: u32 },
    /// Pops `operands` solids; pushes what they share.
    Common { operands: u32 },
    /// Pops a solid; pushes it with faces on the same surface merged.
    Unify,
}

/// The exact surface one segment of a profile sweeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Surface {
    /// A cap, an extruded line, a line revolved at right angles to the axis,
    /// or a loft between two lines in one plane.
    Plane,
    /// A line revolved parallel to the axis, or an extruded arc or circle.
    Cylinder,
    /// Any other revolved line.
    Cone,
    /// A revolved arc whose centre is on the axis.
    Sphere,
    /// A revolved arc or circle whose whole circle clears the axis.
    Torus,
    /// A revolved spline, or a revolved arc whose circle crosses the axis
    /// (an ogive).
    Revolution,
    /// An extruded spline.
    Extrusion,
    /// A loft between two segments that do not share a plane.
    Ruled,
}

/// One revolve, prism or loft of a program and the surfaces it makes, before
/// any boolean: one per swept segment in wire order (outer wire first, then
/// holes; for a loft, span by span), then the two caps of a prism or loft.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Primitive {
    /// Index of the revolve, prism or loft in [`BrepProgram::ops`].
    pub op: usize,
    /// The node the operation is marked with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<String>,
    pub surfaces: Vec<Surface>,
}

// ---------------------------------------------------------------- bytes

fn bad(message: impl AsRef<str>) -> SolidError {
    SolidError::new(
        SolidErrorKind::Brep,
        format!("not a B-rep program: {}", message.as_ref()),
    )
}

/// A little-endian writer.
struct Out(Vec<u8>);

impl Out {
    fn u32(&mut self, v: u32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }

    fn count(&mut self, n: usize) -> Result<(), SolidError> {
        let v = u32::try_from(n).map_err(|_| {
            SolidError::new(
                SolidErrorKind::Brep,
                format!("a B-rep program cannot hold a count of {n}"),
            )
        })?;
        self.u32(v);
        Ok(())
    }

    fn f64(&mut self, v: f64) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }

    fn pt(&mut self, p: Point2) {
        self.f64(p[0]);
        self.f64(p[1]);
    }

    fn vec(&mut self, v: [f64; 3]) {
        v.iter().for_each(|x| self.f64(*x));
    }

    fn mat(&mut self, m: &Mat34) {
        m.iter().flatten().for_each(|x| self.f64(*x));
    }

    fn str(&mut self, s: &str) -> Result<(), SolidError> {
        self.count(s.len())?;
        self.0.extend_from_slice(s.as_bytes());
        Ok(())
    }
}

fn write_seg(out: &mut Out, seg: &BrepSeg) -> Result<(), SolidError> {
    match seg {
        BrepSeg::Line { to } => {
            out.u32(code::SEG_LINE);
            out.pt(*to);
        }
        BrepSeg::Arc {
            to,
            center,
            mid,
            radius,
            ccw,
            reversed,
        } => {
            out.u32(code::SEG_ARC);
            let mut flags = 0;
            if *ccw {
                flags |= code::ARC_CCW;
            }
            if *reversed {
                flags |= code::ARC_REVERSED;
            }
            out.u32(flags);
            out.pt(*to);
            out.pt(*center);
            out.pt(*mid);
            out.f64(*radius);
        }
        BrepSeg::Spline {
            fit,
            params,
            check,
            check_params,
            tol,
            dev,
            reversed,
        } => {
            if params.len() != fit.len() || check_params.len() != check.len() {
                return Err(SolidError::new(
                    SolidErrorKind::Brep,
                    "a spline needs one parameter per fit point and per check point",
                ));
            }
            out.u32(code::SEG_SPLINE);
            out.u32(if *reversed { code::SPLINE_REVERSED } else { 0 });
            out.count(fit.len())?;
            out.count(check.len())?;
            out.f64(*tol);
            out.f64(*dev);
            fit.iter().for_each(|p| out.pt(*p));
            params.iter().for_each(|t| out.f64(*t));
            check.iter().for_each(|p| out.pt(*p));
            check_params.iter().for_each(|t| out.f64(*t));
        }
    }
    Ok(())
}

/// The record code and payload of one operation.
fn op_payload(op: &BrepOp) -> Result<(u32, Vec<u8>), SolidError> {
    let mut out = Out(Vec::new());
    let code = match op {
        BrepOp::Mark { node, component } => {
            out.str(node)?;
            match component {
                Some(c) => {
                    out.u32(1);
                    out.str(c)?;
                }
                None => out.u32(0),
            }
            code::MARK
        }
        BrepOp::Wire { frame, start, segs } => {
            out.mat(frame);
            out.pt(*start);
            out.count(segs.len())?;
            for seg in segs {
                write_seg(&mut out, seg)?;
            }
            code::WIRE
        }
        BrepOp::CircleWire { frame, center, r } => {
            out.mat(frame);
            out.pt(*center);
            out.f64(*r);
            code::CIRCLE
        }
        BrepOp::Face { holes } => {
            out.u32(*holes);
            code::FACE
        }
        BrepOp::Revolve { origin, dir } => {
            out.vec(*origin);
            out.vec(*dir);
            code::REVOLVE
        }
        BrepOp::Prism { dir } => {
            out.vec(*dir);
            code::PRISM
        }
        BrepOp::Loft { sections } => {
            out.u32(*sections);
            code::LOFT
        }
        BrepOp::Transform { m } => {
            out.mat(m);
            code::TRANSFORM
        }
        BrepOp::Fuse { operands } => {
            out.u32(*operands);
            code::FUSE
        }
        BrepOp::Cut { cutters } => {
            out.u32(*cutters);
            code::CUT
        }
        BrepOp::Common { operands } => {
            out.u32(*operands);
            code::COMMON
        }
        BrepOp::Unify => code::UNIFY,
    };
    Ok((code, out.0))
}

/// A little-endian reader over a slice.
struct In<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> In<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], SolidError> {
        let end = self
            .at
            .checked_add(n)
            .filter(|end| *end <= self.bytes.len())
            .ok_or_else(|| bad("the input ends early"))?;
        let out = &self.bytes[self.at..end];
        self.at = end;
        Ok(out)
    }

    fn u32(&mut self) -> Result<u32, SolidError> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn f64(&mut self) -> Result<f64, SolidError> {
        let b = self.take(8)?;
        Ok(f64::from_le_bytes([
            b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        ]))
    }

    fn pt(&mut self) -> Result<Point2, SolidError> {
        Ok([self.f64()?, self.f64()?])
    }

    fn vec(&mut self) -> Result<[f64; 3], SolidError> {
        Ok([self.f64()?, self.f64()?, self.f64()?])
    }

    fn mat(&mut self) -> Result<Mat34, SolidError> {
        let mut m = IDENTITY;
        for cell in m.iter_mut().flatten() {
            *cell = self.f64()?;
        }
        Ok(m)
    }

    fn str(&mut self) -> Result<String, SolidError> {
        let n = self.u32()? as usize;
        let text = std::str::from_utf8(self.take(n)?).map_err(|_| bad("a name is not UTF-8"))?;
        Ok(text.to_string())
    }

    /// `n` values of `size` bytes each, read one at a time by `one`. The
    /// bytes are known to be there before anything is allocated.
    fn many<T>(
        &mut self,
        n: u32,
        size: usize,
        one: impl Fn(&mut In<'a>) -> Result<T, SolidError>,
    ) -> Result<Vec<T>, SolidError> {
        let need = (n as usize)
            .checked_mul(size)
            .ok_or_else(|| bad("a count is too large"))?;
        if self.bytes.len() - self.at < need {
            return Err(bad("the input ends early"));
        }
        (0..n).map(|_| one(self)).collect()
    }

    fn flags(&mut self, known: u32) -> Result<u32, SolidError> {
        let flags = self.u32()?;
        if flags & !known != 0 {
            return Err(bad(format!("unknown flag bits {flags:#x}")));
        }
        Ok(flags)
    }
}

fn read_seg(input: &mut In<'_>) -> Result<BrepSeg, SolidError> {
    match input.u32()? {
        code::SEG_LINE => Ok(BrepSeg::Line { to: input.pt()? }),
        code::SEG_ARC => {
            let flags = input.flags(code::ARC_CCW | code::ARC_REVERSED)?;
            Ok(BrepSeg::Arc {
                to: input.pt()?,
                center: input.pt()?,
                mid: input.pt()?,
                radius: input.f64()?,
                ccw: flags & code::ARC_CCW != 0,
                reversed: flags & code::ARC_REVERSED != 0,
            })
        }
        code::SEG_SPLINE => {
            let flags = input.flags(code::SPLINE_REVERSED)?;
            let nf = input.u32()?;
            let nc = input.u32()?;
            let tol = input.f64()?;
            let dev = input.f64()?;
            Ok(BrepSeg::Spline {
                fit: input.many(nf, 16, In::pt)?,
                params: input.many(nf, 8, In::f64)?,
                check: input.many(nc, 16, In::pt)?,
                check_params: input.many(nc, 8, In::f64)?,
                tol,
                dev,
                reversed: flags & code::SPLINE_REVERSED != 0,
            })
        }
        other => Err(bad(format!("unknown segment kind {other}"))),
    }
}

fn read_op(code: u32, input: &mut In<'_>) -> Result<BrepOp, SolidError> {
    Ok(match code {
        code::MARK => {
            let node = input.str()?;
            let component = match input.u32()? {
                0 => None,
                1 => Some(input.str()?),
                other => return Err(bad(format!("a mark's component flag is {other}"))),
            };
            BrepOp::Mark { node, component }
        }
        code::WIRE => {
            let frame = input.mat()?;
            let start = input.pt()?;
            let n = input.u32()?;
            // The shortest segment is a line: a kind and a point.
            if (input.bytes.len() - input.at) / 20 < n as usize {
                return Err(bad("the input ends early"));
            }
            let segs = (0..n)
                .map(|_| read_seg(input))
                .collect::<Result<Vec<_>, _>>()?;
            BrepOp::Wire { frame, start, segs }
        }
        code::CIRCLE => BrepOp::CircleWire {
            frame: input.mat()?,
            center: input.pt()?,
            r: input.f64()?,
        },
        code::FACE => BrepOp::Face {
            holes: input.u32()?,
        },
        code::REVOLVE => BrepOp::Revolve {
            origin: input.vec()?,
            dir: input.vec()?,
        },
        code::PRISM => BrepOp::Prism { dir: input.vec()? },
        code::LOFT => BrepOp::Loft {
            sections: input.u32()?,
        },
        code::TRANSFORM => BrepOp::Transform { m: input.mat()? },
        code::FUSE => BrepOp::Fuse {
            operands: input.u32()?,
        },
        code::CUT => BrepOp::Cut {
            cutters: input.u32()?,
        },
        code::COMMON => BrepOp::Common {
            operands: input.u32()?,
        },
        code::UNIFY => BrepOp::Unify,
        other => return Err(bad(format!("unknown record code {other}"))),
    })
}

// ---------------------------------------------------------------- the stack

/// What a program's stack holds: a wire or a face as the indexes of the
/// wire records it is made of, or a solid.
enum Item {
    Wire(usize),
    Face(Vec<usize>),
    Solid,
}

fn op_name(op: &BrepOp) -> &'static str {
    match op {
        BrepOp::Mark { .. } => "mark",
        BrepOp::Wire { .. } => "wire",
        BrepOp::CircleWire { .. } => "circle",
        BrepOp::Face { .. } => "face",
        BrepOp::Revolve { .. } => "revolve",
        BrepOp::Prism { .. } => "prism",
        BrepOp::Loft { .. } => "loft",
        BrepOp::Transform { .. } => "transform",
        BrepOp::Fuse { .. } => "fuse",
        BrepOp::Cut { .. } => "cut",
        BrepOp::Common { .. } => "common",
        BrepOp::Unify => "unify",
    }
}

fn pop_wire(stack: &mut Vec<Item>) -> Result<usize, String> {
    match stack.pop() {
        Some(Item::Wire(at)) => Ok(at),
        Some(_) => Err("needs a wire and the stack holds something else".into()),
        None => Err("needs a wire and the stack is empty".into()),
    }
}

fn pop_solids(stack: &mut Vec<Item>, n: usize) -> Result<(), String> {
    for _ in 0..n {
        match stack.pop() {
            Some(Item::Solid) => {}
            Some(_) => return Err("needs a solid and the stack holds something else".into()),
            None => return Err("needs a solid and the stack is empty".into()),
        }
    }
    Ok(())
}

fn pop_face(stack: &mut Vec<Item>) -> Result<Vec<usize>, String> {
    match stack.pop() {
        Some(Item::Face(wires)) => Ok(wires),
        Some(_) => Err("needs a face and the stack holds something else".into()),
        None => Err("needs a face and the stack is empty".into()),
    }
}

fn finite(values: &[f64]) -> bool {
    values.iter().all(|v| v.is_finite())
}

/// The own rules of one wire or circle record.
fn check_wire(op: &BrepOp) -> Result<(), String> {
    match op {
        BrepOp::CircleWire { frame, center, r } => {
            if !is_rigid(frame, RIGID_TOL) {
                return Err("its frame is not a rotation and a shift".into());
            }
            if !(finite(center) && r.is_finite() && *r > 0.0) {
                return Err("it needs a finite centre and a positive radius".into());
            }
        }
        BrepOp::Wire { frame, start, segs } => {
            if !is_rigid(frame, RIGID_TOL) {
                return Err("its frame is not a rotation and a shift".into());
            }
            if segs.is_empty() {
                return Err("it has no segments".into());
            }
            if !finite(start) {
                return Err("its start is not finite".into());
            }
            let mut at = *start;
            for (k, seg) in segs.iter().enumerate() {
                match seg {
                    BrepSeg::Line { to } => {
                        if !finite(to) {
                            return Err(format!("segment {k} is not finite"));
                        }
                    }
                    BrepSeg::Arc {
                        to,
                        center,
                        mid,
                        radius,
                        ..
                    } => {
                        if !(finite(to) && finite(center) && finite(mid) && radius.is_finite()) {
                            return Err(format!("segment {k} is not finite"));
                        }
                        if *radius <= 0.0 {
                            return Err(format!("arc segment {k} has no radius"));
                        }
                    }
                    BrepSeg::Spline {
                        fit,
                        params,
                        check,
                        check_params,
                        tol,
                        dev,
                        reversed,
                    } => {
                        if fit.len() < 2
                            || params.len() != fit.len()
                            || check_params.len() != check.len()
                        {
                            return Err(format!(
                                "spline segment {k} needs two or more fit points and one parameter for each fit and check point"
                            ));
                        }
                        if !(fit.iter().all(|p| finite(p))
                            && check.iter().all(|p| finite(p))
                            && finite(params)
                            && finite(check_params)
                            && tol.is_finite()
                            && dev.is_finite())
                        {
                            return Err(format!("segment {k} is not finite"));
                        }
                        if *tol <= 0.0 || *dev < 0.0 || params.windows(2).any(|w| w[1] <= w[0]) {
                            return Err(format!(
                                "spline segment {k} needs increasing parameters, a positive tolerance and a deviation of 0 or more"
                            ));
                        }
                        // Each check point strictly between the first and
                        // last fit point, in order, at no fit point's
                        // parameter: one curve's samples.
                        let (first, last) = (params[0], params[params.len() - 1]);
                        if check_params.windows(2).any(|w| w[1] <= w[0])
                            || check_params.iter().any(|t| {
                                !(*t > first && *t < last)
                                    || params.binary_search_by(|p| p.total_cmp(t)).is_ok()
                            })
                        {
                            return Err(format!(
                                "spline segment {k}'s check points are not samples between its fit points"
                            ));
                        }
                        let enters = if *reversed {
                            fit[fit.len() - 1]
                        } else {
                            fit[0]
                        };
                        if enters != at {
                            return Err(format!(
                                "spline segment {k} does not start where the segment before it ends"
                            ));
                        }
                    }
                }
                at = seg_end(seg);
            }
            if at != *start {
                return Err("it does not end where it starts".into());
            }
        }
        _ => {}
    }
    Ok(())
}

/// Where a segment ends, in wire order. A spline has at least one fit point
/// wherever this is called.
fn seg_end(seg: &BrepSeg) -> Point2 {
    match seg {
        BrepSeg::Line { to } | BrepSeg::Arc { to, .. } => *to,
        BrepSeg::Spline { fit, reversed, .. } => {
            if *reversed {
                fit[0]
            } else {
                fit[fit.len() - 1]
            }
        }
    }
}

/// True when two wire records can be sections of one loft.
fn sections_match(a: &BrepOp, b: &BrepOp) -> bool {
    match (a, b) {
        (BrepOp::CircleWire { .. }, BrepOp::CircleWire { .. }) => true,
        (BrepOp::Wire { segs: a, .. }, BrepOp::Wire { segs: b, .. }) => {
            a.len() == b.len()
                && a.iter().zip(b).all(|pair| match pair {
                    (BrepSeg::Line { .. }, BrepSeg::Line { .. }) => true,
                    (
                        BrepSeg::Arc {
                            ccw: a,
                            reversed: ra,
                            ..
                        },
                        BrepSeg::Arc {
                            ccw: b,
                            reversed: rb,
                            ..
                        },
                    ) => a == b && ra == rb,
                    (
                        BrepSeg::Spline {
                            params: a,
                            check_params: ca,
                            reversed: ra,
                            ..
                        },
                        BrepSeg::Spline {
                            params: b,
                            check_params: cb,
                            reversed: rb,
                            ..
                        },
                    ) => a == b && ca == cb && ra == rb,
                    _ => false,
                })
        }
        _ => false,
    }
}

fn dot3(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn sub3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn in_space(frame: &Mat34, p: Point2) -> [f64; 3] {
    apply(frame, [p[0], p[1], 0.0])
}

/// The surfaces a wire record sweeps about an axis: its position along the
/// axis and its distance from it are all that matter.
fn revolved_surfaces(wire: &BrepOp, origin: [f64; 3], dir: [f64; 3], out: &mut Vec<Surface>) {
    let axial = |frame: &Mat34, p: Point2| -> (f64, f64) {
        let w = sub3(in_space(frame, p), origin);
        let along = dot3(w, dir);
        let off = sub3(w, [along * dir[0], along * dir[1], along * dir[2]]);
        (along, dot3(off, off).sqrt())
    };
    let of_circle = |frame: &Mat34, center: Point2, radius: f64| {
        let (_, off) = axial(frame, center);
        if off <= AXIS_TOL_MM {
            Surface::Sphere
        } else if off >= radius - AXIS_TOL_MM {
            Surface::Torus
        } else {
            Surface::Revolution
        }
    };
    match wire {
        BrepOp::CircleWire { frame, center, r } => out.push(of_circle(frame, *center, *r)),
        BrepOp::Wire { frame, start, segs } => {
            let mut at = *start;
            for seg in segs {
                match seg {
                    BrepSeg::Line { to } => {
                        let (x0, r0) = axial(frame, at);
                        let (x1, r1) = axial(frame, *to);
                        if r0 <= AXIS_TOL_MM && r1 <= AXIS_TOL_MM {
                            // On the axis: it sweeps nothing.
                        } else if (x1 - x0).abs() <= AXIS_TOL_MM {
                            out.push(Surface::Plane);
                        } else if (r1 - r0).abs() <= AXIS_TOL_MM {
                            out.push(Surface::Cylinder);
                        } else {
                            out.push(Surface::Cone);
                        }
                    }
                    BrepSeg::Arc { center, radius, .. } => {
                        out.push(of_circle(frame, *center, *radius));
                    }
                    BrepSeg::Spline { .. } => out.push(Surface::Revolution),
                }
                at = seg_end(seg);
            }
        }
        _ => {}
    }
}

fn extruded_surfaces(wire: &BrepOp, out: &mut Vec<Surface>) {
    match wire {
        BrepOp::CircleWire { .. } => out.push(Surface::Cylinder),
        BrepOp::Wire { segs, .. } => out.extend(segs.iter().map(|seg| match seg {
            BrepSeg::Line { .. } => Surface::Plane,
            BrepSeg::Arc { .. } => Surface::Cylinder,
            BrepSeg::Spline { .. } => Surface::Extrusion,
        })),
        _ => {}
    }
}

/// The surfaces between two neighbouring sections of a loft.
fn lofted_surfaces(a: &BrepOp, b: &BrepOp, out: &mut Vec<Surface>) {
    let (
        BrepOp::Wire {
            frame: fa,
            start: sa,
            segs: a,
        },
        BrepOp::Wire {
            frame: fb,
            start: sb,
            segs: b,
        },
    ) = (a, b)
    else {
        out.push(Surface::Ruled);
        return;
    };
    let (mut at_a, mut at_b) = (*sa, *sb);
    for (seg_a, seg_b) in a.iter().zip(b) {
        let surface = match (seg_a, seg_b) {
            (BrepSeg::Line { to: to_a }, BrepSeg::Line { to: to_b }) => {
                // Four corners in one plane: the ruled surface is that plane.
                let p = in_space(fa, at_a);
                let u = sub3(in_space(fa, *to_a), p);
                let v = sub3(in_space(fb, at_b), p);
                let w = sub3(in_space(fb, *to_b), p);
                let normal = cross3(u, v);
                let scale = (dot3(normal, normal) * dot3(w, w)).sqrt();
                if dot3(normal, w).abs() <= 1.0e-9 * scale.max(1.0) {
                    Surface::Plane
                } else {
                    Surface::Ruled
                }
            }
            _ => Surface::Ruled,
        };
        out.push(surface);
        at_a = seg_end(seg_a);
        at_b = seg_end(seg_b);
    }
}

impl BrepProgram {
    /// The program as the bytes the shim reads, in the format this module's
    /// documentation describes. The layout is fixed by a committed fixture;
    /// a change to it raises [`BREP_VERSION`].
    /// cite: n/a serialisation, no physics
    pub fn to_bytes(&self) -> Result<Vec<u8>, SolidError> {
        let mut out = Out(Vec::new());
        out.0.extend_from_slice(&BREP_MAGIC);
        out.u32(self.version);
        out.count(self.ops.len())?;
        for op in &self.ops {
            let (code, payload) = op_payload(op)?;
            out.u32(code);
            out.count(payload.len())?;
            out.0.extend_from_slice(&payload);
        }
        Ok(out.0)
    }

    /// Reads a program back from [`BrepProgram::to_bytes`], refusing what
    /// the format says a walker refuses. It does not run the program's
    /// stack; [`BrepProgram::check`] does.
    /// cite: n/a serialisation, no physics
    pub fn from_bytes(bytes: &[u8]) -> Result<BrepProgram, SolidError> {
        let mut input = In { bytes, at: 0 };
        if input.take(4)? != BREP_MAGIC {
            return Err(bad("the first four bytes are not RWBP"));
        }
        let version = input.u32()?;
        if version != BREP_VERSION {
            return Err(bad(format!(
                "it is version {version} and this build reads version {BREP_VERSION}"
            )));
        }
        let count = input.u32()?;
        // The shortest record is a code and a size.
        if (bytes.len() - input.at) / 8 < count as usize {
            return Err(bad("the input ends early"));
        }
        let mut ops = Vec::with_capacity(count as usize);
        for index in 0..count {
            let code = input.u32()?;
            let size = input.u32()? as usize;
            let mut payload = In {
                bytes: input.take(size)?,
                at: 0,
            };
            let op = read_op(code, &mut payload)?;
            if payload.at != size {
                return Err(bad(format!(
                    "record {index} ({}) has {size} bytes of payload and needs {}",
                    op_name(&op),
                    payload.at
                )));
            }
            ops.push(op);
        }
        if input.at != bytes.len() {
            return Err(bad("there are bytes after the last record"));
        }
        Ok(BrepProgram { version, ops })
    }

    /// The node and component that operation `op` is marked with: those of
    /// the last mark at or before it. The shim reports a failure by the
    /// index of the record that failed, and this names the node (R9.6).
    /// cite: n/a lookup, no physics
    #[must_use]
    pub fn blame(&self, op: usize) -> (Option<&str>, Option<&str>) {
        let upto = self.ops.len().min(op.saturating_add(1));
        self.ops[..upto]
            .iter()
            .rev()
            .find_map(|o| match o {
                BrepOp::Mark { node, component } => {
                    Some((Some(node.as_str()), component.as_deref()))
                }
                _ => None,
            })
            .unwrap_or((None, None))
    }

    /// A B-rep error about operation `op`, naming the node and component it
    /// is marked with.
    /// cite: n/a constructor, no physics
    #[must_use]
    pub fn error_at(&self, op: usize, message: impl Into<String>) -> SolidError {
        let (node, component) = self.blame(op);
        let mut e = SolidError::new(SolidErrorKind::Brep, message);
        if let Some(node) = node {
            e = e.at_node(node);
        }
        if let Some(component) = component {
            e = e.for_component(component);
        }
        e
    }

    /// Runs the program's stack without building anything. `sweep` is
    /// called for each revolve, prism and loft with its index and the wire
    /// records it sweeps (a face's outer wire first).
    fn run(&self, mut sweep: impl FnMut(usize, &[usize])) -> Result<(), SolidError> {
        if self.version != BREP_VERSION {
            return Err(SolidError::new(
                SolidErrorKind::Brep,
                format!(
                    "the B-rep program is version {} and this build reads version {BREP_VERSION}",
                    self.version
                ),
            ));
        }
        let mut stack: Vec<Item> = Vec::new();
        for (at, op) in self.ops.iter().enumerate() {
            let step = (|| -> Result<(), String> {
                match op {
                    BrepOp::Mark { .. } => {}
                    BrepOp::Wire { .. } | BrepOp::CircleWire { .. } => {
                        check_wire(op)?;
                        stack.push(Item::Wire(at));
                    }
                    BrepOp::Face { holes } => {
                        let mut wires = (0..*holes)
                            .map(|_| pop_wire(&mut stack))
                            .collect::<Result<Vec<_>, _>>()?;
                        wires.push(pop_wire(&mut stack)?);
                        wires.reverse();
                        let frame_of = |w: usize| match &self.ops[w] {
                            BrepOp::Wire { frame, .. } | BrepOp::CircleWire { frame, .. } => *frame,
                            _ => IDENTITY,
                        };
                        if wires.iter().any(|w| frame_of(*w) != frame_of(wires[0])) {
                            return Err("its wires do not share one frame".into());
                        }
                        stack.push(Item::Face(wires));
                    }
                    BrepOp::Revolve { origin, dir } => {
                        if !(finite(origin) && (dot3(*dir, *dir) - 1.0).abs() <= RIGID_TOL) {
                            return Err(
                                "its axis needs a finite origin and a unit direction".into()
                            );
                        }
                        let wires = pop_face(&mut stack)?;
                        sweep(at, &wires);
                        stack.push(Item::Solid);
                    }
                    BrepOp::Prism { dir } => {
                        if !(finite(dir) && dot3(*dir, *dir) > 0.0) {
                            return Err("its direction needs a length".into());
                        }
                        let wires = pop_face(&mut stack)?;
                        sweep(at, &wires);
                        stack.push(Item::Solid);
                    }
                    BrepOp::Loft { sections } => {
                        if *sections < 2 {
                            return Err("it needs two or more sections".into());
                        }
                        let mut wires = (0..*sections)
                            .map(|_| pop_wire(&mut stack))
                            .collect::<Result<Vec<_>, _>>()?;
                        wires.reverse();
                        if wires
                            .iter()
                            .any(|w| !sections_match(&self.ops[wires[0]], &self.ops[*w]))
                        {
                            return Err("its sections do not share one segment list".into());
                        }
                        sweep(at, &wires);
                        stack.push(Item::Solid);
                    }
                    BrepOp::Transform { m } => {
                        if !is_rigid(m, RIGID_TOL) {
                            return Err("it is not a rotation and a shift".into());
                        }
                        pop_solids(&mut stack, 1)?;
                        stack.push(Item::Solid);
                    }
                    BrepOp::Fuse { operands } | BrepOp::Common { operands } => {
                        if *operands < 2 {
                            return Err("it needs two or more operands".into());
                        }
                        pop_solids(&mut stack, *operands as usize)?;
                        stack.push(Item::Solid);
                    }
                    BrepOp::Cut { cutters } => {
                        if *cutters < 1 {
                            return Err("it needs a cutter".into());
                        }
                        pop_solids(&mut stack, *cutters as usize + 1)?;
                        stack.push(Item::Solid);
                    }
                    BrepOp::Unify => {
                        pop_solids(&mut stack, 1)?;
                        stack.push(Item::Solid);
                    }
                }
                Ok(())
            })();
            step.map_err(|why| {
                self.error_at(at, format!("B-rep operation {at} ({}): {why}", op_name(op)))
            })?;
        }
        match stack.as_slice() {
            [Item::Solid] => Ok(()),
            _ => Err(SolidError::new(
                SolidErrorKind::Brep,
                format!(
                    "the B-rep program leaves {} items on its stack, not one solid",
                    stack.len()
                ),
            )),
        }
    }

    /// Checks that the program is one a walker can run: this version, every
    /// operation finds the operands it pops, every wire is closed and well
    /// formed, the sections of a loft match, and exactly one solid is left.
    /// Every program [`lower`] returns passes.
    /// cite: n/a structural validation, no physics
    pub fn check(&self) -> Result<(), SolidError> {
        self.run(|_, _| {})
    }

    /// Every revolve, prism and loft of the program with the exact surfaces
    /// it makes (R9.3), in program order. These are the faces of each swept
    /// solid before any boolean, one per segment; a kernel's census of a
    /// part that is one sweep should agree. Fails as [`BrepProgram::check`]
    /// does.
    /// cite: n/a classification of swept lines and circles, elementary geometry
    pub fn primitives(&self) -> Result<Vec<Primitive>, SolidError> {
        let mut out = Vec::new();
        self.run(|at, wires| {
            let mut surfaces = Vec::new();
            match &self.ops[at] {
                BrepOp::Revolve { origin, dir } => {
                    for w in wires {
                        revolved_surfaces(&self.ops[*w], *origin, *dir, &mut surfaces);
                    }
                }
                BrepOp::Prism { .. } => {
                    for w in wires {
                        extruded_surfaces(&self.ops[*w], &mut surfaces);
                    }
                    surfaces.extend([Surface::Plane; 2]);
                }
                BrepOp::Loft { .. } => {
                    for pair in wires.windows(2) {
                        lofted_surfaces(&self.ops[pair[0]], &self.ops[pair[1]], &mut surfaces);
                    }
                    surfaces.extend([Surface::Plane; 2]);
                }
                _ => {}
            }
            out.push(Primitive {
                op: at,
                node: self.blame(at).0.map(str::to_string),
                surfaces,
            });
        })?;
        Ok(out)
    }
}

// ---------------------------------------------------------------- lowering

fn invalid(message: impl Into<String>) -> SolidError {
    SolidError::new(SolidErrorKind::InvalidTree, message)
}

fn cross2(a: Point2, b: Point2) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}

/// A contour lowered to one closed wire, before it has a frame.
#[derive(Debug, Clone, PartialEq)]
enum Wire {
    Circle { center: Point2, r: f64 },
    Path { start: Point2, segs: Vec<BrepSeg> },
}

/// The point of an arc half way round between its ends. It lies on the
/// line through the centre at right angles to the chord, on the right of
/// the chord for a counter-clockwise arc and on its left for a clockwise
/// one, whatever the sweep. Only `sqrt` and arithmetic, so it has the same
/// bits on every target.
fn arc_mid(from: Point2, to: Point2, center: Point2, radius: f64, ccw: bool) -> Point2 {
    let chord = [to[0] - from[0], to[1] - from[1]];
    let len = (chord[0] * chord[0] + chord[1] * chord[1]).sqrt();
    let right = [chord[1] / len, -chord[0] / len];
    let side = if ccw { radius } else { -radius };
    [center[0] + side * right[0], center[1] + side * right[1]]
}

/// Which parameters a spline is fitted at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fit {
    /// The curve's own parameters, as the tree gives them: the sections of
    /// a loft share them, so a sample faces the sample of the same index.
    Shared,
    /// Chord length: free to choose where nothing else is lofted to it.
    ChordLength,
}

/// Steps of the grid tree lengths are on, per millimetre.
const GRID_STEPS_PER_MM: f64 = 1.0e6;

/// Steps a chord-length parameter is rounded to over its 0 to 1: twelve
/// digits, which a reader takes exactly (an integer below 2^53 over an
/// exact power of ten).
const PARAM_STEPS: f64 = 1.0e12;

/// The chord-length parameters of `points`: 0 at the first, then the
/// running length of the polyline through them over its whole length, so 1
/// at the last. `None` when two neighbours are one point, which leaves no
/// increasing parameter.
///
/// Fitted at these, a spline moves along the curve at nearly even speed
/// whatever parameter the curve was sampled in. A curve sampled in a
/// parameter that runs at zero speed at an end (a pointed nose sampled in
/// the square root of its length runs as `u^2` at its tip) is otherwise
/// fitted with a long first span whose cubic leaves the curve's side of the
/// axis, which no check point between samples can see.
///
/// The lengths are taken in steps of the 1e-6 mm grid the tree's lengths
/// are on, so each difference is a whole number and the parameters do not
/// depend on how the last bit of a point was parsed or computed; each
/// parameter is then rounded to [`PARAM_STEPS`], so it has few enough
/// digits that any JSON reader gives back the same bits.
fn chord_length(points: &[Point2]) -> Option<Vec<f64>> {
    let grid = |v: f64| (v * GRID_STEPS_PER_MM).round();
    let mut run = Vec::with_capacity(points.len());
    let mut total = 0.0_f64;
    run.push(0.0);
    for w in points.windows(2) {
        let dx = grid(w[1][0]) - grid(w[0][0]);
        let dy = grid(w[1][1]) - grid(w[0][1]);
        total += (dx * dx + dy * dy).sqrt();
        run.push(total);
    }
    let params: Vec<f64> = run
        .iter()
        .map(|d| (d / total * PARAM_STEPS).round() / PARAM_STEPS)
        .collect();
    let increasing = params.windows(2).all(|w| w[1] > w[0]);
    (total.is_finite() && increasing).then_some(params)
}

/// A sampled segment as one spline: every other sample a fit point, the
/// first and last always, and the samples between check points, each with
/// its parameter. A segment too short for that is fitted through all its
/// samples. With [`Fit::ChordLength`] the samples take their chord-length
/// parameters over all the samples, or the given ones where those do not
/// increase. `max_dev` is the segment's own bound on its polyline's
/// distance from the model's curve.
fn spline_of(points: &[Point2], params: &[f64], max_dev: f64, tol_mm: f64, fit: Fit) -> BrepSeg {
    let own;
    let params = match fit {
        Fit::Shared => params,
        Fit::ChordLength => match chord_length(points) {
            Some(p) => {
                own = p;
                &own[..]
            }
            None => params,
        },
    };
    let last = points.len() - 1;
    let alternate = points.len() >= MIN_SAMPLES_TO_ALTERNATE;
    let is_fit = |i: usize| !alternate || i.is_multiple_of(2) || i == last;
    let pick = |want: bool| -> Vec<Point2> {
        (0..=last)
            .filter(|i| is_fit(*i) == want)
            .map(|i| points[i])
            .collect()
    };
    BrepSeg::Spline {
        fit: pick(true),
        params: (0..=last)
            .filter(|i| is_fit(*i))
            .map(|i| params[i])
            .collect(),
        check: pick(false),
        check_params: (0..=last)
            .filter(|i| !is_fit(*i))
            .map(|i| params[i])
            .collect(),
        tol: tol_mm,
        dev: max_dev,
        reversed: false,
    }
}

/// Turns a spline's own direction round: the same curve from its other
/// end. A parameter `t` becomes `-t`, which is exact and keeps the list
/// increasing; `+ 0.0` keeps a zero positive.
fn flip_spline(
    fit: &mut [Point2],
    params: &mut [f64],
    check: &mut [Point2],
    check_params: &mut [f64],
) {
    fit.reverse();
    check.reverse();
    for list in [params, check_params] {
        list.reverse();
        for t in list.iter_mut() {
            *t = -*t + 0.0;
        }
    }
}

/// Twice the signed area a contour encloses: positive when it runs
/// counter-clockwise. The area under each arc is exact, so a contour made of
/// arcs alone (two half circles) has the right sign.
fn area2(contour: &Contour2) -> f64 {
    match contour {
        Contour2::Circle { r, .. } => TAU * r * r,
        Contour2::Path { start, segs } => {
            let mut sum = 0.0;
            let mut at = *start;
            for seg in segs {
                match seg {
                    Seg2::Line { to } => {
                        sum += cross2(at, *to);
                        at = *to;
                    }
                    Seg2::Arc {
                        to,
                        center,
                        radius,
                        ccw,
                    } => {
                        sum += cross2(at, *to);
                        let a = [at[0] - center[0], at[1] - center[1]];
                        let b = [to[0] - center[0], to[1] - center[1]];
                        // The counter-clockwise angle from a to b, in (0, 2 pi].
                        let mut turn = det::atan2(cross2(a, b), a[0] * b[0] + a[1] * b[1]);
                        if turn <= 0.0 {
                            turn += TAU;
                        }
                        let sweep = if *ccw { turn } else { TAU - turn };
                        // Between the chord and the arc.
                        let cap = radius * radius * (sweep - det::sin(sweep));
                        sum += if *ccw { cap } else { -cap };
                        at = *to;
                    }
                    Seg2::Sampled { points, .. } => {
                        for p in points.iter().skip(1) {
                            sum += cross2(at, *p);
                            at = *p;
                        }
                    }
                }
            }
            sum
        }
    }
}

/// True when the contour runs clockwise. A contour that encloses nothing is
/// an error.
fn runs_clockwise(contour: &Contour2) -> Result<bool, SolidError> {
    let area = area2(contour);
    if area == 0.0 || !area.is_finite() {
        return Err(invalid("the contour encloses no area"));
    }
    Ok(area < 0.0)
}

impl Wire {
    /// The contour as a wire in the direction it was drawn, every curve
    /// running with the wire.
    fn of(contour: &Contour2, tol_mm: f64, fit: Fit) -> Result<Wire, SolidError> {
        contour
            .validate(ARC_END_TOL_MM)
            .map_err(|e| invalid(e.to_string()))?;
        Ok(match contour {
            Contour2::Circle { center, r } => Wire::Circle {
                center: *center,
                r: *r,
            },
            Contour2::Path { start, segs } => {
                let mut at = *start;
                let mut out = Vec::with_capacity(segs.len());
                for seg in segs {
                    let lowered = match seg {
                        Seg2::Line { to } => BrepSeg::Line { to: *to },
                        Seg2::Arc {
                            to,
                            center,
                            radius,
                            ccw,
                        } => BrepSeg::Arc {
                            to: *to,
                            center: *center,
                            mid: arc_mid(at, *to, *center, *radius, *ccw),
                            radius: *radius,
                            ccw: *ccw,
                            reversed: false,
                        },
                        Seg2::Sampled {
                            points,
                            params,
                            max_dev,
                        } => spline_of(points, params, *max_dev, tol_mm, fit),
                    };
                    at = seg_end(&lowered);
                    out.push(lowered);
                }
                Wire::Path {
                    start: *start,
                    segs: out,
                }
            }
        })
    }

    /// The contour as a counter-clockwise wire, every spline fitted at
    /// chord length: a revolve's or an extrude's own wire.
    fn counter_clockwise(contour: &Contour2, tol_mm: f64) -> Result<Wire, SolidError> {
        let mut wire = Wire::of(contour, tol_mm, Fit::ChordLength)?;
        if runs_clockwise(contour)? {
            wire.turn_round();
        }
        Ok(wire)
    }

    /// The same wire from the same start, the other way round. Curves turn
    /// with it, so each still runs with the wire.
    fn turn_round(&mut self) {
        let Wire::Path { start, segs } = self else {
            // A circle record is counter-clockwise by definition.
            return;
        };
        // Where each segment started.
        let mut from = Vec::with_capacity(segs.len());
        let mut at = *start;
        for seg in segs.iter() {
            from.push(at);
            at = seg_end(seg);
        }
        let mut turned = Vec::with_capacity(segs.len());
        for (seg, from) in segs.drain(..).zip(from).rev() {
            turned.push(match seg {
                BrepSeg::Line { .. } => BrepSeg::Line { to: from },
                BrepSeg::Arc {
                    center,
                    mid,
                    radius,
                    ccw,
                    reversed,
                    ..
                } => BrepSeg::Arc {
                    to: from,
                    center,
                    mid,
                    radius,
                    ccw: !ccw,
                    reversed,
                },
                BrepSeg::Spline {
                    mut fit,
                    mut params,
                    mut check,
                    mut check_params,
                    tol,
                    dev,
                    reversed,
                } => {
                    flip_spline(&mut fit, &mut params, &mut check, &mut check_params);
                    BrepSeg::Spline {
                        fit,
                        params,
                        check,
                        check_params,
                        tol,
                        dev,
                        reversed,
                    }
                }
            });
        }
        *segs = turned;
    }

    /// R9.4: in a profile revolved about `v = 0`, an arc or spline with
    /// exactly one end on the axis is built from that end. The wire is not
    /// changed; a curve that the wire runs towards the axis is flagged
    /// `reversed`, and a spline's own points are put in the curve's order.
    fn tip_first(&mut self) {
        let Wire::Path { start, segs } = self else {
            return;
        };
        let on_axis = |p: Point2| p[1].abs() <= AXIS_TOL_MM;
        let mut at = *start;
        for seg in segs.iter_mut() {
            let end = seg_end(seg);
            if on_axis(end) && !on_axis(at) {
                match seg {
                    BrepSeg::Line { .. } => {}
                    BrepSeg::Arc { reversed, .. } => *reversed = true,
                    BrepSeg::Spline {
                        fit,
                        params,
                        check,
                        check_params,
                        reversed,
                        ..
                    } => {
                        flip_spline(fit, params, check, check_params);
                        *reversed = true;
                    }
                }
            }
            at = end;
        }
    }

    fn into_op(self, frame: Mat34) -> BrepOp {
        match self {
            Wire::Circle { center, r } => BrepOp::CircleWire { frame, center, r },
            Wire::Path { start, segs } => BrepOp::Wire { frame, start, segs },
        }
    }
}

/// True when two contours can be sections of one loft: both circles, or
/// the same segments in the same order with arcs of the same sense and
/// sampled segments with the same parameters, every one of them.
fn contours_match(a: &Contour2, b: &Contour2) -> bool {
    match (a, b) {
        (Contour2::Circle { .. }, Contour2::Circle { .. }) => true,
        (Contour2::Path { segs: a, .. }, Contour2::Path { segs: b, .. }) => {
            a.len() == b.len()
                && a.iter().zip(b).all(|pair| match pair {
                    (Seg2::Line { .. }, Seg2::Line { .. }) => true,
                    (Seg2::Arc { ccw: a, .. }, Seg2::Arc { ccw: b, .. }) => a == b,
                    (Seg2::Sampled { params: a, .. }, Seg2::Sampled { params: b, .. }) => a == b,
                    _ => false,
                })
        }
        _ => false,
    }
}

fn count(n: usize, what: &str) -> Result<u32, SolidError> {
    u32::try_from(n).map_err(|_| invalid(format!("{n} {what} are too many for one operation")))
}

fn lower_revolve(profile: &Contour2, tol_mm: f64) -> Result<Vec<BrepOp>, SolidError> {
    // The producers refuse a section that crosses itself; a face cannot be
    // made of one.
    if let Some(at) = contour_crossing(profile) {
        return Err(invalid(format!(
            "a revolved section crosses itself near ({:.3}, {:.3})",
            at[0], at[1]
        )));
    }
    let mut wire = Wire::counter_clockwise(profile, tol_mm)?;
    if contour_box(profile).0[1] < -AXIS_TOL_MM {
        return Err(invalid(
            "a revolved profile reaches below its axis (a negative radius)",
        ));
    }
    wire.tip_first();
    Ok(vec![
        wire.into_op(IDENTITY),
        BrepOp::Face { holes: 0 },
        // The tree's revolve: `[x, r]` in the XY plane, about +X.
        BrepOp::Revolve {
            origin: [0.0; 3],
            dir: [1.0, 0.0, 0.0],
        },
    ])
}

fn lower_extrude(region: &Region2, height: f64, tol_mm: f64) -> Result<Vec<BrepOp>, SolidError> {
    if !(height.is_finite() && height > 0.0) {
        return Err(invalid(format!(
            "an extrude needs a positive height, not {height}"
        )));
    }
    let mut ops = vec![Wire::counter_clockwise(&region.outer, tol_mm)?.into_op(IDENTITY)];
    for hole in &region.holes {
        ops.push(Wire::counter_clockwise(hole, tol_mm)?.into_op(IDENTITY));
    }
    ops.push(BrepOp::Face {
        holes: count(region.holes.len(), "holes")?,
    });
    // The tree's extrude: the region in the XY plane, swept along +Z.
    ops.push(BrepOp::Prism {
        dir: [0.0, 0.0, height],
    });
    Ok(ops)
}

fn lower_loft(sections: &[LoftSection], tol_mm: f64) -> Result<Vec<BrepOp>, SolidError> {
    if sections.len() < 2 {
        return Err(invalid("a loft needs two or more sections"));
    }
    let mut wires: Vec<Wire> = Vec::with_capacity(sections.len());
    let mut clockwise = None;
    for section in sections {
        if !is_rigid(&section.frame, RIGID_TOL) {
            return Err(invalid(
                "the frame of a loft section is not a rotation and a shift",
            ));
        }
        let wire = Wire::of(&section.contour, tol_mm, Fit::Shared)?;
        if !contours_match(&sections[0].contour, &section.contour) {
            return Err(invalid(
                "the sections of a loft do not share one segment list",
            ));
        }
        let this = runs_clockwise(&section.contour)?;
        if *clockwise.get_or_insert(this) != this {
            return Err(invalid(
                "the sections of a loft do not all run the same way round",
            ));
        }
        wires.push(wire);
    }
    // Turned together, so segment k of one section still faces segment k of
    // the next and they keep the parameters they share.
    if clockwise == Some(true) {
        wires.iter_mut().for_each(Wire::turn_round);
    }
    let mut ops: Vec<BrepOp> = wires
        .into_iter()
        .zip(sections)
        .map(|(wire, section)| wire.into_op(section.frame))
        .collect();
    ops.push(BrepOp::Loft {
        sections: count(sections.len(), "sections")?,
    });
    Ok(ops)
}

fn lower_node(node: &Node, tol_mm: f64, ops: &mut Vec<BrepOp>) -> Result<(), SolidError> {
    // A node's mark goes after its children and just before its own
    // operations, so a failure in those names this node and not the last
    // child.
    let mark = || BrepOp::Mark {
        node: node.id.clone(),
        component: node.source.clone(),
    };
    let own = |ops: &mut Vec<BrepOp>, new: Vec<BrepOp>| {
        ops.push(mark());
        ops.extend(new);
    };
    let children = |ops: &mut Vec<BrepOp>, nodes: &[Node]| -> Result<(), SolidError> {
        nodes.iter().try_for_each(|n| lower_node(n, tol_mm, ops))
    };
    let lowered = match &node.op {
        Op::Revolve { profile } => lower_revolve(profile, tol_mm).map(|new| own(ops, new)),
        Op::Extrude { region, height } => {
            lower_extrude(region, *height, tol_mm).map(|new| own(ops, new))
        }
        Op::Loft { sections } => lower_loft(sections, tol_mm).map(|new| own(ops, new)),
        Op::Mesh { .. } => Err(SolidError::new(
            SolidErrorKind::Unsupported,
            "an imported mesh has no exact surfaces, so it cannot be written as a B-rep solid",
        )),
        Op::Transform { m, child } => {
            if is_rigid(m, RIGID_TOL) {
                lower_node(child, tol_mm, ops).map(|()| own(ops, vec![BrepOp::Transform { m: *m }]))
            } else {
                Err(invalid("a transform is not a rotation and a shift"))
            }
        }
        Op::Union(nodes) => {
            if nodes.is_empty() {
                Err(invalid("a union has no parts"))
            } else {
                children(ops, nodes).and_then(|()| {
                    if nodes.len() > 1 {
                        let operands = count(nodes.len(), "parts")?;
                        // R9.3: merge faces on one surface after every union.
                        own(ops, vec![BrepOp::Fuse { operands }, BrepOp::Unify]);
                    }
                    Ok(())
                })
            }
        }
        Op::Difference { base, cutters } => lower_node(base, tol_mm, ops)
            .and_then(|()| children(ops, cutters))
            .and_then(|()| {
                if !cutters.is_empty() {
                    let cutters = count(cutters.len(), "cutters")?;
                    own(ops, vec![BrepOp::Cut { cutters }]);
                }
                Ok(())
            }),
        Op::Intersection(nodes) => {
            if nodes.is_empty() {
                Err(invalid("an intersection has no parts"))
            } else {
                children(ops, nodes).and_then(|()| {
                    if nodes.len() > 1 {
                        let operands = count(nodes.len(), "parts")?;
                        own(ops, vec![BrepOp::Common { operands }]);
                    }
                    Ok(())
                })
            }
        }
    };
    lowered.map_err(|e| e.in_node(node))
}

/// Lowers `node` to a B-rep program. `tol_mm` is the tolerance of every
/// spline fit (R9.3); lines, arcs and the surfaces they sweep are exact and
/// do not depend on it.
///
/// Errors: a tree holding an [`crate::tree::Op::Mesh`] node
/// ([`Unsupported`]); a malformed tree ([`InvalidTree`]), with the same
/// messages the mesh backend gives; a tolerance that is not positive
/// ([`InvalidRequest`]). Each names the innermost node that failed.
///
/// [`Unsupported`]: crate::error::SolidErrorKind::Unsupported
/// [`InvalidTree`]: crate::error::SolidErrorKind::InvalidTree
/// [`InvalidRequest`]: crate::error::SolidErrorKind::InvalidRequest
/// cite: n/a mapping of typed segments to exact surfaces, no physics
pub fn lower(node: &Node, tol_mm: f64) -> Result<BrepProgram, SolidError> {
    if !(tol_mm.is_finite() && tol_mm > 0.0) {
        return Err(SolidError::new(
            SolidErrorKind::InvalidRequest,
            format!("the fit tolerance must be positive, not {tol_mm} mm"),
        ));
    }
    let mut ops = Vec::new();
    lower_node(node, tol_mm, &mut ops)?;
    Ok(BrepProgram {
        version: BREP_VERSION,
        ops,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arc_mid_is_half_way_round_for_any_sweep() {
        let c = [10.0, 5.0];
        let on = |deg: f64| {
            let a = deg.to_radians();
            [c[0] + 4.0 * a.cos(), c[1] + 4.0 * a.sin()]
        };
        // (from, to, ccw, where the middle is)
        for (from, to, ccw, want) in [
            (0.0, 90.0, true, 45.0),
            (0.0, 90.0, false, 225.0),
            (0.0, 270.0, true, 135.0),
            (0.0, 180.0, true, 90.0),
            (0.0, 180.0, false, 270.0),
            (200.0, 10.0, true, 285.0),
            (10.0, 200.0, false, 285.0),
        ] {
            let mid = arc_mid(on(from), on(to), c, 4.0, ccw);
            let want = on(want);
            assert!(
                (mid[0] - want[0]).abs() < 1e-12 && (mid[1] - want[1]).abs() < 1e-12,
                "{from} to {to} ccw {ccw}: {mid:?} and not {want:?}"
            );
        }
    }

    #[test]
    fn area_sign_follows_the_direction_even_with_arcs_alone() {
        let half = |to: Point2, ccw: bool| Seg2::Arc {
            to,
            center: [0.0, 0.0],
            radius: 2.0,
            ccw,
        };
        // Two half circles: the polygon through the end points has no area.
        let round = |ccw: bool| Contour2::Path {
            start: [2.0, 0.0],
            segs: vec![half([-2.0, 0.0], ccw), half([2.0, 0.0], ccw)],
        };
        let full = TAU * 4.0;
        assert!((area2(&round(true)) - full).abs() < 1e-9);
        assert!((area2(&round(false)) + full).abs() < 1e-9);
        assert!(!runs_clockwise(&round(true)).unwrap());
        assert!(runs_clockwise(&round(false)).unwrap());
        // A three-quarter arc closed by two lines to its centre.
        let pie = Contour2::Path {
            start: [0.0, 0.0],
            segs: vec![
                Seg2::Line { to: [2.0, 0.0] },
                half([0.0, -2.0], true),
                Seg2::Line { to: [0.0, 0.0] },
            ],
        };
        assert!((area2(&pie) - 0.75 * full).abs() < 1e-9);
    }

    #[test]
    fn spline_fit_takes_alternate_samples_and_always_both_ends() {
        let points = |n: usize| -> Vec<Point2> { (0..n).map(|i| [i as f64, 0.0]).collect() };
        let params = |n: usize| -> Vec<f64> { (0..n).map(|i| 0.5 * i as f64).collect() };
        let split = |n: usize| match spline_of(&points(n), &params(n), 0.002, 0.01, Fit::Shared) {
            BrepSeg::Spline {
                fit,
                params,
                check,
                check_params,
                dev,
                ..
            } => {
                assert_eq!(fit.len(), params.len());
                assert_eq!(check.len(), check_params.len());
                assert_eq!(dev, 0.002, "the samples' own deviation goes with them");
                // A parameter stays with its point, fit or check.
                assert!(fit.iter().zip(&params).all(|(p, t)| *t == 0.5 * p[0]));
                assert!(
                    check
                        .iter()
                        .zip(&check_params)
                        .all(|(p, t)| *t == 0.5 * p[0])
                );
                (
                    fit.iter().map(|p| p[0] as usize).collect::<Vec<_>>(),
                    check.iter().map(|p| p[0] as usize).collect::<Vec<_>>(),
                )
            }
            other => panic!("{other:?}"),
        };
        assert_eq!(split(2), (vec![0, 1], vec![]));
        assert_eq!(split(4), (vec![0, 1, 2, 3], vec![]));
        assert_eq!(split(5), (vec![0, 2, 4], vec![1, 3]));
        // An even count: the last sample is a fit point, not a check point.
        assert_eq!(split(6), (vec![0, 2, 4, 5], vec![1, 3]));
        assert_eq!(split(9), (vec![0, 2, 4, 6, 8], vec![1, 3, 5, 7]));
    }

    #[test]
    fn flipped_spline_keeps_increasing_parameters_and_a_positive_zero() {
        let mut fit = vec![[0.0, 0.0], [1.0, 1.0], [2.0, 4.0]];
        let mut params = vec![0.0, 0.25, 1.0];
        let mut check = vec![[0.5, 0.25], [1.5, 2.25]];
        let mut check_params = vec![0.125, 0.5];
        flip_spline(&mut fit, &mut params, &mut check, &mut check_params);
        assert_eq!(fit, [[2.0, 4.0], [1.0, 1.0], [0.0, 0.0]]);
        assert_eq!(params, [-1.0, -0.25, 0.0]);
        assert!(params[2].is_sign_positive());
        assert_eq!(check, [[1.5, 2.25], [0.5, 0.25]]);
        assert_eq!(check_params, [-0.5, -0.125]);
    }
}
