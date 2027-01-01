//! Source files as text, without losing a byte of one that is not UTF-8.
//!
//! The session works on text: documents are parsed, compared and edited as
//! `String`s. A file may still hold bytes that are no UTF-8 (a STEP file with a
//! name in Latin-1, a comment typed in an old editor), and those have to come
//! back as they were when the file is written again: by an edit elsewhere in it,
//! by a restore, from a copy. So [`decode`] puts one character of a private
//! range for each such byte and [`bytes`] turns it back:
//! `bytes(&decode(b)) == b` for every `b`.

use std::borrow::Cow;

/// The character of byte 0x80; 0xff has the last of the range. No text means
/// anything by these, and one that has them is taken apart byte by byte, so that
/// it comes back too.
const FIRST: u32 = 0x0010_f780;
/// What every character of the range starts with in UTF-8.
const LEAD: [u8; 2] = [0xf4, 0x8f];

/// The character for `byte`, which is not ASCII: in a file that is not UTF-8 no
/// ASCII byte is wrong.
fn stand_in(byte: u8) -> char {
    char::from_u32(FIRST - 0x80 + u32::from(byte)).unwrap_or(char::REPLACEMENT_CHARACTER)
}

/// The byte `c` stands for.
fn stands_for(c: char) -> Option<u8> {
    let n = u32::from(c).checked_sub(FIRST)?;
    u8::try_from(n + 0x80).ok()
}

fn has_stand_in(text: &str) -> bool {
    text.as_bytes().windows(2).any(|w| w == LEAD) && text.chars().any(|c| stands_for(c).is_some())
}

/// `bytes` as text.
pub(crate) fn decode(bytes: &[u8]) -> String {
    if let Ok(t) = std::str::from_utf8(bytes)
        && !has_stand_in(t)
    {
        return t.to_owned();
    }
    let mut out = String::with_capacity(bytes.len() + 16);
    for chunk in bytes.utf8_chunks() {
        for c in chunk.valid().chars() {
            if stands_for(c).is_some() {
                let mut four = [0; 4];
                out.extend(c.encode_utf8(&mut four).bytes().map(stand_in));
            } else {
                out.push(c);
            }
        }
        out.extend(chunk.invalid().iter().copied().map(stand_in));
    }
    out
}

/// The file `text` was [`decode`]d from, or is to be written as.
pub(crate) fn bytes(text: &str) -> Cow<'_, [u8]> {
    if !has_stand_in(text) {
        return text.as_bytes().into();
    }
    let mut out = Vec::with_capacity(text.len());
    for c in text.chars() {
        match stands_for(c) {
            Some(b) => out.push(b),
            None => out.extend(c.encode_utf8(&mut [0; 4]).bytes()),
        }
    }
    out.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_byte_comes_back() {
        let all: Vec<u8> = (0..=255).collect();
        let odd = "a\u{10f780}b\u{10f7ff}\u{10f77f}\u{10f800}\u{fffd}";
        for b in [
            b"".as_slice(),
            b"plain",
            "Tr\u{e4}ger \u{1f680}".as_bytes(),
            b"Tr\xe4ger",
            b"cut \xf0\x9f\x9a",
            &all,
            odd.as_bytes(),
            &[odd.as_bytes(), b"\xe4"].concat(),
        ] {
            let t = decode(b);
            assert_eq!(bytes(&t), b, "{t:?}");
        }
        // Text that is UTF-8 is itself.
        assert_eq!(decode("Tr\u{e4}ger".as_bytes()), "Tr\u{e4}ger");
        assert!(matches!(bytes("Tr\u{e4}ger"), Cow::Borrowed(_)));
        // Two files that differ are two texts.
        assert_ne!(decode(b"\xe4"), decode(b"\xe5"));
    }
}
