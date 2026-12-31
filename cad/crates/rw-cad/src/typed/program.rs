//! A solid program as a tree, with every motion worked into the numbers.
//!
//! The kernel can move a finished solid, but a number that was moved once is
//! exact where a surface that was moved is only close, and two walls that meet
//! have to meet. So a motion goes down to the wires.

use rw_part::worker::{Motion, PROGRAM_VERSION, ProgramPoint, ProgramSeg, SolidOp, SolidProgram};

use crate::place::Frame;
use crate::vector::{V3, add, scale};

/// A solid to be made, and the node of the rocket's own tree it is.
#[derive(Clone, Debug)]
pub struct Solid {
    pub node: String,
    pub what: What,
}

#[derive(Clone, Debug)]
pub enum What {
    /// The face turned once about the line.
    Turned(Face, V3, V3),
    /// The face moved by a vector.
    Pushed(Face, V3),
    /// Straight between each wire and the next.
    Ruled(Vec<Wire>),
    Fused(Vec<Solid>),
    /// The first without the others.
    Cut(Vec<Solid>),
    Common(Vec<Solid>),
}

#[derive(Clone, Debug)]
pub struct Face {
    pub outer: Wire,
    pub holes: Vec<Wire>,
}

/// Counter-clockwise seen from the frame's z.
#[derive(Clone, Debug)]
pub struct Wire {
    pub frame: Frame,
    pub path: Path,
}

#[derive(Clone, Debug)]
pub enum Path {
    Circle(ProgramPoint, f64),
    Pieces(ProgramPoint, Vec<ProgramSeg>),
}

enum Item {
    Wire(Wire),
    Face(Face),
    Solid(Solid),
}

fn turn(m: &Motion, d: V3) -> V3 {
    m.map(|r| r[0] * d[0] + r[1] * d[1] + r[2] * d[2] + 0.0)
}

pub fn moved(m: &Motion, p: V3) -> V3 {
    let t = turn(m, p);
    [0, 1, 2].map(|i| t[i] + m[i][3])
}

/// First `b`, then `a`.
pub fn after(a: &Motion, b: &Motion) -> Motion {
    let columns = [0, 1, 2].map(|k| turn(a, b.map(|r| r[k])));
    let t = moved(a, b.map(|r| r[3]));
    [0, 1, 2].map(|i| [columns[0][i], columns[1][i], columns[2][i], t[i]])
}

/// The way back.
pub fn inverse(m: &Motion) -> Motion {
    let back = [0, 1, 2].map(|k| [m[0][k], m[1][k], m[2][k], 0.0]);
    let t = turn(&back, m.map(|r| -r[3]));
    [0, 1, 2].map(|i| [back[i][0], back[i][1], back[i][2], t[i]])
}

/// Why `m` is no rigid motion, when it is none.
pub fn check(m: &Motion) -> Result<(), String> {
    let row = |i: usize| [m[i][0], m[i][1], m[i][2]];
    let dot = |a: V3, b: V3| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let square = (0..3)
        .all(|i| (0..3).all(|k| (dot(row(i), row(k)) - f64::from(u8::from(i == k))).abs() < 1e-8));
    let ahead = dot(crate::vector::cross(row(0), row(1)), row(2)) > 0.0;
    if m.iter().flatten().all(|x| x.is_finite()) && square && ahead {
        Ok(())
    } else {
        Err("a motion that is not rigid".to_owned())
    }
}

fn frame(m: &Motion) -> Frame {
    Frame {
        origin: m.map(|r| r[3]),
        x: m.map(|r| r[0]),
        y: m.map(|r| r[1]),
        z: m.map(|r| r[2]),
    }
}

impl Wire {
    fn move_by(&mut self, m: &Motion) {
        let f = self.frame;
        self.frame = Frame {
            origin: moved(m, f.origin),
            x: turn(m, f.x),
            y: turn(m, f.y),
            z: turn(m, f.z),
        };
    }

    pub fn at(&self, p: ProgramPoint) -> V3 {
        let f = &self.frame;
        add(add(f.origin, scale(f.x, p[0])), scale(f.y, p[1]))
    }
}

impl Face {
    fn move_by(&mut self, m: &Motion) {
        self.outer.move_by(m);
        self.holes.iter_mut().for_each(|h| h.move_by(m));
    }
}

impl Solid {
    pub fn move_by(&mut self, m: &Motion) {
        match &mut self.what {
            What::Turned(face, origin, dir) => {
                face.move_by(m);
                (*origin, *dir) = (moved(m, *origin), turn(m, *dir));
            }
            What::Pushed(face, by) => {
                face.move_by(m);
                *by = turn(m, *by);
            }
            What::Ruled(wires) => wires.iter_mut().for_each(|w| w.move_by(m)),
            What::Fused(all) | What::Cut(all) | What::Common(all) => {
                all.iter_mut().for_each(|s| s.move_by(m));
            }
        }
    }
}

struct Stack(Vec<Item>);

impl Stack {
    fn take(&mut self, n: usize) -> Result<Vec<Item>, String> {
        let from = (self.0.len().checked_sub(n)).ok_or("an operation without its operands")?;
        Ok(self.0.split_off(from))
    }

    fn wires(&mut self, n: usize) -> Result<Vec<Wire>, String> {
        let all = self.take(n)?.into_iter().map(|i| match i {
            Item::Wire(w) => Ok(w),
            _ => Err("something else where a wire belongs".to_owned()),
        });
        all.collect()
    }

    fn face(&mut self) -> Result<Face, String> {
        match self.take(1)?.pop() {
            Some(Item::Face(f)) => Ok(f),
            _ => Err("something else where a face belongs".to_owned()),
        }
    }

    fn solids(&mut self, n: usize) -> Result<Vec<Solid>, String> {
        let all = self.take(n)?.into_iter().map(|i| match i {
            Item::Solid(s) => Ok(s),
            _ => Err("something else where a solid belongs".to_owned()),
        });
        all.collect()
    }
}

/// The one solid `program` leaves.
///
/// # Errors
/// What is wrong with the program.
pub fn read(program: &SolidProgram) -> Result<Solid, String> {
    if program.version != PROGRAM_VERSION {
        return Err(format!(
            "its program has version {}, not {PROGRAM_VERSION}",
            program.version
        ));
    }
    let mut stack = Stack(Vec::new());
    let mut node = String::new();
    let count = |n: u32| n as usize;
    for op in &program.ops {
        let item = match op {
            SolidOp::Mark { node: n, .. } => {
                node.clone_from(n);
                continue;
            }
            SolidOp::Wire {
                frame: f,
                start,
                segs,
            } => {
                check(f)?;
                Item::Wire(Wire {
                    frame: frame(f),
                    path: Path::Pieces(*start, segs.clone()),
                })
            }
            SolidOp::CircleWire {
                frame: f,
                center,
                r,
            } => {
                check(f)?;
                Item::Wire(Wire {
                    frame: frame(f),
                    path: Path::Circle(*center, *r),
                })
            }
            SolidOp::Face { holes } => {
                let mut all = stack.wires(count(*holes) + 1)?;
                let holes = all.split_off(1);
                let outer = all.pop().ok_or("a face without an outline")?;
                Item::Face(Face { outer, holes })
            }
            SolidOp::Unify => {
                // The kernel merges the faces of one surface itself where it
                // can, and nothing here counts on it.
                let one = stack.solids(1)?.pop();
                Item::Solid(one.ok_or("nothing to merge the faces of")?)
            }
            _ => {
                let what = match op {
                    SolidOp::Revolve { origin, dir } => What::Turned(stack.face()?, *origin, *dir),
                    SolidOp::Prism { dir } => What::Pushed(stack.face()?, *dir),
                    SolidOp::Loft { sections } => What::Ruled(stack.wires(count(*sections))?),
                    SolidOp::Transform { m } => {
                        check(m)?;
                        let mut one = stack.solids(1)?.pop().ok_or("nothing to move")?;
                        one.move_by(m);
                        one.what
                    }
                    SolidOp::Fuse { operands } => What::Fused(stack.solids(count(*operands))?),
                    SolidOp::Cut { cutters } => What::Cut(stack.solids(count(*cutters) + 1)?),
                    SolidOp::Common { operands } => What::Common(stack.solids(count(*operands))?),
                    _ => return Err("an operation out of place".to_owned()),
                };
                Item::Solid(Solid {
                    node: node.clone(),
                    what,
                })
            }
        };
        stack.0.push(item);
    }
    match (stack.0.pop(), stack.0.is_empty()) {
        (Some(Item::Solid(s)), true) => Ok(s),
        _ => Err("a program that does not leave one solid".to_owned()),
    }
}
