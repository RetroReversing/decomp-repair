//! walked_table_index_repairs.py: a table walked by a byte cursor, its shared offset local and a void tail, written
//! back as the game's indexed loop. Complete; `None` (`ni`) where Python raises (`None.start()` on the step cut).
use super::csource::{blank, find};
use super::pattern_repairs::{close, finditer, group, py_int, re, re_m, slice, slice_from, span, Edit};
use super::wave3_m_util::strip;
use super::{cs, escape};
use crate::scan::py_isspace;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;

const FAMILY: &str = "walked_table_index";
const ID: &str = r"[A-Za-z_]\w*";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn esc(t: &[char]) -> String {
    st(&escape(t))
}

fn scalar_size(kind: &[char]) -> Option<usize> {
    match st(kind).as_str() {
        "s8" | "u8" | "char" => Some(1),
        "s16" | "u16" | "short" => Some(2),
        "s32" | "u32" | "int" => Some(4),
        _ => None,
    }
}

fn collapse(t: &[char]) -> Text {
    let mut out: Text = vec![];
    let mut in_space = false;
    for c in t {
        if py_isspace(*c) {
            if !in_space {
                out.push(' ');
            }
            in_space = true;
        } else {
            out.push(*c);
            in_space = false;
        }
    }
    out
}

fn replace_all(t: &[char], needle: &str, with: &str) -> Text {
    let (n, w) = (cs(needle), cs(with));
    let mut out = vec![];
    let mut i = 0;
    while i < t.len() {
        if t[i..].starts_with(&n) {
            out.extend(&w);
            i += n.len();
        } else {
            out.push(t[i]);
            i += 1;
        }
    }
    out
}

/// `_norm(t)`.
fn norm(t: &[char]) -> Text {
    let mut out: Text = vec![];
    let mut last = 0;
    for m in re(r"\b(?:extern|static|const|volatile)\b").find_all(t) {
        out.extend(&t[last..m[0].unwrap()]);
        out.push(' ');
        last = m[1].unwrap();
    }
    out.extend(&t[last..]);
    let c = collapse(&out);
    strip(&replace_all(&c, " *", "*")).to_vec()
}

/// `_decl(text, ident)`: the first declaration line of `ident` (group 1 = its type text).
fn decl(text: &[char], ident: &[char]) -> Option<Caps> {
    re_m(&format!(r"^[ \t]*([A-Za-z_][\w \t\*]*?)\b{}\s*\s*;[ \t]*\n?", esc(ident))).search(text, 0)
}

/// `_offset_local(inner_clean, counter, after)`: (definition caps, local, scale text).
fn offset_local(inner: &[char], counter: &[char], after: &[char]) -> Option<(Caps, Text, Text)> {
    let rx = re_m(&format!(
        r"^[ \t]*({ID})\s*=\s*{}\s*(\*\s*(?:0[xX][0-9a-fA-F]+|\d+)|<<\s*\d+)\s*;[ \t]*\n?",
        esc(counter)
    ));
    for m in rx.find_all(inner) {
        let local = group(inner, &m, 1).to_vec();
        let l = esc(&local);
        if local == counter || re(&format!(r"\b{l}\b\s*(?:[-+*/%|&^]|<<|>>)?=(?!=)")).search(slice_from(inner, m[1].unwrap()), 0).is_some() {
            continue;
        }
        if re(&format!(r"\b{l}\b")).search(slice(inner, 0, m[0].unwrap()), 0).is_some() {
            continue;
        }
        if let Some(nxt) = re(&format!(r"\b{l}\b")).search(after, 0) {
            if re(r"\s*=(?!=)").match_at(slice_from(after, nxt[1].unwrap()), 0).is_none() {
                continue;
            }
        }
        let scale = group(inner, &m, 2).to_vec();
        return Some((m, local, scale));
    }
    None
}

fn count(pattern: &str, t: &[char]) -> usize {
    re(pattern).find_all(t).len()
}

/// `_loop_edits(source, clean, a, b)`: `Err` where Python raises, `Ok(None)` for `None`.
fn loop_edits(source: &[char], clean: &[char], a: usize, b: usize) -> Result<Option<Vec<Edit>>, ()> {
    let region = slice(clean, a, b);
    let number = re(
        r"\(?\s*(?:\(\s*(?:u32|s32|unsigned(?:\s+int)?|int)\s*\)\s*)?(0[xX][0-9a-fA-F]+|\d+)[uUlL]*\s*\)?\Z",
    );
    for d in re(r"\bdo\s*\{").find_all(region) {
        let opening = a + d[1].unwrap() - 1;
        let Some(end) = close(clean, opening, '{', '}').filter(|e| *e != 0) else { continue };
        let tail = re(&format!(r"\s*while\s*\(\s*({ID})\s*<\s*([^;]+?)\s*\)\s*;")).match_at(slice(clean, end, b), 0);
        let Some(tail) = tail else { continue };
        let tail_text = slice(clean, end, b);
        let bound = number.match_at(strip(group(tail_text, &tail, 2)), 0);
        let Some(bound) = bound else { continue };
        if re(r"[1-9a-fA-F]").search(group(strip(group(tail_text, &tail, 2)), &bound, 1), 0).is_none() {
            continue;
        }
        let counter = group(tail_text, &tail, 1).to_vec();
        let loop_end = end + tail[1].unwrap();
        let before = slice(clean, a, a + d[0].unwrap());
        let ce = esc(&counter);
        let zero = format!(r"{ce}\s*=\s*0\s*;");
        let walk = format!(r"({ID})\s*=\s*&\s*({ID})\s*;");
        let init = re(&format!(r"[ \t]*{zero}[ \t]*\n?[ \t]*{walk}[ \t]*\n?[ \t]*$")).search(before, 0).or_else(|| {
            re(&format!(r"[ \t]*{walk}[ \t]*\n?[ \t]*{zero}[ \t]*\n?[ \t]*$")).search(before, 0)
        });
        let Some(init) = init else { continue };
        let (cursor, glob) = (group(before, &init, 1).to_vec(), group(before, &init, 2).to_vec());
        let src_a = slice(source, 0, a);
        let gdecl = decl(src_a, &glob);
        let src_ab = slice(source, a, b);
        let cdecl = decl(src_ab, &cursor);
        let kind: Text = match &gdecl {
            Some(g) => norm(group(src_a, g, 1)),
            None => vec![],
        };
        let Some(size) = scalar_size(&kind) else { continue };
        let Some(cdecl) = cdecl else { continue };
        if re(r"(?:s8|u8|char)\*\Z").match_at(&norm(group(src_ab, &cdecl, 1)), 0).is_none() || cursor == counter {
            continue;
        }
        let body = slice(clean, opening + 1, end - 1);
        let cu = esc(&cursor);
        let steps = re(&format!(
            r"[ \t]*(?:{cu}\s*\+=\s*{size}\s*;\s*{ce}\s*\+=\s*1\s*;|{ce}\s*\+=\s*1\s*;\s*{cu}\s*\+=\s*{size}\s*;)[ \t]*\n[ \t]*$"
        ))
        .search(body, 0);
        let Some(steps) = steps else { continue };
        let inner = &body[..steps[0].unwrap()];
        let labels: Vec<Text> =
            re_m(&format!(r"^[ \t]*({ID})\s*:(?!:)")).find_all(inner).iter().map(|m| group(inner, m, 1).to_vec()).collect();
        let gotos_bad = re(&format!(r"\bgoto\s+({ID})")).find_all(inner).iter().any(|m| !labels.contains(&group(inner, m, 1).to_vec()));
        let ge = esc(&glob);
        let in_ab = slice(clean, a, b);
        if re(r"\b(?:continue|break)\b").search(inner, 0).is_some()
            || gotos_bad
            || re(&format!(r"\b{ce}\s*(?:(?:[-+*/%|&^]|<<|>>)?=(?!=)|\+\+|--)")).search(inner, 0).is_some()
            || re(&format!(r"(?:&|\+\+|--)\s*\b{ce}\b")).search(slice(clean, a, end), 0).is_some()
            || re(&format!(r"\b{cu}\b")).search(slice(clean, loop_end, b), 0).is_some()
            || count(&format!(r"\b{ge}\b"), in_ab) != 1
            || count(&format!(r"\b{cu}\b"), in_ab) != count(&format!(r"\b{cu}\b"), inner) + 3
        {
            continue;
        }
        let ke = esc(&kind);
        let read = re(&format!(r"\*\s*\(\s*{ke}\s*\*\s*\)\s*{cu}\b(?!\s*[\[+\-])"));
        let reads = read.find_all(inner);
        if reads.is_empty() || reads.len() != count(&format!(r"\b{cu}\b"), inner) {
            continue;
        }
        let base = opening + 1;
        let mut edits: Vec<Edit> = reads
            .iter()
            .map(|r| (base + r[0].unwrap(), base + r[1].unwrap(), cs(&format!("*({} *)(&{} + {})", st(&kind), st(&glob), st(&counter)))))
            .collect();
        if let Some((m, local, scale)) = offset_local(inner, &counter, slice(clean, loop_end, b)) {
            edits.push((base + m[0].unwrap(), base + m[1].unwrap(), vec![]));
            let scaled = st(&collapse(&scale));
            let rest = slice_from(inner, m[1].unwrap());
            for u in re(&format!(r"\b{}\b", esc(&local))).find_all(rest) {
                edits.push((base + m[1].unwrap() + u[0].unwrap(), base + m[1].unwrap() + u[1].unwrap(), cs(&format!("({} {scaled})", st(&counter)))));
            }
        }
        let steps_text = slice(body, steps[0].unwrap(), steps[1].unwrap());
        let Some(step_cut) = re(&format!(r"[ \t]*{cu}\s*\+=\s*{size}\s*;[ \t]*\n")).search(steps_text, 0) else { return Err(()) };
        edits.push((base + steps[0].unwrap() + step_cut[0].unwrap(), base + steps[0].unwrap() + step_cut[1].unwrap(), vec![]));
        let init_text = &before[init[0].unwrap()..init[1].unwrap()];
        let cut = re(&format!(r"[ \t]*{walk}[ \t]*\n?")).search(init_text, 0).unwrap();
        edits.push((a + init[0].unwrap() + cut[0].unwrap(), a + init[0].unwrap() + cut[1].unwrap(), vec![]));
        edits.push((a + cdecl[0].unwrap(), a + cdecl[1].unwrap(), vec![]));
        return Ok(Some(edits));
    }
    Ok(None)
}

/// `_tail_edits(source, clean, a, b)`.
fn tail_edits(source: &[char], clean: &[char], a: usize, b: usize) -> Option<Vec<Edit>> {
    let region = slice(clean, a, b);
    re(&format!(r"void(?=\s+{ID}\s*\([^)]*\)\s*\{{)")).match_at(region, 0)?;
    if re(r"\breturn\b").search(region, 0).is_some() {
        return None;
    }
    let last = re(&format!(
        r"\bif\s*\(\s*\(\s*u8\s*\)\s*({ID})\s*==\s*0\s*\)\s*\{{\s*({ID})\s*\(([^;{{}}]*)\)\s*;\s*\}}\s*(?=\}}\s*$)"
    ))
    .find_all(region)
    .into_iter()
    .last()?;
    let (local, callee) = (group(region, &last, 1).to_vec(), group(region, &last, 2).to_vec());
    let src_ab = slice(source, a, b);
    let d = decl(src_ab, &local)?;
    let t = norm(group(src_ab, &d, 1));
    if !["s32", "u32", "int"].iter().any(|x| t == cs(x)) {
        return None;
    }
    re_m(&format!(r"^[ \t]*(?:extern\s+)?(?:s32|int)\s+{}\s*\(", esc(&callee))).search(slice(clean, 0, a), 0)?;
    let start = a + last[0].unwrap();
    let stop = a + last[1].unwrap();
    let seg = slice(clean, start, stop);
    let call = re(&format!(r"{}\s*\(", esc(&callee))).search(seg, 0).unwrap();
    let cast = re(&format!(r"\(\s*u8\s*\)\s*{}", esc(&local))).search(seg, 0).unwrap();
    let final_ = (a..b.min(clean.len())).rev().find(|i| clean[*i] == '}').unwrap();
    let line = source[..start.min(source.len())].iter().rposition(|c| *c == '\n').map_or(0, |p| p + 1);
    let indent: Text = source[line..].iter().take_while(|c| **c == ' ' || **c == '\t').copied().collect();
    let l = st(&local);
    let mut ret = indent;
    ret.extend(cs(&format!("return {l};\n")));
    Some(vec![
        (a, a + 4, cs("s32")),
        (start + cast[0].unwrap(), start + cast[1].unwrap(), local.clone()),
        (start + call[0].unwrap(), start + call[0].unwrap(), cs(&format!("{l} = "))),
        (final_, final_, ret),
    ])
}

/// `_apply(source, edits)`: last start first.
fn apply(source: &[char], edits: &[Edit]) -> Text {
    let mut ordered = edits.to_vec();
    ordered.sort_by(|x, y| (y.0, y.1).cmp(&(x.0, x.1)));
    let mut text = source.to_vec();
    for (start, end, repl) in ordered {
        let mut out = slice(&text, 0, start).to_vec();
        out.extend(repl);
        out.extend(slice_from(&text, end));
        text = out;
    }
    text
}

/// `variants(source, name)`; `None` where the Python raises.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some((a, b)) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let loop_ = loop_edits(source, &clean, a, b).ok()?;
    let tail = tail_edits(source, &clean, a, b);
    let mut out: Vec<(String, Text)> = vec![];
    let mut combined: Vec<Edit> = loop_.clone().unwrap_or_default();
    combined.extend(tail.clone().unwrap_or_default());
    for edits in [Some(combined), loop_, tail] {
        if let Some(edits) = edits.filter(|e| !e.is_empty()) {
            let text = apply(source, &edits);
            if text != source && !out.iter().any(|(_, t)| *t == text) {
                out.push((FAMILY.to_string(), text));
            }
        }
    }
    let _ = (span, py_int);
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "walked_table_index_repairs.variants" => match variants(&text(a[0]), &text(a[1])) {
            Some(r) => Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
            None => Some("ni".to_string()),
        },
        _ => None,
    }
}
