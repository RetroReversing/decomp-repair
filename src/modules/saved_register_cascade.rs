//! saved_register_cascade.py: five source shapes that move a large function's saved registers, one by one and all together.
//! The Python `_block_of` has a typed kernel with the same answers; this port follows the plain loop.
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{close as past_close, finditer, group, re, re_m, slice, Edit};
use super::wave3_m_util::{fullmatch, strip};
use super::{cs, escape};

type Text = Vec<char>;
const LIMIT: usize = 6;
const KEYWORDS: [&str; 8] = ["if", "while", "for", "switch", "return", "sizeof", "do", "else"];
const TYPES: &str = r"(?:unsigned\s+|signed\s+)?(?:[su](?:8|16|32)|int|short|char|long)";

fn g(t: &[char]) -> String { t.iter().collect() }
fn esc(t: &[char]) -> String { g(&escape(t)) }

/// `close(text, start, left, right)`: the index of the closing bracket, or None.
fn close(t: &[char], start: usize, l: char, r: char) -> Option<usize> {
    match past_close(t, start, l, r) { Some(p) if p != 0 => Some(p - 1), _ => None }
}

fn fresh(clean: &[char], base: &str) -> String {
    let mut name = base.to_string();
    while re(&format!(r"\b{name}\b")).search(clean, 0).is_some() { name.push('_'); }
    name
}

fn declare(part: &View, decl: &str) -> Edit {
    let at = part.opening + 1;
    (at, at, cs(&format!("\n  {decl}")))
}

pub type Child = (&'static str, Text);

fn call_scope(source: &[char], part: &View) -> Vec<Child> {
    let clean = &part.clean;
    let mut hits = vec![];
    let pre = slice(clean, 0, part.end);
    let rest_re = re(r"\s*<<\s*0x18\s*\)\s*!=\s*0\s*\)");
    for hit in finditer(&re(&format!(r"\bif\s*\(\s*\(\s*({IDENT})\s*\(")), pre, 0, pre.len()) {
        let name = g(group(pre, &hit, 1));
        if hit[0].unwrap() < part.opening || KEYWORDS.contains(&name.as_str()) { continue; }
        let args_close = close(clean, hit[1].unwrap() - 1, '(', ')');
        let Some(ac) = args_close else { continue };
        let Some(rest) = rest_re.match_at(slice(clean, ac + 1, usize::MAX), 0) else { continue };
        hits.push((hit, ac, ac + 1 + rest[1].unwrap()));
    }
    if hits.is_empty() { return vec![]; }
    let temp = fresh(clean, "callResult");
    let rewrite = |chosen: &[&(Vec<Option<usize>>, usize, usize)]| -> Text {
        let mut edits = vec![declare(part, &format!("s32 {temp};"))];
        for (hit, ac, cond_end) in chosen {
            let call = g(slice(source, hit[2].unwrap(), ac + 1));
            edits.push((hit[0].unwrap(), *cond_end, cs(&format!("do {{ {temp} = {call}; }} while (0); if (({temp} << 0x18) != 0)"))));
        }
        edit(source, &edits)
    };
    let mut out: Vec<Child> = hits.iter().take(LIMIT).map(|h| ("condition_call_scope", rewrite(&[h]))).collect();
    if hits.len() > 1 {
        let all: Vec<_> = hits.iter().collect();
        out.insert(0, ("condition_call_scope", rewrite(&all)));
    }
    out.truncate(LIMIT);
    out
}

fn block_of(clean: &[char], at: usize, opening: usize, end: usize) -> (usize, Option<usize>) {
    let (mut depth, mut i) = (0i32, at);
    while i > opening {
        i -= 1;
        if clean[i] == '}' { depth += 1; }
        else if clean[i] == '{' {
            if depth == 0 { return (i, close(clean, i, '{', '}')); }
            depth -= 1;
        }
    }
    (opening, Some(end))
}

fn loop_body_start(clean: &[char], at: usize, opening: usize) -> Option<usize> {
    let (mut depth, mut i) = (0i32, at);
    let (do_re, loop_re) = (re(r"\bdo$"), re(r"\b(?:for|while)\s*\(.*\)$"));
    while i > opening {
        i -= 1;
        if clean[i] == '}' { depth += 1; }
        else if clean[i] == '{' {
            if depth == 0 {
                let mut head = slice(clean, opening.max(i.saturating_sub(400)), i);
                let mut b = head.len();
                while b > 0 && crate::scan::py_isspace(head[b - 1]) { b -= 1; }
                head = &head[..b];
                let last_line = head.rsplit(|&c| c == '\n').next().unwrap();
                if do_re.search(head, 0).is_some() || loop_re.search(last_line, 0).is_some() { return Some(i); }
            } else {
                depth -= 1;
            }
        }
    }
    None
}

/// The local integer declarations of the function: name -> (type span) of the last one; names in first-seen order.
fn decls(part: &View) -> Vec<(Text, (usize, usize))> {
    let region = slice(&part.clean, part.opening, part.end);
    let mut out: Vec<(Text, (usize, usize))> = vec![];
    for m in finditer(&re_m(&format!(r"(?m)^[ \t]*({TYPES})\s+({IDENT})\s*;")), region, 0, region.len()) {
        let (name, ty) = (group(region, &m, 2).to_vec(), (m[2].unwrap(), m[3].unwrap()));
        if let Some(e) = out.iter_mut().find(|(n, _)| *n == name) { e.1 = ty; } else { out.push((name, ty)); }
    }
    out
}

fn reread_split(source: &[char], part: &View) -> Vec<Child> {
    let (clean, mut out) = (&part.clean, vec![]);
    let pre = slice(clean, 0, part.end);
    for (name, _) in decls(part) {
        let n = esc(&name);
        let word = re(&format!(r"\b{n}\b"));
        let before_re = re(&format!(r"(?<![\w.>]){n}\b(?!\s*=[^=])"));
        let uses_re = re(&format!(r"(?<![\w.>]){n}\b"));
        let again = re(&format!(r"(?<![\w.>]){n}\s*=(?!=)"));
        for hit in finditer(&re(&format!(r"(?<![\w.>]){n}\s*=(?!=)\s*([^;]*);")), pre, 0, pre.len()) {
            let hs = hit[0].unwrap();
            if hs < part.opening || word.search(group(pre, &hit, 1), 0).is_some() { continue; }
            let Some(body) = loop_body_start(clean, hs, part.opening) else { continue };
            if before_re.search(slice(clean, body, hs), 0).is_none() { continue; }
            let (_, block_end) = block_of(clean, hs, part.opening, part.end);
            let Some(block_end) = block_end else { continue };
            if block_end == 0 { continue; }
            let span = slice(clean, hs, block_end);
            let uses = finditer(&uses_re, span, 0, span.len());
            if uses.len() < 2 || again.search(slice(span, hit[1].unwrap() - hs, usize::MAX), 0).is_some() { continue; }
            let fr = fresh(clean, &format!("{}_b1", g(&name)));
            let mut edits: Vec<Edit> = uses.iter().map(|m| (hs + m[0].unwrap(), hs + m[1].unwrap(), cs(&fr))).collect();
            edits.push(declare(part, &format!("s32 {fr};")));
            out.push(("loop_reread_split", edit(source, &edits)));
            if out.len() >= LIMIT { return out; }
        }
    }
    out
}

pub fn biv_arm(source: &[char], part: &View) -> Vec<Child> {
    let (clean, mut out) = (&part.clean, vec![]);
    let pre = slice(clean, 0, part.end);
    let step_re = re(&format!(r"\s*({IDENT})\s*\+=\s*(\d+|0x[0-9A-Fa-f]+)\s*;"));
    for hit in finditer(&re(r"\bif\s*\("), pre, 0, pre.len()) {
        let hs = hit[0].unwrap();
        if hs < part.opening || loop_body_start(clean, hs, part.opening).is_none() { continue; }
        let Some(cond_close) = close(clean, hit[1].unwrap() - 1, '(', ')') else { continue };
        let Some(brace) = re(r"\s*\{").match_at(slice(clean, cond_close + 1, usize::MAX), 0) else { continue };
        let body_open = cond_close + brace[1].unwrap();
        let Some(body_close) = close(clean, body_open, '{', '}') else { continue };
        let rest = slice(clean, body_close + 1, usize::MAX);
        let Some(step) = step_re.match_at(rest, 0) else { continue };
        if re(r"\s*else\b").match_at(rest, 0).is_some() { continue; }
        let pointer = esc(group(rest, &step, 1));
        let inner = slice(clean, body_open, body_close);
        if re(&format!(r"\b{pointer}\b")).search(inner, 0).is_none() || re(&format!(r"\b{pointer}\s*(?:[-+]?=|\+\+|--)")).search(inner, 0).is_some() { continue; }
        let text = g(slice(source, body_close + 1 + step[2].unwrap(), body_close + 1 + step[1].unwrap()));
        out.push(("biv_arm_increment", edit(source, &[(body_close, body_close + 1 + step[1].unwrap(), cs(&format!("{text} }} else {{ {text} }}")))])));
        if out.len() >= LIMIT { break; }
    }
    out
}

fn tail_split(source: &[char], part: &View) -> Vec<Child> {
    let (clean, mut out) = (&part.clean, vec![]);
    let pre = slice(clean, 0, part.end);
    for label in finditer(&re_m(&format!(r"(?m)^[ \t]*({IDENT})[ \t]*:(?!:)[ \t]*\n")), pre, 0, pre.len()) {
        if label[0].unwrap() < part.opening { continue; }
        let name = g(group(pre, &label, 1));
        let jumps = finditer(&re(&format!(r"\bgoto\s+{name}\s*;")), pre, 0, pre.len());
        if jumps.len() != 1 { continue; }
        let tail = re(&format!(r"\s*([^;{{}}]+;)\s*if\s*\(([^;{{}}]*)\)\s*\{{?\s*goto\s+{name}\s*;\s*\}}?\s*(\}}\s*while\b)"));
        let start = label[1].unwrap();
        let Some(first) = re(r"\s*[^;{}]+;").match_at(slice(clean, start, usize::MAX), 0) else { continue };
        let stmt_end = start + first[1].unwrap();
        let Some(cond) = re(r"\s*if\s*\(").match_at(slice(clean, stmt_end, usize::MAX), 0) else { continue };
        let cond_open = stmt_end + cond[1].unwrap() - 1;
        let Some(cond_close) = close(clean, cond_open, '(', ')') else { continue };
        let Some(brace) = re(r"\s*\{").match_at(slice(clean, cond_close + 1, usize::MAX), 0) else { continue };
        let body_open = cond_close + brace[1].unwrap();
        let Some(body_close) = close(clean, body_open, '{', '}') else { continue };
        if re(r"\s*else\b").match_at(slice(clean, body_close + 1, usize::MAX), 0).is_some() { continue; }
        let Some(end) = tail.match_at(clean, body_close + 1) else { continue };
        if end[5].unwrap() + 1 > jumps[0][0].unwrap() { continue; }
        let inner_clean = slice(clean, body_open, body_close);
        if re(r"\b(?:for|while|do|switch)\b").search(inner_clean, 0).is_some() || super::pattern_repairs::contains(inner_clean, "break") { continue; }
        let inner = super::wave3_m_util::sub(&re(r"\bcontinue\s*;"), &cs("break;"), slice(source, body_open + 1, body_close), 0);
        let nxt = g(strip(slice(source, end[2].unwrap(), end[3].unwrap())));
        let test = g(strip(slice(source, end[4].unwrap(), end[5].unwrap())));
        let condition = g(strip(slice(source, cond_open + 1, cond_close)));
        let head = g(strip(slice(source, start, stmt_end)));
        let text = format!("for (;;)\n  {{\n    {head}\n    if (!({condition}))\n    {{\n      {nxt}\n      if ({test})\n      {{\n        continue;\n      }}\n      break;\n    }}\n{}\n    {nxt}\n    if (!({test}))\n    {{\n      break;\n    }}\n  }}\n  ", g(&inner));
        out.push(("goto_loop_tail_split", edit(source, &[(label[0].unwrap(), end[6].unwrap(), cs(&format!("  {text}")))])));
        if out.len() >= LIMIT { break; }
    }
    out
}

pub fn mask_pair(source: &[char], part: &View) -> Vec<Child> {
    let (clean, mut out) = (&part.clean, vec![]);
    let ds = decls(part);
    let region = slice(clean, part.opening, part.end);
    let pre = slice(clean, 0, part.end);
    let u16 = cs(r"u16|unsigned\s+short");
    for low in finditer(&re(&format!(r"\b({IDENT})\s*=\s*({IDENT})\s*&\s*0xFF\s*;\s*")), pre, 0, pre.len()) {
        if low[0].unwrap() < part.opening { continue; }
        let high_re = re(&format!(r"\b({IDENT})\s*=\s*{}\s*&\s*0xFF00\s*;", esc(group(pre, &low, 2))));
        let cut = slice(clean, 0, low[1].unwrap() + 400);
        let Some(high) = high_re.search(cut, low[1].unwrap()) else { continue };
        let (ln, hn) = (group(pre, &low, 1), group(cut, &high, 1));
        let (Some(wide), Some(narrow)) = (ds.iter().find(|(n, _)| n == ln), ds.iter().find(|(n, _)| n == hn)) else { continue };
        let ty = |s: (usize, usize)| slice(region, s.0, s.1);
        if fullmatch(&[&u16], 0, ty(narrow.1)).is_none() || fullmatch(&[&u16], 0, ty(wide.1)).is_some() { continue; }
        out.push(("mask_pair_halfword", edit(source, &[(part.opening + wide.1 .0, part.opening + wide.1 .1, cs("u16"))])));
        if out.len() >= LIMIT { break; }
    }
    out
}

pub type Step = fn(&[char], &View) -> Vec<Child>;

pub fn then(source: &[char], name: &[char], step: Step) -> Option<Text> {
    let part = view(source, name)?;
    step(source, &part).into_iter().next().map(|c| c.1)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let mut out: Vec<Child> = vec![];
    for step in [call_scope as Step, reread_split, biv_arm, tail_split, mask_pair] { out.extend(step(source, &part)); }
    let mut combined: Vec<(Text, Text)> = vec![];
    for (_, child) in out.iter().filter(|c| c.0 == "biv_arm_increment") {
        let (mut text, mut applied) = (child.clone(), 1);
        for step in [tail_split as Step, mask_pair] {
            if let Some(later) = then(&text, name, step) { text = later; applied += 1; }
        }
        if applied > 1 { combined.push((cs("saved_register_cascade"), text)); }
    }
    combined.extend(out.into_iter().map(|(f, t)| (cs(f), t)));
    combined
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "saved_register_cascade.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
