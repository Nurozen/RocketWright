//! The C ABI of `cpp/rwocc.cpp`, declared by hand. Calls that return a
//! pointer return null on failure; calls that return `c_int` return nonzero.
//! The message is then in `rwocc_last_error`, for the calling thread.

use std::ffi::{c_char, c_int};

#[repr(C)]
pub struct RwShape {
    _opaque: [u8; 0],
}

#[repr(C)]
pub struct RwProfile {
    _opaque: [u8; 0],
}

#[repr(C)]
pub struct RwStepOptions {
    pub schema: c_int,
    pub name: *const c_char,
    pub timestamp: *const c_char,
    pub author: *const c_char,
    pub organization: *const c_char,
    pub preprocessor: *const c_char,
    pub originating_system: *const c_char,
    pub authorisation: *const c_char,
    pub product_name: *const c_char,
    pub revolution_to_bspline: c_int,
}

unsafe extern "C" {
    pub fn rwocc_last_error() -> *const c_char;
    pub fn rwocc_occt_version() -> *const c_char;
    pub fn rwocc_init();
    pub fn rwocc_shape_free(s: *mut RwShape);
    pub fn rwocc_profile_free(p: *mut RwProfile);
    pub fn rwocc_bytes_free(b: *mut u8);
    pub fn rwocc_profile_new(frame: *const f64) -> *mut RwProfile;
    pub fn rwocc_profile_loop(p: *mut RwProfile) -> c_int;
    pub fn rwocc_profile_line(p: *mut RwProfile, u0: f64, v0: f64, u1: f64, v1: f64) -> c_int;
    pub fn rwocc_profile_arc(
        p: *mut RwProfile,
        u0: f64,
        v0: f64,
        um: f64,
        vm: f64,
        u1: f64,
        v1: f64,
    ) -> c_int;
    pub fn rwocc_profile_spline(
        p: *mut RwProfile,
        uv: *const f64,
        params: *const f64,
        n: c_int,
    ) -> c_int;
    pub fn rwocc_profile_bezier(p: *mut RwProfile, uv: *const f64, n: c_int) -> c_int;
    pub fn rwocc_profile_circle(p: *mut RwProfile, uc: f64, vc: f64, r: f64) -> c_int;
    pub fn rwocc_extrude(p: *const RwProfile, h: f64) -> *mut RwShape;
    pub fn rwocc_revolve(p: *const RwProfile, axis: *const f64, angle: f64) -> *mut RwShape;
    pub fn rwocc_loft(sections: *const *const RwProfile, n: c_int, ruled: c_int) -> *mut RwShape;
    pub fn rwocc_transform(s: *const RwShape, m: *const f64) -> *mut RwShape;
    pub fn rwocc_boolean(
        op: c_int,
        a: *const RwShape,
        tools: *const *const RwShape,
        n: c_int,
    ) -> *mut RwShape;
    pub fn rwocc_census(s: *const RwShape, out: *mut c_int, surfaces: *mut c_int) -> c_int;
    pub fn rwocc_props(s: *const RwShape, eps: f64, out: *mut f64) -> c_int;
    pub fn rwocc_write_step(
        s: *const RwShape,
        o: *const RwStepOptions,
        out: *mut *mut u8,
        len: *mut usize,
    ) -> c_int;
    pub fn rwocc_read_step(data: *const u8, len: usize) -> *mut RwShape;
    pub fn rwocc_test_throw(kind: c_int) -> c_int;
}
