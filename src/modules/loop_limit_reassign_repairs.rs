//! loop_limit_reassign_repairs.py: a `do { } while (cursor < limit-expression)` whose limit GCC 2.7's loop pass hoists but
//! the target recomputes: the limit goes into a local set in the test through a comma expression.
//! `variants(source, name, header)` returns `[(family, new_source)]`.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{group, re, Edit};
use super::wave3_m_util::strip;
use super::{cs, escape};

type Text = Vec<char>;
const FAMILY: &str = "loop_limit_reassign";
const LIMIT: usize = 8;
const NAME: &str = "__repair_loop_limit";
const CASTS: [&str; 12] = ["u8", "s8", "u16", "s16", "u32", "s32", "int", "unsigned", "char", "short", "long", "signed"];
const CAST: &str = r"\(\s*(?:u32|s32|unsigned(?:\s+int)?|int)\s*\)";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `_match(text, at, open_, close)` (`loop_address_hoist_repairs`): the index closing the bracket at `at`, or -1.
fn bracket(text: &[char], at: usize, o: char, c: char) -> isize {
    let mut depth = 0i64;
    for i in at..text.len() {
        depth += (text[i] == o) as i64 - (text[i] == c) as i64;
        if depth == 0 {
            return i as isize;
        }
    }
    -1
}

/// `_relation(cond)`: `(left, operator, right)` of the one top-level relational operator.
fn relation(cond: &[char]) -> Option<(Text, String, Text)> {
    let (mut depth, mut found, mut at) = (0i64, vec![], 0usize);
    while at < cond.len() {
        let c = cond[at];
        if c == '(' || c == '[' {
            depth += 1;
        } else if c == ')' || c == ']' {
            depth -= 1;
        } else if depth == 0 {
            let pair: String = cond[at..(at + 2).min(cond.len())].iter().collect();
            if ["<<", ">>", "->", "<=", ">=", "==", "!=", "&&", "||"].contains(&pair.as_str()) {
                if pair == "<=" || pair == ">=" {
                    found.push((at, pair));
                }
                at += 2;
                continue;
            }
            if c == '<' || c == '>' {
                found.push((at, c.to_string()));
            } else if "?:,=".contains(c) {
                return None;
            }
        }
        at += 1;
    }
    if found.len() != 1 {
        return None;
    }
    let (at, op) = found.remove(0);
    Some((strip(&cond[..at]).to_vec(), op.clone(), strip(&cond[at + op.len()..]).to_vec()))
}

fn invariant(expr: &[char], lp: &[char]) -> bool {
    if re(r"\[|->|\.|\+\+|--|\?|:|,|\bsizeof\b|(?:^|[(+\-*/<>=&|^])\s*[*&!~]").search(expr, 0).is_some() {
        return false;
    }
    for call in re(&format!(r"({IDENT})\s*\(")).find_all(expr) {
        if !CASTS.contains(&st(group(expr, &call, 1)).as_str()) {
            return false;
        }
    }
    let mut names: Vec<String> = vec![];
    for m in re(IDENT).find_all(expr) {
        let n = st(group(expr, &m, 0));
        if !CASTS.contains(&n.as_str()) && !names.contains(&n) {
            names.push(n);
        }
    }
    if names.is_empty() || re(r"[-+*/]|<<|>>").search(expr, 0).is_none() {
        return false;
    }
    for ident in &names {
        let written = format!(
            r"(?<![\w.>]){i}\s*(?:[-+*/&|^%]|<<|>>)?=(?!=)|\+\+\s*{i}\b|\b{i}\s*(?:\+\+|--)|--\s*{i}\b|(?&)\s*{i}\b",
            i = ident
        );
        if re(&written).search(lp, 0).is_some() {
            return false;
        }
    }
    true
}

/// `(do, brace, close, left, right)`.
type Loop = (usize, usize, usize, usize, usize);

fn loops(clean: &[char], start: usize, end: usize) -> Vec<Loop> {
    let mut found = vec![];
    let seg = &clean[start.min(clean.len())..end.min(clean.len())];
    for m in re(r"\bdo\s*\{").find_all(seg) {
        let brace = start + m[1].unwrap() - 1;
        let close = bracket(clean, brace, '{', '}');
        if close < 0 {
            continue;
        }
        let close = close as usize;
        let Some(tail) = re(r"\s*while\s*\(").match_at(clean, close + 1) else { continue };
        let paren = tail[1].unwrap() - 1;
        let right = bracket(clean, paren, '(', ')');
        if right < 0 || re(r"\s*;").match_at(clean, right as usize + 1).is_none() {
            continue;
        }
        found.push((start + m[0].unwrap(), brace, close, paren + 1, right as usize));
    }
    found
}

/// The integer a name or a cast expression compares as: `Some(true)` unsigned (a `u32` or a pointer), `Some(false)`
/// signed, `None` when nothing here says.
fn unsigned(clean: &[char], text: &str) -> Option<bool> {
    let text = text.trim();
    if re(r"^\(\s*(?:u32|unsigned)").search(&cs(text), 0).is_some() {
        return Some(true);
    }
    if re(r"^\(\s*(?:s32|int)\b").search(&cs(text), 0).is_some() {
        return Some(false);
    }
    if text.is_empty() || !text.chars().all(|c| c.is_alphanumeric() || c == '_') {
        return None;
    }
    let name = st(&escape(&cs(text)));
    let declared = re(&format!(r"\b([A-Za-z_]\w*)\s*(\**)\s*(?<=[\s*]){name}\s*[;,)=\[]"));
    let found = declared.search(clean, 0)?;
    let (kind, stars) = (st(&clean[found[2].unwrap()..found[3].unwrap()]), found[4].unwrap() < found[5].unwrap());
    match kind.as_str() {
        _ if stars => Some(true),
        "u32" => Some(true),
        "s32" | "int" | "s16" | "s8" | "u16" | "u8" => Some(false),
        _ => None,
    }
}

fn rewrite(clean: &[char], lp: &Loop) -> Option<(usize, usize, Text, &'static str)> {
    let (d, _brace, close, left, right) = *lp;
    let cond = &clean[left..right];
    let (side, op, limit) = relation(cond)?;
    let body = &clean[d..close + 1];
    if !invariant(&limit, body) {
        return None;
    }
    let (l, s) = (st(&limit), st(&side));
    let offset = re(&format!(r"^\(*\s*{CAST}\s*\(?\s*({IDENT})\s*\)?\s*\)*\s*-\s*\(*\s*{CAST}\s*\(?\s*({IDENT})\s*\)?\s*\)*$")).match_at(&side, 0);
    let (new, kind) = if let Some(m) = offset {
        let (cursor, base) = (st(group(&side, &m, 1)), st(group(&side, &m, 2)));
        if (op != "<" && op != "<=") || cursor == base {
            return None;
        }
        let (ce, be) = (st(&escape(&cs(&cursor))), st(&escape(&cs(&base))));
        if re(&format!(r"(?<![\w.>]){be}\s*(?:[-+*/&|^%]|<<|>>)?=(?!=)|(?&)\s*{be}\b")).search(body, 0).is_some() {
            return None;
        }
        // `c - b < l` is `c < l + b` only while the cursor stays at or above the base: it starts there and only grows
        let started = re(&format!(r"(?<![\w.>]){ce}\s*=\s*{be}\s*;\s*$")).search(&clean[..d], 0).is_some();
        let writes = re(&format!(r"(?<![\w.>]){ce}\s*(?:[-*/&|^%]|<<|>>)?=(?!=)|--\s*{ce}\b|\b{ce}\s*--|(?<![\w.>]){ce}\s*\+=\s*(?![0-9])"));
        if !started || writes.search(body, 0).is_some() {
            return None;
        }
        (format!("{NAME} = {l} + (u32) {base}, (u32) {cursor} {op} {NAME}"), "u32")
    } else if re(&format!(r"^\(*\s*(?:{CAST}\s*)?\(?\s*({IDENT})\s*\)?\s*\)*$")).match_at(&side, 0).is_some() {
        // A `u32` local would turn a signed test unsigned, so it takes the side's kind, and a signed one only a limit of
        // signed words.
        let kind = if unsigned(clean, &s)? {
            "u32"
        } else {
            let signed = re(IDENT).find_all(&limit).iter().all(|m| {
                let word = st(group(&limit, m, 0));
                matches!(word.as_str(), "s32" | "int" | "s16" | "s8" | "u16" | "u8") || unsigned(clean, &word) == Some(false)
            });
            if !signed || re(r"\d[uU]").search(&limit, 0).is_some() {
                return None;
            }
            "s32"
        };
        (format!("{NAME} = {l}, {s} {op} {NAME}"), kind)
    } else {
        return None;
    };
    Some((left, right, cs(&new), kind))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if st(&part.clean).contains(NAME) {
        return vec![];
    }
    let mut found: Vec<(Loop, (usize, usize, Text, &str))> = vec![];
    for lp in loops(&part.clean, part.opening, part.end) {
        if let Some(r) = rewrite(&part.clean, &lp) {
            found.push((lp, r));
        }
    }
    if found.is_empty() {
        return vec![];
    }
    let start = part.opening + 1;
    let build = |chosen: &[&(Loop, (usize, usize, Text, &str))]| -> Text {
        let decls: String = (0..chosen.len())
            .map(|i| format!("{} {NAME}{}; ", chosen[i].1 .3, if chosen.len() == 1 { String::new() } else { format!("_{i}") }))
            .collect();
        let mut edits: Vec<Edit> = vec![(start, start, cs(&format!("\n  {}", decls.trim_end())))];
        for (i, (lp, (left, right, new, _))) in chosen.iter().map(|c| (&c.0, &c.1)).enumerate().map(|(i, c)| (i, c)) {
            let mut new = st(new);
            let label = if chosen.len() == 1 { NAME.to_string() } else { format!("{NAME}_{i}") };
            if chosen.len() > 1 {
                new = new.replace(NAME, &label);
            }
            let line = source[..lp.0].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
            let lead = &source[line..lp.0];
            let indent: Text = if strip(lead).is_empty() { lead.iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect() } else { cs("  ") };
            let mut ins = cs(&format!("{label} = 0;\n"));
            ins.extend_from_slice(&indent);
            edits.push((lp.0, lp.0, ins));
            edits.push((*left, *right, cs(&new)));
        }
        edit(source, &edits)
    };
    let mut out: Vec<Text> = found.iter().map(|one| build(&[one])).collect();
    if found.len() > 1 {
        let all: Vec<&(Loop, (usize, usize, Text, &str))> = found.iter().collect();
        out.push(build(&all));
    }
    out.into_iter().take(LIMIT).filter(|c| c != source).map(|c| (FAMILY.to_string(), c)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_limit_reassign_repairs.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn a_signed_test_keeps_a_signed_limit() {
        let src = "void f(s32 n) {\n    s32 i;\n    i = 0;\n    do {\n        g(i);\n        i += 1;\n    } while (i < (n * 4));\n}\n";
        assert!(kids(src)[0].contains("s32 __repair_loop_limit;"));
        assert!(kids(&src.replace("f(s32 n)", "f(u32 n)")).is_empty());
        assert!(kids(&src.replace("    s32 i;\n", "")).is_empty());
    }
}
