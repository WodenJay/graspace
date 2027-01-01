use encoding_rs::{GBK, UTF_8, UTF_16BE, UTF_16LE};
use gsp_core::{Document, Encoding, FileContent};
use sha2::{Digest, Sha256};
use std::{io, time::Duration};

pub(super) fn decode(bytes: Vec<u8>) -> FileContent {
    use Encoding::*;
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
        (Gbk, GBK, bytes.as_slice())
    };
    let (text, lossy) = codec.decode_without_bom_handling(data);
    // Some GBK sequences are aliases. Only allow edits after an exact round trip.
    if lossy || (encoding == Gbk && GBK.encode(&text).0.as_ref() != data) {
        return FileContent::ReadOnly(text.into_owned());
    }
    FileContent::Text(Document {
        text: text.into_owned(),
        encoding,
        revision: Sha256::digest(&bytes).into(),
    })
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
