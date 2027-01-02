//! The frames of a drag. The worker is asked about the whole sketch in each
//! ([`SolveSketch`]), and only where the pointer is differs: so the rest is
//! written out once.

use std::sync::{Arc, OnceLock};

use rw_part::worker::{
    CadError, CadErrorCode, Call, DeadlineClass, Output, SketchDrag, SketchSolved, SolveSketch,
};

use super::process::Outgoing;
use super::{CadRequest, CadRole};

/// A sketch something of which is dragged, as every frame asks about it.
#[derive(Debug)]
pub struct HeldSketch {
    ask: SolveSketch,
    /// The files it names.
    payload: Arc<Vec<u8>>,
    /// The request without its braces, for the frames after the first.
    text: OnceLock<String>,
}

impl HeldSketch {
    /// `request` asks how a sketch solves, with the files it names. `None` when
    /// it asks anything else.
    pub fn new(request: CadRequest) -> Option<Self> {
        let Call::SolveSketch(mut ask) = request.call else {
            return None;
        };
        ask.drag = None;
        Some(Self {
            ask: *ask,
            payload: Arc::new(request.payload),
            text: OnceLock::new(),
        })
    }

    /// What is asked, without a drag.
    pub fn sketch(&self) -> &SolveSketch {
        &self.ask
    }

    /// The request of one frame, whole.
    pub fn frame(&self, drag: &SketchDrag) -> CadRequest {
        let ask = SolveSketch {
            drag: Some(drag.clone()),
            ..self.ask.clone()
        };
        CadRequest::new(CadRole::Sketch, Call::SolveSketch(Box::new(ask)))
            .with_payload(self.payload.to_vec())
            .preview()
    }

    /// The same as it goes down the pipe.
    pub(super) fn outgoing(&self, id: u64, drag: &SketchDrag) -> Result<Outgoing, CadError> {
        let unwritten =
            |e: serde_json::Error| CadError::new(CadErrorCode::BadRequest, e.to_string());
        let text = match self.text.get() {
            Some(t) => t,
            None => {
                let call = Call::SolveSketch(Box::new(self.ask.clone()));
                let whole = serde_json::to_string(&call).map_err(unwritten)?;
                let inside = whole.trim_start_matches('{');
                let inside = inside.strip_suffix('}').unwrap_or(inside);
                self.text.get_or_init(|| inside.to_owned())
            }
        };
        let deadline = serde_json::to_string(&DeadlineClass::Call).map_err(unwritten)?;
        let head = format!("{{\"id\":{id},\"deadline\":{deadline},");
        let drag = serde_json::to_string(drag).map_err(unwritten)?;
        let pieces = [head.as_str(), text, ",\"drag\":", &drag, "}"];
        Outgoing::of_text(&pieces, self.payload.clone())
    }
}

/// What a service that only knows whole requests answers a frame with.
pub(super) fn solved(output: Output) -> Result<SketchSolved, CadError> {
    match output {
        Output::SketchSolved(s) => Ok(*s),
        _ => Err(CadError::new(
            CadErrorCode::BadReply,
            "the worker answered a sketch with something else",
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rw_part::worker::Request;
    use serde_json::{Value, json};

    #[test]
    fn a_frame_from_the_kept_text_is_the_request_written_whole() {
        let sketch = json!({ "kind": "sketch", "on": { "plane": "xy" }, "entities": [
            { "id": "p1", "type": "point", "at": [0.1, 2] }] });
        let ask = SolveSketch {
            feature: "f1".into(),
            sketch: sketch.as_object().unwrap().clone(),
            record: None,
            values: [("dimensions/0/value".to_owned(), 1.5)].into(),
            part: None,
            fonts: Vec::new(),
            drag: None,
        };
        let call = Call::SolveSketch(Box::new(ask));
        let request = CadRequest::new(CadRole::Sketch, call).with_payload(vec![1, 2, 3]);
        let held = HeldSketch::new(request).unwrap();
        for (id, to) in [(7, [1.0, 2.0]), (8, [-3.25, 1e-9])] {
            let drag = SketchDrag {
                of: "p1".into(),
                from: None,
                to,
            };
            let sent = held.outgoing(id, &drag).unwrap();
            let size = u32::from_le_bytes(sent.header[..4].try_into().unwrap());
            assert_eq!(size as usize, sent.header.len() - 4);
            let sent: Value = serde_json::from_slice(&sent.header[4..]).unwrap();
            let whole = Request {
                id,
                deadline: DeadlineClass::Call,
                call: held.frame(&drag).call,
            };
            assert_eq!(sent, json!({ "payload": 3, "message": whole }));
        }
        assert!(HeldSketch::new(CadRequest::new(CadRole::Sketch, Call::Ping)).is_none());
    }
}
