//! arm_shared_arg_inline.py: a local assigned once and read by both arms of the next `if`/`else`, written inline.
use super::csource::strip;
use super::integer_repair_support::{edit, view, View, IDENT};
use super::local_weight_ladder::split_declarations;
use super::pattern_repairs::{finditer, group, lstrip, re, re_m, rstrip, slice};
use super::{cs, escape};
use std::collections::BTreeSet;

const FAMILY: &str = "arm_shared_arg_inline";
const LIMIT: usize = 8;
const WORD_TYPES: [&str; 6] = ["s32", "u32", "int", "long", "unsigned", "signed"];
const CASTS: [&str; 15] = ["u8", "u16", "u32", "s8", "s16", "s32", "int", "char", "short", "long", "unsigned", "signed", "void", "u64", "s64"];

type Text = Vec<char>;

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `_close`: depth tested at every character from `opening`; -1 when it never returns to 0.
fn close_every(clean: &[char], opening: usize) -> isize {
    let mut depth = 0;
    for (i, &c) in clean.iter().enumerate().skip(opening) {
        depth += (c == '{') as i32 - (c == '}') as i32;
        if depth == 0 {
            return i as isize;
        }
    }
    -1
}

type Arms = (usize, isize, usize, isize, usize, usize);

fn two_arm_if(clean: &[char], at: usize, limit: usize) -> Option<Arms> {
    let m = re(r"[ \t\r\n]*if\s*\(").match_at(clean, at)?;
    let paren = m[1].unwrap() - 1;
    let mut level = 0i32;
    let mut k = None;
    for j in paren..limit {
        level += (clean[j] == '(') as i32 - (clean[j] == ')') as i32;
        if level == 0 {
            k = Some(j);
            break;
        }
    }
    let k = k?;
    let then_open = clean.iter().skip(k).position(|&c| c == '{').map(|p| p + k)?;
    if !strip(slice(clean, k + 1, then_open)).is_empty() {
        return None;
    }
    let then_close = close_every(clean, then_open);
    if then_close < 0 {
        return None;
    }
    let between = re(r"\s*else\s*\{").match_at(clean, then_close as usize + 1)?;
    let else_open = between[1].unwrap() - 1;
    let else_close = close_every(clean, else_open);
    (else_close > 0).then_some((then_open, then_close, else_open, else_close, paren, k))
}

struct Cand {
    x: Text,
    expr: Text,
    hit: (usize, usize),
    declared: (usize, usize),
    uses: Vec<usize>,
}

fn declaration(clean: &[char], part: &View, x: &[char]) -> Option<(usize, usize, Text)> {
    let found = finditer(
        &re_m(&format!(r"^[ \t]*([A-Za-z_][\w \t]*?[ \t*]+){}[ \t]*;[ \t]*\n", esc(x))),
        slice(clean, part.opening, part.end),
        0,
        part.end.saturating_sub(part.opening),
    );
    if found.len() != 1 {
        return None;
    }
    let h = &found[0];
    Some((part.opening + h[0].unwrap(), part.opening + h[1].unwrap(), group(slice(clean, part.opening, part.end), h, 1).to_vec()))
}

fn wrap(expr: &[char], before: &[char], after: &[char]) -> Text {
    let text = strip(expr);
    if re(&format!(r"^(?:{IDENT}|[0-9a-fA-FxX]+)\Z")).match_at(text, 0).is_some() {
        return text.to_vec();
    }
    if matches!(rstrip(before).last(), Some('(') | Some(',')) && matches!(lstrip(after).first(), Some(',') | Some(')')) {
        return text.to_vec();
    }
    let mut out = cs("(");
    out.extend_from_slice(text);
    out.push(')');
    out
}

fn candidates(source: &[char], name: &[char]) -> Option<(View, Vec<Cand>)> {
    let part = view(source, name)?;
    let clean = part.clean.clone();
    let body = slice(&clean, part.opening, part.end);
    let mut found = vec![];
    let assign = re_m(&format!(r"^([ \t]*)({IDENT})[ \t]*=(?!=)[ \t]*([^;{{}}=]+);[ \t]*\n"));
    let ident = re(IDENT);
    let bad = re(r"[\[\]]|->|\.|\+\+|--|\(\s*\)|(?<![\w)])\*|\bsizeof\b|(?<!\w)(?!(?:M2C_FIELD|M2C_BITWISE)\b)[A-Za-z_]\w*\s*\(");
    for hit in finditer(&assign, &clean, part.opening, part.end) {
        let (x, expr) = (group(&clean, &hit, 2), group(&clean, &hit, 3));
        let Some(declared) = declaration(&clean, &part, x) else { continue };
        let kind: Text = declared.2.iter().flat_map(|&c| if c == '*' { vec![' ', '*', ' '] } else { vec![c] }).collect();
        let words: BTreeSet<String> = kind.split(|&c| crate::scan::py_isspace(c)).filter(|w| !w.is_empty()).map(|w| st(w)).collect();
        let has = |s: &str| words.contains(s);
        let wt = words.iter().any(|w| WORD_TYPES.contains(&w.as_str()));
        if !(has("*") || (wt && !has("volatile") && !has("const"))) || has("volatile") {
            continue;
        }
        let names: BTreeSet<Text> =
            ident.find_all(expr).iter().map(|c| expr[c[0].unwrap()..c[1].unwrap()].to_vec()).filter(|w| !CASTS.contains(&st(w).as_str())).collect();
        if names.contains(x) || bad.search(expr, 0).is_some() {
            continue;
        }
        let xe = esc(x);
        if re(&format!(r"(?<![\w.>]){xe}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)")).find_all(body).len() != 1 || re(&format!(r"(?&)\s*{xe}\b")).search(body, 0).is_some() {
            continue;
        }
        let Some((then_open, then_close, else_open, else_close, cond_start, cond_end)) = two_arm_if(&clean, hit[1].unwrap(), part.end) else { continue };
        let mention = re(&format!(r"(?<![\w.>]){xe}\b"));
        if mention.search(slice(&clean, cond_start, cond_end), 0).is_some() {
            continue;
        }
        let uses: Vec<usize> = mention.find_all(body).iter().map(|c| part.opening + c[0].unwrap()).collect();
        let in_then = |u: usize| (then_open as isize) < u as isize && (u as isize) < then_close;
        let in_else = |u: usize| (else_open as isize) < u as isize && (u as isize) < else_close;
        let (xs, xe_) = (hit[4].unwrap(), hit[5].unwrap());
        let outside = uses.iter().any(|&u| !(in_then(u) || in_else(u)) && !(xs <= u && u < xe_) && !(declared.0 <= u && u < declared.1));
        let (a, b): (Vec<usize>, Vec<usize>) = (uses.iter().cloned().filter(|&u| in_then(u)).collect(), uses.iter().cloned().filter(|&u| in_else(u)).collect());
        if outside || a.is_empty() || b.is_empty() {
            continue;
        }
        let span = slice(&clean, hit[1].unwrap(), (else_close + 1) as usize);
        if names.iter().any(|w| {
            let we = esc(w);
            re(&format!(r"(?<![\w.>]){we}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|\+\+\s*{we}|{we}\s*\+\+|(?&)\s*{we}\b")).search(span, 0).is_some()
        }) {
            continue;
        }
        let mut all = a;
        all.extend(b);
        found.push(Cand { x: x.to_vec(), expr: strip(expr).to_vec(), hit: (hit[0].unwrap(), hit[1].unwrap()), declared: (declared.0, declared.1), uses: all });
    }
    Some((part, found))
}

fn inline(source: &[char], clean: &[char], chosen: &[&Cand]) -> Text {
    let mut changes = vec![];
    for c in chosen {
        changes.push((c.hit.0, c.hit.1, vec![]));
        changes.push((c.declared.0, c.declared.1, vec![]));
        for &u in &c.uses {
            let end = u + c.x.len();
            changes.push((u, end, wrap(&c.expr, slice(clean, u.saturating_sub(12), u), slice(clean, end, end + 12))));
        }
    }
    edit(source, &changes)
}

/// `variants(source, name)`: `(family, text)` pairs.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let base = split_declarations(source, name);
    let Some((part, found)) = candidates(&base, name) else { return vec![] };
    if found.is_empty() {
        return vec![];
    }
    let uniq: Vec<&Cand> = found.iter().filter(|c| found.iter().all(|o| std::ptr::eq(*c, o) || c.x != o.x)).collect();
    let mut result: Vec<(String, Text)> = uniq.iter().map(|c| (FAMILY.to_string(), inline(&base, &part.clean, &[c]))).collect();
    if uniq.len() > 1 {
        result.push((FAMILY.into(), inline(&base, &part.clean, &uniq)));
    }
    result.truncate(LIMIT);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "arm_shared_arg_inline.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        n if n.starts_with("arm_shared_arg_inline.") => Some("ni".into()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_call_is_not_moved_into_the_arms() {
        let made = |value: &str| variants(&cs(&format!("void f(s32 a) {{\n    s32 t;\n\n    t = {value};\n    if (a) {{\n        g(t);\n    }} else {{\n        h(t);\n    }}\n}}\n")), &cs("f")).len();
        assert_eq!((made("a + 1") > 0, made("k(a)")), (true, 0));
    }
}
