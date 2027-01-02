//! The worker wire (`rw_part::worker`): frames, the handshake, and the
//! worker's request loop, over in-memory pipes.

use std::collections::BTreeMap;
use std::io::Cursor;

use rw_part::document::RefKind;
use rw_part::worker::frame::{FrameError, FrameLimits, encode_header, read_frame, write_frame};
use rw_part::worker::{
    BodyFile, BuildPart, CadError, CadErrorCode, Call, CheckPlate, CheckSolids, Hello, HelloReply,
    Identity, KernelInfo, LoopFaultKind, MadeWith, OutlineCurve, Output, PROGRAM_VERSION, PROTOCOL,
    PartSource, Progress, Reply, ReplyBody, Request, RuleState, SketchDrag, SketchStatus,
    SketchTool, SolidProgram, SolidScene, SolveSketch, Step, TestCall, double, serve,
};
use serde_json::{Value, json};

const LIMITS: FrameLimits = FrameLimits {
    header: 1024,
    payload: 1024,
};

fn request(id: u64, call: Call) -> Request {
    Request { id, call }
}

fn framed(message: &impl serde::Serialize, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    write_frame(&mut out, message, payload, &LIMITS).unwrap();
    out
}

#[test]
fn frames_round_trip_back_to_back() {
    let ping = request(1, Call::Ping);
    let echo = request(2, Call::Test(TestCall::Echo));
    let mut pipe = Cursor::new([framed(&ping, &[]), framed(&echo, &[0, 255, 10])].concat());
    let mut next = || read_frame::<Request>(&mut pipe, &LIMITS).unwrap();
    assert_eq!(next(), Some((ping, vec![])));
    assert_eq!(next(), Some((echo, vec![0, 255, 10])));
    assert_eq!(next(), None);
}

#[test]
fn a_frame_has_the_documented_bytes() {
    let bytes = framed(&request(7, Call::Ping), b"xy");
    let header = br#"{"payload":2,"message":{"id":7,"kind":"ping"}}"#;
    let mut want = (header.len() as u32).to_le_bytes().to_vec();
    want.extend(header);
    want.extend(b"xy");
    assert_eq!(bytes, want);
}

#[test]
fn a_reply_carries_a_result_or_a_coded_error() {
    let ok = Reply {
        id: 3,
        body: ReplyBody::Result(Output::Pong { pid: 9 }),
    };
    let failed = Reply {
        id: 4,
        body: ReplyBody::Error(
            CadError::new(CadErrorCode::BadRequest, "no").with_detail(json!({ "at": 1 })),
        ),
    };
    let ok_json = json!({"id": 3, "result": {"kind": "pong", "pid": 9}});
    let failed_json = json!({"id": 4, "error":
        {"code": "cad_bad_request", "message": "no", "detail": {"at": 1}}});
    for (reply, wire) in [(ok, ok_json), (failed, failed_json)] {
        assert_eq!(serde_json::to_value(&reply).unwrap(), wire);
        assert_eq!(serde_json::from_value::<Reply>(wire).unwrap(), reply);
    }
}

#[test]
fn a_step_on_the_wire() {
    let feature = Step::Feature {
        part: "bracket".into(),
        id: "f3".into(),
    };
    let body = "f2.body1".to_owned();
    for (step, want) in [
        (
            feature,
            r#"{"step":{"feature":{"part":"bracket","id":"f3"}}}"#,
        ),
        (
            Step::Mesh { body },
            r#"{"step":{"mesh":{"body":"f2.body1"}}}"#,
        ),
        (Step::Rest, r#"{"step":"rest"}"#),
    ] {
        let p = Progress { step };
        assert_eq!(serde_json::to_string(&p).unwrap(), want);
        assert_eq!(Progress::of(want).unwrap().unwrap(), p);
    }
    assert!(Progress::of(r#"{"step":"another"}"#).unwrap().is_err());
    // A reply is never one.
    let body = ReplyBody::Result(Output::Done);
    let reply = serde_json::to_string(&Reply { id: 1, body }).unwrap();
    assert!(Progress::of(&reply).is_none());
}

#[test]
fn kernel_info_on_the_wire() {
    let asked = json!({"id": 1, "kind": "kernel_info"});
    assert_eq!(
        serde_json::to_value(request(1, Call::KernelInfo)).unwrap(),
        asked
    );
    let info = Output::KernelInfo(KernelInfo {
        solidcraft: "1.2.3".into(),
        solidcore: "0.4.0".into(),
        cube_mm3: 1000.0,
    });
    let wire = json!({"kind": "kernel_info", "solidcraft": "1.2.3", "solidcore": "0.4.0",
        "cube_mm3": 1000.0});
    assert_eq!(serde_json::to_value(&info).unwrap(), wire);
    assert_eq!(serde_json::from_value::<Output>(wire).unwrap(), info);
}

/// A build as both sides see it. `cad/` replays the same two messages.
#[test]
fn build_part_on_the_wire() {
    let wire: Value = serde_json::from_str(include_str!("data/build_part.json")).unwrap();
    let asked: Request = serde_json::from_value(wire["request"].clone()).unwrap();
    assert_eq!(serde_json::to_value(&asked).unwrap(), wire["request"]);
    let Call::BuildPart(b) = &asked.call else {
        panic!("{asked:?}")
    };
    // Every value of the document is there, by the pointer the document
    // itself gives it.
    let doc = rw_part::document::parse("parts/spacer.part.toml", &b.part.document).unwrap();
    let pointers: Vec<String> = doc.values().into_iter().map(|(p, _, _)| p).collect();
    assert_eq!(b.part.values.len(), pointers.len());
    assert!(pointers.iter().all(|p| b.part.values.contains_key(p)));

    let reply: Reply = serde_json::from_value(wire["reply"].clone()).unwrap();
    assert_eq!(serde_json::to_value(&reply).unwrap(), wire["reply"]);
    let ReplyBody::Result(Output::PartBuilt(built)) = reply.body else {
        panic!("{reply:?}")
    };
    let ids: Vec<&str> = built.features.iter().map(|f| f.id.as_str()).collect();
    let in_document: Vec<&str> = doc.features.iter().map(|f| f.id.as_str()).collect();
    assert_eq!(ids, in_document);
    // The spacer is a tube: 10 mm long, 6 mm across, with a 3 mm bore.
    let area = std::f64::consts::PI * (9.0 - 2.25);
    assert!((built.summary.volume - area * 10.0).abs() < 1e-9);
}

#[test]
fn every_code_is_spelled_the_same_in_text_and_on_the_wire() {
    use CadErrorCode::*;
    for code in [
        Unavailable,
        Deadline,
        Memory,
        WorkerDied,
        BadReply,
        Superseded,
        ProtocolMismatch,
        PinMismatch,
        TooLarge,
        BadRequest,
    ] {
        assert_eq!(serde_json::to_value(code).unwrap(), code.as_str());
    }
}

#[test]
fn a_stream_cut_inside_a_frame_is_truncated() {
    let bytes = framed(&request(1, Call::Ping), b"payload");
    let header_end = bytes.len() - 7;
    for n in 1..bytes.len() {
        let part = match n {
            0..4 => "header length",
            n if n < header_end => "header",
            _ => "payload",
        };
        match read_frame::<Request>(&mut &bytes[..n], &LIMITS) {
            Err(FrameError::Truncated { part: p, want, got }) => {
                assert_eq!(p, part, "cut at {n}");
                assert!(got < want);
            }
            other => panic!("cut at {n}: {other:?}"),
        }
    }
}

#[test]
fn oversize_frames_are_refused_before_they_are_read() {
    // Only the length is there: a reader that trusted it would block or fill
    // its memory.
    let long_header = 1025u32.to_le_bytes();
    let r = read_frame::<Value>(&mut &long_header[..], &LIMITS);
    assert!(matches!(
        r,
        Err(FrameError::Oversize {
            part: "header",
            size: 1025,
            limit: 1024
        })
    ));
    let header = br#"{"payload":99999999999,"message":null}"#;
    let mut long_payload = (header.len() as u32).to_le_bytes().to_vec();
    long_payload.extend(header);
    let r = read_frame::<Value>(&mut &long_payload[..], &LIMITS);
    assert!(matches!(
        r,
        Err(FrameError::Oversize {
            part: "payload",
            ..
        })
    ));
    // Text printed on the pipe by mistake.
    let r = read_frame::<Value>(&mut &b"hello from a stray println\n"[..], &LIMITS);
    assert!(matches!(r, Err(FrameError::Oversize { .. })));
}

#[test]
fn oversize_frames_are_not_written() {
    let mut out = Vec::new();
    for (message, payload) in [(json!("x".repeat(2000)), 0), (json!(1), 1025)] {
        let r = write_frame(&mut out, &message, &vec![0; payload], &LIMITS);
        assert!(matches!(r, Err(FrameError::Oversize { .. })));
    }
    assert!(out.is_empty());
}

/// JSON writes `null` for a number that is not finite, and the other end then
/// knows only that the reply does not read.
#[test]
fn a_number_that_is_not_finite_does_not_leave_the_worker() {
    let me = Identity {
        kernel_pin: "pin-a".into(),
        pid: 42,
    };
    let info = |cube_mm3| KernelInfo {
        solidcraft: "null".into(),
        solidcore: "1".into(),
        cube_mm3,
    };
    let asked = [f64::NAN, f64::INFINITY, 1000.0];
    let mut input = framed(&Hello::new("pin-a"), &[]);
    for id in 1..=3 {
        input.extend(framed(&request(id, Call::KernelInfo), &[]));
    }
    let (mut out, mut next) = (Vec::new(), asked.into_iter());
    let served = serve(&mut &input[..], &mut out, &me, &LIMITS, |_, _| {
        let info = info(next.next().unwrap());
        Ok((Output::KernelInfo(info), b"xy".to_vec()))
    });
    served.unwrap();
    let mut pipe = &out[..];
    read_frame::<HelloReply>(&mut pipe, &LIMITS).unwrap();
    let mut reply = || read_frame::<Reply>(&mut pipe, &LIMITS).unwrap().unwrap();
    for id in 1..=2 {
        let (said, payload) = reply();
        let ReplyBody::Error(e) = said.body else {
            panic!("{said:?}")
        };
        assert_eq!((said.id, e.code), (id, CadErrorCode::BadReply));
        assert!(e.message.contains("not finite"), "{e}");
        assert!(payload.is_empty());
    }
    let (said, payload) = reply();
    let want = ReplyBody::Result(Output::KernelInfo(info(1000.0)));
    assert_eq!((said.id, said.body), (3, want));
    assert_eq!(payload, b"xy");
}

#[test]
fn a_header_that_is_not_the_message_is_malformed() {
    let mut bytes = 3u32.to_le_bytes().to_vec();
    bytes.extend(b"{]}");
    let r = read_frame::<Value>(&mut &bytes[..], &LIMITS);
    assert!(matches!(r, Err(FrameError::Malformed(_))));
}

// ---- the worker's loop ----------------------------------------------------------

/// Runs a worker with pin `pin-a` over `input`; everything it wrote.
fn worker(input: Vec<u8>) -> Vec<(Value, Vec<u8>)> {
    let me = Identity {
        kernel_pin: "pin-a".into(),
        pid: 42,
    };
    let mut out = Vec::new();
    serve(
        &mut &input[..],
        &mut out,
        &me,
        &LIMITS,
        |call, payload| match call {
            Call::Test(TestCall::Echo) => Ok((Output::Done, payload)),
            Call::Test(TestCall::Garbage) => Ok((Output::Done, vec![0; 2000])),
            _ => Err(CadError::new(CadErrorCode::BadRequest, "not here")),
        },
    )
    .unwrap();
    let mut pipe = &out[..];
    std::iter::from_fn(|| read_frame(&mut pipe, &LIMITS).unwrap()).collect()
}

fn hello_reply(greeting: &impl serde::Serialize) -> HelloReply {
    let mut out = worker([framed(greeting, &[]), framed(&request(1, Call::Ping), &[])].concat());
    let first = out.remove(0).0;
    let reply = serde_json::from_value(first).unwrap();
    // A refused parent gets no further answer.
    assert_eq!(out.is_empty(), matches!(reply, HelloReply::Refused(_)));
    reply
}

#[test]
fn a_matching_greeting_is_answered_in_kind() {
    let ours = Hello::new("pin-a");
    assert_eq!(hello_reply(&ours), HelloReply::Hello(ours));
}

#[test]
fn another_protocol_or_pin_is_a_coded_refusal() {
    let protocol = Hello {
        protocol: PROTOCOL + 1,
        kernel_pin: "pin-a".into(),
    };
    for (greeting, code) in [
        (json!(protocol), CadErrorCode::ProtocolMismatch),
        (json!(Hello::new("pin-b")), CadErrorCode::PinMismatch),
        (json!({ "id": 1 }), CadErrorCode::BadRequest),
    ] {
        match hello_reply(&greeting) {
            HelloReply::Refused(e) => assert_eq!(e.code, code),
            other => panic!("{greeting}: {other:?}"),
        }
    }
    // The parent refuses a worker the same way.
    let e = Hello::new("pin-b").check(&Hello::new("pin-a")).unwrap_err();
    assert_eq!(e.code, CadErrorCode::PinMismatch);
    assert!(e.hint.unwrap().contains("make cad-worker"));
}

#[test]
fn requests_are_answered_under_their_ids_until_shutdown() {
    let out = worker(
        [
            framed(&Hello::new("pin-a"), &[]),
            framed(&request(5, Call::Ping), &[]),
            framed(&json!({"id": 6, "kind": "from_the_future"}), &[]),
            framed(&request(7, Call::Test(TestCall::Echo)), b"bytes"),
            framed(&request(8, Call::Test(TestCall::Garbage)), &[]),
            framed(&request(9, Call::Shutdown), &[]),
            framed(&request(10, Call::Ping), &[]),
        ]
        .concat(),
    );
    let replies: Vec<Reply> = out[1..]
        .iter()
        .map(|(v, _)| serde_json::from_value(v.clone()).unwrap())
        .collect();
    let ids: Vec<u64> = replies.iter().map(|r| r.id).collect();
    assert_eq!(ids, [5, 6, 7, 8, 9]);
    assert_eq!(replies[0].body, ReplyBody::Result(Output::Pong { pid: 42 }));
    let code = |r: &Reply| match &r.body {
        ReplyBody::Error(e) => Some(e.code),
        ReplyBody::Result(_) => None,
    };
    assert_eq!(code(&replies[1]), Some(CadErrorCode::BadRequest));
    assert_eq!(out[3].1, b"bytes");
    assert_eq!(code(&replies[3]), Some(CadErrorCode::TooLarge));
    assert_eq!(replies[4].body, ReplyBody::Result(Output::Done));
}

#[test]
fn the_default_limits_hold_a_large_part() {
    let limits = FrameLimits::default();
    assert!(encode_header(&json!(1), 200 << 20, &limits).is_ok());
    assert!(encode_header(&json!(1), 257 << 20, &limits).is_err());
}

/// The answer to a build says everything the part tools list, and the meshes
/// come as its payload. The stand-in's answer is one a session can read.
#[test]
fn a_reply_lists_bodies_and_names_and_carries_meshes() {
    let wire: Value = serde_json::from_str(include_str!("data/build_part.json")).unwrap();
    let asked: Request = serde_json::from_value(wire["request"].clone()).unwrap();
    let Call::BuildPart(b) = asked.call else {
        panic!("not a build")
    };
    let double::Act::Answer(built) = double::build(&b) else {
        panic!("it was not asked to misbehave")
    };
    assert_eq!(built.bodies.len(), built.summary.bodies as usize);
    let volume: f64 = built.bodies.iter().map(|b| b.volume).sum();
    assert!((volume - built.summary.volume).abs() < 1e-3);
    let faces = built.named.iter().filter(|n| n.kind == RefKind::Face);
    assert_eq!(
        faces.take(3).map(|n| n.label.as_str()).collect::<Vec<_>>(),
        ["Tube \u{b7} start", "Tube \u{b7} end", "Tube \u{b7} side"]
    );
    // The fillet's edge is of no feature's making, so nothing is said of it.
    assert!(built.features.iter().all(|f| f.lost.is_empty()));

    let files = double::payload(&built);
    let bytes: u64 = built.meshes.iter().map(|m| m.bytes).sum();
    assert_eq!(files.len() as u64, bytes);
    let mesh = rw_part::mesh::MeshFile::decode(&files).unwrap();
    assert_eq!((mesh.triangles.len(), mesh.faces.len()), (12, 6));
    assert_eq!(built.meshes[0].key, blake3::hash(&files).to_hex().as_str());
}

/// Writes `part` wherever a recording left a part out.
fn put_part(asked: &mut Value, part: &Value) {
    match asked {
        Value::Object(fields) => {
            for (name, v) in fields {
                match v {
                    Value::Null if name == "part" => *v = part.clone(),
                    Value::Null if name == "parts" => *v = json!([part]),
                    _ => put_part(v, part),
                }
            }
        }
        Value::Array(all) => all.iter_mut().for_each(|v| put_part(v, part)),
        _ => {}
    }
}

#[test]
fn measuring_and_exporting_on_the_wire() {
    let wire: Value = serde_json::from_str(include_str!("data/part_calls.json")).unwrap();
    let build: Value = serde_json::from_str(include_str!("data/build_part.json")).unwrap();
    let mut part = build["request"].clone();
    for field in ["id", "kind"] {
        part.as_object_mut().unwrap().remove(field);
    }
    for exchange in wire.as_array().unwrap() {
        // The part is the one of the other recording, not written out again.
        let mut asked = exchange["request"].clone();
        put_part(&mut asked, &part);
        let request: Request = serde_json::from_value(asked.clone()).unwrap();
        assert_eq!(serde_json::to_value(&request).unwrap(), asked);
        let answer = double::answer_to(&request.call).unwrap();
        let body = match answer {
            Ok((output, files)) => {
                if let Output::PartExported(said) = &output {
                    let bytes: u64 = said.files.iter().map(|f| f.bytes).sum();
                    assert_eq!(files.len() as u64, bytes);
                }
                ReplyBody::Result(output)
            }
            Err(e) => ReplyBody::Error(e),
        };
        let reply = Reply {
            id: request.id,
            body,
        };
        assert_eq!(serde_json::to_value(&reply).unwrap(), exchange["reply"]);
        assert_eq!(
            serde_json::from_value::<Reply>(exchange["reply"].clone()).unwrap(),
            reply
        );
    }
}

/// The stand-in has no solver, but it says no to what the worker says no to, and
/// a test can bring about every state a sketch has.
#[test]
fn a_stand_in_sketch_has_every_state() {
    let ask = |first: &str, second: &str, entities: Value| SolveSketch {
        feature: "f1".into(),
        sketch: json!({
            "kind": "sketch",
            "on": { "plane": "xy" },
            "entities": entities,
            "dimensions": [
                { "id": "d1", "type": "length", "of": ["l1"], "value": first },
                { "id": "d2", "type": "length", "of": ["l1"], "value": second },
            ],
        })
        .as_object()
        .unwrap()
        .clone(),
        record: None,
        values: [
            ("dimensions/0/value", first),
            ("dimensions/1/value", second),
        ]
        .map(|(at, v)| (at.to_owned(), v.trim_end_matches(" mm").parse().unwrap()))
        .into(),
        part: None,
        fonts: Vec::new(),
        drag: None,
    };
    let line = json!([
        { "id": "p1", "type": "point", "at": [0, 0] },
        { "id": "p2", "type": "point", "at": [9, 0] },
        { "id": "l1", "type": "line", "start": "p1", "end": "p2" },
    ]);
    let twice = double::solve(&ask("9 mm", "9 mm", line.clone())).unwrap();
    assert_eq!(twice.state.status, SketchStatus::Over);
    assert_eq!(twice.state.rules["d2"], RuleState::Redundant);
    let faults = twice.regions.unwrap().faults;
    assert_eq!(
        (faults[0].what, faults[0].at.len()),
        (LoopFaultKind::Open, 2)
    );

    let mut clash = ask("9 mm", "8 mm", line);
    let said = double::solve(&clash).unwrap();
    assert_eq!(said.state.status, SketchStatus::Conflict);
    assert_eq!(said.state.rules["d1"], RuleState::Conflicting);
    assert!(said.regions.is_none() && said.state.message.is_some());
    clash.drag = Some(SketchDrag {
        of: "p2".into(),
        from: None,
        to: [3.0, 3.0],
    });
    assert!(!double::solve(&clash).unwrap().drag.unwrap().reached);
    clash.drag.as_mut().unwrap().of = "p9".into();
    let refused = double::solve(&clash).unwrap_err();
    assert_eq!(refused.code, CadErrorCode::BadRequest);
    clash.values.clear();
    assert!(double::solve(&clash).is_err());
}

/// A spline's knots, points and weights all turn round with it, and no other
/// curve loses its shape.
#[test]
fn a_curve_run_the_other_way_is_the_same_curve() {
    let all = [
        OutlineCurve::Line {
            from: [0.0, 0.0],
            to: [2.0, 1.0],
        },
        OutlineCurve::Arc {
            from: [1.0, 0.0],
            to: [0.0, 1.0],
            center: [0.0, 0.0],
            radius: 1.0,
            ccw: true,
        },
        OutlineCurve::Circle {
            center: [3.0, 0.0],
            radius: 1.0,
            ccw: false,
        },
        OutlineCurve::Spline {
            degree: 2,
            knots: vec![1.0, 1.0, 1.0, 2.0, 4.0, 4.0, 4.0],
            points: vec![[0.0, 0.0], [1.0, 1.0], [2.0, 0.0], [3.0, 5.0]],
            weights: vec![1.0, 0.5, 2.0, 1.0],
        },
    ];
    for c in all {
        let [from, to] = c.ends();
        let back = c.clone().reversed();
        assert_eq!(back.ends(), [to, from]);
        assert_ne!(back, c);
        if let OutlineCurve::Spline { knots, .. } = &back {
            assert_eq!(knots, &[1.0, 1.0, 1.0, 3.0, 4.0, 4.0, 4.0]);
        }
        assert_eq!(back.reversed(), c);
    }
}

/// A file goes in the payload, once, however many parts are made with it.
#[test]
fn files_travel_in_the_payload() {
    let (one, two) = (b"ISO-10303-21; one".as_slice(), b"ISO-10303-21; the other");
    let part = |id: &str, bodies: Vec<BodyFile>| BuildPart {
        key: id.to_owned(),
        part: PartSource {
            id: id.to_owned(),
            document: "format = 1\nname = \"Tray\"\n".to_owned(),
            values: BTreeMap::new(),
        },
        uses: MadeWith {
            bodies,
            ..MadeWith::default()
        },
    };
    let (a, b) = (BodyFile::new("battery", one), BodyFile::new("switch", two));
    let call = Call::CheckSolids(Box::new(CheckSolids {
        scene: SolidScene {
            parts: vec![
                part("tray", vec![a.clone(), b.clone()]),
                part("lid", vec![b.clone(), a.clone()]),
            ],
            shapes: Vec::new(),
            solids: Vec::new(),
        },
        asks: Vec::new(),
    }));
    assert_eq!(call.files(), [&a, &b]);
    let sent = [one, two].concat();
    assert_eq!(
        call.split(&sent).unwrap(),
        [(&a, one), (&b, two.as_slice())]
    );
    let refused = |payload: &[u8]| {
        let e = call.split(payload).unwrap_err();
        assert_eq!(e.code, CadErrorCode::BadRequest);
        e.message
    };
    assert!(refused(&sent[1..]).contains("another one"));
    assert!(refused(&sent[..20]).contains("not sent whole"));
    assert!(refused(&[sent.as_slice(), b"x"].concat()).contains("1 bytes"));
    // A font goes the same way, behind the bodies, and is known to be one.
    let inter = BodyFile::new("lib/fonts/Inter.ttf", b"a font");
    let mut lettered = part("tray", vec![a.clone()]);
    lettered.uses.fonts = vec![inter.clone()];
    let call = Call::BuildPart(Box::new(lettered));
    assert_eq!(call.files(), [&a, &inter]);
    assert_eq!(call.fonts(), [&inter]);
    call.split(&[one, b"a font"].concat()).unwrap();
    // A part that is made with none says nothing of it, as before.
    let plain = serde_json::to_value(part("lid", Vec::new())).unwrap();
    assert!(plain.get("bodies").is_none() && plain.get("fonts").is_none());
}

/// The recorded part is round at an edge; without that it is a plate.
#[test]
fn the_stand_in_has_plates_too() {
    let wire: Value = serde_json::from_str(include_str!("data/build_part.json")).unwrap();
    let mut request: Request = serde_json::from_value(wire["request"].clone()).unwrap();
    let Call::BuildPart(part) = &mut request.call else {
        panic!("not a build")
    };
    let (before, fillet) = part
        .part
        .document
        .rsplit_once("suppressed = false")
        .unwrap();
    part.part.document = format!("{before}suppressed = true{fillet}");
    let ask = |body: &str| {
        let part = (**part).clone();
        let body = body.to_owned();
        double::answer_to(&Call::CheckPlate(Box::new(CheckPlate { part, body }))).unwrap()
    };
    let Ok((Output::Plate(said), _)) = ask("f6") else {
        panic!("not checked")
    };
    let plate = said.plate.unwrap();
    assert!(plate.thickness > 0.0 && plate.face != plate.opposite);
    assert_eq!(ask("f7").unwrap_err().code, CadErrorCode::BadRequest);
}

/// Every program `rw-solid` keeps as a fixture is one the worker's messages can
/// carry, with nothing left out.
#[test]
#[allow(clippy::disallowed_methods)]
fn the_exporter_s_programs_fit_the_message() {
    let all = concat!(env!("CARGO_MANIFEST_DIR"), "/../rw-solid/tests/brep");
    let mut read = 0;
    for entry in std::fs::read_dir(all).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|e| e == "json") {
            let text = std::fs::read_to_string(&path).unwrap();
            let theirs: Value = serde_json::from_str(&text).unwrap();
            let ours: SolidProgram = serde_json::from_value(theirs.clone()).unwrap();
            assert_eq!(ours.version, PROGRAM_VERSION, "{}", path.display());
            let back = serde_json::to_value(&ours).unwrap();
            assert_eq!(back, theirs, "{}", path.display());
            read += 1;
        }
    }
    assert!(read > 15);
}

/// A request as it goes over the wire, and what the stand-in makes of it.
fn tooled(tool: Value) -> Result<rw_part::worker::SketchChanged, CadError> {
    let ask = json!({
        "id": 3, "kind": "apply_sketch_tool",
        "feature": "f1", "next_id": 20, "tool": tool,
        "sketch": {
            "kind": "sketch", "on": { "plane": "xy" },
            "entities": [
                { "id": "p1", "type": "point", "at": [2, 0] },
                { "id": "p2", "type": "point", "at": [9, 0] },
                { "id": "l1", "type": "line", "start": "p1", "end": "p2" },
                { "id": "c1", "type": "circle", "center": "p1", "radius": 1.5 },
            ],
            "dimensions": [
                { "id": "d1", "type": "length", "of": ["l1"], "value": "7 mm" },
                { "id": "d2", "type": "radius", "of": ["c1"], "value": "= params.r" },
            ],
        },
        "values": { "dimensions/0/value": 7.0, "dimensions/1/value": 1.5 },
    });
    let read: Request = serde_json::from_value(ask.clone()).unwrap();
    assert_eq!(serde_json::to_value(&read).unwrap(), ask);
    assert_eq!(read.call.name(), "apply_sketch_tool");
    match double::answer_to(&read.call).unwrap()? {
        (Output::SketchChanged(done), files) if files.is_empty() => Ok(*done),
        other => panic!("{other:?}"),
    }
}

/// Shapes come out as from the worker; the tools that change curves are there
/// as far as a page needs them.
#[test]
fn the_stand_in_changes_sketches() {
    let new = tooled(json!({
        "do": "draw", "shape": "rectangle", "name": "Plate",
        "from": [9.0, 1.0], "to": [30.0, 20.0],
        "width": { "value": "21 mm", "is": 21.0 },
        "height": { "value": "= params.h", "is": 20.0 },
    }))
    .unwrap();
    let list = |of: &str| new.sketch[of].as_array().unwrap().clone();
    assert_eq!(list("shapes")[0]["name"], "Plate");
    assert_eq!(list("dimensions")[3]["value"], "= params.h");
    assert_eq!(new.values["dimensions/3/value"], 20.0);
    assert_eq!(new.values["dimensions/1/value"], 1.5);
    let area = |r: &rw_part::worker::SketchRegion| (r.area - 420.0).abs() < 1e-9;
    assert!(new.solved.regions.unwrap().closed.iter().any(area));
    assert!(new.next_id > 20);

    let less = tooled(json!({ "do": "trim", "of": "l1", "at": [5.0, 0.0] })).unwrap();
    assert_eq!(less.removed, ["l1"]);
    assert_eq!(less.values, [("dimensions/0/value".to_owned(), 1.5)].into());

    let twice = tooled(json!({ "do": "mirror", "of": ["l1"], "line": "y_axis" })).unwrap();
    assert_eq!(twice.added, ["p20", "p21", "l22"]);
    assert_eq!(twice.solved.state.points["p21"], [-9.0, 0.0]);
    let row = tooled(json!({
        "do": "linear_pattern", "of": ["c1"],
        "along": { "line": "x_axis", "count": 3, "spacing": { "value": "10 mm", "is": 10.0 } },
    }))
    .unwrap();
    assert_eq!(row.solved.state.points["p22"], [22.0, 0.0]);

    for (tool, why) in [
        (
            json!({ "do": "split", "of": "l1", "at": [[5.0, 0.0]] }),
            "no kernel",
        ),
        (
            json!({ "do": "trim", "of": "l9", "at": [5.0, 0.0] }),
            "no curve `l9`",
        ),
        (
            json!({ "do": "draw", "shape": "circle", "center": [0.0, 0.0], "radius": 1.0,
                    "diameter": { "value": "5 mm", "is": 6.0 } }),
            "`5 mm` is not 6",
        ),
    ] {
        let e = tooled(tool).unwrap_err();
        assert!(e.message.contains(why), "{e:?}");
    }
    // Every other tool as it is written.
    for tool in [
        json!({ "do": "extend", "of": "l1", "at": [9.0, 0.0] }),
        json!({ "do": "fillet", "of": ["l1", "l2"], "radius": { "value": "2 mm", "is": 2.0 } }),
        json!({ "do": "chamfer", "of": ["l1", "l2"], "near": [1.0, 2.0],
                "distance": { "value": "2 mm", "is": 2.0 }, "second": { "value": "1 mm", "is": 1.0 } }),
        json!({ "do": "offset", "of": ["l1"], "distance": { "value": "2 mm", "is": 2.0 },
                "toward": [0.0, 1.0] }),
        json!({ "do": "circular_pattern", "of": ["c1"], "center": "origin", "count": 6,
                "step": { "value": "60 deg", "is": 60.0 }, "clockwise": true }),
    ] {
        let read: SketchTool = serde_json::from_value(tool.clone()).unwrap();
        assert_eq!(serde_json::to_value(&read).unwrap(), tool);
    }
}
