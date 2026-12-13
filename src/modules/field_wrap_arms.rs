//! field_wrap_arms.py: a field wrapped into a range, which m2c spells with temporaries, written as the compound updates
//! it was. Complete (the patterns are the Python ones, with their named groups, back references and conditionals).
use super::integer_repair_support::{edit, view, View};
use super::pattern_repairs::{close, finditer, lstrip, re, re_m, slice, Edit};
use super::{cs, escape};
use crate::pyre::Regex;
use std::sync::OnceLock;

type Text = Vec<char>;

const FAMILY: &str = "field_wrap_arms";
const IDENT: &str = r"[A-Za-z_]\w*";
const NUMBER: &str = r"-?\s*(?:0[xX][0-9a-fA-F]+|[0-9]+)[uU]?";
const LIMIT: usize = 8;
const PARENS: &str = r"\((?:[^;{}=()]|\((?:[^;{}=()]|\([^;{}=()]*\))*\))*\)";

struct Pats {
    comma: Regex,
    hoisted: Regex,
    guard: Regex,
    update: Regex,
    width: Regex,
}

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn stored(n: u8) -> String {
    let value = format!(
        r"(?:\(\s*[su](?:8|16)\s*\)\s*)?\(\s*(?:\(\s*s32\s*\)\s*)?(?P=copy)\s*(?P<op{n}>[+-])\s*(?P<k{n}>{NUMBER})\s*\)\s*;"
    );
    format!(
        r"(?:(?:(?P<staged{n}>{IDENT})\s*=\s*|(?P=load)\s*=\s*){value}(?(staged{n})\s*(?P=load)\s*=\s*(?P=staged{n})\s*;))"
    )
}

fn pats() -> &'static Pats {
    static P: OnceLock<Pats> = OnceLock::new();
    P.get_or_init(|| {
        let deref = format!(r"\*\s*\(\s*[su](?:8|16)\s*\*\s*\)\s*(?:{PARENS}|[A-Za-z_]\w*)");
        let load = format!(
            r"(?:M2C_FIELD\(\s*[^;{{}}=()]*?(?:\([^;{{}}=()]*\))?\s*,\s*[su](?:8|16)\s*\*\s*,\s*-?\w+\s*\)|\(\s*{deref}\s*\)|{deref})"
        );
        let loaded = format!(
            r"(?P<indent>[ \t]*)(?:do\s*\{{\s*)?(?P<temp>{IDENT})\s*=\s*(?P<load>{load})\s*;(?:\s*\}}\s*while\s*\(\s*0\s*\)\s*;)?\s*(?P<copy>{IDENT})\s*=\s*\(\s*u(?P<bits>8|16)\s*\)\s*(?P=load)\s*;\s*"
        );
        let comma_if = format!(
            r"if\s*\(\s*\(?\s*(?P=temp)\s*<\s*(?P<low>{NUMBER})\s*\)?\s*\|\|\s*\(\s*(?P=var)\s*=\s*(?P=copy)\s*(?P<op2>[+-])\s*(?P<k2>{NUMBER})\s*,\s*\(\s*\(\s*(?P=temp)\s*<\s*(?P<high>{NUMBER})\s*\)\s*==\s*0\s*\)\s*\)\s*\)\s*\{{\s*(?P=load)\s*=\s*(?:\(\s*[su](?:8|16)\s*\)\s*)?(?P=var)\s*;\s*\}}[ \t]*\n?"
        );
        let comma = format!(r"{loaded}(?P<var>{IDENT})\s*=\s*(?P=copy)\s*(?P<op1>[+-])\s*(?P<k1>{NUMBER})\s*;\s*{comma_if}");
        let hoisted = format!(
            r"(?P<indent>[ \t]*)(?P<temp>{IDENT})\s*=\s*(?P<load>{load})\s*;\s*(?P<var>{IDENT})\s*=\s*(?P<copy>{IDENT})\s*(?P<op1>[+-])\s*(?P<k1>{NUMBER})\s*;\s*(?P=copy)\s*=\s*\(\s*u(?P<bits>8|16)\s*\)\s*(?P=load)\s*;\s*{comma_if}"
        );
        let guard = format!(
            r"{loaded}if\s*\(\s*(?P=temp)\s*<\s*(?P<low>{NUMBER})\s*\)\s*\{{\s*{}\s*return\s*;\s*\}}\s*if\s*\(\s*(?P=temp)\s*>=\s*(?P<high>{NUMBER})\s*\)\s*\{{\s*{}\s*\}}[ \t]*\n?",
            stored(1),
            stored(2)
        );
        let update = format!(
            r"(?P<load>{load})\s*=\s*(?:\(\s*[su](?:8|16)\s*\)\s*)?\(\s*\(\s*u(?P<bits>8|16)\s*\)\s*(?P=load)\s*(?P<op>[+-])\s*(?P<k>{NUMBER})\s*\)\s*;"
        );
        Pats { comma: re(&comma), hoisted: re(&hoisted), guard: re(&guard), update: re(&update), width: re(r"(?:,|\()\s*([su])(8|16)\s*\*") }
    })
}

pub struct Ni;

fn named(r: &Regex, t: &[char], m: &[Option<usize>], name: &str) -> Option<Text> {
    let k = *r.names.get(name)?;
    match (m[2 * k], m[2 * k + 1]) {
        (Some(a), Some(b)) => Some(t[a..b].to_vec()),
        _ => None,
    }
}

fn no_space(t: &[char]) -> Text {
    t.iter().copied().filter(|&c| c != ' ').collect()
}

fn term(op: &[char], number: &[char]) -> String {
    format!("{}= {}", st(op), st(&no_space(number)))
}

fn width_of(p: &Pats, load: &[char]) -> Result<(char, Text), Ni> {
    let m = p.width.search(load, 0).ok_or(Ni)?;
    Ok((load[m[2].unwrap()], load[m[4].unwrap()..m[5].unwrap()].to_vec()))
}

fn written(clean: &[char], stop: usize) -> bool {
    re(r"\s*=(?!=)").match_at(&clean[stop.min(clean.len())..], 0).is_some()
}

fn dead_after(part: &View, names: &[Text], start: usize, end: usize) -> bool {
    let clean = &part.clean;
    for name in names {
        let n = esc(name);
        let region = slice(clean, part.opening, part.end);
        let places: Vec<(usize, usize)> =
            re(&format!(r"(?<![\w.>]){n}\b")).find_all(region).iter().map(|m| (part.opening + m[0].unwrap(), part.opening + m[1].unwrap())).collect();
        let declared = re(&format!(r"\b[su](?:8|16|32)\s+{n}\s*;"));
        let all_decl = declared.find_all(clean);
        let body: Vec<(usize, usize)> = places
            .iter()
            .copied()
            .filter(|&(a, _)| !all_decl.iter().any(|m| m[0].unwrap() <= a && a < m[1].unwrap()) && !(start <= a && a < end))
            .collect();
        if finditer(&declared, clean, part.opening, part.end).is_empty() {
            return false;
        }
        if re(&format!(r"(?&)\s*{n}\b")).search(region, 0).is_some() {
            return false;
        }
        if let Some(first) = body.first() {
            if !written(clean, first.1) {
                return false;
            }
        }
        if let Some(later) = body.iter().find(|&&(a, _)| a >= end) {
            if !written(clean, later.1) {
                return false;
            }
        }
    }
    true
}

fn ends_function(part: &View, mut at: usize) -> bool {
    let clean = &part.clean;
    let space = re(r"\s*");
    let arm_re = re(r"\s*else\s*\{");
    let else_re = re(r"\s*else\b");
    loop {
        at = space.match_at(clean, at).unwrap()[1].unwrap();
        if at >= part.end {
            return true;
        }
        if clean[at] != '}' {
            return false;
        }
        at += 1;
        if let Some(arm) = arm_re.match_at(clean, at) {
            match close(clean, arm[1].unwrap() - 1, '{', '}') {
                Some(e) if e != 0 => at = e,
                _ => return false,
            }
        } else if else_re.match_at(clean, at).is_some() {
            return false;
        }
    }
}

fn value_of(p: &Pats, load: &[char]) -> Result<Text, Ni> {
    let (sign, bits) = width_of(p, load)?;
    if sign == 's' {
        return Ok(load.to_vec());
    }
    let mut out = cs("(s");
    out.extend(bits);
    out.extend(cs(") "));
    out.extend_from_slice(load);
    Ok(out)
}

pub fn variants(source: &[char], name: &[char]) -> Result<Vec<(String, Text)>, Ni> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let p = pats();
    let void = re(&format!(r"\bvoid\s+{}\s*\(", esc(name))).search(&part.clean, 0).is_some();
    let mut edits: Vec<Edit> = vec![];
    for (kind, pattern) in [(0, &p.comma), (1, &p.hoisted), (2, &p.guard)] {
        let guard = kind == 2;
        for hit in finditer(pattern, &part.clean, part.opening, part.end) {
            let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
            let g = |n: &str| named(pattern, &part.clean, &hit, n);
            let load = g("load").unwrap();
            let bits = g("bits").unwrap();
            if !edits.iter().all(|(a, b, _)| he <= *a || hs >= *b) || width_of(p, &load)?.1 != bits {
                continue;
            }
            let mut temps = vec![g("temp").unwrap(), g("copy").unwrap()];
            if !guard {
                temps.push(g("var").unwrap());
            } else {
                let mut staged: Vec<Text> = [g("staged1"), g("staged2")].into_iter().flatten().collect();
                staged.sort();
                staged.dedup();
                temps.extend(staged);
            }
            if kind == 1 {
                let before = slice(&part.clean, part.opening, hs);
                if re(&format!(r"\b{}\s*=(?!=)", esc(&g("copy").unwrap()))).search(before, 0).is_some() {
                    continue;
                }
            }
            let mut uniq = temps.clone();
            uniq.sort();
            uniq.dedup();
            if uniq.len() != temps.len() || temps.iter().any(|t| re(&format!(r"\b{}\b", esc(t))).search(&load, 0).is_some()) {
                continue;
            }
            if !dead_after(&part, &temps, hs, he) {
                continue;
            }
            if guard && !(void && ends_function(&part, he)) {
                continue;
            }
            let indent = st(&g("indent").unwrap());
            let low = st(&no_space(&g("low").unwrap()));
            let high = st(&no_space(&g("high").unwrap()));
            let value = st(&value_of(p, &load)?);
            let second = if guard { format!("{value} >= {high}") } else { format!("!({value} < {high})") };
            let ld = st(&load);
            let text = format!(
                "{indent}if ({value} < {low}) {{\n{indent}    {ld} {};\n{indent}}} else if ({second}) {{\n{indent}    {ld} {};\n{indent}}}\n",
                term(&g("op1").unwrap(), &g("k1").unwrap()),
                term(&g("op2").unwrap(), &g("k2").unwrap())
            );
            edits.push((hs, he, cs(&text)));
        }
    }
    for hit in finditer(&p.update, &part.clean, part.opening, part.end) {
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        let g = |n: &str| named(&p.update, &part.clean, &hit, n);
        let load = g("load").unwrap();
        if edits.iter().all(|(a, b, _)| he <= *a || hs >= *b) && width_of(p, &load)?.1 == g("bits").unwrap() {
            edits.push((hs, he, cs(&format!("{} {};", st(&load), term(&g("op").unwrap(), &g("k").unwrap())))));
        }
    }
    edits.sort();
    let mut result: Vec<(String, Text)> = edits.iter().take(LIMIT).map(|c| (FAMILY.to_string(), edit(source, std::slice::from_ref(c)))).collect();
    if edits.len() > 1 {
        result.insert(0, (FAMILY.to_string(), edit(source, &edits)));
    }
    let _ = (lstrip as fn(&[char]) -> &[char], re_m as fn(&str) -> Regex);
    Ok(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "field_wrap_arms.variants" => match variants(&text(a[0]), &text(a[1])) {
            Ok(r) => Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
            Err(Ni) => Some("ni".to_string()),
        },
        _ => None,
    }
}
