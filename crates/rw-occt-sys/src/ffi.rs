//! `include/rwocc.h`, declared by hand. The header is the contract; keep the
//! two in step. Calls that return a pointer return null on failure; calls
//! that return `i32` return `RWOCC_OK` or the failure's code. The detail is
//! then in `rwocc_last_error`, for the calling thread.

use std::ffi::c_char;

pub const RWOCC_OK: i32 = 0;
pub const RWOCC_PROGRAM: i32 = 1;
pub const RWOCC_GEOMETRY: i32 = 2;
pub const RWOCC_SPLINE_FIT: i32 = 3;
pub const RWOCC_MEASURE: i32 = 4;
pub const RWOCC_WRITE: i32 = 5;
pub const RWOCC_READ: i32 = 6;

pub const RWOCC_NO_RECORD: u32 = u32::MAX;
pub const RWOCC_SURFACE_KINDS: usize = 11;

#[repr(C)]
pub struct RwSolid {
    _opaque: [u8; 0],
}

#[repr(C)]
pub struct RwError {
    pub code: i32,
    pub record: u32,
    pub message: *const c_char,
    pub node: *const c_char,
    pub component: *const c_char,
}

#[repr(C)]
#[derive(Default)]
pub struct RwCheck {
    pub valid: u32,
    pub closed: u32,
    pub solids: u32,
    pub shells: u32,
    pub faces: u32,
    pub edges: u32,
    pub free_edges: u32,
    pub nonmanifold_edges: u32,
    pub surfaces: [u32; RWOCC_SURFACE_KINDS],
}

#[repr(C)]
#[derive(Default)]
pub struct RwMeasure {
    pub volume: f64,
    pub volume_error: f64,
    pub min: [f64; 3],
    pub max: [f64; 3],
}

#[repr(C)]
pub struct RwStepHeader {
    pub name: *const c_char,
    pub timestamp: *const c_char,
    pub author: *const c_char,
    pub organization: *const c_char,
    pub preprocessor: *const c_char,
    pub originating_system: *const c_char,
    pub authorisation: *const c_char,
    pub product: *const c_char,
}

unsafe extern "C" {
    pub fn rwocc_build(program: *const u8, len: usize) -> *mut RwSolid;
    pub fn rwocc_check(
        solid: *const RwSolid,
        out: *mut RwCheck,
        shells_per_solid: *mut u32,
        cap: usize,
    ) -> i32;
    pub fn rwocc_measure(solid: *const RwSolid, eps: f64, out: *mut RwMeasure) -> i32;
    pub fn rwocc_write_step(
        solid: *const RwSolid,
        header: *const RwStepHeader,
        out: *mut *mut u8,
        len: *mut usize,
    ) -> i32;
    pub fn rwocc_read_step(bytes: *const u8, len: usize) -> *mut RwSolid;
    pub fn rwocc_free(solid: *mut RwSolid);

    pub fn rwocc_last_error() -> *const RwError;
    pub fn rwocc_bytes_free(bytes: *mut u8);
    pub fn rwocc_kernel() -> *const c_char;
    pub fn rwocc_test_throw(kind: i32) -> i32;
}
