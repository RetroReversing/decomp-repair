//! compound_update_local.py: a global's or field's compound update written through a local updated in its own statement.
//! `variants(source, name, header, arch)`: `arch` `None` is Python's `None`. Answers `Err(Ni)` where a sibling hands back
//! (`fields`, `brace_pairs`, `statements` outside their domain).
use super::arm_block_support::{brace_pairs, statements};
use super::compiler_shape_repairs::fields;
use super::csource::{blank, strip};
use super::integer_abi::scalar;
use super::integer_repair_support::{edit, view, View};
use super::pattern_repairs::{finditer, group, re, re_m, slice, Edit};
use super::{cs, escape, rx};
use crate::pyre::{Regex, DOTALL};
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;
pub struct Ni;

const FAMILY: &str = "compound_update_local";
const LIMIT: usize = 24;
const IDENT: &str = r"[A-Za-z_]\w*";
const OPS: &str = r"(?:<<|>>|[-+|&^*])";
const TYPE: &str = r"(?:(?:unsigned|signed)\s+)?[A-Za-z_]\w*";
const STATEMENT_WORDS: [&str; 12] = ["return", "goto", "break", "continue", "case", "default", "if", "else", "do", "while", "for", "switch"];
const KNOWN: [&str; 21] = [
    "s8", "u8", "s16", "u16", "s32", "u32", "char", "short", "int", "long", "unsigned char", "unsigned short", "unsigned int",
    "unsigned long", "signed char", "signed short", "signed int", "unsigned", "signed", "", "",
];

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `' '.join(text.split())`.
fn squash(t: &[char]) -> Text {
    let mut out = vec![];
    for w in t.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.extend_from_slice(w);
    }
    out
}

/// `re.fullmatch(pattern, text, flags)` with the regex, so named groups can be read.
fn full(pattern: &str, flags: u32, t: &[char]) -> Option<(Regex, Vec<Option<usize>>)> {
    let wrapped = cs(&format!(r"(?:{pattern})\Z"));
    let r = rx(&[&wrapped], flags);
    let m = r.match_at(t, 0)?;
    Some((r, m))
}

fn named(r: &Regex, t: &[char], m: &[Option<usize>], n: &str) -> Text {
    let k = r.names[n];
    t[m[2 * k].unwrap()..m[2 * k + 1].unwrap()].to_vec()
}

fn side_effect_free(text: &[char]) -> bool {
    if re(r"\+\+|--|,|[;{}?]|(?<![=!<>])=(?!=)").search(text, 0).is_some() {
        return false;
    }
    let sizeof = cs("sizeof");
    re(&format!(r"\b({IDENT})\s*\(")).find_all(text).iter().all(|h| group(text, h, 1) == &sizeof[..])
}

fn top_level(text: &[char]) -> Text {
    let (mut out, mut depth) = (vec![], 0i64);
    for &c in text {
        let mut c = c;
        if c == '(' || c == '[' {
            depth += 1;
        } else if c == ')' || c == ']' {
            depth -= 1;
            c = ' ';
        }
        out.push(if depth == 0 { c } else { ' ' });
    }
    out
}

fn integer(spelling: &[char], context: &[char], arch: Option<&[char]>) -> Option<Text> {
    let sp = squash(spelling);
    if scalar(&sp, context, arch, &[]).is_some() || KNOWN.iter().any(|k| !k.is_empty() && cs(k) == sp) {
        Some(sp)
    } else {
        None
    }
}

fn signature(part: &View) -> Text {
    let head = &part.clean[..part.opening];
    let from = head.iter().rposition(|&c| c == '(').map_or(0, |i| i + 1);
    head[from..].to_vec()
}

fn is_local(part: &View, ident: &[char]) -> bool {
    let mut text = signature(part);
    text.push(';');
    text.extend_from_slice(part.body());
    // A name after a comma counts too: `s32 r0, g0, b0, b;` declares `b`. Missed, the family took a local for a global
    // and typed its temporary from a header struct's `u8 b;` member, so `b += db` went through a byte. A call argument
    // after a comma (`f(a, b, c)`) may also read as local: that only declines, which is safe.
    re(&format!(r"[\w*]\s*\b{}\s*(?=[;=,)\[])", esc(ident))).search(&text, 0).is_some()
        || re(&format!(r",\s*\b{}\s*(?=[;=,\[])", esc(ident))).search(&text, 0).is_some()
}

fn extern_(context: &[char], ident: &[char]) -> Option<(Text, bool)> {
    let pat = re_m(&format!(r"^\s*(?:extern\s+|static\s+)?({TYPE})\s+{}\s*(\[[^\]]*\])?\s*(?:=[^;]*)?;", esc(ident)));
    let mut found: Vec<(Text, bool)> = vec![];
    for hit in pat.find_all(context) {
        let item = (squash(group(context, &hit, 1)), hit[4].is_some());
        if !found.contains(&item) {
            found.push(item);
        }
    }
    if found.len() == 1 { found.pop() } else { None }
}

fn type_of(part: &View, lvalue: &[char], header: &[char], arch: Option<&[char]>) -> Result<Option<Text>, Ni> {
    let mut context = blank(header);
    context.push('\n');
    context.extend_from_slice(&part.clean[..part.opening]);
    let text = squash(lvalue);
    if text.first() == Some(&'*') {
        let cast = re(&format!(r"\*\s*\(\s*\(?\s*({TYPE})\s*\*\s*\)")).match_at(&text, 0);
        return Ok(cast.and_then(|c| integer(group(&text, &c, 1), &context, arch)));
    }
    if let Some((r, m)) = full(&format!(r"({IDENT})\s*(\.|->)\s*({IDENT})"), 0, &text) {
        let base = group(&text, &m, 1).to_vec();
        let mut records: BTreeSet<Text> = BTreeSet::new();
        if group(&text, &m, 2) == &['.'][..] {
            if is_local(part, &base) {
                return Ok(None);
            }
            let p = re_m(&format!(r"^\s*(?:extern\s+)?({IDENT})\s+{}\s*;", esc(&base)));
            for hit in p.find_all(&context) {
                records.insert(group(&context, &hit, 1).to_vec());
            }
        } else {
            let mut sig = signature(part);
            sig.push(';');
            sig.extend_from_slice(part.body());
            let p = re(&format!(r"\b({IDENT})\s*\*\s*{}\s*(?=[;=,)])", esc(&base)));
            for hit in p.find_all(&sig) {
                records.insert(group(&sig, &hit, 1).to_vec());
            }
        }
        let _ = r;
        if records.len() != 1 {
            return Ok(None);
        }
        let record = records.into_iter().next().unwrap();
        let field = group(&text, &m, 3).to_vec();
        let all = fields(&context).ok_or(Ni)?;
        let types: BTreeSet<Text> = all.into_iter().filter(|(n, _, f, _)| *n == record && *f == field).map(|(_, t, _, _)| t).collect();
        if types.len() != 1 {
            return Ok(None);
        }
        return Ok(integer(types.iter().next().unwrap(), &context, arch));
    }
    if let Some((_, m)) = full(&format!(r"({IDENT})\s*\[([^\[\]]+)\]"), 0, &text) {
        let base = group(&text, &m, 1);
        let declared = if is_local(part, base) { None } else { extern_(&context, base) };
        return Ok(match declared {
            Some((t, true)) => integer(&t, &context, arch),
            _ => None,
        });
    }
    if full(IDENT, 0, &text).is_some() && !is_local(part, &text) {
        return Ok(match extern_(&context, &text) {
            Some((t, false)) => integer(&t, &context, arch),
            _ => None,
        });
    }
    Ok(None)
}

struct Site {
    start: usize,
    end: usize,
    lv: Text,
    op: Text,
    e: Text,
    typ: Text,
}

fn sites(part: &View, header: &[char], arch: Option<&[char]>) -> Result<Vec<Site>, Ni> {
    let clean = &part.clean;
    let pairs = brace_pairs(clean, part.opening as isize, part.end as isize).ok_or(Ni)?;
    let Some(mut pairs) = pairs else { return Ok(vec![]) };
    if pairs.is_empty() {
        return Ok(vec![]);
    }
    pairs.sort();
    let word = re(IDENT);
    let mut found = vec![];
    for (open, closing) in pairs {
        for (start, end) in statements(clean, open as isize + 1, closing as isize).ok_or(Ni)? {
            let text = strip(slice(clean, start, end)).to_vec();
            if let Some(w) = word.match_at(&text, 0) {
                if STATEMENT_WORDS.iter().any(|k| cs(k) == text[..w[1].unwrap()]) {
                    continue;
                }
            }
            let (lv, op, e);
            if let Some((r, m)) = full(&format!(r"(?P<lv>[^;{{}}=]+?)\s*(?P<op>{OPS})=\s*(?P<e>[^;{{}}]+?)\s*;"), DOTALL, &text) {
                lv = named(&r, &text, &m, "lv");
                op = named(&r, &text, &m, "op");
                e = named(&r, &text, &m, "e");
            } else if let Some((r, m)) =
                full(r"(?P<lv>[^;{}=]+?)\s*=(?!=)\s*(?P<lv2>[^;{}=]+?)\s*(?P<op>[-+])\s*(?P<e>[^;{}]+?)\s*;", DOTALL, &text)
            {
                if squash(&named(&r, &text, &m, "lv")) != squash(&named(&r, &text, &m, "lv2")) {
                    continue;
                }
                e = named(&r, &text, &m, "e");
                if re(r"[-+|&^<>]").search(&top_level(&e), 0).is_some() {
                    continue;
                }
                lv = named(&r, &text, &m, "lv");
                op = named(&r, &text, &m, "op");
            } else {
                continue;
            }
            let (lv, e) = (strip(&lv).to_vec(), strip(&e).to_vec());
            if !(side_effect_free(&lv) && side_effect_free(&e)) {
                continue;
            }
            if let Some(typ) = type_of(part, &lv, header, arch)? {
                found.push(Site { start, end, lv, op, e, typ });
            }
        }
    }
    Ok(found)
}

fn declaration_places(part: &View, source: &[char]) -> Result<(Vec<usize>, Text), Ni> {
    let clean = &part.clean;
    let declaration = format!(
        r"(?:(?:static|register|unsigned|signed|const|struct|union)\s+)*{IDENT}[\s*]+{IDENT}(?:\s*\[[^;\]]*\])?\s*(?:=[^;]*)?;"
    );
    let word = re(IDENT);
    let mut last = None;
    for (start, end) in statements(clean, part.opening as isize + 1, part.end as isize - 1).ok_or(Ni)? {
        let text = strip(slice(clean, start, end)).to_vec();
        let Some(w) = word.match_at(&text, 0) else { break };
        if STATEMENT_WORDS.iter().any(|k| cs(k) == text[..w[1].unwrap()]) || full(&declaration, 0, &text).is_none() {
            break;
        }
        last = Some(end);
    }
    let first_line = (part.opening..clean.len()).find(|&i| clean[i] == '\n').map_or(0, |i| i + 1);
    let tail = &source[first_line.min(source.len())..];
    let n = tail.iter().take_while(|&&c| c == ' ' || c == '\t').count();
    let indent = if n == 0 { cs("    ") } else { tail[..n].to_vec() };
    let mut places = vec![];
    if let Some(l) = last {
        let line_end = (l..clean.len()).find(|&i| clean[i] == '\n');
        places.push(line_end.map_or(l, |i| i + 1));
    }
    places.push(first_line);
    Ok((places, indent))
}

pub fn variants(source: &[char], name: &[char], header: &[char], arch: Option<&[char]>) -> Result<Vec<(String, Text)>, Ni> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    if strip(part.body()).is_empty() {
        return Ok(vec![]);
    }
    let found = sites(&part, header, arch)?;
    if found.is_empty() {
        return Ok(vec![]);
    }
    let mut names: Vec<Text> = vec![];
    for number in 1..=found.len() {
        let fresh = cs(&format!("upd{number}"));
        let p = re(&format!(r"\b{}\b", esc(&fresh)));
        if p.search(&part.clean, 0).is_some() || p.search(header, 0).is_some() {
            return Ok(vec![]);
        }
        names.push(fresh);
    }
    let (places, indent) = declaration_places(&part, source)?;
    let steps = |site: &Site, local: &[char]| -> Edit {
        let line = source[..site.start].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
        let lead = &source[line..site.start];
        let own: Text = if strip(lead).is_empty() {
            let n = lead.iter().take_while(|&&c| c == ' ' || c == '\t').count();
            lead[..n].to_vec()
        } else {
            indent.clone()
        };
        let o: String = own.iter().collect();
        let (l, lv, op, e) = (local.iter().collect::<String>(), site.lv.iter().collect::<String>(), site.op.iter().collect::<String>(), site.e.iter().collect::<String>());
        (site.start, site.end, cs(&format!("{l} = {lv};\n{o}{l} {op}= {e};\n{o}{lv} = {l};")))
    };
    let decl = |site: &Site, local: &[char], place: usize| -> Edit {
        let mut line = indent.clone();
        line.extend(&site.typ);
        line.push(' ');
        line.extend_from_slice(local);
        line.extend(cs(";\n"));
        (place, place, line)
    };
    let mut out: Vec<(String, Text)> = vec![];
    for (number, site) in found.iter().enumerate() {
        for &place in &places {
            let result = edit(source, &[steps(site, &names[number]), decl(site, &names[number], place)]);
            let item = (FAMILY.to_string(), result.clone());
            if result != source && !out.contains(&item) {
                out.push(item);
            }
        }
    }
    if found.len() > 1 {
        let mut edits: Vec<Edit> = found.iter().enumerate().map(|(n, s)| steps(s, &names[n])).collect();
        edits.extend(found.iter().enumerate().map(|(n, s)| decl(s, &names[n], places[0])));
        let result = edit(source, &edits);
        let item = (FAMILY.to_string(), result.clone());
        if result != source && !out.contains(&item) {
            out.push(item);
        }
    }
    out.truncate(LIMIT);
    let _ = (finditer as fn(&Regex, &[char], usize, usize) -> Vec<Vec<Option<usize>>>);
    Ok(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "compound_update_local.variants" => {
            let arch = if a[3] == "none" { None } else { Some(text(a[3])) };
            match variants(&text(a[0]), &text(a[1]), &text(a[2]), arch.as_deref()) {
                Ok(r) => Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
                Err(Ni) => Some("ni".to_string()),
            }
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_local_declared_in_a_list_is_never_taken_for_a_global() {
        let header = cs("typedef struct {\n    u8 r;\n    u8 g;\n    u8 b;\n} Colour;\n");
        let source = cs("void f(s32 n, s32 d) {\n    s32 r0, g0, b0, b;\n\n    b = n << 8;\n    b += d;\n    out(b);\n}\n");
        let kids = variants(&source, &cs("f"), &header, None).ok().unwrap_or_default();
        assert!(kids.iter().all(|(_, t)| !t.iter().collect::<String>().contains("u8 upd")), "{kids:?}");
    }
}
