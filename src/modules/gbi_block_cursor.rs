//! gbi_block_cursor.py: display-list commands written through a block-scoped cursor copy (`Gfx *_g = gfx++;`).
//! `None` from `rewrite` is Python's `None` (nothing to do); only a clean/source line-count mismatch (never seen: `_blank` keeps
//! every newline) answers `ni` through `dispatch`.
use super::csource::{blank, find};
use super::wave3_i_util::*;
use super::{cs, escape, rx};
use crate::pyre::MULTILINE;

const IDENT: &str = r"[A-Za-z_]\w*";

fn fullmatch(p: &[char], t: &[char]) -> Option<Vec<Option<usize>>> {
    rx(&[&cs("(?:"), p, &cs(r")\Z")], 0).match_at(t, 0)
}

fn names(text: &[char], var: &[char]) -> bool {
    rx(&[&cs(r"(?<![\w.>])"), &escape(var), &cs(r"\b")], 0).search(text, 0).is_some()
}

type Types = Vec<(Text, Text)>;
fn lookup<'a>(types: &'a Types, k: &[char]) -> Option<&'a Text> {
    types.iter().find(|(n, _)| n == k).map(|(_, t)| t)
}

fn pointer_types(clean: &[char], start: usize, opening: usize, end: usize) -> Types {
    let mut types: Types = vec![];
    let head = sl(clean, start, opening);
    let a = find_ch(head, '(', 0, usize::MAX) + 1;
    let r = rfind_ch(head, ')', 0, head.len());
    let b = if r < 0 { head.len() as isize - 1 } else { r };
    let params: &[char] = if a > b || b < 0 { &[] } else { sl(head, a as usize, b as usize) };
    let one = re(&format!(r"(?:\s*(?:const\s+)?({IDENT})\s*\*\s*({IDENT})\s*)\Z"), 0);
    for part in params.split(|&c| c == ',') {
        if let Some(h) = one.match_at(part, 0) {
            let (k, v) = (g(part, &h, 2).to_vec(), g(part, &h, 1).to_vec());
            match types.iter().position(|(n, _)| *n == k) { Some(i) => types[i].1 = v, None => types.push((k, v)) }
        }
    }
    let decl = re(&format!(r"^[ \t]*(?:const\s+)?({IDENT})\s*\*\s*({IDENT})\s*;"), MULTILINE);
    let body = sl(clean, opening, end);
    for h in decl.find_all(body) {
        let ty = g(body, &h, 1);
        if ["return", "goto", "else"].iter().any(|k| cs(k).as_slice() == ty) { continue; }
        let k = g(body, &h, 2).to_vec();
        if lookup(&types, &k).is_none() { types.push((k, ty.to_vec())); }
    }
    types
}

fn next_use_is_assignment(clean: &[char], at: usize, end: usize, var: &[char]) -> bool {
    let seg = sl(clean, at, end);
    let pat = rx(&[&cs(r"(?<![\w.>])"), &escape(var), &cs(r"\b")], 0);
    match pat.search(seg, 0) {
        Some(h) => re(r"\s*=(?!=)", 0).match_at(from(seg, h[1].unwrap()), 0).is_some(),
        None => true,
    }
}

fn split_lines(t: &[char]) -> Vec<Text> {
    t.split(|&c| c == '\n').map(|x| x.to_vec()).collect()
}

/// `rewrite(source, name, kinds)`: `Some(None)` is Python's `None`; `None` is a case this twin leaves to Python.
pub fn rewrite(source: &[char], name: &[char], kinds: &[&str]) -> Option<Option<Text>> {
    let Some((start, end)) = find(source, name) else { return Some(None) };
    let clean = blank(source);
    let opening = find_ch(&clean, '{', start, end);
    if opening < 0 { return Some(None); }
    let opening = opening as usize;
    let types = pointer_types(&clean, start, opening, end);
    let mut lines = split_lines(sl(source, opening, end));
    let plain = split_lines(sl(&clean, opening, end));
    if lines.len() != plain.len() { return None; }
    let mut offsets = vec![];
    let mut at = opening;
    for l in &lines { offsets.push(at); at += l.len() + 1; }
    let mut edits: Vec<(usize, usize, Vec<Text>)> = vec![];
    let has = |k: &str| kinds.contains(&k);
    let mut i = 0;
    while i < lines.len() {
        let line = &plain[i];
        let run = fullmatch(&cs(&format!(r"([ \t]*)({IDENT})->({IDENT})\s*=\s*[^;{{}}]*;\s*")), line);
        let copy = fullmatch(&cs(&format!(r"([ \t]*)({IDENT})\s*=\s*({IDENT})\+\+\s*;\s*")), line);
        if has("run") && i + 2 < lines.len() {
            if let Some(run) = &run {
                let (ind, ptr) = (g(line, run, 1).to_vec(), g(line, run, 2).to_vec());
                if let Some(ty) = lookup(&types, &ptr) {
                    let second = fullmatch(&cat(&[&escape(&ind), &escape(&ptr), &cs(&format!(r"->({IDENT})\s*=\s*[^;{{}}]*;\s*"))]), &plain[i + 1]);
                    let step = fullmatch(&cat(&[&escape(&ind), &escape(&ptr), &cs(r"(?:\+\+|\s*\+=\s*1)\s*;\s*")]), &plain[i + 2]);
                    // The last two stores of a longer record (`v->x = ..; v->y = ..; v->z = ..; v++;`) are no packet.
                    let tail = i > 0
                        && fullmatch(&cat(&[&escape(&ind), &escape(&ptr), &cs(&format!(r"->{IDENT}\s*=\s*[^;{{}}]*;\s*"))]), &plain[i - 1]).is_some();
                    if !tail && second.is_some() && step.is_some() && !(i..i + 2).any(|k| {
                        let p = &plain[k];
                        let eq = find_ch(p, '=', 0, usize::MAX) as usize;
                        names(from(p, eq + 1), &ptr)
                    }) {
                        let mut body = vec![];
                        for k in i..i + 2 {
                            let tail = from(&lines[k], ind.len());
                            let mut pre = ptr.clone();
                            pre.extend(cs("->"));
                            let swapped = if tail.starts_with(&pre) { cat(&[&cs("_g->"), from(tail, pre.len())]) } else { tail.to_vec() };
                            body.push(cat(&[&ind, &cs("    "), &swapped]));
                        }
                        let mut new = vec![cat(&[&ind, &cs("{")]), cat(&[&ind, &cs("    "), ty, &cs(" *_g = "), &ptr, &cs("++;")])];
                        new.extend(body);
                        new.push(cat(&[&ind, &cs("}")]));
                        edits.push((i, i + 3, new));
                        i += 3;
                        continue;
                    }
                }
            }
        }
        if has("copy") {
            if let Some(copy) = &copy {
                let (ind, dst, cur) = (g(line, copy, 1).to_vec(), g(line, copy, 2).to_vec(), g(line, copy, 3).to_vec());
                if lookup(&types, &dst).is_some() && lookup(&types, &cur).is_some() && dst != cur {
                    let mut last: Option<usize> = None;
                    let mut j = i + 1;
                    let lead = rx(&[&cs(r"(?:break|case\b|default\b|return\b|goto\b|"), &escape(&dst), &cs(r"\s*=)")], 0);
                    let cur_rx = rx(&[&cs(r"\b"), &escape(&cur), &cs(r"\b")], 0);
                    while j < lines.len() {
                        let body = &plain[j];
                        if strip(body).is_empty() { j += 1; continue; }
                        if !body.starts_with(&ind) || matches!(body.get(ind.len()), Some(' ') | Some('\t') | Some('}')) { break; }
                        let text = from(body, ind.len());
                        if lead.match_at(text, 0).is_some()
                            || fullmatch(&cs(r"[^{};]*;\s*"), text).is_none()
                            || (cur_rx.search(text, 0).is_some() && names(text, &dst))
                        { break; }
                        if names(text, &dst) {
                            let ok = rx(&[&cs("(?:"), &cs(r"\s*"), &escape(&dst), &cs(&format!(r"->{IDENT}\s*=[^;]*;\s*")), &cs(r")\Z")], 0).match_at(text, 0).is_some();
                            if !ok { break; }
                            let eq = find_ch(text, '=', 0, usize::MAX) as usize;
                            if names(from(text, eq + 1), &dst) { break; }
                            last = Some(j);
                        }
                        j += 1;
                    }
                    if let Some(last) = last {
                        if next_use_is_assignment(&clean, offsets[last] + plain[last].len(), end, &dst) {
                            let mut body = vec![];
                            let mut from_pat = dst.clone();
                            from_pat.extend(cs("->"));
                            for k in i + 1..=last {
                                let text = replace_all(&lines[k], &from_pat, &cs("_g->"));
                                body.push(if strip(&text).is_empty() { text } else { cat(&[&cs("    "), &text]) });
                            }
                            let ty = lookup(&types, &dst).unwrap();
                            let mut new = vec![cat(&[&ind, &cs("{")]), cat(&[&ind, &cs("    "), ty, &cs(" *_g = "), &cur, &cs("++;")])];
                            new.extend(body);
                            new.push(cat(&[&ind, &cs("}")]));
                            edits.push((i, last + 1, new));
                            i = last + 1;
                            continue;
                        }
                    }
                }
            }
        }
        i += 1;
    }
    if edits.is_empty() { return Some(None); }
    for (a, b, new) in edits.into_iter().rev() {
        lines.splice(a..b, new);
    }
    let mut joined: Text = vec![];
    for (k, l) in lines.iter().enumerate() {
        if k > 0 { joined.push('\n'); }
        joined.extend_from_slice(l);
    }
    Some(Some(cat(&[sl(source, 0, opening), &joined, from(source, end)])))
}

fn replace_all(t: &[char], pat: &[char], with: &[char]) -> Text {
    let mut out = vec![];
    let mut i = 0;
    while i < t.len() {
        if t[i..].starts_with(pat) { out.extend_from_slice(with); i += pat.len(); } else { out.push(t[i]); i += 1; }
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let mut out: Vec<Text> = vec![];
    for kinds in [&["run", "copy"][..], &["run"], &["copy"]] {
        if let Some(text) = rewrite(source, name, kinds)? {
            if !text.is_empty() && text != source && !out.contains(&text) { out.push(text); }
        }
    }
    Some(out.into_iter().map(|t| (cs("gbi_block_cursor"), t)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "gbi_block_cursor.variants" => Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |v| list(&v, |(f, t)| tuple(&[s(f), s(t)])))),
        "gbi_block_cursor.rewrite" => {
            let kinds: Vec<String> = items(a[2]).iter().map(|k| text(k).iter().collect()).collect();
            let kinds: Vec<&str> = kinds.iter().map(|k| k.as_str()).collect();
            Some(rewrite(&text(a[0]), &text(a[1]), &kinds).map_or("ni".into(), |v| opt(v, |t| s(&t))))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tail_of_a_longer_record_is_no_packet() {
        let source = cs("void f(Vtx *v, Gfx *d) {\n    v->x = 1;\n    v->y = 2;\n    v->z = 3;\n    v++;\n    d->w0 = 4;\n    d->w1 = 5;\n    d++;\n    d->w0 = 6;\n    d->w1 = 7;\n    d++;\n}\n");
        let out: String = variants(&source, &cs("f")).unwrap()[0].1.iter().collect();
        assert!(out.contains("    v->x = 1;\n    v->y = 2;\n    v->z = 3;\n    v++;\n"), "{out}");
        assert_eq!(out.matches("Gfx *_g = d++;").count(), 2, "{out}");
        assert_eq!(out.matches("Vtx *_g").count(), 0, "{out}");
    }
}
