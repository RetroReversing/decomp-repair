//! lookup_loop_inline.py: a table search that m2c unrolled into goto spaghetti, written once as an inline helper and called
//! where it was. `variants` answers `Err(())` (`ni`) where the Python raises (a function the rewrite loses, a helper
//! without a body).
use super::csource::{blank, find, strip};
use super::pattern_repairs::{close, finditer, group, re, slice, slice_from};
use super::wave3_m_util::sub as sub_lit;
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;
type R<T> = Result<T, ()>;
const HELPER: &str = "lookup_loop_inline";
const PRIVATE: &str = "lookup_loop_inline_private";
const ID: &str = r"[A-Za-z_]\w*";
const NUM: &str = r"(?:0[xX][0-9A-Fa-f]+|\d+)";
const TYPE: &str = r"(?:u8|s8|u16|s16|u32|s32)";

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}
fn find_from(t: &[char], ch: char, start: usize, end: usize) -> Option<usize> {
    (start..end.min(t.len())).find(|&i| t[i] == ch)
}
fn find_char(t: &[char], ch: char, start: usize) -> Option<usize> {
    find_from(t, ch, start, t.len())
}
fn rfind_nl(t: &[char], end: usize) -> usize {
    (0..end.min(t.len())).rev().find(|&i| t[i] == '\n').map_or(0, |i| i + 1)
}

fn busy() -> String {
    format!(r"\(\s*\*\s*\(\s*(?P<btype>{TYPE})\s*\*\s*\)\s*\(\s*\(\s*char\s*\*\s*\)\s*\(\s*&\s*(?P<busy>{ID})\s*\)\s*\+\s*(?P<v>{ID})\s*\)\s*\)\s*!=\s*0")
}
fn table() -> String {
    format!(r"\(\s*\*\s*\(\s*(?P<ttype>{TYPE})\s*\*\s*\)\s*\(\s*\(\s*char\s*\*\s*\)\s*\(\s*&\s*(?P<tab>{ID})\s*\)\s*\+\s*(?P=v)\s*\)\s*\)\s*!=\s*(?P<key>{ID})")
}
fn step() -> String {
    format!(
        r"(?P<cnt>{ID})\s*\+=\s*1\s*;\s*(?P=v)\s*\+=\s*(?P<stride>{NUM})\s*;\s*if\s*\(\s*(?:(?P=cnt)\s*>=\s*(?P<lim1>{NUM})U?|(?P<lim2>{NUM})U?\s*<=\s*(?P=cnt))\s*\)\s*\{{\s*(?P<res>{ID})\s*=\s*-1\s*;\s*\}}\s*else\s*\{{\s*"
    )
}
fn test() -> String {
    let (b, t) = (busy(), table());
    format!(r"if\s*\(\s*\(\s*{b}\s*\)\s*\|\|\s*\(\s*{t}\s*\)\s*\)\s*\{{\s*")
}
fn labelled() -> String {
    let (t, s) = (test(), step());
    format!(r"(?P<label>{ID})\s*:\s*{t}{s}goto\s+(?P=label)\s*;\s*\}}\s*\}}\s*else\s*\{{\s*goto\s+(?P<found>{ID})\s*;\s*\}}")
}
fn for_form() -> String {
    let (t, s) = (test(), step());
    format!(r"for\s*\(\s*;\s*;\s*\)\s*\{{\s*{t}{s}continue\s*;\s*\}}\s*\}}\s*else\s*\{{\s*goto\s+(?P<found>{ID})\s*;\s*\}}\s*break\s*;\s*\}}")
}

/// A match with its pattern, to read named groups.
struct Hit {
    caps: Vec<Option<usize>>,
    re: crate::pyre::Regex,
}
impl Hit {
    fn start(&self) -> usize {
        self.caps[0].unwrap()
    }
    fn end(&self) -> usize {
        self.caps[1].unwrap()
    }
    fn span(&self, n: &str) -> Option<(usize, usize)> {
        let i = *self.re.names.get(n)?;
        Some((self.caps[2 * i]?, self.caps[2 * i + 1]?))
    }
    fn g(&self, t: &[char], n: &str) -> Option<Text> {
        self.span(n).map(|(a, b)| t[a..b].to_vec())
    }
}
fn hits(pattern: &str, flags: u32, t: &[char], pos: usize, endpos: usize) -> Vec<Hit> {
    let r = super::rx(&[&cs(pattern)], flags);
    finditer(&r, t, pos, endpos).into_iter().map(|caps| Hit { caps, re: r.clone() }).collect()
}
fn first(pattern: &str, flags: u32, t: &[char], pos: usize, endpos: usize) -> Option<Hit> {
    let r = super::rx(&[&cs(pattern)], flags);
    r.search(slice(t, 0, endpos), pos).map(|caps| Hit { caps, re: r })
}
fn matched(pattern: &str, flags: u32, t: &[char], pos: usize) -> Option<Hit> {
    let r = super::rx(&[&cs(pattern)], flags);
    r.match_at(t, pos).map(|caps| Hit { caps, re: r })
}
const M: u32 = crate::pyre::MULTILINE;

fn stub_pattern(found: &[char]) -> String {
    format!(r"(?P<label>\b{})\s*:\s*(?P<res>{ID})\s*=\s*(?P<cnt>{ID})\s*\|\s*\(\s*(?P<id>{ID})\s*&\s*0[xX]80000000\s*\)\s*;\s*goto\s+(?P<join>{ID})\s*;[ \t]*\n?", st(found))
}

fn apply(source: &[char], edits: &[(usize, usize, Text)]) -> Text {
    let mut source = source.to_vec();
    let mut sorted = edits.to_vec();
    sorted.sort();
    for (mut start, end, text) in sorted.into_iter().rev() {
        if text.is_empty() && end >= 1 && source.get(end - 1) == Some(&'\n') {
            while start > 0 && (source[start - 1] == ' ' || source[start - 1] == '\t') {
                start -= 1;
            }
        }
        source = cat(&[slice(&source, 0, start), &text, slice_from(&source, end)]);
    }
    source
}

fn words(clean: &[char], name: &[char]) -> usize {
    re(&format!(r"(?<![\w.]){}\b", esc(name))).find_all(clean).len()
}

struct Site {
    hit: Hit,
    signature: (Text, Text, Text, Text, Text, Text),
}

fn sites(clean: &[char], start: usize, end: usize) -> Vec<Site> {
    let mut found: Vec<Site> = vec![];
    for pattern in [labelled(), for_form()] {
        for m in hits(&pattern, 0, clean, start, end) {
            let lim = m.g(clean, "lim1").or_else(|| m.g(clean, "lim2")).unwrap_or_default();
            let g = |n: &str| m.g(clean, n).unwrap();
            let signature = (g("btype"), g("busy"), g("ttype"), g("tab"), g("stride"), lim);
            found.push(Site { hit: m, signature });
        }
    }
    found.sort_by_key(|s| s.hit.start());
    found
}

fn helper(name: &str, sig: &(Text, Text, Text, Text, Text, Text)) -> Text {
    let (btype, busy, ttype, tab, stride, limit) = (st(&sig.0), st(&sig.1), st(&sig.2), st(&sig.3), st(&sig.4), st(&sig.5));
    cs(&format!(
        "static inline s32 {name}(s32 id) {{\n    u32 i = 0;\n    s32 key = id & 0x7FFFFFFF;\n    s32 off = 0;\n\n    for (; i < {limit}; i++, off += {stride}) {{\n        if (*({btype} *)((char *)(&{busy}) + off) == 0 && *({ttype} *)((char *)(&{tab}) + off) == key) {{\n            return i | (id & 0x80000000);\n        }}\n    }}\n    return -1;\n}}\n\n"
    ))
}

fn cleanup(source: &[char], start: usize) -> Text {
    let mut source = source.to_vec();
    for _ in 0..40 {
        let clean = blank(&source);
        let region = slice_from(&clean, start);
        if let Some(m) = hits(&format!(r"goto\s+(?P<label>{ID})\s*;\s*(?P=label)\s*:"), 0, region, 0, region.len()).into_iter().next() {
            let label = m.g(region, "label").unwrap();
            source = cat(&[slice(&source, 0, start + m.start()), slice_from(&source, start + m.end() - label.len() - 1)]);
            continue;
        }
        let mut changed = false;
        for m in hits(&format!(r"^[ \t]*(?P<label>{ID})[ \t]*:(?!:)"), M, region, 0, region.len()) {
            let label = m.g(region, "label").unwrap();
            let l = st(&label);
            if l == "default" || l == "case" || re(&format!(r"\bgoto\s+{}\b", l)).search(region, 0).is_some() {
                continue;
            }
            if re(&format!(r"\b(?:case|default)\b[^:\n]*\b{l}\s*:")).search(slice(&clean, start + m.start(), start + m.end()), 0).is_some() {
                continue;
            }
            if re(r"(?:loop|found|join|skip|have|negative|handle|setup|[A-Za-z_]+_\d+)").match_at(&label, 0).is_none() {
                continue;
            }
            let (line, end) = (start + m.start(), start + m.end());
            if let Some(tail) = re(r"[ \t]*\n").match_at(slice_from(&source, end), 0) {
                source = cat(&[slice(&source, 0, line), slice_from(&source, end + tail[1].unwrap())]);
            } else {
                let rest = slice_from(&source, end);
                let mut s = 0;
                while s < rest.len() && (rest[s] == ' ' || rest[s] == '\t') {
                    s += 1;
                }
                source = cat(&[slice(&source, 0, start + m.span("label").unwrap().0), &rest[s..]]);
            }
            changed = true;
            break;
        }
        if !changed {
            break;
        }
    }
    source
}

fn decl(clean: &[char], name: &[char]) -> Option<(usize, usize)> {
    let p = format!(r"^[ \t]*(?:register\s+)?(?:unsigned\s+(?:int\s+)?|{TYPE}\s+|int\s+|long\s+)[\w\s\*]*?\b{}\s*;[ \t]*\n", st(name));
    first(&p, M, clean, 0, clean.len()).map(|m| (m.start(), m.end()))
}

fn site_edits(clean: &[char], opening: usize, span: (usize, usize), site: &Hit, helper_name: &str) -> Option<Vec<(usize, usize, Text)>> {
    let g = |n: &str| site.g(clean, n).unwrap();
    let found = g("found");
    let stub = first(&stub_pattern(&found), 0, clean, opening, span.1)?;
    if stub.g(clean, "cnt")? != g("cnt") || stub.g(clean, "res")? != g("res") {
        return None;
    }
    let ident = stub.g(clean, "id").unwrap();
    let (loop_start, loop_end) = (site.start(), site.end());
    let mut edits = vec![];
    let (cnt, v, key) = (st(&g("cnt")), st(&g("v")), st(&g("key")));
    let region = slice(clean, opening, loop_start);
    for pattern in [
        format!(r"(?<![\w.]){cnt}\s*=\s*0\s*;[ \t]*\n?"),
        format!(r"(?<![\w.]){v}\s*=\s*0\s*;[ \t]*\n?"),
        format!(r"(?<![\w.]){key}\s*=\s*{}\s*&\s*0[xX]7[Ff]{{7}}\s*;[ \t]*\n?", st(&ident)),
    ] {
        let last = hits(&pattern, 0, region, 0, region.len()).pop()?;
        edits.push((opening + last.start(), opening + last.end(), vec![]));
    }
    edits.push((stub.start(), stub.end(), vec![]));
    let join = st(&stub.g(clean, "join").unwrap());
    let jr = slice(clean, opening, span.1);
    if let Some(j) = re(&format!(r"(?<![\w.]){join}\s*:[ \t]*\n?")).search(jr, 0) {
        edits.push((opening + j[0].unwrap(), opening + j[1].unwrap(), vec![]));
    }
    let prefix = slice(clean, rfind_nl(clean, loop_start), loop_start);
    let after = re(r"[^\n]*\n(?:[ \t]*\n)*([ \t]*)").match_at(slice_from(clean, loop_end), 0);
    let lead: Text = match after {
        Some(a) if prefix.is_empty() => group(slice_from(clean, loop_end), &a, 1).to_vec(),
        _ => vec![],
    };
    edits.push((loop_start, loop_end, cat(&[&lead, &cs(&format!("{} = {helper_name}({});", st(&g("res")), st(&ident)))])));
    Some(edits)
}

fn rewrite(source: &[char], name: &[char]) -> R<Option<Text>> {
    let Some(span) = find(source, name) else { return Ok(None) };
    let clean = blank(source);
    let Some(opening) = find_from(&clean, '{', span.0, span.1) else { return Ok(None) };
    if re(r"\bvolatile\b").search(slice(&clean, span.0, span.1), 0).is_some() {
        return Ok(None);
    }
    let mut groups: Vec<((Text, Text, Text, Text, Text, Text), Vec<Site>)> = vec![];
    for site in sites(&clean, opening, span.1) {
        match groups.iter_mut().find(|(k, _)| *k == site.signature) {
            Some(g) => g.1.push(site),
            None => groups.push((site.signature.clone(), vec![site])),
        }
    }
    let mut best: Option<usize> = None;
    for (i, g) in groups.iter().enumerate() {
        if best.map_or(true, |b| g.1.len() > groups[b].1.len()) {
            best = Some(i);
        }
    }
    let Some(best) = best else { return Ok(None) };
    let (signature, group) = &groups[best];
    if group.len() < 2 {
        return Ok(None);
    }
    let mut helper_name = "find_entry".to_string();
    while re(&format!(r"\b{helper_name}\b")).search(&clean, 0).is_some() {
        helper_name.push('_');
    }
    let mut edits = vec![];
    let mut touched: BTreeSet<Text> = BTreeSet::new();
    for site in group {
        let Some(made) = site_edits(&clean, opening, span, &site.hit, &helper_name) else { return Ok(None) };
        edits.extend(made);
        let g = |n: &str| site.hit.g(&clean, n).unwrap();
        for k in ["cnt", "v", "key", "res"] {
            touched.insert(g(k));
        }
        let stub = first(&stub_pattern(&g("found")), 0, &clean, 0, clean.len()).ok_or(())?;
        touched.insert(stub.g(&clean, "id").unwrap());
    }
    let mut result = apply(source, &edits);
    let (start, _) = find(&result, name).ok_or(())?;
    result = cleanup(&result, start);
    let (start, end) = find(&result, name).ok_or(())?;
    let clean = blank(&result);
    let mut drop = vec![];
    let region = slice(&clean, start, end);
    for var in &touched {
        if words(region, var) == 1 {
            if let Some((a, b)) = decl(region, var) {
                drop.push((start + a, start + b, vec![]));
            }
        }
    }
    let result = apply(&result, &drop);
    let (start, _) = find(&result, name).ok_or(())?;
    Ok(Some(cat(&[slice(&result, 0, start), &helper(&helper_name, signature), slice_from(&result, start)])))
}

fn enclosing(clean: &[char], at: usize, floor: usize) -> Option<(usize, usize)> {
    let (mut depth, mut pos) = (0i64, at);
    while pos > floor {
        pos -= 1;
        if clean[pos] == '}' {
            depth += 1;
        } else if clean[pos] == '{' {
            if depth == 0 {
                let end = close(clean, pos, '{', '}')?;
                return Some((pos, end));
            }
            depth -= 1;
        }
    }
    None
}

fn skip_ws(clean: &[char], pos: usize) -> usize {
    re(r"\s*").match_at(clean, pos).map_or(pos, |m| m[1].unwrap())
}

fn statement_end(clean: &[char], pos: usize) -> Option<usize> {
    let pos = skip_ws(clean, pos);
    if re(r"if\b").match_at(slice(clean, pos, pos + 3), 0).is_some() {
        let mut end = find_char(clean, '(', pos).and_then(|o| close(clean, o, '(', ')'));
        while let Some(e) = end {
            let e = skip_ws(clean, e);
            let next = if clean.get(e) != Some(&'{') { find_char(clean, ';', e).map(|n| n + 1) } else { close(clean, e, '{', '}') };
            let Some(e2) = next else { return None };
            let Some(more) = re(r"\s*else\b\s*").match_at(clean, e2) else { return Some(e2) };
            let e3 = more[1].unwrap();
            end = Some(e3);
            if re(r"if\b").match_at(slice(clean, e3, e3 + 3), 0).is_some() {
                end = find_char(clean, '(', e3).and_then(|o| close(clean, o, '(', ')'));
            }
        }
        return end;
    }
    find_char(clean, ';', pos).map(|s| s + 1)
}

fn declared(clean: &[char], name: &[char]) -> Option<Text> {
    let m = first(&format!(r"^[ \t]*(?P<type>(?:register\s+)?[A-Za-z_][\w ]*?)\s+{}\s*;", st(name)), M, clean, 0, clean.len())?;
    let t = m.g(clean, "type").unwrap();
    let squashed = sub_lit(&re(r"\s+"), &cs(" "), &t, 0);
    let replaced = sub_lit(&re(r"register "), &[], &squashed, 0);
    Some(strip(&replaced).to_vec())
}

fn private(source: &[char], name: &[char], helper_name: &[char]) -> R<Option<Text>> {
    let Some(span) = find(source, name) else { return Ok(None) };
    let clean = blank(source);
    let opening = find_from(&clean, '{', span.0, span.1).ok_or(())?;
    let body_end = span.1;
    let mut taken: Vec<Text> = vec![];
    let mut edits: Vec<(usize, usize, Text)> = vec![];
    for m in hits(&format!(r"(?P<res>{ID})\s*=\s*{}\s*\(\s*(?P<id>{ID})\s*\)\s*;", st(helper_name)), 0, &clean, opening, body_end) {
        let (res, ident) = (m.g(&clean, "res").unwrap(), m.g(&clean, "id").unwrap());
        let Some(copy) = matched(&format!(r"\s*(?P<x>{ID})\s*=\s*{}\s*;", st(&res)), 0, &clean, m.end()) else { continue };
        let slot = copy.g(&clean, "x").unwrap();
        let end = statement_end(&clean, copy.end());
        let pre = slice(&clean, opening, m.start());
        let assign = hits(&format!(r"(?<![\w.]){}\s*=\s*(?P<expr>[^;{{}}=][^;{{}}]*);", st(&ident)), 0, pre, 0, pre.len()).pop();
        let (Some(end), Some(assign)) = (end, assign) else { continue };
        let first_pos = opening + assign.start();
        if re(&format!(r"(?<![\w.]){}\b", st(&ident))).search(slice(&clean, opening + assign.end(), m.start()), 0).is_some() {
            continue;
        }
        let whole = slice(&clean, opening, body_end);
        let kind = declared(whole, &ident);
        let Some(kind) = kind else { continue };
        if Some(&kind) != declared(whole, &slot).as_ref() {
            continue;
        }
        let block = enclosing(&clean, first_pos, opening);
        if let Some(b) = block {
            if end > b.1 {
                continue;
            }
        }
        let mut bad = ident != slot && re(&format!(r"(?<![\w.]){}\b", st(&slot))).search(slice(&clean, first_pos, m.end()), 0).is_some();
        let mut checks: Vec<(&Text, &[char])> = vec![(&slot, slice(&clean, end, body_end))];
        if ident != slot {
            checks.push((&ident, slice(&clean, m.end(), body_end)));
        }
        for (var, rest) in checks {
            let v = st(var);
            let nxt = re(&format!(r"(?<![\w.]){v}\s*=[^=]")).search(rest, 0);
            let upto = nxt.map_or(rest.len(), |n| n[0].unwrap());
            if re(&format!(r"(?<![\w.]){v}\b")).search(slice(rest, 0, upto), 0).is_some() {
                bad = true;
            }
        }
        if bad {
            continue;
        }
        let mut fresh = cat(&[&slot, &cs("_p")]);
        while taken.contains(&fresh) || re(&format!(r"\b{}\b", st(&fresh))).search(&clean, 0).is_some() {
            fresh.push('_');
        }
        taken.push(fresh.clone());
        for (lo, hi, var) in [(first_pos, m.end(), &ident), (copy.start(), end, &slot)] {
            let region = slice(&clean, lo, hi);
            for hit in re(&format!(r"(?<![\w.>]){}\b(?!\s*:(?!:))", st(var))).find_all(region) {
                edits.push((lo + hit[0].unwrap(), lo + hit[1].unwrap(), fresh.clone()));
            }
        }
        if let Some(b) = block {
            let at = b.0 + 1;
            let following = skip_ws(&clean, at);
            let indent = " ".repeat(following - rfind_nl(&clean, following));
            edits.push((at, at, cs(&format!("\n{indent}{} {};", st(&kind), st(&fresh)))));
        } else {
            edits.push((opening + 1, opening + 1, cs(&format!("\n    {} {};", st(&kind), st(&fresh)))));
        }
    }
    if edits.is_empty() {
        return Ok(None);
    }
    Ok(Some(apply(source, &edits)))
}

pub fn variants(source: &[char], name: &[char]) -> R<Vec<(String, Text)>> {
    let Some(helper_text) = rewrite(source, name)? else { return Ok(vec![]) };
    if helper_text == source {
        return Ok(vec![]);
    }
    let mut out = vec![(HELPER.to_string(), helper_text.clone())];
    let m = re(r"static inline s32 (\w+)\(s32 id\)").search(&helper_text, 0).ok_or(())?;
    let helper_name = group(&helper_text, &m, 1).to_vec();
    if let Some(p) = private(&helper_text, name, &helper_name)? {
        if p != helper_text {
            out.push((PRIVATE.to_string(), p));
        }
    }
    Ok(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "lookup_loop_inline.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Err(()) => "ni".to_string(),
            Ok(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
        }),
        _ => None,
    }
}

