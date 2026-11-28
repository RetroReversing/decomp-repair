//! repeated_block_scratch_reuse.py: per-block locals of repeated straight-line blocks written as one scratch variable per role.
//! `None` (keep the Python): never (the cases where Python would raise cannot be reached from `variants`).
use super::{cs, escape, rx};
use crate::modules::csource::{blank, find, strip, sub};
use crate::pyre::Regex;
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;
const MAX_ROLES: usize = 6;
const IDENT: &str = r"[A-Za-z_]\w*";
const SCALAR: &str = r"(?:f32|f64|float|double|s8|u8|s16|u16|s32|u32|s64|u64|char|short|int|long|unsigned\s+(?:char|short|int|long)|signed\s+(?:char|short|int|long))";

fn re(p: &str) -> Regex {
    rx(&[&cs(p)], 0)
}
fn join(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}
fn sl(t: &[char], a: usize, b: usize) -> &[char] {
    let (a, b) = (a.min(t.len()), b.min(t.len()));
    if a >= b { &t[0..0] } else { &t[a..b] }
}
fn g<'a>(t: &'a [char], c: &[Option<usize>], n: usize) -> &'a [char] {
    &t[c[2 * n].unwrap()..c[2 * n + 1].unwrap()]
}
fn find_from(t: &[char], ch: char, a: usize, b: usize) -> Option<usize> {
    (a..b.min(t.len())).find(|&i| t[i] == ch)
}
fn pat(parts: &[&[char]]) -> Regex {
    rx(parts, 0)
}
/// `re.sub(r'\s+', ' ', t)`.
fn squash(t: &[char]) -> Text {
    let mut out = vec![];
    let mut i = 0;
    while i < t.len() {
        if py_isspace(t[i]) {
            while i < t.len() && py_isspace(t[i]) {
                i += 1;
            }
            out.push(' ');
        } else {
            out.push(t[i]);
            i += 1;
        }
    }
    out
}

pub type Body = (Text, usize, usize, usize);

/// `_function(source, name)`: (clean, offset of the body's `{`, end of the function, start of the function).
pub fn function(source: &[char], name: &[char]) -> Option<Body> {
    let span = find(source, name)?;
    let clean = blank(source);
    let head = pat(&[&cs(r"\b"), &escape(name), &cs(r"\s*\([^{};]*\)\s*\{")]).search(sl(&clean, span.0, span.1), 0)?;
    Some((clean, span.0 + head[1].unwrap() - 1, span.1, span.0))
}

pub type Decl = (Text, Vec<Text>, (usize, usize));

/// `_declared(clean, opening, end)`.
pub fn declared(clean: &[char], opening: usize, end: usize) -> Vec<Decl> {
    let decl = re(&format!(r"((?:{SCALAR})\b|{IDENT})[ \t]+([A-Za-z_*][^;{{}}]*);[ \t]*\n?"));
    let ident = re(&format!(r"^{IDENT}\Z"));
    let scalar = re(&format!(r"^{SCALAR}\Z"));
    let limited = &clean[..end.min(clean.len())];
    let not_a_type = ["return", "goto", "else", "case", "break", "continue", "default", "sizeof"];
    let mut found = vec![];
    let mut position = opening + 1;
    loop {
        let mut start = position;
        while start < end && py_isspace(clean[start]) {
            start += 1;
        }
        let Some(m) = decl.match_at(limited, start) else { return found };
        let ty = g(limited, &m, 1);
        let first: String = ty.split(|&c| py_isspace(c)).find(|w| !w.is_empty()).unwrap_or(&[]).iter().collect();
        let rest = g(limited, &m, 2);
        let lead: Text = rest.iter().skip_while(|&&c| py_isspace(c)).copied().collect();
        if not_a_type.contains(&first.as_str()) || lead.first() == Some(&'=') || lead.first() == Some(&'(') {
            return found;
        }
        let names: Vec<Text> = rest.split(|&c| c == ',').map(|n| strip(n).to_vec()).collect();
        let normal = squash(ty);
        let plain = names.iter().all(|n| ident.search(n, 0).is_some()) && scalar.search(&normal, 0).is_some();
        found.push((normal, if plain { names } else { vec![] }, (m[0].unwrap(), m[1].unwrap())));
        position = m[1].unwrap();
    }
}

/// `_mentions(clean, name, start, end)`.
pub fn mentions(clean: &[char], name: &[char], start: usize, end: usize) -> Vec<usize> {
    let part = sl(clean, start, end);
    let word = pat(&[&cs(r"(?<![\w.>])"), &escape(name), &cs(r"\b")]);
    let colon = re(r"\s*:(?!:)");
    word.find_all(part)
        .into_iter()
        .filter(|m| colon.match_at(sl(clean, start + m[1].unwrap(), end), 0).is_none())
        .map(|m| start + m[0].unwrap())
        .collect()
}

/// `_begins_assignment(clean, name, at, end)`.
fn begins_assignment(clean: &[char], name: &[char], at: usize, end: usize) -> bool {
    let before = sl(clean, at.saturating_sub(60), at);
    if re(r"(?:^|[;{}])\s*$").search(before, 0).is_none() {
        return false;
    }
    let tail = sl(clean, at + name.len(), end);
    let Some(assign) = re(r"\s*=(?!=)").match_at(tail, 0) else { return false };
    let Some(semi) = tail.iter().position(|&c| c == ';') else { return false };
    pat(&[&cs(r"(?<![\w.>])"), &escape(name), &cs(r"\b")]).search(sl(tail, assign[1].unwrap(), semi), 0).is_none()
}

type Role = (Text, Text, Vec<Text>);

/// `_roles(clean, start, opening, end, declared)`.
fn roles(clean: &[char], start: usize, end: usize, decls: &[Decl]) -> Vec<Role> {
    if decls.is_empty() || re(r"\b(?:for|while|do|goto|switch|volatile)\b").search(sl(clean, start, end), 0).is_some() {
        return vec![];
    }
    let first = decls[decls.len() - 1].2 .1;
    let mut types: Vec<(Text, Text)> = vec![];
    for (kind, names, _) in decls {
        for name in names {
            match types.iter_mut().find(|(n, _)| n == name) {
                Some(p) => p.1 = kind.clone(),
                None => types.push((name.clone(), kind.clone())),
            }
        }
    }
    let suffix = re(r"(?:_?\d+|[xyzXYZ])$");
    let mut groups: Vec<((Text, Text), Vec<Text>)> = vec![];
    for (name, kind) in &types {
        let stripped = sub(&suffix, name, &[]);
        let stem = if stripped.is_empty() { name.clone() } else { stripped };
        match groups.iter_mut().find(|(k, _)| k.0 == *kind && k.1 == stem) {
            Some(p) => p.1.push(name.clone()),
            None => groups.push(((kind.clone(), stem), vec![name.clone()])),
        }
    }
    let mut found: Vec<(usize, Text, Text, Vec<Text>)> = vec![];
    for ((kind, stem), names) in groups {
        if names.len() < 2 {
            continue;
        }
        let mut spans: Vec<(usize, usize, Text)> = vec![];
        let mut ok = true;
        for name in &names {
            let hits = mentions(clean, name, first, end);
            if hits.is_empty() || !begins_assignment(clean, name, hits[0], end) {
                ok = false;
                break;
            }
            spans.push((hits[0], hits[hits.len() - 1], name.clone()));
        }
        if ok {
            spans.sort();
            if (0..spans.len() - 1).all(|i| spans[i].1 < spans[i + 1].0) {
                found.push((spans[0].0, kind, stem, spans.into_iter().map(|s| s.2).collect()));
            }
        }
    }
    found.sort();
    found.into_iter().map(|r| (r.1, r.2, r.3)).collect()
}

/// `_apply(source, edits)`: each edit is (start, stop, text), applied last to first.
fn apply(source: &[char], mut edits: Vec<(usize, usize, Text)>) -> Text {
    edits.sort();
    let mut source = source.to_vec();
    for (start, stop, text) in edits.into_iter().rev() {
        source = join(&[&source[..start], &text, &source[stop.min(source.len()).max(start)..]]);
    }
    source
}

fn comma_list(names: &[Text]) -> Text {
    let mut out = vec![];
    for (i, n) in names.iter().enumerate() {
        if i > 0 {
            out.extend(cs(", "));
        }
        out.extend_from_slice(n);
    }
    out
}

fn declaration_text(kind: &[char], kept: &[Text]) -> Text {
    if kept.is_empty() { vec![] } else { join(&[kind, &cs(" "), &comma_list(kept), &cs(";\n")]) }
}

/// `_merged(source, name, chosen)`: `source` with each role in `chosen` written as one variable, or `None`.
fn merged(source: &[char], name: &[char], chosen: &[Role]) -> Option<Text> {
    let (clean, opening, end, _) = function(source, name)?;
    let decls = declared(&clean, opening, end);
    let mut used: BTreeSet<Text> = re(IDENT).find_all(sl(&clean, opening, end)).iter().map(|m| clean[opening + m[0].unwrap()..opening + m[1].unwrap()].to_vec()).collect();
    let mut rename: Vec<(Text, Text)> = vec![];
    for (_, stem, members) in chosen {
        let survivor = if members.contains(stem) || !used.contains(stem) { stem.clone() } else { members[0].clone() };
        used.insert(survivor.clone());
        for m in members {
            match rename.iter_mut().find(|(k, _)| k == m) {
                Some(p) => p.1 = survivor.clone(),
                None => rename.push((m.clone(), survivor.clone())),
            }
        }
    }
    let mut edits = vec![];
    let mut seen: BTreeSet<Text> = BTreeSet::new();
    for (kind, names, (start, stop)) in &decls {
        if names.is_empty() {
            continue;
        }
        let mut kept = vec![];
        for n in names {
            let target = rename.iter().find(|(k, _)| k == n).map_or(n.clone(), |p| p.1.clone());
            if seen.insert(target.clone()) {
                kept.push(target);
            }
        }
        edits.push((*start, *stop, declaration_text(kind, &kept)));
    }
    for (member, survivor) in &rename {
        if member != survivor {
            let from = decls.last()?.2 .1;
            for at in mentions(&clean, member, from, end) {
                edits.push((at, at + member.len(), survivor.clone()));
            }
        }
    }
    Some(apply(source, edits))
}

pub fn statements(clean: &[char], start: usize, end: usize) -> Vec<(usize, usize)> {
    let mut spans = vec![];
    let mut position = start;
    while let Some(stop) = find_from(clean, ';', position, end) {
        spans.push((position, stop + 1));
        position = stop + 1;
    }
    spans
}

fn named(t: &[char]) -> BTreeSet<Text> {
    let r = re(&format!(r"(?<![\w.>]){IDENT}"));
    r.find_all(t).iter().map(|m| t[m[0].unwrap()..m[1].unwrap()].to_vec()).collect()
}

/// `_direct_one(source, name)`.
fn direct_one(source: &[char], name: &[char]) -> Option<Text> {
    let (clean, opening, end, _) = function(source, name)?;
    let decls = declared(&clean, opening, end);
    if decls.is_empty() {
        return None;
    }
    let stmts = statements(&clean, decls[decls.len() - 1].2 .1, end.saturating_sub(1));
    let text: Vec<&[char]> = stmts.iter().map(|&(a, b)| sl(&clean, a, b)).collect();
    for (_, names, _) in &decls {
        for local in names {
            let le = escape(local);
            let set_re = pat(&[&cs(r"\s*"), &le, &cs(r"\s*=(?!=)")]);
            let store_re = pat(&[&cs(r"^\s*[^=;]*(?:->|\[)[^=;]*=\s*"), &le, &cs(r"\s*;\Z")]);
            let sets: Vec<usize> = (0..text.len()).filter(|&i| set_re.match_at(text[i], 0).is_some()).collect();
            let stores: Vec<usize> = (0..text.len()).filter(|&i| store_re.search(text[i], 0).is_some()).collect();
            if sets.len() != 1 || stores.len() != 1 || stores[0] < sets[0] {
                continue;
            }
            let vm = pat(&[&cs(r"\s*"), &le, &cs(r"\s*=\s*([^;]*);")]).match_at(text[sets[0]], 0)?;
            let value = strip(g(text[sets[0]], &vm, 1)).to_vec();
            if re(&format!(r"{IDENT}\s*\(|=|\+\+|--")).search(&value, 0).is_some() {
                continue;
            }
            let lm = pat(&[&cs(r"^\s*([^=;]*?)\s*=\s*"), &le, &cs(r"\s*;\Z")]).search(text[stores[0]], 0)?;
            let lhs = g(text[stores[0]], &lm, 1).to_vec();
            let reads: Vec<usize> = (0..text.len())
                .filter(|&i| i != sets[0] && i != stores[0] && !mentions(text[i], local, 0, text[i].len()).is_empty())
                .collect();
            if reads.iter().any(|&i| i < sets[0]) {
                continue;
            }
            let used = named(&value);
            let top = reads.iter().copied().max().unwrap_or(sets[0]).max(sets[0]);
            let guarded: BTreeSet<Text> = if reads.is_empty() { BTreeSet::new() } else { used };
            let assigns = |u: &Text, i: usize| pat(&[&cs(r"\s*"), &escape(u), &cs(r"\s*=(?!=)")]).match_at(text[i], 0).is_some();
            if guarded.iter().any(|u| (sets[0] + 1..top + 1).any(|i| i != stores[0] && assigns(u, i))) {
                continue;
            }
            if named(&lhs).iter().any(|u| (sets[0]..stores[0]).any(|i| assigns(u, i))) {
                continue;
            }
            let wrapped = if re(r"^[\w.]+\Z").search(&value, 0).is_some() { value.clone() } else { join(&[&cs("("), &value, &cs(")")]) };
            let (a, b) = stmts[sets[0]];
            let lead: Text = sl(source, a, b).iter().take_while(|&&c| py_isspace(c)).copied().collect();
            let mut edits = vec![(a, b, join(&[&lead, &lhs, &cs(" = "), &value, &cs(";")])), (stmts[stores[0]].0, stmts[stores[0]].1, vec![])];
            for &i in &reads {
                let (ra, rb) = stmts[i];
                for at in mentions(&clean, local, ra, rb) {
                    edits.push((at, at + local.len(), wrapped.clone()));
                }
            }
            for (kind, dn, (start, stop)) in &decls {
                if dn.contains(local) {
                    let kept: Vec<Text> = dn.iter().filter(|n| *n != local).cloned().collect();
                    edits.push((*start, *stop, declaration_text(kind, &kept)));
                }
            }
            let applied = apply(source, edits);
            return Some(sub(&re(r"\n[ \t]*\n(?=[ \t]*\S)"), &applied, &cs("\n")));
        }
    }
    None
}

/// `_direct(source, name)`.
fn direct(source: &[char], name: &[char]) -> Text {
    let mut source = source.to_vec();
    for _ in 0..64 {
        match direct_one(&source, name) {
            Some(step) if step != source => source = step,
            _ => break,
        }
    }
    source
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some((clean, opening, end, start)) = function(source, name) else { return Some(vec![]) };
    let found = roles(&clean, start, end, &declared(&clean, opening, end));
    if found.is_empty() {
        return Some(vec![]);
    }
    let mut out = vec![];
    if let Some(m) = merged(source, name, &found) {
        if !m.is_empty() && m != source {
            out.push((cs("repeated_block_scratch_reuse"), m.clone()));
            let d = direct(&m, name);
            if d != m {
                out.push((cs("repeated_block_scratch_reuse_direct"), d));
            }
        }
    }
    if found.len() > 1 {
        for role in found.iter().take(MAX_ROLES) {
            if let Some(one) = merged(source, name, std::slice::from_ref(role)) {
                if !one.is_empty() && one != source {
                    out.push((cs("repeated_block_scratch_reuse_role"), one));
                }
            }
        }
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "repeated_block_scratch_reuse.variants" => {
            let r = variants(&text(a[0]), &text(a[1]))?;
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
