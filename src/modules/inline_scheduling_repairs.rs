//! inline_scheduling_repairs.py: bounded GCC scheduling hypotheses (inline identities, expression placement, stack
//! address temporaries, structured loops, argument masks, swapped assignments, hoisted loop invariants).
//! Public Python-named functions: `comparison_literal`, `singles`, `variants`. `None` ("ni") when a sibling hands back.
use super::cs;
use super::csource::strip;
use super::integer_repair_support::{edit, locals_for, view, View, IDENT, NUMBER};
use super::pattern_repairs::{close, finditer, group, py_int, re, slice, span};
use super::wave24a_util::{esc, fullmatch};
use super::{argument_mask_repairs, structured_loop_repairs};
use std::collections::BTreeSet;

type Text = Vec<char>;
type Cand = (String, Text);

const INT_TYPES: [&str; 3] = ["int", "s32", "signed int"];

/// `comparison_literal(text)`.
pub fn comparison_literal(text: &[char]) -> bool {
    let t = strip(text);
    let mut t: &[char] = t;
    while let Some(c) = t.first() {
        if *c == '(' || *c == ')' { t = &t[1..]; } else { break; }
    }
    while let Some(c) = t.last() {
        if *c == '(' || *c == ')' { t = &t[..t.len() - 1]; } else { break; }
    }
    let t: Text = t.iter().copied().filter(|&c| c != ' ').collect();
    if matches!(t.last(), Some('u' | 'U' | 'l' | 'L')) {
        return false;
    }
    let lower: String = t.iter().collect::<String>().to_lowercase();
    let base = if lower.contains("0x") { 16 } else { 10 };
    match py_int(&t, base) {
        Some(v) => -(1i128 << 31) <= v && v < (1i128 << 31),
        None => false,
    }
}

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn find_in(source: &[char], needle: &str) -> bool {
    let n = cs(needle);
    source.windows(n.len()).any(|w| w == n.as_slice())
}

fn idents(t: &[char]) -> Vec<Text> {
    re(IDENT).find_all(t).iter().map(|m| t[m[0].unwrap()..m[1].unwrap()].to_vec()).collect()
}

fn balanced(body: &[char], upto: usize) -> bool {
    let b = &body[..upto];
    b.iter().filter(|&&c| c == '(').count() == b.iter().filter(|&&c| c == ')').count()
}

/// `singles(source, name, header='')`; `None`: a sibling handed the call back.
pub fn singles(source: &[char], name: &[char], header: &[char]) -> Option<Vec<Cand>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if re(r"\b(?:volatile|asm|__asm__)\b").search(&part.clean, 0).is_some() {
        return Some(vec![]);
    }
    let mut decls: Vec<(Text, Text)> = vec![];
    for d in locals_for(&part) {
        let (n, t) = (d.name(&part).to_vec(), d.type_(&part).to_vec());
        match decls.iter_mut().find(|(k, _)| *k == n) {
            Some(e) => e.1 = t,
            None => decls.push((n, t)),
        }
    }
    let get = |n: &[char]| decls.iter().find(|(k, _)| k == n).map(|(_, t)| t.clone());
    let is_int = |t: &[char]| INT_TYPES.iter().any(|k| cs(k) == t);
    let body = part.body();
    let off = part.opening + 1;
    let mut result: Vec<Cand> = vec![];

    let helper = |result: &mut Vec<Cand>, start: usize, end: usize, expression: String, typ: &str, arguments: &str, body_: &str| {
        let fresh = "__repair_inline";
        if find_in(source, fresh) {
            return;
        }
        let definition = format!("static __inline__ {typ} {fresh}({arguments}) {{ return {body_}; }}\n");
        let mut t = cs(&definition);
        t.extend(edit(source, &[(start, end, cs(&expression))]));
        result.push(("inline_scalar_shape".into(), t));
    };

    let cmp = re(&format!(r"\b({IDENT})\s*(<|>)\s*(-?\s*{NUMBER})"));
    for hit in finditer(&cmp, body, 0, body.len()).into_iter().take(4) {
        let Some(typ) = get(group(body, &hit, 1)) else { continue };
        if !is_int(&typ) || !comparison_literal(group(body, &hit, 3)) {
            continue;
        }
        let typ = s(&typ);
        let (v, op, lit) = (s(group(body, &hit, 1)), s(group(body, &hit, 2)), s(group(body, &hit, 3)));
        let a = off + hit[0].unwrap();
        let e = off + hit[1].unwrap();
        helper(&mut result, a, e, format!("__repair_inline({v}, {lit})"), "int", &format!("{typ} a, {typ} b"), &format!("a {op} b"));
        let rev = if op == ">" { "<" } else { ">" };
        helper(&mut result, a, e, format!("__repair_inline({lit}, {v})"), "int", &format!("{typ} a, {typ} b"), &format!("a {rev} b"));
    }
    for (op, reverse) in [("<", ">"), (">", "<")] {
        let hits = finditer(&re(&format!(r"\b({IDENT})\s*{op}\s*((?:\(\s*-?\s*{NUMBER}\s*\))|(?:-?\s*{NUMBER}))")), body, 0, body.len());
        let mut types: Vec<Text> = vec![];
        for (_, t) in &decls {
            if !types.contains(t) {
                types.push(t.clone());
            }
        }
        for typ in types {
            if !is_int(&typ) {
                continue;
            }
            let matching: Vec<&Vec<Option<usize>>> = hits.iter().filter(|h| get(group(body, h, 1)).map_or(false, |t| t == typ) && comparison_literal(group(body, h, 2))).collect();
            if !(2..=8).contains(&matching.len()) || find_in(source, "__repair_inline") {
                continue;
            }
            let edits: Vec<_> = matching.iter().map(|h| (off + h[0].unwrap(), off + h[1].unwrap(), cs(&format!("__repair_inline({}, {})", s(group(body, h, 2)), s(group(body, h, 1)))))).collect();
            let mut t = cs(&format!("static __inline__ int __repair_inline({} a, {} b) {{ return a {reverse} b; }}\n", s(&typ), s(&typ)));
            t.extend(edit(source, &edits));
            result.insert(0, ("inline_scalar_shape".into(), t));
        }
    }
    let loads = re(&format!(r"\b({IDENT})\s*=\s*([^;{{}}]+);"));
    for hit in finditer(&loads, body, 0, body.len()).into_iter().take(64) {
        let Some(typ) = get(group(body, &hit, 1)) else { continue };
        let expr = strip(group(body, &hit, 2));
        if !expr.starts_with(&['*'])
            || re(&format!(r"\+\+|--|=(?!=)|\b{IDENT}\s*\(")).search(expr, 0).is_some()
            || fullmatch(r"[\w\s*()+.>\[\]-]+", expr).is_none()
        {
            continue;
        }
        let (a, b) = span(&hit, 2);
        helper(&mut result, off + a, off + b, format!("__repair_inline({})", s(expr)), &s(&typ), &format!("{} a", s(&typ)), "a");
    }
    let float_re = re(&format!(r"\b(?:float|f32)\s+({IDENT})\s*;"));
    let floats: BTreeSet<Text> = finditer(&float_re, body, 0, body.len()).iter().map(|m| group(body, m, 1).to_vec()).collect();
    for hit in finditer(&re(&format!(r"\b({IDENT})\s*\*\s*(\d+\.\d+[fF])")), body, 0, body.len()).into_iter().take(4) {
        if floats.contains(group(body, &hit, 1)) {
            helper(&mut result, off + hit[0].unwrap(), off + hit[1].unwrap(), format!("__repair_inline({})", s(group(body, &hit, 1))), "float", "float a", &format!("a * {}", s(group(body, &hit, 2))));
        }
    }
    let value = re(&format!(r"(?<=[;{{}}])\s*({IDENT})\s*=\s*({IDENT})\s*([+*])\s*({IDENT}|{NUMBER})\s*;"));
    for hit in finditer(&value, body, 0, body.len()) {
        if !balanced(body, hit[0].unwrap()) {
            continue;
        }
        let (lhs, left, op, right) = (group(body, &hit, 1), group(body, &hit, 2), group(body, &hit, 3), group(body, &hit, 4));
        let (Some(tl), Some(tleft)) = (get(lhs), get(left)) else { continue };
        let tr = get(right);
        if tr.is_none() && fullmatch(NUMBER, right).is_none() {
            continue;
        }
        if tleft != tl || tr.map_or(false, |t| t != tl) {
            continue;
        }
        if find_in(source, "__repair_value") {
            continue;
        }
        let rep = format!("{{ {} __repair_value; __repair_value = {} {} {}; {} = __repair_value; }}", s(&tl), s(left), s(op), s(right), s(lhs));
        result.push(("expression_placement".into(), edit(source, &[(off + hit[0].unwrap(), off + hit[1].unwrap(), cs(&rep))])));
    }
    let mut arrays: Vec<(Text, Text)> = vec![];
    for d in finditer(&re(&format!(r"\b(s32|u32|int|float|f32)\s+({IDENT})\s*\[\s*\d+\s*\]\s*;")), body, 0, body.len()) {
        let (n, t) = (group(body, &d, 2).to_vec(), group(body, &d, 1).to_vec());
        match arrays.iter_mut().find(|(k, _)| *k == n) {
            Some(e) => e.1 = t,
            None => arrays.push((n, t)),
        }
    }
    let calls = re(&format!(r"(?<=[;{{}}])\s*({IDENT})\s*\(([^;{{}}]*)\)\s*;"));
    let addr = re(&format!(r"(?&)\s*({IDENT})\s*\[\s*0\s*\]"));
    for hit in finditer(&calls, body, 0, body.len()) {
        if !balanced(body, hit[0].unwrap()) {
            continue;
        }
        let args = group(body, &hit, 2);
        for address in finditer(&addr, args, 0, args.len()) {
            let array = group(args, &address, 1);
            let Some((_, ty)) = arrays.iter().find(|(k, _)| k == array) else { continue };
            if find_in(source, "__repair_address") {
                continue;
            }
            let call = strip(slice(source, off + hit[0].unwrap(), off + hit[1].unwrap()));
            let old = &args[address[0].unwrap()..address[1].unwrap()];
            let n = call.windows(old.len()).filter(|w| *w == old).count();
            // non-overlapping count, as `str.count`
            let mut count = 0;
            let mut i = 0;
            while i + old.len() <= call.len() {
                if &call[i..i + old.len()] == old { count += 1; i += old.len(); } else { i += 1; }
            }
            let _ = n;
            if count != 1 {
                continue;
            }
            let replaced = super::csource::sub(&re(&esc(old)), call, &cs("__repair_address"));
            let rep = format!("{{ {} *__repair_address; __repair_address = {}; {} __repair_address = 0; }}", s(ty), s(old), s(&replaced));
            result.push(("stack_address_temporary".into(), edit(source, &[(off + hit[0].unwrap(), off + hit[1].unwrap(), cs(&rep))])));
        }
    }
    for (f, t) in structured_loop_repairs::variants(source, name)? {
        result.push((s(&f), t));
    }
    match argument_mask_repairs::variants(source, name, header) {
        Ok(v) => {
            for (f, t) in v {
                result.push((f.to_string(), t));
            }
        }
        Err(_) => return None,
    }
    swaps_and_hoists(source, &part, &decls, &mut result);
    // Round-robin the families.
    let mut pools: Vec<(String, Vec<Text>)> = vec![];
    let mut seen: Vec<Cand> = vec![];
    for c in result {
        if seen.contains(&c) {
            continue;
        }
        seen.push(c.clone());
        match pools.iter_mut().find(|(f, _)| *f == c.0) {
            Some(p) => p.1.push(c.1),
            None => pools.push((c.0, vec![c.1])),
        }
    }
    let mut selected: Vec<Cand> = vec![];
    for p in pools.iter_mut() {
        p.1.reverse();
    }
    while pools.iter().any(|p| !p.1.is_empty()) && selected.len() < 24 {
        for p in pools.iter_mut() {
            if !p.1.is_empty() && selected.len() < 24 {
                selected.push((p.0.clone(), p.1.pop().unwrap()));
            }
        }
    }
    Some(selected)
}

fn swaps_and_hoists(source: &[char], part: &View, decls: &[(Text, Text)], result: &mut Vec<Cand>) {
    let body = part.body();
    let off = part.opening + 1;
    let has = |n: &[char]| decls.iter().any(|(k, _)| k == n);
    let ty = |n: &[char]| decls.iter().find(|(k, _)| k == n).map(|(_, t)| t.clone());
    let scalar = format!(r"{IDENT}(?:\s*[+*]\s*(?:{IDENT}|{NUMBER}))?");
    let pair = re(&format!(r"(?<=[;{{}}])\s*({IDENT})\s*=\s*({scalar});\s*({IDENT})\s*=\s*({scalar});"));
    for hit in finditer(&pair, body, 0, body.len()) {
        if !balanced(body, hit[0].unwrap()) {
            continue;
        }
        let (a, x, b, y) = (group(body, &hit, 1), group(body, &hit, 2), group(body, &hit, 3), group(body, &hit, 4));
        let mut joined = x.to_vec();
        joined.push(' ');
        joined.extend_from_slice(y);
        let refs: BTreeSet<Text> = idents(&joined).into_iter().collect();
        let mut all = refs.clone();
        all.insert(a.to_vec());
        all.insert(b.to_vec());
        if a == b || all.iter().any(|v| !has(v)) || refs.contains(a) || refs.contains(b) {
            continue;
        }
        let types: BTreeSet<Text> = all.iter().filter_map(|v| ty(v)).collect();
        if types.len() != 1 {
            continue;
        }
        result.push(("scalar_schedule_order".into(), edit(source, &[(off + hit[0].unwrap(), off + hit[1].unwrap(), cs(&format!("\n{} = {}; {} = {};", s(b), s(y), s(a), s(x))))])));
    }
    let first_re = re(&format!(r"\s*({IDENT})\s*=\s*({scalar});"));
    let jump = re(r"\b(?:goto|break|continue)\b");
    for lp in finditer(&re(r"\bdo\s*\{"), body, 0, body.len()) {
        let opening = off + lp[1].unwrap() - 1;
        let Some(end) = close(&part.clean, opening, '{', '}').filter(|&e| e != 0) else { continue };
        let inner = slice(&part.clean, opening + 1, end - 1);
        let Some(first) = first_re.match_at(inner, 0) else { continue };
        let (lhs, expr) = (group(inner, &first, 1), group(inner, &first, 2));
        let refs: BTreeSet<Text> = idents(expr).into_iter().collect();
        let rest = slice(&part.clean, opening + 1 + first[1].unwrap(), end - 1);
        let mut all = refs.clone();
        all.insert(lhs.to_vec());
        if all.iter().any(|v| !has(v)) || refs.contains(lhs) || jump.search(rest, 0).is_some() {
            continue;
        }
        if all.iter().any(|v| {
            let e = esc(v);
            re(&format!(r"\b{e}\s*(?:=(?!=)|[+*/%&|^-]=|\+\+|--)|(?:\+\+|--)\s*\b{e}\b")).search(rest, 0).is_some()
        }) {
            continue;
        }
        let a = off + lp[0].unwrap();
        result.push(("loop_invariant_placement".into(), edit(source, &[(a, a, cs(&format!("{} = {};\n", s(lhs), s(expr)))), (opening + 1, opening + 1 + first[1].unwrap(), vec![])])));
    }
}

/// `variants(source, name, header='')`; `None`: a sibling handed the call back.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Option<Vec<Cand>> {
    let result = singles(source, name, header)?;
    let mut combined: Vec<Cand> = vec![];
    for (family, first) in result.iter().take(8) {
        for (other, second) in singles(first, name, header)? {
            if other != *family {
                combined.push(("combined_scheduling".into(), second));
                break;
            }
        }
        if combined.len() == 4 {
            break;
        }
    }
    let mut out: Vec<Cand> = vec![];
    for c in result.into_iter().chain(combined) {
        if !out.contains(&c) {
            out.push(c);
        }
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "inline_scheduling_repairs.variants" | "inline_scheduling_repairs.singles" => {
            if a.is_empty() || a.len() > 3 || a.iter().any(|x| *x == "none") || a.len() < 2 {
                return Some("ni".into());
            }
            let header = if a.len() == 3 { text(a[2]) } else { vec![] };
            let r = if name.ends_with("variants") { variants(&text(a[0]), &text(a[1]), &header) } else { singles(&text(a[0]), &text(a[1]), &header) };
            match r {
                Some(v) => Some(list(&v, |(f, t)| tuple(&[super::fmt::s(&cs(f)), super::fmt::s(t)]))),
                None => Some("ni".into()),
            }
        }
        "inline_scheduling_repairs.comparison_literal" => {
            if a.len() != 1 || a[0] == "none" {
                return Some("ni".into());
            }
            Some(b(comparison_literal(&text(a[0]))))
        }
        _ => None,
    }
}
