//! Keeps the stand-in out of the way of tests that are not about solids.
//!
//! The stand-in's shapes are boxes: one in a tube always runs into it, and no
//! wall is as thick as it should be. So what it says of solids together is
//! taken back, unless one of the parts has the line `double: solids` in its
//! description.
//!
//! Its boxes of the rocket's own components are round the wrong place too, and an
//! export compares places with the project. There each is told as one point of
//! the shape it was sent.

use rw_part::worker::{
    Answer, Call, ExportSolids, Meets, Motion, Output, SolidAnswer, SolidOp, SolidProgram,
    SolidSource,
};

pub fn quiet(call: &Call, answer: Answer) -> Answer {
    if let Call::ExportSolids(asked) = call {
        return placed(asked, answer);
    }
    let Call::CheckSolids(asked) = call else {
        return answer;
    };
    let loud = |text: &str| text.contains("double: solids");
    if asked.scene.parts.iter().any(|p| loud(&p.part.document)) {
        return answer;
    }
    let (mut output, files) = answer?;
    if let Output::SolidsChecked(c) = &mut output {
        for a in &mut c.answers {
            match a {
                SolidAnswer::Meetings(all) => {
                    for m in all {
                        m.how = Meets::Apart;
                    }
                }
                SolidAnswer::Fit(f) => (f.clearance, f.beyond) = (1.0, [0.0; 2]),
                SolidAnswer::Openings(all) => {
                    for e in all.iter_mut().flat_map(|o| &mut o.ends) {
                        e.covers.clear();
                        e.not_checked.clear();
                    }
                }
                SolidAnswer::Wall(w) => w.thickness = 2.0,
                SolidAnswer::NotChecked(_) => {}
            }
        }
    }
    Ok((output, files))
}

fn placed(asked: &ExportSolids, answer: Answer) -> Answer {
    let (mut output, files) = answer?;
    if let Output::SolidsExported(said) = &mut output {
        for s in &asked.scene.solids {
            let SolidSource::Shape { shape } = s.of else {
                continue;
            };
            let shape = asked.scene.shapes.get(shape as usize);
            let solid = shape.and_then(|s| s.solids.first());
            let at = solid.and_then(|s| Some(moved(s.copies.first()?, point(&s.program)?)));
            let body = said.bodies.iter_mut().find(|b| b.name == s.id);
            if let (Some(at), Some(body)) = (at, body) {
                (body.min, body.max, body.center) = (at, at, at);
            }
        }
    }
    Ok((output, files))
}

fn moved(m: &Motion, p: [f64; 3]) -> [f64; 3] {
    m.map(|r| r[0] * p[0] + r[1] * p[1] + r[2] * p[2] + r[3])
}

/// A point of the first solid that `program` makes, before anything cuts it.
fn point(program: &SolidProgram) -> Option<[f64; 3]> {
    let mut at = None;
    let mut made = false;
    for op in &program.ops {
        let (frame, [u, v]) = match op {
            SolidOp::Wire { frame, start, .. } => (frame, *start),
            SolidOp::CircleWire { frame, center, r } => (frame, [center[0] + r, center[1]]),
            SolidOp::Revolve { .. } | SolidOp::Prism { .. } | SolidOp::Loft { .. } => {
                made = true;
                continue;
            }
            SolidOp::Transform { m } if made => {
                at = at.map(|p| moved(m, p));
                continue;
            }
            _ => continue,
        };
        if made {
            break;
        }
        at.get_or_insert(moved(frame, [u, v, 0.0]));
    }
    at
}
