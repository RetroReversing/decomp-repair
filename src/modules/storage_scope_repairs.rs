//! storage_scope_repairs.py: bundle a pointer's branch-local integer storage with a sibling debug scope.
//! Everything is ported; `None` never occurs (the Python's `_scan` kernel and its pure fallback agree).
use super::{cs, rx};
use crate::modules::csource;

type Text = Vec<char>;

const IDENT: &str = r"[A-Za-z_]\w*";

fn re(p: &str) -> crate::pyre::Regex { rx(&[&cs(p)], 0) }
fn g<'a>(t: &'a [char], c: &[Option<usize>], n: usize) -> &'a [char] { &t[c[2 * n].unwrap()..c[2 * n + 1].unwrap()] }
fn st(t: &[char], a: usize, b: usize) -> &[char] { csource::sl(t, a, b) }
fn strip(t: &[char]) -> &[char] { csource::strip(t) }

/// `_python_close`: depth is tested at every character from `start`.
fn close(text: &[char], start: usize, left: char, right: char) -> Option<usize> {
    let mut depth = 0i64;
    for pos in start..text.len() {
        depth += (text[pos] == left) as i64 - (text[pos] == right) as i64;
        if depth == 0 { return Some(pos); }
    }
    None
}

fn join(parts: &[&[char]]) -> Text { parts.iter().flat_map(|p| p.iter().copied()).collect() }

/// `variants(source, name, arch, flags)`.
pub fn variants(source: &[char], name: &[char], arch: Option<&[char]>, flags: &[Text]) -> Option<Vec<Text>> {
    let gflag = re(r"(?:-g[1-3]?)\Z");
    if arch != Some(&cs("mips")[..]) || !flags.iter().any(|f| gflag.match_at(f, 0).is_some()) {
        return Some(vec![]);
    }
    let Some(span) = csource::find(source, name) else { return Some(vec![]) };
    let clean = csource::blank(source);
    let head = st(&clean, span.0, span.1);
    let Some(definition) = rx(&[&cs(r"\b"), &super::escape(name), &cs(r"\s*\([^{};]*\)\s*{")], 0).search(head, 0) else { return Some(vec![]) };
    let opening = span.0 + definition[1].unwrap() - 1;
    let body: Text = st(&clean, opening, span.1).to_vec();
    let src_part = st(source, opening, span.1);
    if src_part.iter().any(|&c| c == '"' || c == '\'') || body.contains(&'#')
        || re(r"\b(?:volatile|goto|asm|__asm__)\b").search(&body, 0).is_some() {
        return Some(vec![]);
    }
    let declarations = rx(&[&cs(&format!(r"(?:^|(?<=[;{{}}]))\s*void\s*\*\s*({IDENT})\s*;"))], 0).find_all(&body);
    let mut result: Vec<Text> = vec![];
    for test in re(r"\bif\s*\(").find_all(&body) {
        let tend = test[1].unwrap();
        let Some(end) = close(&body, tend - 1, '(', ')') else { continue };
        let Some(arm) = re(r"\s*{").match_at(&body[end + 1..], 0) else { continue };
        let first = end + 1 + arm[1].unwrap() - 1;
        let Some(middle) = close(&body, first, '{', '}') else { continue };
        let Some(sibling) = re(r"\s*else\s*{").match_at(&body[middle + 1..], 0) else { continue };
        let second = middle + 1 + sibling[1].unwrap() - 1;
        let Some(last) = close(&body, second, '{', '}') else { continue };
        if re(r"\bdo\s*{[^{}]+}\s*while\s*\(\s*0\s*\)\s*;").search(st(&body, first, middle), 0).is_none() { continue; }
        for decl in &declarations {
            let var = g(&body, decl, 1).to_vec();
            let vs: String = var.iter().collect();
            if declarations.iter().filter(|d| g(&body, d, 1) == &var[..]).count() != 1
                || re(&format!(r"(?&)\s*{vs}\b")).search(&body, 0).is_some() { continue; }
            if decl[1].unwrap() >= test[0].unwrap()
                || re(&format!(r"\b{vs}\b")).find_all(st(&body, 0, first)).len() != 1 { continue; }
            let load_pattern = re(&format!(r"\b{vs}\s*=\s*\*\s*\(\s*void\s*\*\s*\*\s*\)\s*([^;{{}}]+);"));
            let fb = st(&body, first, middle);
            let load = load_pattern.search(fb, 0);
            let other = load_pattern.find_all(st(&body, second, last));
            let Some(load) = load else { continue };
            if other.len() != 1 { continue; }
            if re(&format!(r"\+\+|--|=|\b{IDENT}\s*\(")).search(g(fb, &load, 1), 0).is_some() { continue; }
            let before = join(&[&fb[..load[0].unwrap()], st(&body, last + 1, body.len())]);
            if re(&format!(r"\b{vs}\b")).search(&before, 0).is_some() { continue; }
            let remaining = join(&[&fb[..load[0].unwrap()], &fb[load[1].unwrap()..]]);
            let remaining = csource::sub(&re(&format!(r"\(\s*char\s*\*\s*\)\s*{vs}\b")), &remaining, &[]);
            if re(&format!(r"\b{vs}\b")).search(&remaining, 0).is_some() { continue; }
            let tail_start = second + other[0][1].unwrap();
            let tail = st(&body, tail_start, last);
            let statements = re(r"[^;]+;").find_all(tail);
            let all: Text = statements.iter().flat_map(|m| tail[m[0].unwrap()..m[1].unwrap()].iter().copied()).collect();
            if !(2..=6).contains(&statements.len()) || strip(&all) != strip(tail) { continue; }
            let stmt = re(&format!(r"(?:\s*{IDENT}\s*=(?!=)[^;{{}}]+;)\Z"));
            if !statements.iter().all(|m| stmt.match_at(&tail[m[0].unwrap()..m[1].unwrap()], 0).is_some()) { continue; }
            if re(&format!(r"\b(?:if|for|while|return|break|continue)\b|\+\+|--|\b{IDENT}\s*\(")).search(tail, 0).is_some() { continue; }
            let mut fresh = String::from("__repair_pointer_bits");
            while re(&format!(r"\b{fresh}\b")).search(&clean, 0).is_some() { fresh.push('_'); }
            let mut text: Text = st(source, opening + first, opening + middle).to_vec();
            let (ls, le) = (load[0].unwrap(), load[1].unwrap());
            let seg = text[ls..le].to_vec();
            let loaded = match re(r"\(\s*void\s*\*\s*\*\s*\)").search(&seg, 0) {
                Some(m) => join(&[&seg[..m[0].unwrap()], &cs("(int*)"), &seg[m[1].unwrap()..]]),
                None => seg,
            };
            text = join(&[&text[..ls], &loaded, &text[le..]]);
            text = csource::sub(&re(&format!(r"\b{vs}\b")), &text, &cs(&fresh));
            let mut edits: Vec<(usize, usize, Text)> = vec![
                (first, middle, text),
                (decl[1].unwrap(), decl[1].unwrap(), cs(&format!("\nint {fresh};"))),
                (tail_start, tail_start, cs("\ndo {\n")),
                (last, last, cs("\n} while(0);\n")),
            ];
            edits.sort_by(|a, b| b.cmp(a));
            let mut candidate = source.to_vec();
            for (a, b, r) in edits {
                candidate = join(&[&candidate[..opening + a], &r, &candidate[opening + b..]]);
            }
            result.push(candidate);
            if result.len() == 2 { return Some(result); }
        }
    }
    let mut out: Vec<Text> = vec![];
    for r in result { if !out.contains(&r) { out.push(r); } }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "storage_scope_repairs.variants" => {
            let arch = if a[2] == "none" { None } else { Some(text(a[2])) };
            let flags: Vec<Text> = items(a[3]).into_iter().map(text).collect();
            let r = variants(&text(a[0]), &text(a[1]), arch.as_deref(), &flags)?;
            Some(list(&r, |t| s(t)))
        }
        _ => None,
    }
}
