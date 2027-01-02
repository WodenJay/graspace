/// The web address covering byte `hit` of `line`.
pub(crate) fn at(line: &str, hit: usize) -> Option<&str> {
    let mut from = 0;
    while let Some(found) = line[from..].find("http") {
        let start = from + found;
        let Some(scheme) = scheme(&line[start..]) else {
            from = start + "http".len();
            continue;
        };
        let body = start + scheme;
        let end = body + length(&line[body..]);
        if end > body && (start..end).contains(&hit) {
            return Some(&line[start..end]);
        }
        from = end;
    }
    None
}

fn scheme(text: &str) -> Option<usize> {
    ["https://", "http://"]
        .into_iter()
        .find(|scheme| text.starts_with(scheme))
        .map(str::len)
}

fn length(text: &str) -> usize {
    let mut open = Vec::new();
    let mut end = text.len();
    for (at, c) in text.char_indices() {
        let ends = match c {
            '(' => {
                open.push(at);
                false
            }
            ')' => open.pop().is_none(),
            // A list without spaces, unlike an address nested in another's path or query.
            ',' | ';' => scheme(&text[at + 1..]).is_some(),
            _ => is_boundary(c),
        };
        if ends {
            end = at;
            break;
        }
    }
    // A parenthesis that never closes belongs to the surrounding text.
    let end = open.first().copied().unwrap_or(end);
    text[..end]
        .trim_end_matches(['.', ',', ';', ':', '!', '?'])
        .len()
}

/// Chinese and Japanese letters stay: addresses may contain them unescaped.
pub(crate) fn is_boundary(c: char) -> bool {
    c.is_whitespace()
        || c.is_control()
        || matches!(c, '"' | '\'' | '<' | '>' | '[' | ']' | '`')
        // Chinese dashes, curly quotes and ellipses.
        || matches!(c, '\u{2014}' | '\u{2018}'..='\u{201f}' | '\u{2026}')
        // CJK punctuation, skipping the iteration mark and other letters at U+3005..=U+3007.
        || matches!(c, '\u{3001}'..='\u{3003}' | '\u{3008}'..='\u{3011}' | '\u{3014}'..='\u{301f}')
        // Full-width and half-width forms, skipping digits and letters.
        || matches!(c, '\u{ff01}'..='\u{ff0f}' | '\u{ff1a}'..='\u{ff20}' | '\u{ff3b}'..='\u{ff40}' | '\u{ff5b}'..='\u{ff64}')
}
