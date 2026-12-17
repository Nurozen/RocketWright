//! The solid layer as a bare wasm32 module, for the test that wasm32 and
//! native builds evaluate a tree to the same bytes (R4.7).
//!
//! `make solid-wasm` builds this example for `wasm32-unknown-unknown`;
//! `scripts/solid-wasm-run.mjs` loads the module under Node and feeds it the
//! committed trees of `tests/trees/`; `tests/wasm_native.rs` compares what
//! comes back with what the same code gives natively. `make solid-wasm-test`
//! runs all three.
//!
//! The module has no imports and no `wasm-bindgen` glue, so nothing but the
//! solid layer's own code runs in it. A host drives it with three calls:
//!
//! ```text
//! ptr = rw_solid_input(len)   the host copies `len` bytes of case JSON to `ptr`
//! n   = rw_solid_run()        evaluates the case; `n` bytes of result
//! out = rw_solid_output()     where those `n` bytes are
//! ```
//!
//! The result's layout is documented on `case::run`. Cargo also builds this
//! example natively with the crate's tests; nothing loads that library.

#[path = "../tests/support/case.rs"]
mod case;

use std::sync::{Mutex, MutexGuard, PoisonError};

static INPUT: Mutex<Vec<u8>> = Mutex::new(Vec::new());
static OUTPUT: Mutex<Vec<u8>> = Mutex::new(Vec::new());

/// The buffer, whatever an earlier panic left in it: every call overwrites
/// it before reading.
fn locked(buffer: &Mutex<Vec<u8>>) -> MutexGuard<'_, Vec<u8>> {
    buffer.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Makes room for `len` bytes of input and returns where to write them. The
/// pointer is good until the next call of this function.
/// cite: n/a test harness entry point, no physics
#[unsafe(no_mangle)]
pub extern "C" fn rw_solid_input(len: u32) -> *mut u8 {
    let mut input = locked(&INPUT);
    input.clear();
    input.resize(len as usize, 0);
    input.as_mut_ptr()
}

/// Evaluates the case in the input buffer and returns the length of the
/// result, which is never zero: a case that fails gives a result that says
/// so.
/// cite: n/a test harness entry point, no physics
#[unsafe(no_mangle)]
pub extern "C" fn rw_solid_run() -> u32 {
    let result = case::run(&locked(&INPUT));
    let len = u32::try_from(result.len()).unwrap_or(0);
    *locked(&OUTPUT) = result;
    len
}

/// Where the last result is. The pointer is good until the next
/// [`rw_solid_run`].
/// cite: n/a test harness entry point, no physics
#[unsafe(no_mangle)]
pub extern "C" fn rw_solid_output() -> *const u8 {
    locked(&OUTPUT).as_ptr()
}
