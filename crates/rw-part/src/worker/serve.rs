use std::io::{Read, Write};

use serde_json::Value;

use super::frame::{FrameError, FrameLimits, encode_header, read_frame, reads_back, write_frame};
use super::{
    CadError, CadErrorCode, Call, DeadlineClass, Hello, HelloReply, Output, Reply, ReplyBody,
    Request,
};

/// What a worker says about itself.
#[derive(Debug, Clone)]
pub struct Identity {
    pub kernel_pin: String,
    pub pid: u32,
}

/// A handler's result: the output and its payload.
pub type Answer = Result<(Output, Vec<u8>), CadError>;

/// The worker's side of the conversation: answers the handshake, pings and
/// shutdown itself and hands every other request to `handle`. Returns when the
/// parent closes the pipe, asks for shutdown, or is refused.
///
/// `handle` should let a kernel panic end the process: the parent reports the
/// panic from stderr and starts a clean worker. This loop does not see the pipe
/// close while `handle` runs, so the worker program must watch for that itself
/// (a thread that reads stdin and exits at its end).
pub fn serve(
    input: &mut impl Read,
    output: &mut impl Write,
    me: &Identity,
    limits: &FrameLimits,
    mut handle: impl FnMut(Call, DeadlineClass, Vec<u8>) -> Answer,
) -> Result<(), FrameError> {
    let Some((hello, _)) = read_frame::<Value>(input, limits)? else {
        return Ok(());
    };
    let ours = Hello::new(me.kernel_pin.clone());
    let checked = serde_json::from_value::<Hello>(hello)
        .map_err(|e| bad_request(format!("the first message is not a greeting: {e}")))
        .and_then(|theirs| ours.check(&theirs));
    if let Err(e) = checked {
        return write_frame(output, &HelloReply::Refused(e), &[], limits);
    }
    write_frame(output, &HelloReply::Hello(ours), &[], limits)?;

    while let Some((message, payload)) = read_frame::<Value>(input, limits)? {
        // Read apart from the rest, so a request this build does not know is
        // still answered under its own id.
        let id = message.get("id").and_then(Value::as_u64).unwrap_or(0);
        let mut last = false;
        let answer = match serde_json::from_value::<Request>(message) {
            Err(e) => Err(bad_request(format!("unknown request: {e}"))),
            Ok(request) => match request.call {
                Call::Ping => Ok((Output::Pong { pid: me.pid }, Vec::new())),
                Call::Shutdown => {
                    last = true;
                    Ok((Output::Done, Vec::new()))
                }
                call => handle(call, request.deadline, payload),
            },
        };
        let (body, payload) = match answer {
            Ok((output, payload)) => (ReplyBody::Result(output), payload),
            Err(e) => (ReplyBody::Error(e), Vec::new()),
        };
        let refused = match encode_header(&Reply { id, body }, payload.len(), limits) {
            Ok(header) => match reads_back::<Reply>(&header) {
                Ok(()) => {
                    output.write_all(&header)?;
                    output.write_all(&payload)?;
                    output.flush()?;
                    None
                }
                Err(e) => Some(CadError::new(
                    CadErrorCode::BadReply,
                    format!("the result has a number in it that is not finite ({e})"),
                )),
            },
            Err(e @ FrameError::Oversize { .. }) => Some(CadError::new(
                CadErrorCode::TooLarge,
                format!("the result is too large to send: {e}"),
            )),
            Err(e) => return Err(e),
        };
        if let Some(e) = refused {
            let body = ReplyBody::Error(e);
            write_frame(output, &Reply { id, body }, &[], limits)?;
        }
        if last {
            break;
        }
    }
    Ok(())
}

fn bad_request(message: String) -> CadError {
    CadError::new(CadErrorCode::BadRequest, message)
}
