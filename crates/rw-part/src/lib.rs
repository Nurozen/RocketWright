//! What RocketWright owns about a custom part, apart from the kernel that
//! builds it. The kernel runs in a separate worker program; both sides of that
//! pipe link this crate, so it names nothing of the kernel's.
//!
//! - [`document`]: the part document, `parts/<id>.part.toml`: its types, its
//!   text form, and the table that says what each kind of feature holds.
//! - [`diag`]: the codes of what can be wrong with one.
//! - [`bodies`]: the STEP files a part can be made with, and their names.
//! - [`worker`]: the messages between a session and its worker processes, and
//!   the frames that carry them.
//! - [`looks`]: which faces of a finished part each look of its document is on.
//! - [`plane`]: where a sketch lies, for the planes that need no kernel.
//! - [`mesh`]: the file a built body is drawn, picked and measured from.
//!
//! Pure crate (invariant I5): builds for native and wasm32, with no filesystem,
//! clock, randomness, or threads. Enforced by the root `clippy.toml`. The
//! framing works over any `Read` and `Write`; `rw-project` owns the processes.
#![deny(clippy::disallowed_methods, clippy::disallowed_types)]

pub mod bodies;
pub mod diag;
pub mod document;
pub mod looks;
pub mod mesh;
pub mod plane;
pub mod worker;
