//! Safe Rust over the shim's six calls. Lengths are millimetres.
//!
//! The kernel keeps state for the whole process (its message printers, the
//! STEP writer's product counter), so every call here holds one
//! process-wide lock (R9.6, F13). The shim's last error is per thread and is
//! read before the lock is let go, so it always belongs to the call that
//! failed.
//!
//! Safety of the `unsafe` blocks: each passes a pointer this module owns (a
//! live [`Solid`], a slice with its own length, a struct on the stack) to a
//! shim function that catches every C++ exception, so nothing unwinds into
//! Rust.

use std::ffi::{CStr, CString, c_char};
use std::fmt;
use std::ptr::NonNull;
use std::sync::{Mutex, MutexGuard, PoisonError};

use crate::ffi;

/// What kind of failure an [`Error`] is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorKind {
    /// The bytes are not a program this kernel runs; nothing was built.
    Program,
    /// A record of the program could not be built.
    Geometry,
    /// A fitted spline strays from a check point by more than its tolerance.
    SplineFit,
    /// The volume integration failed, or the shape has no extent.
    Measure,
    /// The shape could not be written as STEP.
    Write,
    /// The bytes are not a STEP file the kernel reads, or hold no shape.
    Read,
    /// The shape was built but is not one sound solid ([`Check::require_sound`]).
    Unsound,
    /// Anything else, including a C++ exception the shim did not expect.
    Internal,
}

/// A failed kernel call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error {
    pub kind: ErrorKind,
    pub message: String,
    /// Index of the program record that failed, for [`Solid::build`].
    pub record: Option<u32>,
    /// The tree node and component of the last mark at or before that
    /// record.
    pub node: Option<String>,
    pub component: Option<String>,
}

impl Error {
    fn new(kind: ErrorKind, message: impl Into<String>) -> Error {
        Error {
            kind,
            message: message.into(),
            record: None,
            node: None,
            component: None,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(node) = &self.node {
            write!(f, "{node}: ")?;
        }
        f.write_str(&self.message)?;
        if let Some(record) = self.record {
            write!(f, " (record {record})")?;
        }
        Ok(())
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

static KERNEL: Mutex<()> = Mutex::new(());

/// The process-wide lock. A panic while holding it leaves the kernel no
/// worse than before, so a poisoned lock is taken as it is.
fn kernel() -> MutexGuard<'static, ()> {
    KERNEL.lock().unwrap_or_else(PoisonError::into_inner)
}

fn text(p: *const c_char) -> String {
    if p.is_null() {
        return String::new();
    }
    // SAFETY: the shim's strings are NUL-terminated and live until the next
    // call on this thread; the caller still holds the lock.
    unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned()
}

fn some(s: String) -> Option<String> {
    (!s.is_empty()).then_some(s)
}

/// The error of the call that just failed on this thread. Call with the
/// lock held.
fn last_error() -> Error {
    // SAFETY: never null; points at the shim's per-thread error.
    let e = unsafe { &*ffi::rwocc_last_error() };
    let kind = match e.code {
        ffi::RWOCC_PROGRAM => ErrorKind::Program,
        ffi::RWOCC_GEOMETRY => ErrorKind::Geometry,
        ffi::RWOCC_SPLINE_FIT => ErrorKind::SplineFit,
        ffi::RWOCC_MEASURE => ErrorKind::Measure,
        ffi::RWOCC_WRITE => ErrorKind::Write,
        ffi::RWOCC_READ => ErrorKind::Read,
        _ => ErrorKind::Internal,
    };
    Error {
        kind,
        message: some(text(e.message)).unwrap_or_else(|| "unknown failure".to_string()),
        record: (e.record != ffi::RWOCC_NO_RECORD).then_some(e.record),
        node: some(text(e.node)),
        component: some(text(e.component)),
    }
}

fn status(code: i32) -> Result<()> {
    if code == ffi::RWOCC_OK {
        Ok(())
    } else {
        Err(last_error())
    }
}

/// The kernel's name and version, such as `OpenCascade 8.0.2`.
pub fn kernel_version() -> String {
    let _kernel = kernel();
    // SAFETY: a static string.
    text(unsafe { ffi::rwocc_kernel() })
}

/// Throws inside the shim and returns the error it turned into. `kind`: 0 a
/// kernel failure, 1 a `std::exception`, anything else a bare value. For
/// tests of the exception fence (R9.6).
pub fn test_throw(kind: i32) -> Result<()> {
    let _kernel = kernel();
    // SAFETY: no pointers.
    status(unsafe { ffi::rwocc_test_throw(kind) })
}

/// The names of [`Check::surfaces`], in order: the kernel's surface types.
pub const SURFACE_TYPES: [&str; ffi::RWOCC_SURFACE_KINDS] = [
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

/// The relative error R9.6 asks of the volume (F17).
pub const VOLUME_EPS: f64 = 1e-9;

/// Topology of a shape; every count is of distinct sub-shapes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Check {
    /// The kernel's own validity check.
    pub valid: bool,
    /// At least one shell, and none with a free boundary.
    pub closed: bool,
    pub solids: u32,
    /// Shells over all solids.
    pub shells: u32,
    /// The shell count of each solid, in the kernel's order.
    pub shells_per_solid: Vec<u32>,
    pub faces: u32,
    pub edges: u32,
    /// Edges used by one face only: 0 for a watertight shape.
    pub free_edges: u32,
    /// Edges used by faces more than twice: 0 for a manifold shape (F14).
    pub nonmanifold_edges: u32,
    /// Faces per surface type, in the order of [`SURFACE_TYPES`].
    pub surfaces: [u32; ffi::RWOCC_SURFACE_KINDS],
}

impl Check {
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

    /// R9.6's check of a built or read solid: valid, closed, no free edge,
    /// no edge on more than two faces (F14), and `solids` solids of
    /// `shells_per_solid` shells each, solid for solid in any order (both
    /// lists are compared sorted). The counts come from the plan
    /// (deviations 33 and 37); a merge of parts that do not touch expects
    /// several solids.
    pub fn require_sound(&self, solids: u32, shells_per_solid: &[u32]) -> Result<()> {
        let mut wrong = Vec::new();
        if !self.valid {
            wrong.push("the kernel's own check calls it invalid".to_string());
        }
        if !self.closed || self.free_edges > 0 {
            wrong.push(format!("it is not closed ({} free edges)", self.free_edges));
        }
        if self.nonmanifold_edges > 0 {
            wrong.push(format!(
                "{} edges are shared by more than two faces",
                self.nonmanifold_edges
            ));
        }
        if self.solids != solids {
            wrong.push(format!(
                "{} solids where {solids} were expected",
                self.solids
            ));
        } else {
            // Solid for solid, in any order: the kernel's order is its own.
            let mut found = self.shells_per_solid.clone();
            let mut want = shells_per_solid.to_vec();
            found.sort_unstable();
            want.sort_unstable();
            if found != want {
                wrong.push(format!(
                    "shells per solid {found:?} where {want:?} were expected"
                ));
            }
        }
        if wrong.is_empty() {
            Ok(())
        } else {
            Err(Error::new(ErrorKind::Unsound, wrong.join("; ")))
        }
    }
}

/// Volume and exact bounding box.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Measure {
    pub volume: f64,
    /// The relative error the adaptive integration reached.
    pub volume_error: f64,
    pub min: [f64; 3],
    pub max: [f64; 3],
}

impl Measure {
    pub fn size(&self) -> [f64; 3] {
        [
            self.max[0] - self.min[0],
            self.max[1] - self.min[1],
            self.max[2] - self.min[2],
        ]
    }
}

/// What a STEP file says about itself. Every field is written on every
/// call, so the bytes depend on the shape and these strings alone (F13).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StepHeader<'a> {
    /// `FILE_NAME.name`.
    pub name: &'a str,
    /// `FILE_NAME.time_stamp`.
    pub timestamp: &'a str,
    pub author: &'a str,
    pub organization: &'a str,
    /// `FILE_NAME.preprocessor_version`.
    pub preprocessor: &'a str,
    pub originating_system: &'a str,
    pub authorisation: &'a str,
    /// The product's id and name.
    pub product: &'a str,
}

impl Default for StepHeader<'_> {
    /// R9.1's fixed fields: the epoch as the time stamp, no author or
    /// organisation. The caller names the file, the product and the
    /// originating system.
    fn default() -> Self {
        StepHeader {
            name: "",
            timestamp: "1970-01-01T00:00:00",
            author: "",
            organization: "",
            preprocessor: "",
            originating_system: "",
            authorisation: "",
            product: "",
        }
    }
}

/// A shape the kernel built or read: usually one solid; [`Solid::check`]
/// tells.
pub struct Solid(NonNull<ffi::RwSolid>);

// SAFETY: the shape is only ever touched under the process-wide lock, so it
// may be dropped or used from another thread than the one that made it.
unsafe impl Send for Solid {}

impl Drop for Solid {
    fn drop(&mut self) {
        let _kernel = kernel();
        // SAFETY: owned, freed once.
        unsafe { ffi::rwocc_free(self.0.as_ptr()) }
    }
}

impl Solid {
    /// Call with the lock held, right after the shim call that made `p`.
    fn take(p: *mut ffi::RwSolid) -> Result<Solid> {
        NonNull::new(p).map(Solid).ok_or_else(last_error)
    }

    /// Runs a B-rep program (`rw_solid::brep`'s bytes) and returns the shape
    /// it leaves. A failure names the record, and the node and component of
    /// the mark before it.
    pub fn build(program: &[u8]) -> Result<Solid> {
        let _kernel = kernel();
        // SAFETY: a slice and its length.
        Solid::take(unsafe { ffi::rwocc_build(program.as_ptr(), program.len()) })
    }

    /// The shape a STEP file holds, as the file has it: the reader adds
    /// what the kernel needs and a STEP file never holds (the edge at a
    /// pole, curves in each face's parameters) and repairs nothing that
    /// would change the file's geometry or topology (no self-intersection,
    /// small-face or split-face fixes).
    pub fn read_step(bytes: &[u8]) -> Result<Solid> {
        let _kernel = kernel();
        // SAFETY: a slice and its length.
        Solid::take(unsafe { ffi::rwocc_read_step(bytes.as_ptr(), bytes.len()) })
    }

    /// Topology, the edge-to-face census and faces per surface type.
    pub fn check(&self) -> Result<Check> {
        let mut out = ffi::RwCheck::default();
        let mut shells = vec![0u32; 4];
        let _kernel = kernel();
        // SAFETY: a live shape, a struct and a buffer of `shells.len()`.
        let call = |out: &mut ffi::RwCheck, shells: &mut Vec<u32>| unsafe {
            ffi::rwocc_check(self.0.as_ptr(), out, shells.as_mut_ptr(), shells.len())
        };
        status(call(&mut out, &mut shells))?;
        let solids = out.solids as usize;
        if solids > shells.len() {
            shells.resize(solids, 0);
            status(call(&mut out, &mut shells))?;
        }
        shells.truncate(solids);
        Ok(Check {
            valid: out.valid == 1,
            closed: out.closed == 1,
            solids: out.solids,
            shells: out.shells,
            shells_per_solid: shells,
            faces: out.faces,
            edges: out.edges,
            free_edges: out.free_edges,
            nonmanifold_edges: out.nonmanifold_edges,
            surfaces: out.surfaces,
        })
    }

    /// Volume by adaptive integration to the relative error `eps` (R9.6
    /// asks [`VOLUME_EPS`]), and the exact bounding box.
    pub fn measure(&self, eps: f64) -> Result<Measure> {
        let mut out = ffi::RwMeasure::default();
        let _kernel = kernel();
        // SAFETY: a live shape and a struct.
        status(unsafe { ffi::rwocc_measure(self.0.as_ptr(), eps, &mut out) })?;
        Ok(Measure {
            volume: out.volume,
            volume_error: out.volume_error,
            min: out.min,
            max: out.max,
        })
    }

    /// The shape as the bytes of an AP214 STEP file in millimetres, one
    /// product. Any character of a header field outside printable ASCII,
    /// and any backslash, is written as ISO 10303-21's `\X2\` or `\X4\`
    /// directive ([`crate::part21::escape`], [`crate::part21::encode`]), so
    /// every field reads back as given.
    pub fn write_step(&self, header: &StepHeader<'_>) -> Result<Vec<u8>> {
        let c = |s: &str| {
            CString::new(crate::part21::escape(s))
                .map_err(|_| Error::new(ErrorKind::Write, "a STEP header field holds a NUL"))
        };
        let fields = [
            c(header.name)?,
            c(header.timestamp)?,
            c(header.author)?,
            c(header.organization)?,
            c(header.preprocessor)?,
            c(header.originating_system)?,
            c(header.authorisation)?,
            c(header.product)?,
        ];
        let raw = ffi::RwStepHeader {
            name: fields[0].as_ptr(),
            timestamp: fields[1].as_ptr(),
            author: fields[2].as_ptr(),
            organization: fields[3].as_ptr(),
            preprocessor: fields[4].as_ptr(),
            originating_system: fields[5].as_ptr(),
            authorisation: fields[6].as_ptr(),
            product: fields[7].as_ptr(),
        };
        let mut ptr = std::ptr::null_mut();
        let mut len = 0usize;
        let _kernel = kernel();
        // SAFETY: a live shape, a header whose strings outlive the call, and
        // two out-parameters.
        status(unsafe { ffi::rwocc_write_step(self.0.as_ptr(), &raw, &mut ptr, &mut len) })?;
        if ptr.is_null() {
            return Err(Error::new(ErrorKind::Write, "the kernel returned no bytes"));
        }
        // SAFETY: the shim's buffer of `len` bytes, freed right after the copy.
        let bytes = unsafe { std::slice::from_raw_parts(ptr, len) }.to_vec();
        unsafe { ffi::rwocc_bytes_free(ptr) };
        // The writer copies the names byte for byte; the file's strings are
        // put in the standard's alphabet here.
        Ok(crate::part21::encode(&bytes))
    }
}
