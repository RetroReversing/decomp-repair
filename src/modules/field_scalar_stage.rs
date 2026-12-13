//! field_scalar_stage.py: vector fields kept in scalar locals (a local record's written fields staged, a pointer's repeated field reads cached).
use super::csource::{blank, find};
use super::pattern_repairs::close;
use super::wave3_m_util::{find_ch, join, strip, sub};
use super::{cs, rx};
use crate::pyre::Regex;

const FAMILY: &str = "field_scalar_stage";
const MAX_PAIRS: usize = 4;
const EARLY: [usize; 4] = [0, 1, 2, 3];
const DECL: &str = r"^[ \t]*(?:const[ \t]+)?[A-Za-z_]\w*(?:[ \t]+\w+)*[ \t]+\**[ \t]*\w+(?:\[\d+\])?(?:[ \t]*,[ \t]*\**[ \t]*\w+(?:\[\d+\])?)*[ \t]*;[ \t]*$";

type Text = Vec<char>;

fn re(p: &str) -> Regex { rx(&[&cs(p)], 0) }
fn t(s: &str) -> Text { cs(s) }
fn st(x: &[char]) -> String { x.iter().collect() }

/// `{record type: [float field names in order]}`, in first-insertion order (a repeated type keeps its place, takes the last fields).
type Structs = Vec<(String, Vec<String>)>;

fn lookup<'a, V>(m: &'a [(String, V)], k: &str) -> Option<&'a V> { m.iter().find(|(a, _)| a == k).map(|(_, v)| v) }

/// dict comprehension over names: duplicates keep their first position.
fn dedupe(v: &[String]) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for x in v { if !out.contains(x) { out.push(x.clone()); } }
    out
}

/// `_structs(source)`.
fn structs_of(source: &[char]) -> Structs {
    let mut found: Structs = vec![];
    let record = re(r"typedef\s+struct\s*\w*\s*\{([^{}]*)\}\s*(\w+)\s*;");
    let field = re(r"\b(f32|float)\s+([\w\s,]+);");
    let clean = blank(source);
    for m in record.find_all(&clean) {
        let body = &clean[m[2].unwrap()..m[3].unwrap()];
        let tname = st(&clean[m[4].unwrap()..m[5].unwrap()]);
        let mut fields: Vec<String> = vec![];
        let hits = field.find_all(body);
        for h in &hits {
            for n in st(&body[h[4].unwrap()..h[5].unwrap()]).split(',') {
                fields.push(st(strip(&t(n))));
            }
        }
        let leftover = sub(&re(r"\b(?:f32|float)\b|[\w\s,;]"), &[], body, 0);
        let words = re(r"\bf32\b|\bfloat\b").find_all(body).len();
        if !fields.is_empty() && leftover.is_empty() && words == hits.len() {
            match found.iter_mut().find(|(a, _)| *a == tname) {
                Some(e) => e.1 = fields,
                None => found.push((tname, fields)),
            }
        }
    }
    found
}

struct Split { params: Text, opening: usize, end: usize, decls: Vec<Text>, statements: Vec<Text> }

/// `_split(source, name)`.
fn split(source: &[char], name: &[char]) -> Option<Split> {
    let sp = find(source, name)?;
    let clean = blank(source);
    let paren = find_ch(&clean, '(', sp.0, sp.1)?;
    let opening = find_ch(&clean, '{', sp.0, sp.1)?;
    let end = close(&clean, opening, '{', '}')?;
    let shut = close(&clean, paren, '(', ')')?;
    if shut > opening { return None; }
    let inner = &source[opening + 1..end - 1];
    let ci = &clean[opening + 1..end - 1];
    if ci.contains(&'{') || ci.contains(&'}') { return None; }
    let lines: Vec<Text> = inner.split(|&c| c == '\n').map(|x| x.to_vec()).collect();
    let decl = re(DECL);
    let mut cut = 0;
    while cut < lines.len() && (strip(&lines[cut]).is_empty() || (decl.match_at(&lines[cut], 0).is_some() && !lines[cut].contains(&'='))) { cut += 1; }
    Some(Split { params: source[paren + 1..shut - 1].to_vec(), opening, end, decls: lines[..cut].to_vec(), statements: lines[cut..].to_vec() })
}

type Staged = Vec<(String, Vec<(String, String)>)>;

/// `_stage(...)`: (new statements, scalar names per record), or None.
fn stage(types: &[(String, String)], structs: &Structs, declared: &[String], statements: &[Text], chosen: Option<&[String]>) -> Option<(Vec<Text>, Staged)> {
    let mut staged: Staged = vec![];
    let joined = statements.join(&'\n');
    for record in declared {
        if let Some(c) = chosen { if !c.contains(record) { continue; } }
        let kind = lookup(types, record)?;
        let fields = dedupe(lookup(structs, kind)?);
        let mut bad = false;
        for f in &fields {
            let p = re(&format!(r"\s*{record}\.{f}\s*=(?!=)"));
            let n = statements.iter().filter(|s| p.match_at(s, 0).is_some()).count();
            if n != 1 { bad = true; }
        }
        if bad || re(&format!(r"(?&)\s*{record}\b")).search(&joined, 0).is_some() { continue; }
        staged.push((record.clone(), fields.iter().map(|f| (f.clone(), format!("{record}_{f}"))).collect()));
    }
    if staged.is_empty() { return None; }
    let mut result = vec![];
    for line in statements {
        let mut line = line.clone();
        for (record, names) in &staged {
            for (f, scalar) in names {
                let w = re(&format!(r"(\s*){record}\.{f}\s*=(?!=)\s*(.*);\s*$"));
                if let Some(m) = w.match_at(&line, 0) {
                    let g1 = line[m[2].unwrap()..m[3].unwrap()].to_vec();
                    let g2 = line[m[4].unwrap()..m[5].unwrap()].to_vec();
                    line = join(&[&g1, &t(scalar), &t(" = "), &g2, &t(";\n"), &g1, &t(&format!("{record}.{f} = {scalar};"))]);
                } else {
                    line = sub(&re(&format!(r"(?<![\w.>]){record}\.{f}\b(?!\s*=(?!=))")), &t(scalar), &line, 0);
                }
            }
        }
        result.push(line);
    }
    Some((result, staged))
}

type Cached = Vec<(String, Vec<(String, String)>)>;

/// `_cache(...)`: (new statements, {pointer: {field: scalar}}), or None.
fn cache(structs: &Structs, pointers: &[(String, String)], statements: &[Text], order: bool, volatile: bool, chosen: Option<&[String]>, early: usize) -> Option<(Vec<Text>, Cached)> {
    let mut cached: Vec<(String, String, Vec<String>)> = vec![];
    let mut first: Option<usize> = None;
    for (pointer, kind) in pointers {
        if let Some(c) = chosen { if !c.contains(pointer) { continue; } }
        let sfields = lookup(structs, kind)?;
        let read = |f: &str| -> usize {
            let p = re(&format!(r"(?<![\w.>]){pointer}->{f}\b(?!\s*=(?!=))"));
            statements.iter().map(|s| p.find_all(s).len()).sum()
        };
        let wp = re(&format!(r"(?<![\w.>]){pointer}->\w+\s*=(?!=)"));
        let writes: usize = statements.iter().map(|s| wp.find_all(s).len()).sum();
        let fields: Vec<String> = sfields.iter().filter(|f| read(f) >= 2).cloned().collect();
        if !fields.is_empty() && writes == 0 { cached.push((pointer.clone(), kind.clone(), fields)); }
    }
    if cached.is_empty() { return None; }
    let storeish = re(r"(?<![\w.>])\*\s*\w+\s*=(?!=)|\w+\s*->\s*\w+\s*=(?!=)|\w+\s*\[[^\]]*\]\s*=(?!=)|\b\w+\s*\(");
    let ifs = re(r"\s*if\s*\(");
    for (pointer, _, fields) in &cached {
        let pats: Vec<Regex> = fields.iter().map(|f| re(&format!(r"(?<![\w.>]){pointer}->{f}\b"))).collect();
        let uses: Vec<usize> = (0..statements.len()).filter(|&i| pats.iter().any(|p| p.search(&statements[i], 0).is_some())).collect();
        for i in 0..*uses.last()? {
            if storeish.search(&statements[i], 0).is_some() && ifs.match_at(&statements[i], 0).is_none() { return None; }
        }
        first = Some(first.map_or(uses[0], |f| f.min(uses[0])));
    }
    let first = first?;
    let mut names: Cached = vec![];
    let (mut loads, mut hoisted): (Vec<Text>, Vec<Text>) = (vec![], vec![]);
    for (pointer, kind, fields) in &cached {
        names.push((pointer.clone(), dedupe(fields).iter().map(|f| (f.clone(), format!("{pointer}_{f}"))).collect()));
        let seq: Vec<&String> = if order { fields.iter().rev().collect() } else { fields.iter().collect() };
        for f in seq {
            if volatile && f == fields.last().unwrap() {
                let load = t(&format!("    {pointer}_{f} = ((const volatile {kind} *){pointer})->{f};"));
                if early > 0 { hoisted.push(load) } else { loads.push(load) }
            } else {
                loads.push(t(&format!("    {pointer}_{f} = {pointer}->{f};")));
            }
        }
    }
    if early > 0 && (hoisted.is_empty() || first < early) { return None; }
    let mut result = vec![];
    for (i, line) in statements.iter().enumerate() {
        if early <= first && i == first - early && !hoisted.is_empty() { result.extend(hoisted.iter().cloned()); }
        if i == first { result.extend(loads.iter().cloned()); }
        let mut line = line.clone();
        for (pointer, fields) in &names {
            for (f, scalar) in fields {
                line = sub(&re(&format!(r"(?<![\w.>]){pointer}->{f}\b")), &t(scalar), &line, 0);
            }
        }
        result.push(line);
    }
    Some((result, names))
}

fn combos2(v: &[String]) -> Vec<Vec<String>> {
    let mut out = vec![];
    for i in 0..v.len() { for j in i + 1..v.len() { out.push(vec![v[i].clone(), v[j].clone()]); } }
    out
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let structs = structs_of(source);
    let sp = if structs.is_empty() { None } else { split(source, name) };
    let Some(Split { params, opening, end, decls, statements }) = sp else { return Some(vec![]) };
    let mut pointers: Vec<(String, String)> = vec![];
    let pm = re(r"\s*(?:const\s+)?(\w+)\s*\*\s*(\w+)\s*$");
    for piece in params.split(|&c| c == ',') {
        if let Some(h) = pm.match_at(piece, 0) {
            let k = st(&piece[h[2].unwrap()..h[3].unwrap()]);
            let p = st(&piece[h[4].unwrap()..h[5].unwrap()]);
            if lookup(&structs, &k).is_some() {
                match pointers.iter_mut().find(|(a, _)| *a == p) { Some(e) => e.1 = k, None => pointers.push((p, k)) }
            }
        }
    }
    let mut declared: Vec<String> = vec![];
    let mut types: Vec<(String, String)> = vec![];
    let dm = re(r"\s*(\w+)\s+(\w+(?:\s*,\s*\w+)*)\s*;");
    for line in &decls {
        if let Some(h) = dm.match_at(line, 0) {
            let k = st(&line[h[2].unwrap()..h[3].unwrap()]);
            if lookup(&structs, &k).is_some() {
                for v in st(&line[h[4].unwrap()..h[5].unwrap()]).split(',') {
                    let v = st(strip(&t(v)));
                    if !declared.contains(&v) { declared.push(v.clone()); }
                    match types.iter_mut().find(|(a, _)| *a == v) { Some(e) => e.1 = k.clone(), None => types.push((v, k.clone())) }
                }
            }
        }
    }
    let staged = if declared.is_empty() { None } else { stage(&types, &structs, &declared, &statements, None) };
    let records: Vec<String> = staged.as_ref().map_or(vec![], |s| s.1.iter().map(|(r, _)| r.clone()).collect());
    let mut subsets: Vec<Vec<String>> = vec![];
    if !records.is_empty() { subsets.push(records.clone()); }
    if records.len() > 1 { for r in &records { subsets.push(vec![r.clone()]); } }
    if records.len() > 2 { subsets.extend(combos2(&records).into_iter().take(MAX_PAIRS)); }
    let mut found: Vec<(Text, Text)> = vec![];
    let mut cacheable: Vec<String> = vec![];
    for (p, k) in &pointers {
        if cache(&structs, &[(p.clone(), k.clone())], &statements, false, false, None, 0).is_some() { cacheable.push(p.clone()); }
    }
    let mut psubs: Vec<Vec<String>> = cacheable.iter().map(|p| vec![p.clone()]).collect();
    if cacheable.len() > 1 { psubs.push(cacheable.clone()); }
    // (chosen, volatile, order, early)
    let mut caches: Vec<Option<(Vec<String>, bool, bool, usize)>> = vec![None];
    for s in &psubs { caches.push(Some((s.clone(), false, false, 0))); }
    for s in &psubs {
        for r in [false, true] {
            let ks: &[usize] = if !r { &[0] } else { &EARLY };
            for &k in ks { caches.push(Some((s.clone(), true, r, k))); }
        }
    }
    let mut chosens: Vec<Option<&Vec<String>>> = vec![None];
    chosens.extend(subsets.iter().map(Some));
    for chosen in &chosens {
        for c in &caches {
            let firsts: &[bool] = if chosen.is_some() && c.is_some() { &[false, true] } else { &[false] };
            for &cache_first in firsts {
                if chosen.is_none() && c.is_none() { continue; }
                let mut body = statements.clone();
                let mut groups: Vec<Vec<String>> = vec![];
                if let Some(ch) = chosen {
                    let (b, names) = stage(&types, &structs, &declared, &body, Some(ch))?;
                    body = b;
                    groups.push(names.iter().flat_map(|(_, n)| n.iter().map(|(_, s)| s.clone())).collect());
                }
                if let Some((ch, vol, ord, ear)) = c {
                    let Some((b, names)) = cache(&structs, &pointers, &body, *ord, *vol, Some(ch), *ear) else { continue };
                    body = b;
                    groups.push(names.iter().flat_map(|(_, n)| n.iter().map(|(_, s)| s.clone())).collect());
                }
                if cache_first { groups.reverse(); }
                let mut lines: Vec<Text> = decls.clone();
                for g in &groups { lines.push(t(&format!("    f32 {};", g.join(", ")))); }
                lines.extend(body);
                let joined = lines.join(&'\n');
                let candidate = join(&[&source[..opening + 1], &joined, &source[end - 1..]]);
                let fam = t(FAMILY);
                if candidate != source && !found.iter().any(|(f, x)| *f == fam && *x == candidate) { found.push((fam, candidate)); }
            }
        }
    }
    Some(found)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "field_scalar_stage.variants" => Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |r| list(&r, |(f, x)| tuple(&[s(f), s(x)])))),
        _ => None,
    }
}
