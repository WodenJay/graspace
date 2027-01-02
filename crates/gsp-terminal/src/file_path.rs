use crate::web_address;
use std::ops::Range;

const ENCLOSING: [(char, char); 7] = [
    ('"', '"'),
    ('\'', '\''),
    ('`', '`'),
    ('(', ')'),
    ('[', ']'),
    ('<', '>'),
    ('“', '”'),
];

/// What may be a file path at byte `hit` of `line`, in the order to look them up.
/// Only the disk can tell a name with spaces from prose, or a name with a colon from grep output.
pub(crate) fn candidates(line: &str, hit: usize) -> Vec<String> {
    let mut found: Vec<_> = ENCLOSING
        .into_iter()
        .filter_map(|pair| enclosed(line, hit, pair))
        .collect();
    found.sort_by_key(String::len);
    let word = word(line, hit, is_boundary);
    // Chinese text often touches a path, but may also be part of its name.
    let narrower = [
        self::word(line, hit, |c| is_boundary(c) || web_address::is_boundary(c)),
        self::word(line, hit, |c| is_boundary(c) || !c.is_ascii()),
    ];
    let located = narrower
        .into_iter()
        .flatten()
        .filter_map(|range| located(line, range, hit));
    for range in word.into_iter().chain(located) {
        let text = &line[range];
        if !found.iter().any(|known| known == text) {
            found.push(text.to_owned());
        }
    }
    found
}

/// The text between the nearest quotes or brackets, with a position that follows them.
fn enclosed(line: &str, hit: usize, (left, right): (char, char)) -> Option<String> {
    let (before, after) = line.split_at(hit);
    let (_, start) = before.rsplit_once(left)?;
    let (end, rest) = after.split_once(right)?;
    if start.contains(right) || end.contains(left) || (start.is_empty() && end.is_empty()) {
        return None;
    }
    let position = rest
        .split(|c: char| c != ':' && !c.is_ascii_digit())
        .next()
        .unwrap();
    let position = if position.starts_with(':') {
        position.trim_end_matches(':')
    } else {
        ""
    };
    Some(format!("{start}{end}{position}"))
}

fn is_boundary(c: char) -> bool {
    c.is_whitespace() || "\"'()[]<>{}`".contains(c)
}

fn word(line: &str, hit: usize, ends: impl Fn(char) -> bool) -> Option<Range<usize>> {
    let (before, after) = line.split_at(hit);
    let start = before
        .char_indices()
        .rfind(|(_, c)| ends(*c))
        .map_or(0, |(at, c)| at + c.len_utf8());
    let end = after
        .split(ends)
        .next()?
        .trim_end_matches(['.', ',', ';', ':', '!', '?'])
        .len();
    (end > 0).then(|| start..hit + end)
}

/// The path at `hit` with its line and column, without text that a colon attaches to it.
fn located(line: &str, word: Range<usize>, hit: usize) -> Option<Range<usize>> {
    let mut path = word.start..word.start;
    let mut numbers = 0;
    let mut at = word.start;
    for part in line[word].split(':') {
        let end = at + part.len();
        let drive = matches!(line[path.clone()].as_bytes(), [letter] if letter.is_ascii_alphabetic())
            && part.starts_with(['/', '\\']);
        let number = numbers < 2 && !path.is_empty() && is_lines(part);
        if number {
            numbers += 1;
        }
        if drive || number {
            path.end = end;
        } else {
            if path.contains(&hit) {
                break;
            }
            path = at..end;
            numbers = 0;
        }
        at = end + 1;
    }
    path.contains(&hit).then_some(path)
}

/// A number, or a range such as `10-20`.
fn is_lines(text: &str) -> bool {
    let (first, last) = text.split_once(['-', '–']).unwrap_or((text, "0"));
    [first, last]
        .iter()
        .all(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}
