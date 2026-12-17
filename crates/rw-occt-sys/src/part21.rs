//! Strings in a STEP file as ISO 10303-21 (edition 2) asks: inside a
//! string, only the basic alphabet (space to `~`) appears as itself, and
//! every other character is written with the control directives `\X2\`
//! (characters of the basic multilingual plane, four hex digits each) and
//! `\X4\` (any other, eight hex digits each), closed by `\X0\`.
//!
//! The kernel's writer copies the names it is given (the product, the
//! file name) byte for byte, so a name with an accent or a CJK character
//! reached the file as raw UTF-8, and it writes a line feed or a tab as
//! `\N\` or `\T\`, which are not directives of the standard. [`encode`]
//! rewrites the strings of a written file and leaves everything outside
//! them, and every string that is already the basic alphabet, as it was.
//! A string's own quotes (`''`) and backslashes (`\\`) are already
//! escaped by the writer and stay so. A line break inside a string is the
//! writer's layout, which the standard says readers ignore, and stays; one
//! that falls between the bytes of a character is taken out of it.
//!
//! The writer is not trusted with a backslash either: [`escape`] puts a
//! name in the standard's alphabet before the writer sees it, so `encode`
//! is the net under strings that did not pass through it.

/// `text` as the body of a string in the standard's alphabet, before the
/// kernel's writer sees it: every character outside space to `~`, and
/// every backslash, as a `\X2\` or `\X4\` directive. The writer then has
/// only plain characters and whole directives to copy; it doubles a quote
/// itself. Its own handling of a backslash depends on what follows (it
/// doubles some, keeps `\N\` as it is), so no backslash of a name reaches
/// it bare: a name holding the text of a directive reads back as that
/// text. Wrapping a long line it may break a directive's hex digits, which
/// a reader takes as layout.
#[must_use]
pub fn escape(text: &str) -> String {
    let mut out = Vec::with_capacity(text.len());
    let mut run: Vec<u32> = Vec::new();
    for c in text.chars() {
        if c != '\\' && (' '..='~').contains(&c) {
            flush(&mut run, &mut out);
            out.push(c as u8);
        } else {
            run.push(u32::from(c));
        }
    }
    flush(&mut run, &mut out);
    // Only ASCII was pushed.
    String::from_utf8(out).unwrap_or_default()
}

/// The file with every string's characters outside the basic alphabet
/// written as `\X2\` or `\X4\` directives. Bytes outside strings and
/// comments are copied unchanged; so is a file with nothing to encode.
/// A byte that is not part of a UTF-8 character (the writer never writes
/// one) is written as `\X\hh`, the standard's directive for one octet.
pub fn encode(file: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(file.len());
    let mut i = 0;
    while i < file.len() {
        match file[i] {
            b'\'' => i = string(file, i, &mut out),
            b'/' if file.get(i + 1) == Some(&b'*') => {
                // A comment, copied to its end.
                let end = find(file, i + 2, b"*/").map_or(file.len(), |k| k + 2);
                out.extend_from_slice(&file[i..end]);
                i = end;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    out
}

fn find(hay: &[u8], from: usize, needle: &[u8]) -> Option<usize> {
    hay.get(from..)?
        .windows(needle.len())
        .position(|w| w == needle)
        .map(|k| from + k)
}

/// What a string holds, one item at a time.
enum Item {
    /// Bytes copied as they are: basic characters, `''`, `\\`, a
    /// directive that is already the standard's, a line break.
    Keep(usize),
    /// One character to encode, by its code point, and the bytes it took.
    Char(u32, usize),
}

/// Copies the string that starts with the quote at `start` (encoding it),
/// and returns where the file goes on after its closing quote.
fn string(file: &[u8], start: usize, out: &mut Vec<u8>) -> usize {
    out.push(b'\'');
    let mut i = start + 1;
    // The characters waiting for one `\X2\` or `\X4\` run.
    let mut run: Vec<u32> = Vec::new();
    loop {
        let Some(&b) = file.get(i) else {
            flush(&mut run, out);
            return i;
        };
        let item = match b {
            b'\'' if file.get(i + 1) == Some(&b'\'') => Item::Keep(2),
            b'\'' => {
                flush(&mut run, out);
                out.push(b'\'');
                return i + 1;
            }
            b'\\' => match &file[i + 1..] {
                [b'\\', ..] => Item::Keep(2),
                [b'N', b'\\', ..] => Item::Char(0x0A, 3),
                [b'T', b'\\', ..] => Item::Char(0x09, 3),
                rest => Item::Keep(1 + directive_len(rest)),
            },
            b'\n' | b'\r' => Item::Keep(1),
            0x20..=0x7E => Item::Keep(1),
            0x00..=0x7F => Item::Char(u32::from(b), 1),
            _ => match utf8(&file[i..]) {
                Some((c, n)) => Item::Char(c, n),
                // Not UTF-8: one octet, as the standard writes one.
                None => {
                    flush(&mut run, out);
                    out.extend_from_slice(format!("\\X\\{b:02X}").as_bytes());
                    i += 1;
                    continue;
                }
            },
        };
        match item {
            Item::Keep(n) => {
                flush(&mut run, out);
                let n = n.min(file.len() - i);
                out.extend_from_slice(&file[i..i + n]);
                i += n;
            }
            Item::Char(c, n) => {
                run.push(c);
                i += n;
            }
        }
    }
}

/// How many bytes after a backslash belong to a directive the writer
/// already wrote in the standard's form (`X2\...\X0\`, `S\c`, `P?\`), so
/// they are copied whole; 0 when it is none of them.
fn directive_len(rest: &[u8]) -> usize {
    match rest {
        [b'X', b'2' | b'4', b'\\', ..] => find(rest, 3, b"\\X0\\").map_or(0, |k| k + 4),
        [b'X', b'\\', _, _, ..] => 4,
        [b'S', b'\\', _, ..] => 3,
        [b'P', _, b'\\', ..] => 3,
        _ => 0,
    }
}

/// The code point of the UTF-8 character at the start of `bytes` and the
/// bytes it takes, or `None` when they do not start with one. The writer
/// wraps a long string at a byte count, so its line break can fall between
/// the bytes of one character: a line break after the first byte is
/// layout, skipped and taken with the character, which is then whole.
fn utf8(bytes: &[u8]) -> Option<(u32, usize)> {
    let n = match bytes.first()? {
        0xC2..=0xDF => 2,
        0xE0..=0xEF => 3,
        0xF0..=0xF4 => 4,
        _ => return None,
    };
    let mut char_bytes = [0u8; 4];
    let mut have = 0;
    let mut taken = 0;
    while have < n {
        let b = *bytes.get(taken)?;
        taken += 1;
        if have > 0 && (b == b'\n' || b == b'\r') {
            continue;
        }
        char_bytes[have] = b;
        have += 1;
    }
    let s = std::str::from_utf8(&char_bytes[..n]).ok()?;
    s.chars().next().map(|c| (u32::from(c), taken))
}

/// Writes the waiting characters as directives: runs of the basic plane
/// under one `\X2\`, any other under one `\X4\`, each closed by `\X0\`.
fn flush(run: &mut Vec<u32>, out: &mut Vec<u8>) {
    let mut k = 0;
    while k < run.len() {
        let wide = run[k] > 0xFFFF;
        out.extend_from_slice(if wide { b"\\X4\\" } else { b"\\X2\\" });
        while k < run.len() && (run[k] > 0xFFFF) == wide {
            let hex = if wide {
                format!("{:08X}", run[k])
            } else {
                format!("{:04X}", run[k])
            };
            out.extend_from_slice(hex.as_bytes());
            k += 1;
        }
        out.extend_from_slice(b"\\X0\\");
    }
    run.clear();
}

#[cfg(test)]
mod tests {
    use super::{encode, escape};

    fn enc(s: &str) -> String {
        String::from_utf8(encode(s.as_bytes())).expect("ASCII out")
    }

    #[test]
    fn basic_strings_and_everything_outside_strings_are_unchanged() {
        let file = "ISO-10303-21;\nHEADER;\n/* a 'comment' */\nFILE_NAME('fins.step','1970-01-01T00:00:00',(''),(''),'','RocketWright 0.1','');\n#1=PRODUCT('Bob''s fins (fins)','a\\\\b',$,(#2));\n";
        assert_eq!(enc(file), file);
    }

    #[test]
    fn characters_outside_the_basic_alphabet_become_directives() {
        // A Latin letter and a CJK one share one run; the quote stays
        // doubled.
        assert_eq!(
            enc("#1=PRODUCT('Bob''s Flosse \u{fc} \u{9ccd} (fins)');"),
            "#1=PRODUCT('Bob''s Flosse \\X2\\00FC\\X0\\ \\X2\\9CCD\\X0\\ (fins)');"
        );
        assert_eq!(enc("'\u{e9}\u{e8}'"), "'\\X2\\00E900E8\\X0\\'");
        // Past the basic plane: eight hex digits under \X4\.
        assert_eq!(enc("'a\u{1F680}b'"), "'a\\X4\\0001F680\\X0\\b'");
        assert_eq!(
            enc("'\u{e9}\u{1F680}\u{e9}'"),
            "'\\X2\\00E9\\X0\\\\X4\\0001F680\\X0\\\\X2\\00E9\\X0\\'"
        );
        // Control characters, and the writer's own \N\ and \T\, which are
        // not the standard's.
        assert_eq!(
            enc("'a\u{1}b\u{7f}'"),
            "'a\\X2\\0001\\X0\\b\\X2\\007F\\X0\\'"
        );
        assert_eq!(
            enc("'one\\N\\two\\T\\'"),
            "'one\\X2\\000A\\X0\\two\\X2\\0009\\X0\\'"
        );
        // A backslash the writer escaped is a backslash, not a directive.
        assert_eq!(enc("'a\\\\N\\\\b'"), "'a\\\\N\\\\b'");
    }

    #[test]
    fn directives_already_in_the_standards_form_and_layout_stay() {
        for s in [
            "'\\X2\\00FC\\X0\\'",
            "'\\X4\\0001F680\\X0\\'",
            "'\\X\\E9'",
            "'\\S\\a'",
            "'\\PA\\'",
            "'a long\nname'",
        ] {
            assert_eq!(enc(s), s);
        }
    }

    #[test]
    fn a_character_split_by_the_writers_line_break_is_whole_again() {
        // U+826F is E8 89 AF; the writer broke its line after E8, and after
        // E8 89 in the second string.
        assert_eq!(
            encode(b"'\xE8\n\x89\xAFa', '\xE8\x89\r\n\xAF'"),
            b"'\\X2\\826F\\X0\\a', '\\X2\\826F\\X0\\'"
        );
        // A break before a character's first byte is layout and stays.
        assert_eq!(encode(b"'a\n\xC3\xA9'"), b"'a\n\\X2\\00E9\\X0\\'");
    }

    #[test]
    fn names_are_escaped_before_the_writer_sees_them() {
        assert_eq!(escape("Fins (fins)"), "Fins (fins)");
        assert_eq!(escape("Bob's"), "Bob's");
        assert_eq!(escape("a\\b"), "a\\X2\\005C\\X0\\b");
        // The text of a directive stays text.
        assert_eq!(
            escape("\\N\\ \u{fc}"),
            "\\X2\\005C\\X0\\N\\X2\\005C\\X0\\ \\X2\\00FC\\X0\\"
        );
        assert_eq!(
            escape("\u{1F680}\t"),
            "\\X4\\0001F680\\X0\\\\X2\\0009\\X0\\"
        );
        // What `escape` writes, `encode` keeps.
        let s = format!("'{}'", escape("\u{9ccd}\\X\\E9 \u{e9}"));
        assert_eq!(String::from_utf8(encode(s.as_bytes())).unwrap(), s);
    }

    #[test]
    fn the_output_is_the_basic_alphabet_and_line_breaks() {
        let out = encode("X('\u{e4}\u{3}\u{10FFFF}', 'ok') /* \u{e4} */ Y('\u{20ac}')".as_bytes());
        // The comment is not a string: copied as it is.
        let text = String::from_utf8(out).unwrap();
        assert!(text.contains("/* \u{e4} */"), "{text}");
        let strings: String = text.replace("/* \u{e4} */", "");
        assert!(
            strings
                .bytes()
                .all(|b| (0x20..=0x7E).contains(&b) || b == b'\n'),
            "{strings}"
        );
        // Bytes that are not UTF-8 are octets.
        assert_eq!(encode(b"'\xff'"), b"'\\X\\FF'");
    }
}
