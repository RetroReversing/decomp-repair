//! Helpers for the rewrites that move statements between the arms and tails of `if` chains: statement units, matching
//! brackets and whether a block always leaves its function or loop. Every index is a code point of the text given; the
//! text is the function's `clean` view (comments and strings blanked), so the same indexes address the source.
//! No repair of its own (no `dispatch`, no `REPAIR_META`).

/// The index of the bracket that closes the one at `open` (`{`, `(` or `[`), `None` when it never does.
pub fn matching(clean: &[char], open: usize) -> Option<usize> {
    let (l, r) = match clean.get(open)? {
        '{' => ('{', '}'),
        '(' => ('(', ')'),
        '[' => ('[', ']'),
        _ => return None,
    };
    let mut depth = 0i64;
    for (i, &c) in clean.iter().enumerate().skip(open) {
        if c == l {
            depth += 1;
        } else if c == r {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

/// The first index at or after `i` that is not white space.
pub fn skip_ws(clean: &[char], mut i: usize) -> usize {
    while i < clean.len() && clean[i].is_whitespace() {
        i += 1;
    }
    i
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The identifier or keyword starting at `i` (empty when there is none).
pub fn word_at(clean: &[char], i: usize) -> String {
    let mut j = i;
    while j < clean.len() && is_word_char(clean[j]) {
        j += 1;
    }
    clean[i.min(j)..j].iter().collect()
}

/// Whether `clean[i..]` starts with the keyword `kw` as a whole word.
pub fn keyword_at(clean: &[char], i: usize, kw: &str) -> bool {
    word_at(clean, i) == kw
}

/// The end (exclusive) of the statement unit that starts at `i`: a `;` statement, a braced block, an `if`/`else`
/// chain, a loop or `switch` with its body, a `do`/`while`, or a label (`name:` alone). `None` when the text is not
/// shaped like one (a `{` inside an expression statement, an unclosed bracket).
pub fn unit_end(clean: &[char], i: usize) -> Option<usize> {
    let i = skip_ws(clean, i);
    if i >= clean.len() {
        return None;
    }
    if clean[i] == '{' {
        return matching(clean, i).map(|e| e + 1);
    }
    let w = word_at(clean, i);
    let after = i + w.chars().count();
    match w.as_str() {
        "if" => {
            let p = skip_ws(clean, after);
            let close = matching(clean, p)?;
            let mut end = unit_end(clean, close + 1)?;
            loop {
                let n = skip_ws(clean, end);
                if keyword_at(clean, n, "else") {
                    end = unit_end(clean, n + 4)?;
                } else {
                    return Some(end);
                }
            }
        }
        "for" | "while" | "switch" => {
            let p = skip_ws(clean, after);
            let close = matching(clean, p)?;
            unit_end(clean, close + 1)
        }
        "do" => {
            let body = unit_end(clean, after)?;
            let n = skip_ws(clean, body);
            if !keyword_at(clean, n, "while") {
                return None;
            }
            let p = skip_ws(clean, n + 5);
            let close = matching(clean, p)?;
            let semi = skip_ws(clean, close + 1);
            (clean.get(semi) == Some(&';')).then_some(semi + 1)
        }
        _ => {
            if !w.is_empty() && w != "case" && w != "default" {
                let n = skip_ws(clean, after);
                if clean.get(n) == Some(&':') && clean.get(n + 1) != Some(&':') {
                    return Some(n + 1);
                }
            }
            let mut depth = 0i64;
            let mut k = i;
            while k < clean.len() {
                match clean[k] {
                    '(' | '[' => depth += 1,
                    ')' | ']' => depth -= 1,
                    '{' | '}' => return None,
                    ';' if depth == 0 => return Some(k + 1),
                    _ => {}
                }
                k += 1;
            }
            None
        }
    }
}

/// The statement units between `lo` and `hi` (a block's body), each `(start, end)`; `None` when one is not a unit.
pub fn units(clean: &[char], lo: usize, hi: usize) -> Option<Vec<(usize, usize)>> {
    let mut out = vec![];
    let mut i = skip_ws(clean, lo);
    while i < hi {
        let end = unit_end(clean, i)?;
        if end > hi {
            return None;
        }
        out.push((i, end));
        i = skip_ws(clean, end);
    }
    Some(out)
}

/// Whether the unit `(a, b)` is a label (`name:`), a `case` or a `default`.
pub fn is_label(clean: &[char], a: usize, b: usize) -> bool {
    let w = word_at(clean, a);
    if w == "case" || w == "default" {
        return true;
    }
    clean[a..b].last() == Some(&':') && !w.is_empty() && !matches!(w.as_str(), "if" | "for" | "while" | "do" | "switch")
}

/// Whether the text holds a label anywhere (`name:` at the start of a statement) or a `case`/`default`.
pub fn has_label(clean: &[char], lo: usize, hi: usize) -> bool {
    let mut i = lo;
    while i < hi {
        let c = clean[i];
        if (c.is_alphabetic() || c == '_') && (i == 0 || !is_word_char(clean[i - 1]) && clean[i - 1] != '.') {
            let w = word_at(clean, i);
            let n = i + w.chars().count();
            if w == "case" || w == "default" {
                return true;
            }
            let k = skip_ws(clean, n);
            if clean.get(k) == Some(&':') && clean.get(k + 1) != Some(&':') && clean.get(k.wrapping_sub(1)).is_some() {
                // a label, unless the colon belongs to a `?:` (the word is then preceded by `?` before any `;`)
                let mut b = i;
                let mut ternary = false;
                while b > lo {
                    b -= 1;
                    match clean[b] {
                        '?' => {
                            ternary = true;
                            break;
                        }
                        ';' | '{' | '}' => break,
                        _ => {}
                    }
                }
                if !ternary {
                    return true;
                }
            }
            i = n.max(i + 1);
        } else {
            i += 1;
        }
    }
    false
}

/// Whether the unit `(a, b)` always leaves: a `return`, `goto`, `break` or `continue` statement, or a braced block
/// whose last unit does.
pub fn exits(clean: &[char], a: usize, b: usize) -> bool {
    let a = skip_ws(clean, a);
    if a >= b {
        return false;
    }
    if clean[a] == '{' {
        let Some(close) = matching(clean, a) else { return false };
        return block_exits(clean, a + 1, close);
    }
    matches!(word_at(clean, a).as_str(), "return" | "goto" | "break" | "continue")
}

/// Whether the block body `lo..hi` always leaves (its last unit does).
pub fn block_exits(clean: &[char], lo: usize, hi: usize) -> bool {
    match units(clean, lo, hi) {
        Some(list) => list.last().is_some_and(|&(a, b)| exits(clean, a, b)),
        None => false,
    }
}

/// The text with every run of white space dropped, as characters.
pub fn squeeze(text: &[char]) -> Vec<char> {
    text.iter().copied().filter(|c| !c.is_whitespace()).collect()
}

/// The white space that opens the line holding `at`.
pub fn line_indent(text: &[char], at: usize) -> Vec<char> {
    let mut s = at.min(text.len());
    while s > 0 && text[s - 1] != '\n' {
        s -= 1;
    }
    let mut e = s;
    while e < text.len() && (text[e] == ' ' || text[e] == '\t') {
        e += 1;
    }
    text[s..e].to_vec()
}

/// The text before `at` with trailing white space removed, as an exclusive end index.
pub fn trim_end_at(text: &[char], mut at: usize) -> usize {
    while at > 0 && text[at - 1].is_whitespace() {
        at -= 1;
    }
    at
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cs(s: &str) -> Vec<char> {
        s.chars().collect()
    }

    #[test]
    fn units_split_a_block() {
        let t = cs("a = 1; if (a) { b(); } else { c(); } L: return;");
        let u = units(&t, 0, t.len()).unwrap();
        let texts: Vec<String> = u.iter().map(|&(a, b)| t[a..b].iter().collect()).collect();
        assert_eq!(texts, vec!["a = 1;", "if (a) { b(); } else { c(); }", "L:", "return;"]);
    }

    #[test]
    fn exits_sees_nested_blocks() {
        let t = cs("{ x(); { y(); return; } }");
        assert!(exits(&t, 0, t.len()));
        let t = cs("{ x(); if (a) { return; } }");
        assert!(!exits(&t, 0, t.len()));
    }

    #[test]
    fn labels_are_found_but_ternaries_are_not() {
        let t = cs("a = b ? c : d; return;");
        assert!(!has_label(&t, 0, t.len()));
        let t = cs("a = 1; blk_2: return;");
        assert!(has_label(&t, 0, t.len()));
    }
}
