//! The stand-in CAD worker of `rw-project`'s tests, with the kernel pin of
//! this build, for tests of the whole program: `rocketwright` starts no other.
//! It is a program of its own so that the other one links nothing of this
//! workspace but `rw-part` and sees only the environment it was given.

#[path = "../../../rw-project/src/bin/rw-cad-worker-double.rs"]
mod double;

fn main() -> std::process::ExitCode {
    double::run(rw_project::cad::KERNEL_PIN)
}
