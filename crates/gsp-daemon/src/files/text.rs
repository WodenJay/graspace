use chardetng::{EncodingDetector, Iso2022JpDetection, Utf8Detection};
use encoding_rs::{GBK, UTF_8, UTF_16BE, UTF_16LE};
use gsp_core::{Document, Encoding, FileContent, Revision};
use sha2::{Digest, Sha256};
use std::{io, time::Duration};

/// The detector often takes short Chinese text for Korean or a European language.
/// Several of these characters in a row are still unlikely in any other encoding.
const FREQUENT: &str = "的一是不了在人有我他这个们中来上大为和国地到以说时要就出会可也你对生能\
    而子那得于着下自之年过发后作里用道行所然家种事成方多经么去法学如都同现当没动面起看定天分还进好小\
    部其些主样理心她本前开但因只从想实日军者意无力它与长把机十民第公此已工使情明性知全三又关点正业外\
    将两高间由问很最重并物手应战向头文体政美相见被利什二等产或新己制身果加西斯月话合回特代内信表化老\
    给世位次度门任常先海通教儿原东声提立及比员解水名真论处走义各入几口认条平系气题活尔更别打女变四神\
    总何电数安少报才结反受目太量再感建务做接必场件计管期市直德资命山金指克许统区保至队形社便空决治展\
    马科司五基眼书非则听白却界达光放强即像难且权思王象完设式色路记南品住告类求据程北边死张该交规万取\
    拉格望觉术领共确传师观清今切院让识候带导争运登录返函码测试错误器装";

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
    let mut hanzi = text.chars().filter(|c| matches!(c, '一'..='鿿'));
    if chinese && (guess == GBK || common > 1 && hanzi.all(|c| FREQUENT.contains(c))) {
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
