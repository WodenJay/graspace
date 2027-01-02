use chardetng::{EncodingDetector, Iso2022JpDetection, Utf8Detection};
use encoding_rs::{GBK, UTF_8, UTF_16BE, UTF_16LE};
use gsp_core::{Document, Encoding, FileContent, Revision};
use sha2::{Digest, Sha256};
use std::{io, time::Duration};

pub(super) fn decode(bytes: Vec<u8>) -> FileContent {
    use Encoding::*;
    let revision = Sha256::digest(&bytes).into();
    let (encoding, codec, data) = if let Some(rest) = bytes.strip_prefix(b"\xff\xfe") {
        (Utf16Le, UTF_16LE, rest)
    } else if let Some(rest) = bytes.strip_prefix(b"\xfe\xff") {
        (Utf16Be, UTF_16BE, rest)
    } else if bytes.contains(&0) {
        return FileContent::Binary;
    } else if let Some(rest) = bytes.strip_prefix(b"\xef\xbb\xbf") {
        (Utf8Bom, UTF_8, rest)
    } else if str::from_utf8(&bytes).is_ok() {
        (Utf8, UTF_8, bytes.as_slice())
    } else {
        return legacy(&bytes, revision);
    };
    let (text, lossy) = codec.decode_without_bom_handling(data);
    if lossy {
        return FileContent::ReadOnly(text.into_owned(), revision);
    }
    FileContent::Text(Document {
        text: text.into_owned(),
        encoding,
        revision,
    })
}

/// Nothing in the file names an older encoding, so edits need strong evidence for GBK.
fn legacy(bytes: &[u8], revision: Revision) -> FileContent {
    let mut detector = EncodingDetector::new(Iso2022JpDetection::Deny);
    // Detection is slow. Plain ASCII lines say nothing, and this much of the rest is enough.
    let mut left = 64 * 1024;
    for line in bytes.split_inclusive(|b| *b == b'\n') {
        if left > 0 && !line.is_ascii() {
            let part = &line[..line.len().min(left)];
            detector.feed(part, false);
            left -= part.len();
        }
    }
    detector.feed(&[], true);
    let guess = detector.guess(None, Utf8Detection::Deny);
    let (text, lossy) = GBK.decode_without_bom_handling(bytes);
    let (common, rare) = characters(bytes);
    // Some GBK sequences are aliases. Only allow edits after an exact round trip.
    let chinese =
        !lossy && common > 0 && rare * 9 <= common && GBK.encode(&text).0.as_ref() == bytes;
    // Even a GBK guess can be entirely half-width Shift-JIS katakana.
    let ambiguous = bytes
        .iter()
        .all(|b| b.is_ascii() || (0xa1..=0xdf).contains(b));
    if chinese && guess == GBK && common >= 2 && !ambiguous {
        return FileContent::Text(Document {
            text: text.into_owned(),
            encoding: Encoding::Gbk,
            revision,
        });
    }
    // The detector needs about six characters to recognize Chinese.
    let text = if chinese && common < 6 {
        text
    } else {
        guess.decode_without_bom_handling(bytes).0
    };
    FileContent::ReadOnly(text.into_owned(), revision)
}

/// Counts the common Chinese characters in GBK text, and everything but punctuation
/// that Chinese text rarely has. Text in another encoding looks mostly rare.
fn characters(gbk: &[u8]) -> (usize, usize) {
    let (mut common, mut rare) = (0, 0);
    let mut bytes = gbk.iter();
    while let Some(lead) = bytes.next() {
        // 0x80 is a euro sign on its own.
        if *lead <= 0x80 {
            continue;
        }
        match (lead, bytes.next()) {
            (0xa1..=0xa3, Some(0xa1..)) => {}
            (0xb0..=0xd7, Some(0xa1..)) => common += 1,
            _ => rare += 1,
        }
    }
    (common, rare)
}

pub(super) fn encode(encoding: &Encoding, text: &str) -> io::Result<Vec<u8>> {
    use Encoding::*;
    Ok(match encoding {
        Utf8 => text.as_bytes().to_vec(),
        Utf8Bom => [b"\xef\xbb\xbf", text.as_bytes()].concat(),
        Utf16Le | Utf16Be => std::iter::once(0xfeff)
            .chain(text.encode_utf16())
            .flat_map(if *encoding == Utf16Le {
                u16::to_le_bytes
            } else {
                u16::to_be_bytes
            })
            .collect(),
        Gbk => {
            let (bytes, _, lossy) = GBK.encode(text);
            if lossy || GBK.decode_without_bom_handling(&bytes).0 != text {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "Some characters cannot be saved in GBK",
                ));
            }
            bytes.into_owned()
        }
    })
}

pub(super) fn restore(original: &Document, text: &str) -> String {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let kinds = ["\n", "\r\n", "\r"];
    let mut counts = [0; 3];
    let mut endings = Vec::new();
    let mut chars = original.text.bytes().peekable();
    while let Some(byte) = chars.next() {
        let kind = match byte {
            b'\n' => 0,
            b'\r' if chars.next_if_eq(&b'\n').is_some() => 1,
            b'\r' => 2,
            _ => continue,
        };
        endings.push(kind as u8);
        counts[kind] += 1;
    }
    let main = endings.first().copied().map_or(0, |first| {
        (0..3)
            .max_by_key(|&i| (counts[i], i == first as usize))
            .unwrap()
    });
    if counts[main] == endings.len() {
        return text.replace('\n', kinds[main]);
    }
    // Match unchanged lines across insertions and deletions. Within a replaced
    // block pair the old and new lines, using the majority for extra breaks.
    let before = original.normalized();
    let diff = similar::TextDiff::configure()
        .timeout(Duration::from_millis(100))
        .diff_lines(&before, &text);
    let mut result = String::with_capacity(text.len());
    for op in diff.ops() {
        let mut old = op.old_range();
        for i in op.new_range() {
            let line = diff.new_slices()[i];
            if let Some(body) = line.strip_suffix('\n') {
                let kind = old
                    .next()
                    .and_then(|i| endings.get(i))
                    .map_or(main, |k| *k as usize);
                result.push_str(body);
                result.push_str(kinds[kind]);
            } else {
                result.push_str(line);
            }
        }
    }
    result
}
