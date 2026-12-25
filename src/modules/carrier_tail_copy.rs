//! m2c's `v = K; goto L;` into a labelled tail that stores `v`: each site gets its own copy of the tail with `K`
//! written in it, which the compiler cross-jumps back.
//!
//! ```text
//! case 1:                              case 1:
//!     v = 0xE;                             p->type = 0xE;
//! L:                                       if (f(p)) return 1;
//!     p->type = v;                         goto out;
//!     if (f(p)) return 1;       ->     case 2:
//!     goto out;                            p->type = 0x16;
//! case 2:                                  if (f(p)) return 1;
//!     v = 0x16;                            goto out;
//!     goto L;
//! ```
//!
//! An N64 function of fifteen cases had two such tails, and copying them took its score 6885 -> 4945 where the
//! tail-copying modules, which take no constant, gave nothing. The tail runs to its first `goto` or `return`, or to
//! the next `case`/`default:` when what follows is `default: M:` (then the copy ends `goto M;`). Refused unless every
//! `goto L;` has a literal for `v` before it in its own block and `v` is read nowhere but in the tail. An integer that
//! is a float's bits, into an `f32` carrier, is written as the float m2c meant. At most four children: every tail
//! copied at once, and each alone when there are two or three.

use std::collections::BTreeMap;

use super::integer_repair_support::view;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "carrier_tail_copy",
    families: &["carrier_tail_copy"],
    needs: &["source", "name"],
    order: 66,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "carrier_tail_copy";

fn word(c: u8) -> bool {
    c == b'_' || c.is_ascii_alphanumeric()
}

/// The positions of `name` as a whole word in `text`, member names (`.v`, `->v`) left out.
fn uses(text: &str, name: &str) -> Vec<usize> {
    let b = text.as_bytes();
    text.match_indices(name)
        .map(|(at, _)| at)
        .filter(|&at| {
            let end = at + name.len();
            (at == 0 || !word(b[at - 1]))
                && (end == b.len() || !word(b[end]))
                && !text[..at].ends_with('.')
                && !text[..at].ends_with("->")
        })
        .collect()
}

fn literal(t: &str) -> bool {
    let t = t.strip_prefix('-').unwrap_or(t);
    let t = t.trim_end_matches(['f', 'F', 'u', 'U', 'l', 'L', ')']);
    match t.strip_prefix("0x") {
        Some(hex) => !hex.is_empty() && t.bytes().skip(2).all(|c| c.is_ascii_hexdigit()),
        None => t.starts_with(|c: char| c.is_ascii_digit()) && t.bytes().all(|c| c.is_ascii_digit() || c == b'.'),
    }
}

struct Site {
    /// the `v = K;` statement, its line included
    assign: (usize, usize),
    value: String,
}

/// The nearest `v = K;` before `at` in the same block, with only braceless, label-free statements that leave `v` alone
/// between them.
fn assigned(clean: &str, at: usize, carrier: &str) -> Option<Site> {
    let mut end = clean[..at].trim_end().len();
    loop {
        if !clean[..end].ends_with(';') {
            return None;
        }
        let start = clean[..end - 1].rfind([';', '{', '}', ':']).map_or(0, |i| i + 1);
        let statement = clean[start..end - 1].trim();
        if let Some(value) = statement.strip_prefix(carrier).map(str::trim_start).and_then(|r| r.strip_prefix('=')) {
            let value = value.trim();
            if !literal(value) {
                return None;
            }
            let line = start + clean[start..end].find(carrier)?;
            let from = clean[..line].rfind('\n').map_or(line, |i| i + 1);
            let to = if clean[end..].starts_with('\n') { end + 1 } else { end };
            return Some(Site { assign: (from, to), value: value.to_string() });
        }
        if !uses(statement, carrier).is_empty() || statement.starts_with("case ") || statement.starts_with("goto ") {
            return None;
        }
        end = clean[..start].trim_end().len();
    }
}

/// The statements a `goto` to the label ending at `from` runs: `(end of the text to copy, what to add after it)`.
fn tail(clean: &str, from: usize) -> Option<(usize, String)> {
    let b = clean.as_bytes();
    let (mut depth, mut parens, mut i, mut start) = (0i32, 0i32, from, from);
    while i < b.len() {
        let rest = clean[i..].trim_start();
        if depth == 0 && parens == 0 && clean[start..i].trim().is_empty() {
            let at = clean.len() - rest.len();
            if rest.starts_with("case ") || rest.starts_with("default:") || rest.starts_with('}') {
                let after = rest.strip_prefix("default:")?.trim_start();
                let label: String = after.chars().take_while(|&c| c.is_ascii_alphanumeric() || c == '_').collect();
                return (!label.is_empty() && after[label.len()..].starts_with(':'))
                    .then(|| (at, format!("goto {label};\n")));
            }
        }
        match b[i] {
            b'(' => parens += 1,
            b')' => parens -= 1,
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth < 0 {
                    return None;
                }
                start = i + 1;
            }
            b';' if parens == 0 => {
                let statement = clean[start..i].trim();
                if depth == 0 && (statement.starts_with("goto ") || statement == "return" || statement.starts_with("return "))
                {
                    let to = if clean[i + 1..].starts_with('\n') { i + 2 } else { i + 1 };
                    return Some((to, String::new()));
                }
                if statement == "break" || statement == "continue" {
                    return None;
                }
                start = i + 1;
            }
            b':' if parens == 0 && !clean[start..i].contains('?') => return None,
            _ => {}
        }
        i += 1;
    }
    None
}

/// The edits that copy one label's tail into every `goto` to it.
fn copied(source: &str, clean: &str, body: (usize, usize), label: &str) -> Option<Vec<(usize, usize, String)>> {
    let head = format!("\n{label}:\n");
    if clean.matches(&head).count() != 1 {
        return None;
    }
    let at = clean.find(&head)? + 1;
    let from = at + head.len() - 1;
    let (to, suffix) = tail(clean, from)?;
    let jump = format!("goto {label};");
    let jumps: Vec<usize> = clean.match_indices(&jump).map(|m| m.0).collect();
    if jumps.is_empty() || to > body.1 || jumps.iter().any(|&j| j >= from && j < to) {
        return None;
    }
    // the carrier: a local the first jump sets to a literal and the tail reads
    let carrier = {
        let mut names: Vec<&str> = clean[from..to]
            .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .filter(|w| w.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_'))
            .collect();
        names.dedup();
        names.into_iter().find(|n| !uses(&clean[from..to], n).is_empty() && assigned(clean, jumps[0], n).is_some())?
    };
    let sites: Vec<Site> = jumps.iter().map(|&j| assigned(clean, j, carrier)).collect::<Option<_>>()?;
    let own = assigned(clean, at, carrier);
    // declared in the body, and read nowhere but in the tail
    let declaration = uses(&clean[body.0..body.1], carrier).into_iter().map(|p| p + body.0).find(|&p| {
        let line = clean[..p].rfind('\n').map_or(0, |i| i + 1);
        let before = clean[line..p].trim();
        clean[p + carrier.len()..].starts_with(';') && !before.is_empty() && before.bytes().all(|c| word(c) || c == b' ')
    })?;
    let mut elsewhere = false;
    for p in uses(&clean[body.0..body.1], carrier).into_iter().map(|p| p + body.0) {
        let after = clean[p + carrier.len()..].trim_start();
        let written = after.starts_with('=') && !after.starts_with("==");
        if p >= from && p < to {
            if written || after.starts_with("++") || after.starts_with("--") || clean[..p].ends_with('&') {
                return None;
            }
        } else if p != declaration && !written {
            elsewhere = true;
        }
    }
    if elsewhere {
        return None;
    }
    let float = clean[..declaration].trim_end().ends_with("f32");
    let spell = |value: &str| -> String {
        let bits = value.strip_prefix("0x").filter(|h| h.len() == 8).and_then(|h| u32::from_str_radix(h, 16).ok());
        match bits {
            Some(bits) if float => format!("{:?}f", f32::from_bits(bits)),
            _ => value.to_string(),
        }
    };
    let filled = |value: &str| -> String {
        let mut text = source[from..to].to_string();
        let value = spell(value);
        for p in uses(&clean[from..to], carrier).into_iter().rev() {
            text.replace_range(p..p + carrier.len(), &value);
        }
        text + &suffix
    };
    let mut edits = vec![];
    for (&j, site) in jumps.iter().zip(&sites) {
        edits.push((site.assign.0, site.assign.1, String::new()));
        let line = clean[..j].rfind('\n').map_or(j, |i| i + 1);
        let line = if clean[line..j].trim().is_empty() { line } else { j };
        let end = j + jump.len();
        let end = if clean[end..].starts_with('\n') { end + 1 } else { end };
        edits.push((line, end, filled(&site.value)));
    }
    // the label's own way in keeps its copy, with its own constant
    match own {
        Some(site) => {
            edits.push((site.assign.0, site.assign.1, String::new()));
            edits.push((at, from, String::new()));
            for p in uses(&clean[from..to], carrier) {
                edits.push((from + p, from + p + carrier.len(), spell(&site.value)));
            }
        }
        None => edits.push((at, from, String::new())),
    }
    Some(edits)
}

fn applied(source: &str, mut edits: Vec<(usize, usize, String)>) -> Option<String> {
    edits.sort();
    if edits.windows(2).any(|w| w[1].0 < w[0].1) {
        return None;
    }
    let mut out = source.to_string();
    for (a, b, text) in edits.into_iter().rev() {
        out.replace_range(a..b, &text);
    }
    Some(out)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let text: String = source.iter().collect();
    let clean: String = part.clean.iter().collect();
    if !text.is_ascii() || !clean.contains("goto ") {
        return vec![];
    }
    let body = (part.opening, part.end);
    let mut found = BTreeMap::new();
    for line in clean[body.0..body.1].lines() {
        let Some(label) = line.strip_suffix(':') else { continue };
        if label.is_empty() || label == "default" || !label.bytes().all(word) {
            continue;
        }
        if let Some(edits) = copied(&text, &clean, body, label) {
            found.insert(label.to_string(), edits);
        }
    }
    let mut out = vec![];
    // tails that nest or share a carrier would overlap: `applied` refuses them
    if let Some(all) = applied(&text, found.values().flatten().cloned().collect()) {
        if !found.is_empty() {
            out.push((FAMILY.to_string(), cs(&all)));
        }
    }
    if (2..=3).contains(&found.len()) {
        for edits in found.into_values() {
            if let Some(one) = applied(&text, edits) {
                out.push((FAMILY.to_string(), cs(&one)));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "carrier_tail_copy.variants" => {
            Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "s32 f(P *p, s32 k) {\n    s32 v;\n\n    switch (k) {\n    case 1:\n        v = 0xE;\nshared:\n        p->type = v;\n        if (g(p) != 0) {\n            return 1;\n        }\n        goto out;\n    case 2:\n        v = 0x16;\n        p->x = 0;\n        goto shared;\n    }\nout:\n    return 0;\n}\n";

    fn run(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn each_jump_gets_the_tail_with_its_constant() {
        let out = run(SOURCE);
        assert_eq!(out.len(), 1);
        assert_eq!(
            out[0],
            "s32 f(P *p, s32 k) {\n    s32 v;\n\n    switch (k) {\n    case 1:\n        p->type = 0xE;\n        if (g(p) != 0) {\n            return 1;\n        }\n        goto out;\n    case 2:\n        p->x = 0;\n        p->type = 0x16;\n        if (g(p) != 0) {\n            return 1;\n        }\n        goto out;\n    }\nout:\n    return 0;\n}\n"
        );
    }

    #[test]
    fn a_carrier_read_elsewhere_or_not_a_literal_is_left() {
        assert!(run(&SOURCE.replace("return 0;", "return v;")).is_empty());
        assert!(run(&SOURCE.replace("v = 0x16;", "v = k;")).is_empty());
    }
}
