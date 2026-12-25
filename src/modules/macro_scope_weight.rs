//! macro_scope_weight.py: loop-depth weights hidden in macros (`do { } while (0)` unwrapped everywhere, a few uses re-wrapped).
//! Complete for every argument (the Python never raises).
use super::csource::blank;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, finditer, lstrip, re, rstrip, slice, Edit};
use super::wave3_m_util::fullmatch;
use super::{cs, escape};
use crate::pyre::{DOTALL, MULTILINE};

type Text = Vec<char>;
const LIMIT: usize = 40;
const SITES: usize = 12;

fn g(t: &[char]) -> String { t.iter().collect() }
fn strip(t: &[char]) -> &[char] { rstrip(lstrip(t)) }

#[derive(Clone)]
struct Macro { name: Text, wrapped: bool, define: (usize, usize), body: Text, open: (usize, usize), close: (usize, usize) }

/// `macros(source)`.
fn macros(source: &[char]) -> Vec<Macro> {
    let line = super::rx(&[&cs(&format!(
        r"^[ \t]*#[ \t]*define[ \t]+({IDENT})(\([^)\n]*\))?([ \t]*)((?:[^\n\\]|\\\n|\\(?!\n))*)$"))], MULTILINE);
    let wrapped_re = cs(r"(do[ \t\\\n]*\{)(.*)(\}[ \t\\\n]*while[ \t\\\n]*\([ \t\\\n]*0[ \t\\\n]*\))[ \t]*$");
    let mut found = vec![];
    for m in finditer(&line, source, 0, source.len()) {
        let name = source[m[2].unwrap()..m[3].unwrap()].to_vec();
        let (ts, te) = (m[8].unwrap(), m[9].unwrap());
        let text = &source[ts..te];
        let define = (m[0].unwrap(), m[1].unwrap());
        if let Some(w) = fullmatch(&[&wrapped_re], DOTALL, text) {
            found.push(Macro { name, wrapped: true, define, body: text[w[4].unwrap()..w[5].unwrap()].to_vec(),
                open: (ts + w[2].unwrap(), ts + w[3].unwrap()), close: (ts + w[6].unwrap(), ts + w[7].unwrap()) });
            continue;
        }
        let stripped = strip(text);
        if stripped.first() == Some(&'{') && stripped.last() == Some(&'}') && close(stripped, 0, '{', '}') == Some(stripped.len()) {
            found.push(Macro { name, wrapped: false, define, body: stripped[1..stripped.len() - 1].to_vec(), open: (0, 0), close: (0, 0) });
        }
    }
    found
}

/// Whether `before` ends in a `case`, `default` or plain label's colon (not a `?:` one): a statement starts there.
fn after_label(before: &[char]) -> bool {
    let start = before[..before.len() - 1].iter().rposition(|&c| ";{}".contains(c)).map_or(0, |p| p + 1);
    let text = strip(&before[start..]);
    re(r"^(?:case\b[^?]*|default\s*|[A-Za-z_]\w*\s*):$").match_at(text, 0).is_some()
}

/// `uses(clean, name, definition)`: `None` when any use is part of something larger.
pub fn uses(clean: &[char], name: &[char], definition: (usize, usize)) -> Option<Vec<(usize, usize)>> {
    let mut found = vec![];
    let args = re(r"\s*\(");
    let tail_re = re(r"[ \t\\\n]*;");
    let else_re = re(r"[ \t\\\n]*;\s*else\b");
    for hit in finditer(&re(&format!(r"\b{}\b", g(&escape(name)))), clean, 0, clean.len()) {
        let (s, e) = (hit[0].unwrap(), hit[1].unwrap());
        if definition.0 <= s && s < definition.1 { continue; }
        let before = rstrip(&clean[..s]);
        match before.last() { Some(c) if ";{}\\".contains(*c) => {} Some(':') if after_label(before) => {} _ => return None }
        let arguments = args.match_at(slice(clean, e, clean.len()), 0);
        let closing = arguments.and_then(|a| close(clean, e + a[1].unwrap() - 1, '(', ')'));
        let tail = closing.and_then(|c| tail_re.match_at(slice(clean, c, clean.len()), 0));
        match (closing, tail) {
            (Some(c), Some(t)) if else_re.match_at(slice(clean, c, clean.len()), 0).is_none() => found.push((s, c + t[1].unwrap())),
            _ => return None,
        }
    }
    Some(found)
}

fn usable(body: &[char]) -> bool {
    re(r"\b(?:break|continue|goto|case|default)\b").search(&blank(body), 0).is_none()
}

fn unwrap_variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let clean = blank(source);
    let part = view(source, name);
    let mut macro_edits: Vec<Vec<Edit>> = vec![];
    for m in macros(source) {
        if m.wrapped && usable(&m.body) && uses(&clean, &m.name, m.define).is_some() {
            macro_edits.push(vec![(m.open.0, m.open.1, cs("{")), (m.close.0, m.close.1, cs("}"))]);
        }
    }
    let family = cs("macro_one_shot_unwrap");
    let mut out: Vec<(Text, Text)> = macro_edits.iter().take(6).map(|s| (family.clone(), edit(source, s))).collect();
    let mut body_edits: Vec<Vec<Edit>> = vec![];
    if let Some(p) = &part {
        let region = slice(&p.clean, p.opening, p.end);
        for w in finditer(&re(r"\bdo\s*\{"), region, 0, region.len()) {
            let opening = p.opening + w[1].unwrap() - 1;
            let end = close(&p.clean, opening, '{', '}');
            let tail = end.and_then(|e| re(r"\s*while\s*\(\s*0\s*\)\s*;").match_at(slice(&p.clean, e, p.clean.len()), 0));
            if let (Some(e), Some(t)) = (end, tail) {
                if usable(slice(&p.clean, opening + 1, e - 1)) {
                    body_edits.push(vec![(p.opening + w[0].unwrap(), opening, vec![]), (e, e + t[1].unwrap(), vec![])]);
                }
            }
        }
    }
    let together: Vec<Edit> = macro_edits.iter().flatten().cloned().collect();
    let inside: Vec<Edit> = body_edits.iter().flatten().cloned().collect();
    if macro_edits.len() > 1 { out.push((family.clone(), edit(source, &together))); }
    if body_edits.len() > 1 { out.push((family.clone(), edit(source, &inside))); }
    if !macro_edits.is_empty() && !body_edits.is_empty() {
        out.push((family.clone(), edit(source, &[&together[..], &inside[..]].concat())));
    }
    let mut unique: Vec<(Text, Text)> = vec![];
    for o in out { if !unique.contains(&o) { unique.push(o); } }
    unique
}

fn rewrap_variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = blank(source);
    let mut sites: Vec<(usize, usize)> = vec![];
    let do_open = re(r"\bdo\s*\{\s*$");
    for m in macros(source) {
        if m.wrapped || !usable(&m.body) { continue; }
        let Some(found) = uses(&clean, &m.name, m.define) else { continue };
        for (a, b) in found {
            if part.opening < a && a < part.end && do_open.search(&clean[..a], 0).is_none() { sites.push((a, b)); }
        }
    }
    sites.sort();
    sites.dedup();
    sites.truncate(SITES);
    let mut out = vec![];
    let wrap = |chosen: &[(usize, usize)]| -> Text {
        let edits: Vec<Edit> = chosen.iter().map(|&(a, b)| (a, b, cs(&format!("do {{ {} }} while (0);", g(&source[a..b]))))).collect();
        edit(source, &edits)
    };
    for i in 0..sites.len() { out.push((cs("macro_one_shot_rewrap"), wrap(&sites[i..i + 1]))); }
    for i in 0..sites.len() {
        for j in i + 1..sites.len() { out.push((cs("macro_one_shot_rewrap"), wrap(&[sites[i], sites[j]]))); }
    }
    out.truncate(LIMIT);
    out
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], _header: &[char]) -> Vec<(Text, Text)> {
    let mut v = unwrap_variants(source, name);
    v.extend(rewrap_variants(source, name));
    v
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "macro_scope_weight.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_use_after_a_case_label_is_a_statement() {
        let source = "#define PUTC(c) do { if (--n == 0) flush(c); else *p++ = (c); } while (0)\nvoid f(s32 c) {\n    switch (c) {\n    case 1:\n        PUTC(c);\n        break;\n    default:\n        PUTC(c);\n    }\n}\n";
        let out = variants(&cs(source), &cs("f"), &[]);
        assert!(out.iter().any(|(f, t)| g(f) == "macro_one_shot_unwrap" && g(t).starts_with("#define PUTC(c) { if")), "{}", out.len());
        // a `?:` colon is not a boundary
        let ternary = source.replace("    default:\n        PUTC(c);", "    default:\n        x = c ? 1 : PUTC(c);");
        assert!(variants(&cs(&ternary), &cs("f"), &[]).iter().all(|(f, _)| g(f) != "macro_one_shot_unwrap"));
    }
}
