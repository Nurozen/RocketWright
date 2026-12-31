//! Keeps the stand-in out of the way of tests that are not about solids.
//!
//! The stand-in's shapes are boxes: one in a tube always runs into it, and no
//! wall is as thick as it should be. So what it says of solids together is
//! taken back, unless one of the parts has the line `double: solids` in its
//! description.

use rw_part::worker::{Answer, Call, Meets, Output, SolidAnswer};

pub fn quiet(call: &Call, answer: Answer) -> Answer {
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
