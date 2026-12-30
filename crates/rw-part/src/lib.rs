//! What RocketWright owns about a custom part, apart from the kernel that
//! builds it. The kernel runs in a separate worker program; both sides of that
//! pipe link this crate, so it names nothing of the kernel's.
//!
//! - [`worker`]: the messages between a session and its worker processes, and
//!   the frames that carry them.
//! - [`mesh`]: the file a built body is drawn, picked and measured from.
//!
//! Pure crate (invariant I5): builds for native and wasm32, with no filesystem,
//! clock, randomness, or threads. Enforced by the root `clippy.toml`. The
//! framing works over any `Read` and `Write`; `rw-project` owns the processes.
#![deny(clippy::disallowed_methods, clippy::disallowed_types)]

pub mod mesh;
pub mod worker;
