//! loop_counter_unify.py: every loop counter of one width written as one variable. Complete.
use super::csource::{blank, find};
use super::loop_address_hoist_repairs::loops_of;
use super::loop_counter_roles_repairs::{apply, overlap, rename, stepped};
use super::pattern_repairs::{re, re_m, slice};
use super::wave3_m_util::{grp, span};
use super::{cs, escape};

type Text = Vec<char>;
type Span = (usize, usize);
type Region = (usize, usize, Vec<Span>);
type Edit = (usize, usize, Text);

const FAMILY: &str = "loop_counter_unify";
const INTEGER: &str = r"(?:(?:unsigned|signed)\s+)?(?:char|short|int|long)|[su](?:8|16|32)";
const IDENT: &str = r"[A-Za-z_]\w*";
const NUMBER: &str = r"(?:-?\d+|0x[0-9A-Fa-f]+)[uUlL]*";
const GAP: usize = 400;
const AT_MOST: usize = 6;

pub(crate) fn width(kind: &str) -> Option<&'static str> {
    Some(match kind {
        "u8" | "s8" | "char" | "unsigned char" | "signed char" => "byte",
        "u16" | "s16" | "short" | "unsigned short" | "signed short" => "half",
        "s32" | "u32" | "int" | "long" | "unsigned" | "unsigned int" | "signed int" | "unsigned long" | "signed long" => "word",
        _ => return None,
    })
}

fn unsigned_of(w: &str) -> &'static str { match w { "byte" => "u8", "half" => "u16", _ => "u32" } }

pub(crate) struct Info { pub(crate) kind: String, pub(crate) decl: Span, pub(crate) regions: Vec<Region> }

fn st(t: &[char]) -> String { t.iter().collect() }
fn esc(t: &[char]) -> String { escape(t).iter().collect() }

pub(crate) fn scan(source: &[char], name: &[char]) -> Option<(Vec<(Text, Info)>, Text)> { scan_with(source, name, false) }

/// m2c's step through a temporary, `t = i + 1; i = t;`, counted as a step when `temp_steps` (loop_counter_chain).
fn temp_stepped(clean: &[char], var: &[char], lp: Span) -> bool {
    let v = esc(var);
    re(&format!(r"{IDENT}\s*=\s*(?<![\w.>]){v}\s*[+-]\s*\w+\s*;\s*(?<![\w.>]){v}\s*=\s*{IDENT}\s*;")).search(slice(clean, lp.0, lp.1), 0).is_some()
}

pub(crate) fn scan_with(source: &[char], name: &[char], temp_steps: bool) -> Option<(Vec<(Text, Info)>, Text)> {
    let sp = find(source, name)?;
    let clean = blank(source);
    let opening = (sp.0..sp.1.min(clean.len())).find(|&i| clean[i] == '{')?;
    if re(r"\b(?:asm|__asm__)\b").search(slice(&clean, sp.0, sp.1), 0).is_some() { return None; }
    let end = sp.1;
    let loops = loops_of(&clean, opening, end);
    let mut found: Vec<(Text, Info)> = vec![];
    let region_text = slice(&clean, opening, end);
    let decl_re = re_m(&format!(r"^[ \t]*({INTEGER})[ \t]+({IDENT})[ \t]*;[ \t]*\n"));
    let bad_between = re_m(r"\b(?:goto|return|break|continue|else|switch|case|default|do|for|while)\b|^[ \t]*[A-Za-z_]\w*[ \t]*:(?!:)");
    let braces = re(r"[{}]");
    for decl in decl_re.find_all(region_text) {
        let var = grp(region_text, &decl, 2).unwrap().to_vec();
        let kind: String = st(grp(region_text, &decl, 1).unwrap()).split_whitespace().collect::<Vec<_>>().join(" ");
        let spans = (opening + decl[0].unwrap(), opening + decl[1].unwrap());
        let v = esc(&var);
        if found.iter().any(|(k, _)| *k == var) || width(&kind).is_none() || re(&format!(r"(?<![\w.>])&\s*{}\b", st(&var))).search(region_text, 0).is_some() { continue; }
        let mut regions: Vec<Span> = vec![];
        let set = re(&format!(r"(?<![\w.>]){v}\s*=(?!=)\s*{NUMBER}\s*;"));
        let mention = re(&format!(r"(?<![\w.>]){v}\b"));
        for hit in set.find_all(region_text) {
            let at = opening + hit[1].unwrap();
            let Some(&lp) = loops.iter().find(|l| l.0 >= at) else { continue };
            let between = slice(&clean, at, lp.0);
            let far = lp.0 - at > GAP || between.iter().filter(|&&c| c == ';').count() > AT_MOST;
            if mention.search(between, 0).is_some() || (far && braces.search(between, 0).is_some()) || bad_between.search(between, 0).is_some() || !(stepped(&clean, &var, lp) || (temp_steps && temp_stepped(&clean, &var, lp))) { continue; }
            regions.push((opening + hit[0].unwrap(), lp.1));
        }
        let for_re = re(&format!(r"for\s*\(\s*{v}\s*=\s*{NUMBER}\s*;"));
        for &lp in &loops {
            if for_re.match_at(slice(&clean, lp.0, lp.1), 0).is_some() && (stepped(&clean, &var, lp) || (temp_steps && temp_stepped(&clean, &var, lp))) { regions.push(lp); }
        }
        regions.sort(); regions.dedup();
        if regions.is_empty() || regions.windows(2).any(|w| w[0].1 > w[1].0) { continue; }
        let every: Vec<Span> = mention.find_all(region_text).iter().map(|m| (opening + m[0].unwrap(), opening + m[1].unwrap()))
            .filter(|&(a, _)| !(spans.0 <= a && a < spans.1)).collect();
        let owned: Vec<Vec<Span>> = regions.iter().map(|r| every.iter().copied().filter(|m| r.0 <= m.0 && m.0 < r.1).collect()).collect();
        if owned.iter().map(|o| o.len()).sum::<usize>() != every.len() { continue; }
        found.push((var, Info { kind, decl: spans, regions: regions.iter().zip(owned).map(|(r, o)| (r.0, r.1, o)).collect() }));
    }
    let _ = span;
    Some((found, clean))
}

pub(crate) fn widest(found: &[(Text, Info)], names: &[Text]) -> String {
    let info = |v: &Text| &found.iter().find(|(k, _)| k == v).unwrap().1;
    let mut kinds: Vec<String> = vec![];
    for n in names { let k = info(n).kind.clone(); if !kinds.contains(&k) { kinds.push(k); } }
    if kinds.len() == 1 { return kinds.pop().unwrap(); }
    let unsigned: Vec<&String> = kinds.iter().filter(|k| k.starts_with('u')).collect();
    if unsigned.len() == 1 { return unsigned[0].clone(); }
    unsigned_of(width(&kinds[0]).unwrap()).to_string()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some((found, clean)) = scan(source, name) else { return vec![] };
    if found.is_empty() { return vec![]; }
    let info = |v: &Text| &found.iter().find(|(k, _)| k == v).unwrap().1;
    let mut groups: Vec<(&str, Vec<Text>)> = vec![];
    for (var, i) in &found {
        let w = width(&i.kind).unwrap();
        match groups.iter_mut().find(|(k, _)| *k == w) { Some(g) => g.1.push(var.clone()), None => groups.push((w, vec![var.clone()])) }
    }
    let mut result: Vec<(String, Text)> = vec![];
    for (_, names) in groups {
        let every: Vec<&Region> = names.iter().flat_map(|v| info(v).regions.iter()).collect();
        if names.len() < 2 || every.iter().enumerate().any(|(i, a)| every[i + 1..].iter().any(|b| overlap(a, b))) { continue; }
        let mut order = names.clone();
        order.sort_by_key(|v| info(v).decl.0);
        let mut best = order[0].clone();
        for v in &order {
            let key = |x: &Text| (info(x).regions.len() as i64, -(order.iter().position(|o| o == x).unwrap() as i64));
            if key(v) > key(&best) { best = v.clone(); }
        }
        let mut survivors = vec![order[0].clone()];
        if best != order[0] { survivors.push(best); }
        for survivor in survivors {
            let mut edits: Vec<Edit> = vec![];
            for other in &names {
                if *other != survivor {
                    for region in &info(other).regions { edits.extend(rename(region, &survivor)); }
                    edits.push((info(other).decl.0, info(other).decl.1, vec![]));
                }
            }
            let wanted = widest(&found, &names);
            let sv = info(&survivor);
            if wanted != sv.kind {
                let line: Text = clean[sv.decl.0..].iter().copied().take_while(|&c| c == ' ' || c == '\t').collect();
                edits.push((sv.decl.0, sv.decl.1, cs(&format!("{}{} {};\n", st(&line), wanted, st(&survivor)))));
            }
            let text = apply(source, &edits);
            let item = (FAMILY.to_string(), text);
            if item.1 != source && !result.contains(&item) { result.push(item); }
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_counter_unify.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
