//! bit_predicate_repairs.py: extract pure integer predicates and stage their masked bits without changing reads.
//! Public Python-named functions: `wrap`, `variants`, `stages` (plus the private helpers). `helper_tunings` hands back
//! ("ni") when Python would raise `ValueError` on a helper without braces.
use super::cs;
use super::csource::{blank, find};
use super::decoded_byte_repairs::address_escape;
use super::integer_abi::scalar;
use super::integer_repair_support::{edit, view, View, IDENT, INTEGER};
use super::pattern_repairs::{finditer, group, lstrip, re, re_m, slice, slice_from, span};
use super::wave24a_util::esc;
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;
pub type Kind = (u32, bool);

const FAMILIES: [&str; 2] = ["inline_bit_predicate", "staged_bit_predicate"];
const DEPTHS: [usize; 7] = [0, 1, 3, 5, 2, 4, 6];
const LIMIT: usize = 14;

/// `wrap(text, depth)`.
pub fn wrap(text: &str, depth: usize) -> String {
    format!("{}{}{}", "do{".repeat(depth), text, "}while(0);".repeat(depth))
}

fn idents(t: &[char]) -> Vec<Text> {
    re(IDENT).find_all(t).iter().map(|m| t[m[0].unwrap()..m[1].unwrap()].to_vec()).collect()
}

fn lookup<'a>(types: &'a [(Text, Kind)], k: &[char]) -> Option<&'a Kind> {
    types.iter().find(|(n, _)| n == k).map(|(_, v)| v)
}

pub type Facts = (View, Vec<(Text, Kind)>, BTreeSet<Text>);

pub fn facts(source: &[char], name: &[char], header: &[char], arch: Option<&[char]>, language: Option<&[char]>, int_bits: Option<i128>) -> Option<Facts> {
    if language != Some(&['c'][..]) || int_bits != Some(32) || source.len() + header.len() > 150000 {
        return None;
    }
    let part = view(source, name)?;
    let mut ctx = header.to_vec();
    ctx.push('\n');
    ctx.extend_from_slice(source);
    let context = blank(&ctx);
    if re(r"\\\n|\?\?|%:|\b(?:volatile|_Atomic|asm|__asm__|typeof|__typeof__|_Generic|setjmp|longjmp|__LINE__|__COUNTER__)\b").search(&part.clean, 0).is_some() {
        return None;
    }
    let macros: BTreeSet<Text> = finditer(&re_m(&format!(r"^\s*#\s*define\s+({IDENT})")), &context, 0, context.len()).iter().map(|m| group(&context, m, 1).to_vec()).collect();
    for k in ["unsigned", "int", "static", "__inline__", "return", "do", "while"] {
        if macros.contains(&cs(k)) {
            return None;
        }
    }
    let mut kinds: Vec<(Text, Vec<Kind>)> = vec![];
    let pattern = re(&format!(r"\b({INTEGER})\s+({IDENT}(?:\s*,\s*{IDENT})*)\s*(?=[;=,)])"));
    let from = find(source, name)?.0;
    let region = slice(&part.clean, from, part.end);
    for hit in finditer(&pattern, region, 0, region.len()) {
        let Some(kind) = scalar(group(region, &hit, 1), &context, arch, &[]) else { continue };
        if kind.0 > 32 {
            continue;
        }
        for v in idents(group(region, &hit, 2)) {
            match kinds.iter_mut().find(|(n, _)| *n == v) {
                Some((_, l)) => l.push(kind),
                None => kinds.push((v, vec![kind])),
            }
        }
    }
    let mut types: Vec<(Text, Kind)> = kinds.into_iter().filter(|(v, t)| t.len() == 1 && !macros.contains(v)).map(|(v, t)| (v, t[0])).collect();
    let body = part.body();
    let names: Vec<Text> = types.iter().map(|(n, _)| n.clone()).collect();
    for variable in names {
        let decl = re(&format!(r"\b({IDENT})\s*\**\s*{}\s*(?=[;=,)\[])", esc(&variable)));
        let n = finditer(&decl, &part.clean, 0, part.clean.len())
            .iter()
            .filter(|m| !["return", "goto", "else", "case", "break", "continue"].iter().any(|k| group(&part.clean, m, 1) == cs(k)))
            .count();
        let escaped = {
            let known = |t: &[char]| lookup(&types, t).is_some();
            address_escape(body, &variable, &known)
        };
        if n != 1 || escaped {
            types.retain(|(k, _)| *k != variable);
        }
    }
    Some((part, types, macros))
}

/// `predicates(part, types)`: `(start, end, word, mask)` of each `(word & mask) == mask` site.
fn predicates(part: &View, types: &[(Text, Kind)]) -> Vec<(usize, usize, Text, Text)> {
    let atom = format!(r"(?:\(\s*{INTEGER}\s*\)\s*)?{IDENT}");
    let mask = format!(r"(?:\(\s*1\s*<<\s*{IDENT}\s*\)|{atom})");
    let pattern = re(&format!(r"\(\s*(?P<word>{IDENT})\s*&\s*(?P<mask>{mask})\s*\)\s*==\s*(?P=mask)(?!\w)"));
    let region = slice(&part.clean, part.opening, part.end);
    let mut skip: BTreeSet<Text> = idents(&cs(INTEGER)).into_iter().collect();
    for k in ["unsigned", "signed", "short", "char", "int", "u8", "u16", "u32", "s8", "s16", "s32"] {
        skip.insert(cs(k));
    }
    let mut out = vec![];
    for hit in finditer(&pattern, region, 0, region.len()) {
        let (w, m) = (group(region, &hit, 1), group(region, &hit, 2));
        let mut joined = w.to_vec();
        joined.push(' ');
        joined.extend_from_slice(m);
        let found: BTreeSet<Text> = idents(&joined).into_iter().collect();
        if found.iter().filter(|n| !skip.contains(*n)).all(|n| lookup(types, n).is_some()) {
            let (a, b) = span(&hit, 0);
            out.push((part.opening + a, part.opening + b, w.to_vec(), m.to_vec()));
        }
    }
    out
}

fn fresh(context: &[char], stem: &str) -> String {
    let mut stem = stem.to_string();
    while re(&format!(r"\b{}\b", esc(&cs(&stem)))).search(context, 0).is_some() {
        stem.push('_');
    }
    stem
}

fn compact(t: &[char]) -> Text {
    t.iter().copied().filter(|c| !py_isspace(*c)).collect()
}

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn helper_tunings(source: &[char], name: &[char], macros: &BTreeSet<Text>) -> Option<Vec<(Text, Text)>> {
    let mut result = vec![];
    let Some(focal) = view(source, name) else { return Some(vec![]) };
    let pattern = re(&format!(r"static\s+__inline__\s+int\s+(__repair_bit_predicate_*)\s*\(unsigned int\s+({IDENT}),unsigned int\s+({IDENT})\)\s*{{"));
    let blanked = blank(source);
    for hit in finditer(&pattern, &blanked, 0, blanked.len()) {
        let (helper, a, b) = (group(&blanked, &hit, 1).to_vec(), group(&blanked, &hit, 2).to_vec(), group(&blanked, &hit, 3).to_vec());
        let Some(sp) = find(source, &helper) else { continue };
        if macros.contains(&helper) || macros.contains(&a) || macros.contains(&b) || helper == a || helper == b || a == b && false {
            continue;
        }
        // `{helper, a, b} & macros` is non-empty exactly when one of the three is a macro.
        if re(&format!(r"\b{}\s*\(", esc(&helper))).search(focal.body(), 0).is_none() {
            continue;
        }
        let bl = blank(slice(source, sp.0, sp.1));
        let open = bl.iter().position(|&c| c == '{')?;
        let close = bl.iter().rposition(|&c| c == '}')?;
        let body = if open + 1 <= close { &bl[open + 1..close] } else { &bl[0..0] };
        let predicate = format!("return ({}&{})=={};", s(&a), s(&b), s(&b));
        if !(0..7).any(|k| compact(body) == compact(&cs(&wrap(&predicate, k)))) {
            continue;
        }
        let definition = slice(source, sp.0, sp.1);
        for depth in DEPTHS {
            let mut replacement = cs(&format!("static __inline__ int {}(unsigned int {},unsigned int {}){{{}}}", s(&helper), s(&a), s(&b), wrap(&predicate, depth)));
            let rb = definition.iter().rposition(|&c| c == '}')?;
            replacement.extend_from_slice(&definition[rb + 1..]);
            if compact(&replacement) != compact(definition) {
                result.push((cs(FAMILIES[0]), edit(source, &[(sp.0, sp.1, replacement)])));
            }
        }
        if !result.is_empty() {
            break;
        }
    }
    Some(result)
}

/// `variants(source, name, header='', arch=None, *, language=None, int_bits=None)`; `None`: Python would raise.
pub fn variants(source: &[char], name: &[char], header: &[char], arch: Option<&[char]>, language: Option<&[char]>, int_bits: Option<i128>) -> Option<Vec<(Text, Text)>> {
    let Some((part, types, macros)) = facts(source, name, header, arch, language, int_bits) else { return Some(vec![]) };
    if re("__repair_bit_predicate").search(source, 0).is_some() {
        return helper_tunings(source, name, &macros);
    }
    let mut context = source.to_vec();
    context.push('\n');
    context.extend_from_slice(header);
    let mut results = vec![];
    let at = find(source, name)?.0;
    for (start, end, word, mask) in predicates(&part, &types).into_iter().take(2) {
        let helper = fresh(&context, "__repair_bit_predicate");
        let a = fresh(&context, "word");
        let b = fresh(&context, "mask");
        for depth in DEPTHS {
            let definition = format!("static __inline__ int {helper}(unsigned int {a},unsigned int {b}){{{}}}\n", wrap(&format!("return ({a}&{b})=={b};"), depth));
            let candidate = edit(source, &[(start, end, cs(&format!("{helper}({},{})", s(&word), s(&mask)))), (at, at, cs(&definition))]);
            results.push((cs(FAMILIES[0]), candidate));
        }
    }
    results.truncate(LIMIT);
    Some(results)
}

/// `stages(source, name, header='', arch=None, *, language=None, int_bits=None)`.
pub fn stages(source: &[char], name: &[char], header: &[char], arch: Option<&[char]>, language: Option<&[char]>, int_bits: Option<i128>) -> Vec<(Text, Text)> {
    let Some((part, types, _)) = facts(source, name, header, arch, language, int_bits) else { return vec![] };
    if re("__repair_masked_bits").search(source, 0).is_some() {
        return vec![];
    }
    let mut results: Vec<(Text, Text)> = vec![];
    let clean = &part.clean;
    let asg = re(&format!(r"(?<=[;{{}}])\s*({IDENT})\s*=\s*$"));
    let dcl = re(&format!(r"(?<=[;{{}}])\s*({INTEGER})\s+({IDENT})\s*=\s*$"));
    let tail_re = re(&format!(r"\s*({IDENT})\s*=\s*([^;{{}}]+);"));
    let odd = re(&format!(r"[^\w\s+*()\-]|\b{IDENT}\s*\("));
    for (start, end, word, mask) in predicates(&part, &types) {
        let prefix = slice(clean, part.opening, start);
        let assignment = asg.search(prefix, 0);
        let declaration = dcl.search(prefix, 0);
        if (assignment.is_none() && declaration.is_none()) || lstrip(slice_from(clean, end)).first() != Some(&';') {
            continue;
        }
        let dest: Text = match (&assignment, &declaration) {
            (Some(m), _) => group(prefix, m, 1).to_vec(),
            (None, Some(m)) => group(prefix, m, 2).to_vec(),
            _ => unreachable!(),
        };
        let mut joined = word.clone();
        joined.push(' ');
        joined.extend_from_slice(&mask);
        if lookup(&types, &dest).is_none() || idents(&joined).contains(&dest) {
            continue;
        }
        let rest = slice_from(clean, end);
        let stop = end + (rest.len() - lstrip(rest).len()) + 1;
        let begin = part.opening + assignment.as_ref().or(declaration.as_ref()).unwrap()[0].unwrap();
        let temp = fresh(&[source, &cs("\n"), header].concat(), "__repair_masked_bits");
        let (w, m) = (s(&word), s(&mask));
        let raw = format!("unsigned int {temp}; {temp}=(unsigned int)({w})^(unsigned int)({m}); {temp}&=(unsigned int)({m});");
        let final_ = format!("{}=({temp}==0);", s(&dest));
        if declaration.is_some() && assignment.is_none() {
            let value = format!("({{{raw}({temp}==0);}})");
            results.push((cs(FAMILIES[1]), edit(source, &[(start, end, cs(&value))])));
            if results.len() >= 8 {
                break;
            }
            continue;
        }
        results.push((cs(FAMILIES[1]), edit(source, &[(begin, stop, cs(&format!("{{{raw}{final_}}}")))])));
        if let Some(tail) = tail_re.match_at(slice(clean, stop, part.end), 0) {
            let region = slice(clean, stop, part.end);
            let t1 = group(region, &tail, 1);
            let ops: BTreeSet<Text> = idents(group(region, &tail, 2)).into_iter().collect();
            if lookup(&types, t1) == Some(&(32, false)) && ops.iter().all(|o| lookup(&types, o).is_some()) && !ops.contains(&dest) && odd.search(group(region, &tail, 2), 0).is_none() {
                let mut bad: BTreeSet<Text> = idents(&mask).into_iter().collect();
                bad.insert(word.clone());
                if !bad.contains(t1) {
                    let addr = slice(source, stop, stop + tail[1].unwrap());
                    results.push((cs(FAMILIES[1]), edit(source, &[(begin, stop + tail[1].unwrap(), cs(&format!("{{{raw}{}{final_}}}", s(addr))))])));
                }
            }
        }
        if results.len() >= 8 {
            break;
        }
    }
    results.truncate(8);
    results
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "bit_predicate_repairs.variants" | "bit_predicate_repairs.stages" => {
            if a.len() != 6 || a[0] == "none" || a[1] == "none" || a[2] == "none" {
                return Some("ni".into());
            }
            let arch = if a[3] == "none" { None } else { Some(text(a[3])) };
            let language = if a[4] == "none" { None } else { Some(text(a[4])) };
            let Ok(bits) = (if a[5] == "none" { Ok(None) } else { a[5].parse::<i128>().map(Some) }) else { return Some("ni".into()) };
            let v = if name.ends_with("variants") {
                let Some(v) = variants(&text(a[0]), &text(a[1]), &text(a[2]), arch.as_deref(), language.as_deref(), bits) else { return Some("ni".into()) };
                v
            } else {
                stages(&text(a[0]), &text(a[1]), &text(a[2]), arch.as_deref(), language.as_deref(), bits)
            };
            Some(list(&v, |(f, t)| tuple(&[s_(f), s_(t)])))
        }
        _ => None,
    }
}

fn s_(t: &[char]) -> String {
    super::fmt::s(t)
}
