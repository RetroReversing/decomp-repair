//! paired_coordinate_address.py: stage two real coordinate addresses on opposite sides of an O1 scope.
//! Public Python-named functions: `variants(source, name, header='', flags=None)`. `flags` may be a list of strings or one
//! string (split on whitespace); anything else is handed back ("ni").
use super::cs;
use super::csource::blank;
use super::integer_abi::scalar;
use super::integer_repair_support::{edit, split_args, view, IDENT};
use super::pattern_repairs::{close, finditer, group, re, re_m, rstrip, slice, slice_from, span};
use super::pointer_pair_repairs::{pure, qualified_types, Macros};
use super::wave24a_util::{esc, fullmatch};
use crate::pyre::IGNORECASE;
use std::collections::BTreeSet;

type Text = Vec<char>;

const FAMILY: &str = "paired_coordinate_address";
const LIMIT: usize = 6;
const FRESH: [&str; 4] = ["__repair_coord_offset", "__repair_coord_base", "__repair_coord_x", "__repair_coord_y"];

fn s(t: &[char]) -> String {
    t.iter().collect()
}

pub fn definitions(text: &[char]) -> Macros {
    let mut out: Macros = vec![];
    let r = re_m(&format!(r"^\s*#\s*define\s+({IDENT})(?:\(([^\n)]*)\))?[^\S\n]+([^\n]+)"));
    for m in finditer(&r, text, 0, text.len()) {
        let key = group(text, &m, 1).to_vec();
        let params = m[4].map(|_| group(text, &m, 2).to_vec());
        let body = group(text, &m, 3).to_vec();
        match out.iter_mut().find(|e| e.0 == key) {
            Some(e) => {
                e.1 = params;
                e.2 = body;
            }
            None => out.push((key, params, body)),
        }
    }
    out
}

fn mget<'a>(macros: &'a Macros, k: &[char]) -> Option<&'a (Text, Option<Text>, Text)> {
    macros.iter().find(|e| e.0 == k)
}

fn any_search(patterns: &[String], t: &[char]) -> bool {
    patterns.iter().any(|p| re(p).search(t, 0).is_some())
}

pub fn byte_record_index(index: &[char], source: &[char], header: &[char], macros: &Macros, active: &[char]) -> bool {
    let Some(hit) = fullmatch(&format!(r"\s*({IDENT})\s*\.\s*({IDENT})\s*"), index) else { return false };
    let (outer, field) = (group(index, &hit, 1), group(index, &hit, 2));
    let Some(o) = mget(macros, outer) else { return false };
    if o.1.is_some() || mget(macros, field).is_some() {
        return false;
    }
    let obj_re = re_ci(&format!(r"\s*({IDENT})\s*\[\s*({IDENT})\s*&\s*(?:0[xX]0*FFFF|65535)\s*\]\s*"));
    let Some(obj) = obj_re.match_at(&o.2, 0) else { return false };
    let (obj1, obj2) = (group(&o.2, &obj, 1).to_vec(), group(&o.2, &obj, 2).to_vec());
    let Some(m1) = mget(macros, &obj1) else { return false };
    if m1.1.is_some() {
        return false;
    }
    for n in [outer, &obj1[..]] {
        let r = re_m(&format!(r"^\s*#\s*define\s+{}\b", esc(n)));
        if finditer(&r, source, 0, source.len()).len() != 1 {
            return false;
        }
    }
    let array = fullmatch(&format!(r"\s*({IDENT})\s*"), &m1.2).map(|m| group(&m1.2, &m, 1).to_vec());
    let mut both = source.to_vec();
    both.push('\n');
    both.extend_from_slice(header);
    let volatile_types = qualified_types(&both);
    if volatile_types.iter().any(|t| re(&format!(r"\b{}\s+\**\s*{}\b", esc(t), esc(&obj2))).search(active, 0).is_some()) {
        return false;
    }
    let Some(array) = array else { return false };
    if mget(macros, &obj2).is_some() || mget(macros, &array).is_some() {
        return false;
    }
    for n in [outer, &obj1[..]] {
        if re_m(&format!(r"^\s*#\s*define\s+{}\b", esc(n))).search(header, 0).is_some() {
            return false;
        }
    }
    let ea = esc(&array);
    if re(&format!(r"\b(?:volatile|_Atomic)\b[^;\n]*\b{ea}\b")).search(header, 0).is_some() {
        return false;
    }
    if volatile_types.iter().any(|t| re(&format!(r"\b{}\s+\**\s*{ea}\b", esc(t))).search(header, 0).is_some()) {
        return false;
    }
    let shadow = format!(r"\b{IDENT}(?:\s+\**\s*|\s*\*+\s*){ea}\s*(?=[;=,\[)]|$)");
    let indirect = format!(r"\(\s*\*+\s*{ea}\s*\)");
    let multi = format!(r"\b{IDENT}\s+[^;{{}}()]*,\s*\**\s*{ea}\s*(?:[;=,\[])");
    let typeof_shadow = format!(r"\b(?:__typeof__|typeof)\s*\([^;{{}}]*\)\s*\**\s*{ea}\s*(?=[;=,\[])");
    if any_search(&[shadow, indirect, multi, typeof_shadow], active) {
        return false;
    }
    let decl = finditer(&re(&format!(r"\bextern\s+({IDENT})\s+{ea}\s*\[\s*\]\s*;")), source, 0, source.len());
    if decl.len() != 1 {
        return false;
    }
    let record = group(source, &decl[0], 1).to_vec();
    if mget(macros, &record).is_some() {
        return false;
    }
    let types = finditer(&re(&format!(r"\btypedef\s+struct\s*\{{([^{{}}]*)\}}\s*{}\s*;", esc(&record))), source, 0, source.len());
    if types.len() != 1 {
        return false;
    }
    let inner = group(source, &types[0], 1);
    if finditer(&re(&format!(r"\bu8\s+{}\s*;", esc(field))), inner, 0, inner.len()).len() != 1 {
        return false;
    }
    re(r"\b(?:volatile|_Atomic)\b").search(inner, 0).is_none()
}

pub fn re_ci(p: &str) -> crate::pyre::Regex {
    super::rx(&[&cs(&format!(r"(?:{p})\Z"))], IGNORECASE)
}

fn idents(t: &[char]) -> Vec<Text> {
    re(IDENT).find_all(t).iter().map(|m| t[m[0].unwrap()..m[1].unwrap()].to_vec()).collect()
}

fn count_prefix(pattern: &str, t: &[char]) -> usize {
    finditer(&re(pattern), t, 0, t.len()).len()
}

/// `variants(source, name, header='', flags=None)`.
pub fn variants(source: &[char], name: &[char], header: &[char], flags: &[Text]) -> Vec<(Text, Text)> {
    let fl: Vec<String> = flags.iter().map(|f| s(f)).collect();
    if !fl.iter().any(|f| f == "-mgp32")
        || fl.iter().any(|f| {
            ["-D", "-include", "-imacros", "-Wp,", "-Xpreprocessor", "@", "-mgp64"].iter().any(|p| f.starts_with(p)) || (f.starts_with("-mabi") && f != "-mabi=32" && f != "-mabi=o32")
        })
    {
        return vec![];
    }
    let clean = blank(source);
    let hclean = blank(header);
    let mut context = clean.clone();
    context.push('\n');
    context.extend_from_slice(&hclean);
    if re_m(r"^\s*#\s*(?:include(?:_next)?|import|if|ifdef|ifndef|elif|else|endif|undef)\b|\b(?:volatile|_Atomic|asm|__asm__|setjmp|longjmp|__LINE__|__COUNTER__|__builtin_\w*|class|namespace|template|operator)\b|::").search(&clean, 0).is_some() {
        return vec![];
    }
    if re_m(r"^\s*#\s*(?:include(?:_next)?|import)\b").search(&hclean, 0).is_some() {
        return vec![];
    }
    let mips = cs("mips");
    for (t, expected) in [("u8", (8, false)), ("u16", (16, false)), ("u32", (32, false)), ("s32", (32, true))] {
        if scalar(&cs(t), &context, Some(&mips), &[]) != Some(expected) {
            return vec![];
        }
    }
    let Some(part) = view(source, name) else { return vec![] };
    let mut suffix = 1;
    let sfx = |n: usize| if n > 1 { format!("_{n}") } else { String::new() };
    while FRESH.iter().any(|n| re(&format!(r"\b{n}{}\b", sfx(suffix))).search(&context, 0).is_some()) {
        suffix += 1;
    }
    let names: Vec<String> = FRESH.iter().map(|n| format!("{n}{}", sfx(suffix))).collect();
    let (offset, base, px, py) = (&names[0], &names[1], &names[2], &names[3]);
    let macros = definitions(&context);
    let qc = qualified_types(&context);
    if ["u8", "u16", "u32", "s32"].iter().any(|k| qc.contains(&cs(k))) {
        return vec![];
    }
    let mut blocked: BTreeSet<Text> = ["u8", "u16", "u32", "s32"].iter().map(|k| cs(k)).collect();
    for n in &names {
        blocked.insert(cs(n));
    }
    if macros.iter().any(|m| blocked.contains(&m.0)) {
        return vec![];
    }
    let helper = re(&format!(
        r"\bstatic\s+inline\s+({IDENT})\s*\*\s*({IDENT})\s*\(\s*s32\s+({IDENT})\s*\)\s*\{{\s*return\s*&\s*\(\s*\(\s*(?:\1)\s*\*\s*\)\s*({IDENT})\s*\)\s*\[\s*(?:\3)\s*\]\s*;\s*\}}"
    ));
    let head = slice(&clean, 0, part.opening);
    let mut result: Vec<(Text, Text)> = vec![];
    for h in finditer(&helper, head, 0, head.len()) {
        let (typ, func, table) = (group(head, &h, 1).to_vec(), group(head, &h, 2).to_vec(), group(head, &h, 4).to_vec());
        let (et, ef, etab) = (esc(&typ), esc(&func), esc(&table));
        if mget(&macros, &typ).is_some() || mget(&macros, &func).is_some() || mget(&macros, &table).is_some() {
            continue;
        }
        if count_prefix(&format!(r"\b{ef}\s*\([^;{{}}]*\)\s*\{{"), head) != 1 {
            continue;
        }
        if re(&format!(r"\b(?:volatile|_Atomic)\b[^;\n]*\b{etab}\b")).search(&hclean, 0).is_some() {
            continue;
        }
        if qc.iter().any(|t| re(&format!(r"\b{}\s+\**\s*{etab}\b", esc(t))).search(&hclean, 0).is_some()) {
            continue;
        }
        let pair = re(&format!(r"\btypedef\s+struct\s*\{{\s*u16\s+({IDENT})\s*;\s*u16\s+({IDENT})\s*;\s*\}}\s*{et}\s*;"));
        let types = finditer(&pair, head, 0, head.len());
        if types.len() != 1 || group(head, &types[0], 1) == group(head, &types[0], 2) {
            continue;
        }
        if count_prefix(&format!(r"\bextern\s+u16\s+{etab}\s*\[\s*\]\s*\[\s*2\s*\]\s*;"), head) != 1 {
            continue;
        }
        let (x, y) = (group(head, &types[0], 1).to_vec(), group(head, &types[0], 2).to_vec());
        if mget(&macros, &x).is_some() || mget(&macros, &y).is_some() {
            continue;
        }
        let from = clean[..part.opening].iter().rposition(|&c| c == '}').map_or(0, |i| i + 1);
        let active = slice(&clean, from, part.end);
        let alt = format!("{etab}|{ef}|u16|u32");
        let shadow = format!(r"\b{IDENT}(?:\s+\**\s*|\s*\*+\s*)(?:{alt})\s*(?=[;=,\[)]|$)");
        let typeof_shadow = format!(r"\b(?:__typeof__|typeof)\s*\([^;{{}}]*\)\s*\**\s*(?:{alt})\s*(?=[;=,\[])");
        let multi = format!(r"\b{IDENT}\s+[^;{{}}()]*,\s*\**\s*(?:{alt})\s*(?:[;=,\[])");
        let pointer_shadow = format!(r"\(\s*\*+\s*(?:{alt})\s*\)");
        if any_search(&[shadow, typeof_shadow, multi, pointer_shadow], active) {
            continue;
        }
        let access = re(&format!(r"\b{ef}\s*\(\s*({IDENT}\s*\.\s*{IDENT})\s*\)\s*->\s*({}|{})\b", esc(&x), esc(&y)));
        let body = slice(&clean, part.opening + 1, part.end);
        for call in finditer(&re_m(&format!(r"^[ \t]*({IDENT})\s*\(")), body, 0, body.len()) {
            let start = part.opening + 1 + call[2].unwrap();
            let cname = group(body, &call, 1);
            if ["if", "while", "for", "switch", "return"].iter().any(|k| cname == cs(k).as_slice()) || cname == func.as_slice() || mget(&macros, cname).is_some() {
                continue;
            }
            let lead = rstrip(slice(&clean, part.opening + 1, start));
            if !matches!(lead.last(), None | Some(';') | Some('{') | Some('}')) {
                continue;
            }
            let opening = part.opening + 1 + call[1].unwrap() - 1;
            let Some(end) = close(&clean, opening, '(', ')').filter(|&e| e != 0) else { continue };
            let tail = slice(&clean, end, part.end);
            let Some(semi_m) = re(r"\s*;").match_at(tail, 0) else { continue };
            let semi = end + semi_m[1].unwrap();
            let args = slice(&clean, opening + 1, end - 1);
            let hits = finditer(&access, args, 0, args.len());
            if hits.len() != 2 || group(args, &hits[0], 2) != x.as_slice() || group(args, &hits[1], 2) != y.as_slice() || group(args, &hits[0], 1) != group(args, &hits[1], 1) {
                continue;
            }
            let index = group(args, &hits[0], 1).to_vec();
            if !byte_record_index(&index, &clean, &hclean, &macros, active) || !pure(&index, &macros, 0) {
                continue;
            }
            let stripped = super::csource::sub(&access, args, &cs("__repair_coord_value"));
            if !split_args(&stripped).iter().all(|&(a, b)| pure(&stripped[a..b], &macros, 0)) {
                continue;
            }
            let tokens: BTreeSet<Text> = idents(&stripped).into_iter().collect();
            let index_macro = {
                let m = re(IDENT).match_at(&index, 0).unwrap();
                index[..m[1].unwrap()].to_vec()
            };
            if tokens.iter().any(|t| mget(&macros, t).is_some() && *t != index_macro) {
                continue;
            }
            let alt_tokens: Vec<String> = tokens.iter().map(|t| esc(t)).collect();
            let joined = alt_tokens.join("|");
            if qc.iter().any(|q| re(&format!(r"\b{}\s+\**\s*(?:{joined})\b", esc(q))).search(&context, 0).is_some()) {
                continue;
            }
            if tokens.iter().any(|t| re(&format!(r"\b(?:volatile|_Atomic)\b[^;\n]*\b{}\b", esc(t))).search(&context, 0).is_some()) {
                continue;
            }
            let original = slice(source, start, semi);
            let open = original.iter().position(|&c| c == '(').unwrap();
            let rpar = original.iter().rposition(|&c| c == ')').unwrap();
            let call_args = &original[open + 1..rpar.max(open + 1)];
            let (h0, h1) = (span(&hits[0], 0), span(&hits[1], 0));
            let replaced = edit(call_args, &[(h0.0, h0.1, cs(&format!("*{px}"))), (h1.0, h1.1, cs(&format!("{py}[1]")))]);
            let mut call_text = original[..open + 1].to_vec();
            call_text.extend(replaced);
            call_text.extend_from_slice(slice_from(original, rpar));
            let code = format!(
                "{{ u32 {offset}, {base}; u16 *{px}, *{py}; {offset} = (u32){} * 4; {base} = (u32){}; do {{ {px} = (u16 *)({offset} + {base}); }} while (0); {py} = (u16 *)({base} + {offset}); {} }}",
                s(&index),
                s(&table),
                s(&call_text)
            );
            result.push((cs(FAMILY), edit(source, &[(start, semi, cs(&code))])));
            if result.len() >= LIMIT {
                return result;
            }
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "paired_coordinate_address.variants" => {
            if a.len() != 4 || a[0] == "none" || a[1] == "none" || a[2] == "none" {
                return Some("ni".into());
            }
            let flags: Vec<Text> = if a[3] == "none" {
                vec![]
            } else if a[3].starts_with('[') {
                let raw = items(a[3]);
                if raw.iter().any(|i| *i == "none" || i.starts_with('[')) {
                    return Some("ni".into());
                }
                raw.iter().map(|i| text(i)).collect()
            } else {
                // a string: `str.split()` on whitespace
                let t = text(a[3]);
                t.split(|&c| crate::scan::py_isspace(c)).filter(|w| !w.is_empty()).map(|w| w.to_vec()).collect()
            };
            Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2]), &flags), |(f, t)| tuple(&[super::fmt::s(f), super::fmt::s(t)])))
        }
        _ => None,
    }
}


