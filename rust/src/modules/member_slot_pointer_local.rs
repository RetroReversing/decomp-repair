//! member_slot_pointer_local.py: a member slot reached through the same `*(T *)(base + K)` more than once in a block, held in a pointer local.
use super::csource::{blank, find};
use super::pattern_repairs::close;
use super::wave3_m_util::{int0, grp, rfind_ch, rstrip, strip};
use super::{cs, escape, rx};

const FAMILY: &str = "member_slot_pointer_local";
const LIMIT: usize = 6;
type Text = Vec<char>;

/// `_blocks(clean, start, end)`: `(open, close)` of every `{ }` pair in `clean[start:end]`, in the order the pairs close.
pub fn blocks(clean: &[char], start: usize, end: usize) -> Vec<(usize, usize)> {
    let (mut stack, mut found) = (vec![], vec![]);
    for p in start..end.min(clean.len()) {
        if clean[p] == '{' { stack.push(p); } else if clean[p] == '}' { if let Some(o) = stack.pop() { found.push((o, p)); } }
    }
    found
}

/// `_is_loop_body(clean, opening)`.
pub fn is_loop_body(clean: &[char], opening: usize) -> bool {
    let head = rstrip(&clean[..opening]);
    let ends = |w: &str| head.len() >= w.len() && head[head.len() - w.len()..].iter().copied().eq(w.chars());
    ends("do") || (ends(")") && rx(&[&cs(r"\b(?:for|while)\s*\([^{};]*\)$")], 0).search(head, 0).is_some())
}

/// `_assigned(text, base)`.
pub fn assigned(text: &[char], base: &[char]) -> bool {
    let n = escape(base);
    rx(&[&cs(r"(?<![\w.>])"), &n, &cs(r"\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*"), &n, &cs(r"\b|\b"), &n, &cs(r"\s*(?:\+\+|--)|&\s*"), &n, &cs(r"\b")], 0)
        .search(text, 0).is_some()
}

/// `variants(source, name)`; `None` where the Python raises (an offset like `010` that `int(x, 0)` refuses).
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(span) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let opening = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{');
    let end = match opening { Some(o) => close(&clean, o, '{', '}'), None => None };
    let (Some(opening), Some(end)) = (opening, end) else { return Some(vec![]) };
    if end == 0 { return Some(vec![]); }
    let blks = blocks(&clean, opening + 1, end - 1);
    let access = rx(&[&cs(r"\*\s*\(\(\s*([A-Za-z_][\w \t]*?\s*\*+)\s*\)\s*\(\(\(\s*char\s*\*\s*\)\s*([A-Za-z_]\w*)\s*\)\s*\+\s*(0[xX][0-9A-Fa-f]+|\d+)\s*\)\s*\)")], 0);
    let ws = rx(&[&cs(r"\s+")], 0);
    // (not in_loop, -len, start, stop, key, hit spans)
    let mut found: Vec<(bool, i64, usize, usize, (Text, Text, u128), Vec<(usize, usize)>)> = vec![];
    for &(start, stop) in &blks {
        let inside = &clean[start + 1..stop];
        let mut counts: Vec<((Text, Text, u128), Vec<(usize, usize)>)> = vec![];
        for hit in access.find_all(inside) {
            let ty = strip(&super::wave3_m_util::sub(&ws, &cs(" "), grp(inside, &hit, 1).unwrap(), 0)).to_vec();
            let offset = match int0(grp(inside, &hit, 3).unwrap()) { Ok(Some(v)) => v, _ => return None };
            let key = (ty, grp(inside, &hit, 2).unwrap().to_vec(), offset);
            let sp = (hit[0].unwrap(), hit[1].unwrap());
            match counts.iter_mut().find(|(k, _)| *k == key) { Some(e) => e.1.push(sp), None => counts.push((key, vec![sp])) }
        }
        for (key, hits) in counts {
            if hits.len() < 2 || assigned(inside, &key.1) { continue; }
            let inner = blks.iter().any(|&(a, b)| start < a && b < stop
                && hits.iter().filter(|h| a < start + 1 + h.0 && start + 1 + h.0 < b).count() == hits.len());
            if inner { continue; }
            let in_loop = blks.iter().any(|&(a, b)| a <= start && stop <= b && is_loop_body(&clean, a));
            found.push((!in_loop, -(hits.len() as i64), start, stop, key, hits));
        }
    }
    found.sort_by(|x, y| (x.0, x.1, x.2).cmp(&(y.0, y.1, y.2)));
    let mut result = vec![];
    for (_, _, start, stop, key, hits) in found {
        let (ptype, base, offset) = key;
        let mut local = base.clone();
        local.extend(cs(&format!("_slot_{offset:x}")));
        if rx(&[&cs(r"\b"), &escape(&local), &cs(r"\b")], 0).search(source, 0).is_some() { continue; }
        let ls = rfind_ch(source, '\n', 0, start).map_or(0, |x| x + 1);
        let mut indent: Text = source[ls..start].iter().copied().take_while(|&c| c == ' ' || c == '\t').collect();
        indent.extend(cs("  "));
        let mut text: Text = source[start + 1..stop].to_vec();
        for &(a, b) in hits.iter().rev() {
            let mut t: Text = text[..a].to_vec();
            t.extend(cs("(*"));
            t.extend_from_slice(&local);
            t.push(')');
            t.extend_from_slice(&text[b..]);
            text = t;
        }
        let mut decl: Text = cs("\n");
        decl.extend_from_slice(&indent);
        decl.extend_from_slice(&ptype);
        decl.push(' ');
        decl.extend_from_slice(&local);
        decl.extend(cs(" = ("));
        decl.extend_from_slice(&ptype);
        decl.extend(cs(") (((char *) "));
        decl.extend_from_slice(&base);
        decl.extend(cs(&format!(") + {:#x});", offset)));
        let mut out: Text = source[..start + 1].to_vec();
        out.extend(decl);
        out.extend(text);
        out.extend_from_slice(&source[stop..]);
        result.push((cs(FAMILY), out));
        if result.len() >= LIMIT { break; }
    }
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "member_slot_pointer_local.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(match r { None => "ni".to_string(), Some(r) => list(&r, |(f, t)| tuple(&[s(f), s(t)])) })
        }
        _ => None,
    }
}
