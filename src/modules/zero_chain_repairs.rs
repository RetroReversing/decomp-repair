//! zero_chain_repairs.py: split standalone zero assignment chains (`a = (b = 0);`) into independent local stores.
//! `variants(source, name, header, language, int_bits)`: `language` and `int_bits` are the Python keyword arguments
//! (`None` is `None`); only `language == 'c'` with `int_bits == 32` does anything.
use super::csource::{blank, strip};
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::close;
use super::wave3_m_util::{finditer, fullmatch, grp};
use super::{cs, rx};
use crate::pyre::{Regex, MULTILINE};
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;
const IDENT: &str = r"[A-Za-z_]\w*";
const LIMIT: usize = 5;

fn re(p: &str) -> Regex {
    rx(&[&cs(p)], 0)
}
fn rem(p: &str) -> Regex {
    rx(&[&cs(p)], MULTILINE)
}
fn string(t: &[char]) -> String {
    t.iter().collect()
}
fn count(t: &[char], c: char) -> usize {
    t.iter().filter(|&&x| x == c).count()
}
fn contains(t: &[char], s: &str) -> bool {
    let n = cs(s);
    t.windows(n.len()).any(|w| w == &n[..])
}

pub fn variants(source: &[char], name: &[char], header: &[char], language: Option<&[char]>, int_bits: Option<i64>) -> Vec<(String, Text)> {
    if language != Some(&cs("c")[..]) || int_bits != Some(32) || source.len().max(header.len()) > 128000 {
        return vec![];
    }
    let mut both = source.to_vec();
    both.push('\n');
    both.extend_from_slice(header);
    let context = blank(&both);
    if re(r"\\(?:\r\n?|\n)|\?\?|%:").search(&both, 0).is_some()
        || rem(r"^\s*#\s*(\w+)").find_all(&context).iter().any(|m| grp(&context, m, 1).unwrap() != cs("define"))
        || re(r"\b(?:asm|__asm|__asm__|setjmp|longjmp|_Pragma|class|namespace|template|__attribute__|__declspec|typeof|__typeof__|__auto_type|_Generic|__LINE__|__COUNTER__)\b").search(&context, 0).is_some()
    {
        return vec![];
    }
    let Some(mut part) = view(source, name) else { return vec![] };
    part.end = match close(&part.clean, part.opening, '{', '}') {
        Some(e) if e != 0 => e,
        _ => return vec![],
    };
    // dict(re.findall(...)): the last definition of a name wins
    let mut macros: BTreeMap<Text, Text> = BTreeMap::new();
    for m in rem(&format!(r"^\s*#\s*define\s+({IDENT})([^\n]*)")).find_all(&context) {
        macros.insert(grp(&context, &m, 1).unwrap().to_vec(), grp(&context, &m, 2).unwrap().to_vec());
    }
    let mut aliases: BTreeSet<String> = ["int", "unsigned int"].iter().map(|s| s.to_string()).collect();
    for (alias, canonical) in [("s32", "int"), ("u32", "unsigned int")] {
        let defs: Vec<Text> = re(&format!(r"\btypedef\s+([^;{{}}]+)\s+{alias}\s*;")).find_all(&context).iter().map(|m| grp(&context, m, 1).unwrap().to_vec()).collect();
        let all = defs.iter().all(|d| {
            let joined: Vec<String> = d.split(|&c| crate::scan::py_isspace(c)).filter(|w| !w.is_empty()).map(string).collect();
            let j = joined.join(" ");
            j.strip_prefix("signed ").unwrap_or(&j) == canonical
        });
        if !defs.is_empty() && all {
            aliases.insert(alias.to_string());
        }
    }
    let reserved: BTreeSet<Text> = ["unsigned", "signed", "int", "u32", "s32"].iter().map(|s| cs(s)).chain([name.to_vec()]).collect();
    if macros.keys().any(|k| reserved.contains(k)) {
        return vec![];
    }
    let alt: Vec<String> = aliases.iter().cloned().collect();
    let declaration = re(&format!(r"(?<=[;{{}}])\s*({})\s+({IDENT}(?:\s*,\s*{IDENT})*)\s*;", alt.join("|")));
    let mut bindings: BTreeMap<Text, Vec<(usize, usize, Text)>> = BTreeMap::new();
    for hit in finditer(&declaration, &part.clean, part.opening, part.end) {
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        let prefix = &part.clean[part.opening + 1..hs.max(part.opening + 1)];
        if count(prefix, '{') != count(prefix, '}') || count(prefix, '(') != count(prefix, ')') {
            continue;
        }
        let names = grp(&part.clean, &hit, 2).unwrap();
        for m in re(IDENT).find_all(names) {
            bindings.entry(names[m[0].unwrap()..m[1].unwrap()].to_vec()).or_default().push((hs, he, grp(&part.clean, &hit, 1).unwrap().to_vec()));
        }
    }
    let body = part.body();
    let mut eligible: BTreeMap<Text, Text> = BTreeMap::new();
    for (variable, spans) in &bindings {
        let v = string(variable);
        if spans.len() != 1 || macros.contains_key(variable) || re(&format!(r"(?&)\s*\(*\s*\b{v}\b")).search(body, 0).is_some() {
            continue;
        }
        let (s0, s1, _) = &spans[0];
        let mut others = part.clean[part.opening + 1..*s0].to_vec();
        others.extend(std::iter::repeat(' ').take(s1 - s0));
        others.extend_from_slice(&part.clean[*s1..part.end.min(part.clean.len())]);
        if re(&format!(r"(?:\b(?!(?:return|if|while|for|switch|sizeof)\b){IDENT}(?:\s+|(?=[(*]))|,)\s*[*()\s]*\b{v}\b")).search(&others, 0).is_some() {
            continue;
        }
        let word = re(&format!(r"\b{v}\b|[{{}};#]"));
        if macros.values().any(|r| word.search(r, 0).is_some()) {
            continue;
        }
        if macros.keys().any(|mc| re(&format!(r"\b{}\s*\([^;{{}}]*\b{v}\b", string(mc))).search(body, 0).is_some()) {
            continue;
        }
        eligible.insert(variable.clone(), spans[0].2.clone());
    }
    let pattern = re(&format!(r"(?<=[;{{}}])\s*({IDENT})\s*=\s*(?:\(\s*({IDENT})\s*=\s*0\s*\)|({IDENT})\s*=\s*0)\s*;"));
    let mut changes: Vec<(usize, usize, Text)> = vec![];
    for hit in finditer(&pattern, &part.clean, part.opening + 1, part.end) {
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        let left = grp(&part.clean, &hit, 1).unwrap();
        let right = grp(&part.clean, &hit, 2).or_else(|| grp(&part.clean, &hit, 3)).unwrap();
        if left == right || !eligible.contains_key(left) || !eligible.contains_key(right) || eligible[left] != eligible[right] {
            continue;
        }
        let prefix = &part.clean[part.opening + 1..hs];
        if count(prefix, '(') != count(prefix, ')') {
            continue;
        }
        let original = &source[hs..he];
        if contains(original, "/*") || contains(original, "//") {
            continue;
        }
        let leading = &source[hs..hit[2].unwrap()];
        let indent = match leading.iter().rposition(|&c| c == '\n') {
            Some(p) => &leading[p + 1..],
            None => leading,
        };
        let mut r = leading.to_vec();
        r.extend_from_slice(left);
        r.extend(cs(" = 0;\n"));
        r.extend_from_slice(indent);
        r.extend_from_slice(right);
        r.extend(cs(" = 0;"));
        changes.push((hs, he, r));
        if changes.len() == 16 {
            break;
        }
    }
    let mut groups: Vec<Vec<(usize, usize, Text)>> = vec![];
    if changes.len() > 1 {
        groups.push(changes.clone());
        groups.extend(changes.iter().map(|c| vec![c.clone()]));
    } else {
        groups.push(changes.clone());
    }
    let mut out: Vec<(String, Text)> = vec![];
    for g in groups.iter().filter(|g| !g.is_empty()) {
        let t = edit(source, g);
        if !out.iter().any(|(_, x)| *x == t) {
            out.push(("split_local_zero_chain".to_string(), t));
        }
    }
    out.truncate(LIMIT);
    let _ = (strip, fullmatch);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "zero_chain_repairs.variants" => {
            let language = if a[3] == "none" { None } else { Some(text(a[3])) };
            let bits = if a[4] == "none" { None } else { Some(int(a[4]) as i64) };
            Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2]), language.as_deref(), bits), |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}
