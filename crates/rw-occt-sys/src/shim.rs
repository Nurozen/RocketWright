//! Safe Rust over the shim. Lengths are millimetres.
//!
//! OpenCascade keeps state for the whole process (its message printers, the
//! STEP writer's settings and product counter), so every call here takes one
//! process-wide lock (R9.6). A [`Profile`] or [`Shape`] stays on the thread
//! that made it.
//!
//! Safety of the `unsafe` blocks: each passes pointers this module owns (a
//! live `Profile` or `Shape`, or a slice with its own length) to a shim
//! function that catches every C++ exception, so nothing unwinds into Rust.

use std::ffi::{CStr, CString, c_int};
use std::fmt;
use std::sync::{Mutex, MutexGuard, Once, PoisonError};

use crate::ffi;

/// A failed kernel call: the shim's message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error(pub String);

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

static KERNEL: Mutex<()> = Mutex::new(());
static INIT: Once = Once::new();

/// The process-wide lock. The first holder removes OpenCascade's printers, so
/// the kernel never writes to stdout or stderr (F12).
fn kernel() -> MutexGuard<'static, ()> {
    let guard = KERNEL.lock().unwrap_or_else(PoisonError::into_inner);
    INIT.call_once(|| unsafe { ffi::rwocc_init() });
    guard
}

/// The message of the call that just failed on this thread.
fn last_error() -> Error {
    let text = unsafe { CStr::from_ptr(ffi::rwocc_last_error()) };
    Error(text.to_string_lossy().into_owned())
}

fn status(code: c_int) -> Result<()> {
    if code == 0 { Ok(()) } else { Err(last_error()) }
}

fn count(n: usize) -> Result<c_int> {
    c_int::try_from(n).map_err(|_| Error(format!("{n} items are too many for one call")))
}

/// The OpenCascade version the shim was compiled against, such as `8.0.2`.
pub fn occt_version() -> String {
    let _kernel = kernel();
    unsafe { CStr::from_ptr(ffi::rwocc_occt_version()) }
        .to_string_lossy()
        .into_owned()
}

/// Throws inside the shim and returns the error it turned into. `kind`: 0 an
/// OpenCascade failure, 1 a `std::exception`, anything else a bare value.
/// For tests of the exception fence (R9.6).
pub fn test_throw(kind: i32) -> Result<()> {
    let _kernel = kernel();
    status(unsafe { ffi::rwocc_test_throw(kind) })
}

/// A frame for [`Profile::new`]: the XY plane, normal +Z.
pub const XY: [f64; 9] = [0., 0., 0., 1., 0., 0., 0., 1., 0.];
/// A frame for [`Profile::new`]: u is the radius along +X and v the height
/// along +Z, the half-plane a profile is revolved from.
pub const XZ: [f64; 9] = [0., 0., 0., 1., 0., 0., 0., 0., 1.];
/// The Z axis for [`Profile::revolve`].
pub const Z_AXIS: [f64; 6] = [0., 0., 0., 0., 0., 1.];

/// A planar sketch of closed loops in a frame: the first loop is the outer
/// boundary and each later one a hole. Loops may be drawn in either direction.
pub struct Profile(*mut ffi::RwProfile);

impl Drop for Profile {
    fn drop(&mut self) {
        let _kernel = kernel();
        unsafe { ffi::rwocc_profile_free(self.0) }
    }
}

impl Profile {
    /// `frame` is the origin, the u axis and the v axis; the sketch's normal
    /// is u x v.
    pub fn new(frame: &[f64; 9]) -> Result<Profile> {
        let _kernel = kernel();
        let p = unsafe { ffi::rwocc_profile_new(frame.as_ptr()) };
        if p.is_null() {
            Err(last_error())
        } else {
            Ok(Profile(p))
        }
    }

    /// Starts the next loop, a hole.
    pub fn new_loop(&mut self) -> Result<()> {
        let _kernel = kernel();
        status(unsafe { ffi::rwocc_profile_loop(self.0) })
    }

    pub fn line(&mut self, a: [f64; 2], b: [f64; 2]) -> Result<()> {
        let _kernel = kernel();
        status(unsafe { ffi::rwocc_profile_line(self.0, a[0], a[1], b[0], b[1]) })
    }

    /// A circular arc from `a` through `m` to `b`. The curve keeps that
    /// direction in the file, whichever way the loop runs (R9.4).
    pub fn arc(&mut self, a: [f64; 2], m: [f64; 2], b: [f64; 2]) -> Result<()> {
        let _kernel = kernel();
        status(unsafe { ffi::rwocc_profile_arc(self.0, a[0], a[1], m[0], m[1], b[0], b[1]) })
    }

    /// An interpolating cubic B-spline through `points`; `params` gives each
    /// point's parameter (chord length when absent).
    pub fn spline(&mut self, points: &[[f64; 2]], params: Option<&[f64]>) -> Result<()> {
        if params.is_some_and(|p| p.len() != points.len()) {
            return Err(Error("a spline needs one parameter per point".into()));
        }
        let n = count(points.len())?;
        let params = params.map_or(std::ptr::null(), <[f64]>::as_ptr);
        let _kernel = kernel();
        status(unsafe { ffi::rwocc_profile_spline(self.0, points.as_ptr().cast(), params, n) })
    }

    /// A Bezier curve whose control points are `poles` (degree one less than
    /// their number).
    pub fn bezier(&mut self, poles: &[[f64; 2]]) -> Result<()> {
        let n = count(poles.len())?;
        let _kernel = kernel();
        status(unsafe { ffi::rwocc_profile_bezier(self.0, poles.as_ptr().cast(), n) })
    }

    /// A full circle, a loop by itself.
    pub fn circle(&mut self, center: [f64; 2], radius: f64) -> Result<()> {
        let _kernel = kernel();
        status(unsafe { ffi::rwocc_profile_circle(self.0, center[0], center[1], radius) })
    }

    /// The closed polygon through `points`.
    pub fn polygon(&mut self, points: &[[f64; 2]]) -> Result<()> {
        for (i, a) in points.iter().enumerate() {
            self.line(*a, points[(i + 1) % points.len()])?;
        }
        Ok(())
    }

    /// The sketch swept `height` along its normal.
    pub fn extrude(&self, height: f64) -> Result<Shape> {
        let _kernel = kernel();
        Shape::take(unsafe { ffi::rwocc_extrude(self.0, height) })
    }

    /// The sketch turned by `angle` radians about `axis`, a point and a
    /// direction.
    pub fn revolve(&self, axis: &[f64; 6], angle: f64) -> Result<Shape> {
        let _kernel = kernel();
        Shape::take(unsafe { ffi::rwocc_revolve(self.0, axis.as_ptr(), angle) })
    }
}

/// A boolean operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Union = 0,
    Difference = 1,
    Intersection = 2,
}

/// The names of [`Census::surfaces`], in order.
pub const SURFACE_TYPES: [&str; 11] = [
    "Plane",
    "Cylinder",
    "Cone",
    "Sphere",
    "Torus",
    "BSpline",
    "Bezier",
    "Revolution",
    "Extrusion",
    "Offset",
    "Other",
];

/// Topology counts of a shape; every count is of distinct sub-shapes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Census {
    /// The kernel's own validity check.
    pub valid: bool,
    pub solids: u32,
    pub shells: u32,
    pub faces: u32,
    pub edges: u32,
    /// At least one shell, and none with a free boundary.
    pub closed: bool,
    /// Edges used by one face only (0 for a watertight part).
    pub free_edges: u32,
    /// Edges used by faces more than twice (F14).
    pub nonmanifold_edges: u32,
    /// Faces per surface type, in the order of [`SURFACE_TYPES`].
    pub surfaces: [u32; 11],
}

impl Census {
    /// The faces per surface type as text, such as `Plane:14, Cylinder:2`;
    /// types with no face are left out.
    pub fn surface_text(&self) -> String {
        let parts: Vec<String> = SURFACE_TYPES
            .iter()
            .zip(self.surfaces)
            .filter(|(_, n)| *n > 0)
            .map(|(name, n)| format!("{name}:{n}"))
            .collect();
        if parts.is_empty() {
            "none".into()
        } else {
            parts.join(", ")
        }
    }
}

/// Volume and exact bounding box.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Props {
    pub volume: f64,
    pub min: [f64; 3],
    pub max: [f64; 3],
}

impl Props {
    pub fn size(&self) -> [f64; 3] {
        [
            self.max[0] - self.min[0],
            self.max[1] - self.min[1],
            self.max[2] - self.min[2],
        ]
    }
}

/// What a STEP file says about itself. Every field is written on every call,
/// so the bytes depend on the shape and these values alone (F13).
#[derive(Clone, Copy, Debug)]
pub struct StepOptions<'a> {
    /// 203, 214 or 242.
    pub schema: i32,
    pub name: &'a str,
    pub timestamp: &'a str,
    pub author: &'a str,
    pub organization: &'a str,
    pub preprocessor: &'a str,
    pub originating_system: &'a str,
    pub authorisation: &'a str,
    /// The product's id and name.
    pub product_name: &'a str,
    /// Write surfaces of revolution as NURBS.
    pub revolution_to_bspline: bool,
}

impl Default for StepOptions<'_> {
    fn default() -> Self {
        StepOptions {
            schema: 214,
            name: "part",
            timestamp: "1970-01-01T00:00:00",
            author: "",
            organization: "",
            preprocessor: "RocketWright",
            originating_system: "RocketWright",
            authorisation: "",
            product_name: "part",
            revolution_to_bspline: false,
        }
    }
}

/// A solid, or whatever an operation returned; [`Shape::census`] tells.
pub struct Shape(*mut ffi::RwShape);

impl Drop for Shape {
    fn drop(&mut self) {
        let _kernel = kernel();
        unsafe { ffi::rwocc_shape_free(self.0) }
    }
}

impl Shape {
    /// Call with the lock held, right after the shim call that made `p`.
    fn take(p: *mut ffi::RwShape) -> Result<Shape> {
        if p.is_null() {
            Err(last_error())
        } else {
            Ok(Shape(p))
        }
    }

    /// A solid through the outer loops of `sections`, in order; `ruled`
    /// joins neighbours with straight lines.
    pub fn loft(sections: &[&Profile], ruled: bool) -> Result<Shape> {
        let ptrs: Vec<*const ffi::RwProfile> = sections.iter().map(|p| p.0.cast_const()).collect();
        let n = count(ptrs.len())?;
        let _kernel = kernel();
        Shape::take(unsafe { ffi::rwocc_loft(ptrs.as_ptr(), n, c_int::from(ruled)) })
    }

    /// `m` is a 3 x 4 row-major rigid transform.
    pub fn transform(&self, m: &[f64; 12]) -> Result<Shape> {
        let _kernel = kernel();
        Shape::take(unsafe { ffi::rwocc_transform(self.0, m.as_ptr()) })
    }

    pub fn translate(&self, d: [f64; 3]) -> Result<Shape> {
        self.transform(&[1., 0., 0., d[0], 0., 1., 0., d[1], 0., 0., 1., d[2]])
    }

    /// Turned `angle` radians about +Z.
    pub fn rotate_z(&self, angle: f64) -> Result<Shape> {
        let (s, c) = angle.sin_cos();
        self.transform(&[c, -s, 0., 0., s, c, 0., 0., 0., 0., 1., 0.])
    }

    /// `self` combined with every tool. Faces of the result that lie on one
    /// surface are merged (R9.3).
    pub fn boolean(&self, op: Op, tools: &[&Shape]) -> Result<Shape> {
        let ptrs: Vec<*const ffi::RwShape> = tools.iter().map(|s| s.0.cast_const()).collect();
        let n = count(ptrs.len())?;
        let _kernel = kernel();
        Shape::take(unsafe { ffi::rwocc_boolean(op as c_int, self.0, ptrs.as_ptr(), n) })
    }

    pub fn census(&self) -> Result<Census> {
        let mut out = [0 as c_int; 8];
        let mut surfaces = [0 as c_int; 11];
        {
            let _kernel = kernel();
            status(unsafe { ffi::rwocc_census(self.0, out.as_mut_ptr(), surfaces.as_mut_ptr()) })?;
        }
        let n = |v: c_int| u32::try_from(v).unwrap_or(0);
        Ok(Census {
            valid: out[0] == 1,
            solids: n(out[1]),
            shells: n(out[2]),
            faces: n(out[3]),
            edges: n(out[4]),
            closed: out[5] == 1,
            free_edges: n(out[6]),
            nonmanifold_edges: n(out[7]),
            surfaces: surfaces.map(n),
        })
    }

    /// Volume and bounding box. `eps > 0` integrates adaptively to that
    /// relative error, which a solid with spline faces needs (F17); `0.0`
    /// uses the kernel's fixed-order rule.
    pub fn props(&self, eps: f64) -> Result<Props> {
        let mut out = [0.0; 7];
        let _kernel = kernel();
        status(unsafe { ffi::rwocc_props(self.0, eps, out.as_mut_ptr()) })?;
        Ok(Props {
            volume: out[0],
            min: [out[1], out[2], out[3]],
            max: [out[4], out[5], out[6]],
        })
    }

    /// The shape as the bytes of a STEP file, millimetres.
    pub fn write_step(&self, o: &StepOptions) -> Result<Vec<u8>> {
        let c = |s: &str| CString::new(s).map_err(|_| Error("a STEP field holds a NUL".into()));
        let name = c(o.name)?;
        let timestamp = c(o.timestamp)?;
        let author = c(o.author)?;
        let organization = c(o.organization)?;
        let preprocessor = c(o.preprocessor)?;
        let originating_system = c(o.originating_system)?;
        let authorisation = c(o.authorisation)?;
        let product_name = c(o.product_name)?;
        let options = ffi::RwStepOptions {
            schema: o.schema,
            name: name.as_ptr(),
            timestamp: timestamp.as_ptr(),
            author: author.as_ptr(),
            organization: organization.as_ptr(),
            preprocessor: preprocessor.as_ptr(),
            originating_system: originating_system.as_ptr(),
            authorisation: authorisation.as_ptr(),
            product_name: product_name.as_ptr(),
            revolution_to_bspline: c_int::from(o.revolution_to_bspline),
        };
        let mut ptr = std::ptr::null_mut();
        let mut len = 0usize;
        let _kernel = kernel();
        status(unsafe { ffi::rwocc_write_step(self.0, &options, &mut ptr, &mut len) })?;
        let bytes = unsafe { std::slice::from_raw_parts(ptr, len) }.to_vec();
        unsafe { ffi::rwocc_bytes_free(ptr) };
        Ok(bytes)
    }

    /// The shape a STEP file holds.
    pub fn read_step(data: &[u8]) -> Result<Shape> {
        let _kernel = kernel();
        Shape::take(unsafe { ffi::rwocc_read_step(data.as_ptr(), data.len()) })
    }
}
