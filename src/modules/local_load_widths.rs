//! local_load_widths.py: locals that only hold one narrow load (declared at the load's width or `s32`), and a search's symbol base.
use super::csource::{blank, find, strip};
use super::{cs, escape, rx};
use crate::pyre::{DOTALL, MULTILINE};

type Text = Vec<char>;

const FAMILY_WIDTH: &str = "load_width_local";
const FAMILY_BASE: &str = "symbol_base_inline";
const LIMIT: usize = 16;
const IDENT: &str = r"[A-Za-z_]\w*";

fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

fn span(source: &[char], name: &[char]) -> Option<(usize, usize)> {
    let (s0, s1) = find(source, name)?;
    let clean = blank(source);
    let head = rx(&[&cs(r"\b"), &escape(name), &cs(r"\s*\([^{};]*\)\s*\{")], 0);
    let h = head.search(&clean[s0..s1.min(clean.len())], 0)?;
    Some((s0 + h[1].unwrap() - 1, s1))
}

fn declaration(var: &[char]) -> crate::pyre::Regex {
    rx(&[&cs(r"^([ \t]*)([su](?:8|16|32)|int)[ \t]+"), &escape(var), &cs(r"[ \t]*;")], MULTILINE)
}

/// `(var, declared, other, load)` for each width site in the body.
fn width_sites(source: &[char], sp: (usize, usize)) -> Vec<(Text, Text, Text, Text)> {
    let clean = blank(source);
    let body = &clean[sp.0.min(clean.len())..sp.1.min(clean.len())];
    let mut sites = vec![];
    let decl_re = rx(&[&cs(&format!(r"^[ \t]*([su](?:8|16|32)|int)[ \t]+({IDENT})[ \t]*;"))], MULTILINE);
    for decl in decl_re.find_all(body) {
        let declared = body[decl[2].unwrap()..decl[3].unwrap()].to_vec();
        let var = body[decl[4].unwrap()..decl[5].unwrap()].to_vec();
        let ev = escape(&var);
        let sets = rx(&[&cs(r"(?<![\w.>])"), &ev, &cs(r"\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)\s*([^;]*);")], 0).find_all(body);
        let bad = rx(&[&cs(r"(?&)\s*"), &ev, &cs(r"\b|\+\+\s*"), &ev, &cs(r"\b|"), &ev, &cs(r"\s*(?:\+\+|--)")], 0);
        if sets.is_empty() || bad.search(body, 0).is_some() {
            continue;
        }
        let plain = rx(&[&cs(r"(?<![\w.>])"), &ev, &cs(r"\s*=(?!=)")], 0);
        let full1 = rx(&[&cs(r"(?:\*\s*\(\s*\(\s*([su](?:8|16))\s*\*\s*\).*\))\Z")], DOTALL);
        let full2 = rx(&[&cs(r"(?:\(\s*\(\s*Field_([su](?:8|16))\s*\*\s*\).*->\s*v)\Z")], DOTALL);
        let mut kinds: Vec<Option<Text>> = vec![];
        let mut add = |k: Option<Text>| if !kinds.contains(&k) { kinds.push(k) };
        for s in &sets {
            let whole = &body[s[0].unwrap()..s[1].unwrap()];
            if plain.match_at(whole, 0).is_none() {
                add(None);
                continue;
            }
            let rhs = strip(&body[s[2].unwrap()..s[3].unwrap()]);
            let m = full1.match_at(rhs, 0).or_else(|| full2.match_at(rhs, 0));
            add(m.map(|m| rhs[m[2].unwrap()..m[3].unwrap()].to_vec()));
        }
        if kinds.len() != 1 || kinds[0].is_none() {
            continue;
        }
        let load = kinds.pop().unwrap().unwrap();
        let s32 = cs("s32");
        let mut other = if declared == load { s32.clone() } else { load.clone() };
        if declared != load && declared != s32 && declared != cs("int") {
            other = load.clone();
        }
        sites.push((var, declared, other, load));
    }
    sites
}

fn retype(source: &[char], sp: (usize, usize), changes: &[(Text, Text)]) -> Text {
    let mut source = source.to_vec();
    for (var, new) in changes {
        let Some(d) = declaration(var).search(&source, sp.0) else { continue };
        if d[0].unwrap() > sp.1 {
            continue;
        }
        source = cat(&[&source[..d[4].unwrap()], new, &source[d[5].unwrap()..]]);
    }
    source
}

fn bases(source: &[char], sp: (usize, usize)) -> Vec<(Text, Text)> {
    let clean = blank(source);
    let mut out = vec![];
    let end = sp.1.min(clean.len());
    let hit_re = rx(&[&cs(&format!(r"^[ \t]*(__base_\w+)\s*=\s*({IDENT})\s*;[ \t]*\n"))], MULTILINE);
    for hit in hit_re.find_all(&clean[..end]) {
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        if hs < sp.0 {
            continue;
        }
        let var = clean[hit[2].unwrap()..hit[3].unwrap()].to_vec();
        let sym = clean[hit[4].unwrap()..hit[5].unwrap()].to_vec();
        let ev = escape(&var);
        let n = rx(&[&cs(r"(?<![\w.>])"), &ev, &cs(r"\s*=(?!=)")], 0).find_all(&clean[sp.0.min(end)..end]).len();
        if n != 1 {
            continue;
        }
        let mut child = cat(&[&source[..hs], &source[he..]]);
        let decl = rx(&[&cs(r"^[ \t]*[\w ]+?\*?[ \t]*\*?"), &ev, &cs(r"[ \t]*;[ \t]*\n")], MULTILINE);
        if let Some(m) = decl.search(&child, 0) {
            child = cat(&[&child[..m[0].unwrap()], &child[m[1].unwrap()..]]);
        }
        let uses = rx(&[&cs(r"(?<![\w.>])"), &ev, &cs(r"\b")], 0);
        child = super::csource::sub(&uses, &child, &sym);
        out.push((cs(FAMILY_BASE), child));
    }
    out
}

/// `variants(source, name)`: `[(family, new_source)]`, at most 16, unique and different from the source.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(sp) = span(source, name) else { return vec![] };
    let mut out = bases(source, sp);
    let sites = width_sites(source, sp);
    let fw = cs(FAMILY_WIDTH);
    if sites.len() > 1 {
        let a: Vec<_> = sites.iter().map(|s| (s.0.clone(), s.3.clone())).collect();
        let b: Vec<_> = sites.iter().map(|s| (s.0.clone(), cs("s32"))).collect();
        out.push((fw.clone(), retype(source, sp, &a)));
        out.push((fw.clone(), retype(source, sp, &b)));
    }
    for s in &sites {
        out.push((fw.clone(), retype(source, sp, &[(s.0.clone(), s.2.clone())])));
    }
    let mut unique: Vec<(Text, Text)> = vec![];
    for (f, c) in out {
        if c != source && !unique.iter().any(|u| u.1 == c) {
            unique.push((f, c));
        }
    }
    unique.truncate(LIMIT);
    unique
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "local_load_widths.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
