//! Says what this process is at, so that the parent can stop one feature that
//! does not come to an end, and name it.

use rw_cad::Watch;
use rw_part::worker::frame::{FrameLimits, write_frame};
use rw_part::worker::{Progress, Step};

use crate::clock;

/// Sent at once: what follows may never return.
pub fn starts(step: Step) {
    let out = &mut std::io::stdout();
    // Without a parent to read it this process is about to end.
    let _ = write_frame(out, &Progress { step }, &[], &FrameLimits::default());
}

/// Tells of each feature of a part while it is built.
pub struct Of<'a> {
    pub part: &'a str,
}

impl Watch for Of<'_> {
    fn ms(&self) -> f64 {
        clock::cpu_ms()
    }

    fn starts(&self, feature: Option<&str>) {
        starts(feature.map_or(Step::Rest, |id| Step::Feature {
            part: self.part.to_owned(),
            id: id.to_owned(),
        }));
    }
}
