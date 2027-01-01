//! Frames: how a message and its bytes travel on the pipe.
//!
//! ```text
//! u32 little-endian   length of the header in bytes
//! header              JSON, UTF-8: {"payload": <bytes that follow>, "message": …}
//! payload             that many raw bytes (often none)
//! ```
//!
//! Sizes are checked against [`FrameLimits`] before anything is read into
//! memory, so a stray `println!` on the pipe is an [`FrameError::Oversize`]
//! header (four ASCII bytes read as at least 512 MiB) and not an allocation.

use std::io::{self, Read, Write};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

/// The largest frame either side accepts or sends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameLimits {
    pub header: u32,
    pub payload: u64,
}

impl Default for FrameLimits {
    fn default() -> Self {
        Self {
            header: 16 << 20,
            payload: 256 << 20,
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum FrameError {
    #[error("{0}")]
    Io(#[from] io::Error),
    /// The stream ended inside a frame.
    #[error("the {part} ended after {got} of {want} bytes")]
    Truncated {
        part: &'static str,
        want: u64,
        got: u64,
    },
    #[error("a {part} of {size} bytes is over the limit of {limit}")]
    Oversize {
        part: &'static str,
        size: u64,
        limit: u64,
    },
    /// The header is not the JSON that was expected.
    #[error("unreadable header: {0}")]
    Malformed(String),
}

#[derive(Serialize)]
struct HeaderOut<'a, M> {
    payload: u64,
    message: &'a M,
}

#[derive(Deserialize)]
struct HeaderIn<M> {
    payload: u64,
    message: M,
}

/// The bytes of a frame up to its payload: the length and the header.
/// [`FrameError::Oversize`] means nothing should be sent.
pub fn encode_header<M: Serialize>(
    message: &M,
    payload_len: usize,
    limits: &FrameLimits,
) -> Result<Vec<u8>, FrameError> {
    let payload = checked(payload_len, limits)?;
    let mut out = vec![0; 4];
    serde_json::to_writer(&mut out, &HeaderOut { payload, message })
        .map_err(|e| FrameError::Malformed(e.to_string()))?;
    sized(out, limits)
}

/// Whether the other end can read what [`encode_header`] wrote. JSON has no word
/// for a number that is not finite: `null` is written in its place, and a message
/// that needs a number there does not read.
pub(super) fn reads_back<M: DeserializeOwned>(frame: &[u8]) -> Result<(), serde_json::Error> {
    let header = &frame[4..];
    if !header.windows(4).any(|w| w == b"null") {
        return Ok(());
    }
    serde_json::from_slice::<HeaderIn<M>>(header).map(|_| ())
}

/// [`encode_header`] for a message that is JSON already, in pieces: one that is
/// sent over and over need not be written out again each time.
pub fn encode_text(
    pieces: &[&str],
    payload_len: usize,
    limits: &FrameLimits,
) -> Result<Vec<u8>, FrameError> {
    let payload = checked(payload_len, limits)?;
    let mut out = vec![0; 4];
    out.extend_from_slice(format!("{{\"payload\":{payload},\"message\":").as_bytes());
    for p in pieces {
        out.extend_from_slice(p.as_bytes());
    }
    out.push(b'}');
    sized(out, limits)
}

fn checked(payload_len: usize, limits: &FrameLimits) -> Result<u64, FrameError> {
    let payload = payload_len as u64;
    if payload > limits.payload {
        return Err(FrameError::Oversize {
            part: "payload",
            size: payload,
            limit: limits.payload,
        });
    }
    Ok(payload)
}

/// Puts the length of the header in the four bytes left for it.
fn sized(mut out: Vec<u8>, limits: &FrameLimits) -> Result<Vec<u8>, FrameError> {
    let size = (out.len() - 4) as u64;
    match u32::try_from(size) {
        Ok(n) if n <= limits.header => out[..4].copy_from_slice(&n.to_le_bytes()),
        _ => {
            return Err(FrameError::Oversize {
                part: "header",
                size,
                limit: limits.header.into(),
            });
        }
    }
    Ok(out)
}

/// Writes one frame and flushes. Writes nothing when it is over a limit.
pub fn write_frame<M: Serialize>(
    w: &mut impl Write,
    message: &M,
    payload: &[u8],
    limits: &FrameLimits,
) -> Result<(), FrameError> {
    let header = encode_header(message, payload.len(), limits)?;
    w.write_all(&header)?;
    w.write_all(payload)?;
    w.flush()?;
    Ok(())
}

/// Reads one frame. `None`: the stream ended between frames.
pub fn read_frame<M: DeserializeOwned>(
    r: &mut impl Read,
    limits: &FrameLimits,
) -> Result<Option<(M, Vec<u8>)>, FrameError> {
    let mut len = Vec::with_capacity(4);
    r.by_ref().take(4).read_to_end(&mut len)?;
    if len.is_empty() {
        return Ok(None);
    }
    let len: [u8; 4] = len.try_into().map_err(|v: Vec<u8>| FrameError::Truncated {
        part: "header length",
        want: 4,
        got: v.len() as u64,
    })?;
    let header = read_part(
        r,
        "header",
        u32::from_le_bytes(len).into(),
        limits.header.into(),
    )?;
    let header: HeaderIn<M> =
        serde_json::from_slice(&header).map_err(|e| FrameError::Malformed(e.to_string()))?;
    let payload = read_part(r, "payload", header.payload, limits.payload)?;
    Ok(Some((header.message, payload)))
}

fn read_part(
    r: &mut impl Read,
    part: &'static str,
    want: u64,
    limit: u64,
) -> Result<Vec<u8>, FrameError> {
    if want > limit {
        return Err(FrameError::Oversize {
            part,
            size: want,
            limit,
        });
    }
    // Grows with what arrives: a header that lies about its size costs nothing.
    let mut buf = Vec::new();
    let got = r.by_ref().take(want).read_to_end(&mut buf)? as u64;
    if got < want {
        return Err(FrameError::Truncated { part, want, got });
    }
    Ok(buf)
}
