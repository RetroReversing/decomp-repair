//! captured_repairs.py: three captured-shape repairs (call arity with its prototype, byte offsets on struct pointers, a
//! flat switch of argument assignments folded into one call per arm). Complete for every argument.
use super::csource::{blank, find, strip};
use super::m2cfix::split_top_level;
use super::pattern_repairs::{close, close_paren, finditer, re, slice, slice_from};
use super::wave3_m_util::{fullmatch, grp, span};
use super::cs;
use std::collections::BTreeSet;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;

const ID: &str = r"[A-Za-z_]\w*";

fn p(pattern: &str) -> String { pattern.replace("<ID>", ID) }

fn fm(pattern: &str, t: &[char]) -> bool { fullmatch(&[&cs(pattern)], 0, t).is_some() }

fn join(parts: &[Text], sep: &str) -> Text {
    let mut out = vec![];
    for (i, x) in parts.iter().enumerate() {
        if i > 0 { out.extend(cs(sep)); }
        out.extend_from_slice(x);
    }
    out
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some((lo, hi)) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = clean[..hi.min(clean.len())].iter().enumerate().skip(lo).find(|(_, &c)| c == '{').map(|(i, _)| i) else { return vec![] };
    if slice(&clean, opening, hi).contains(&'#') || re(r"\b(?:volatile|vu8|vu16|vu32)\b").search(&clean, 0).is_some() { return vec![]; }
    let mut result: Vec<(String, Text)> = vec![];
    let body = slice(&clean, opening, hi).to_vec();
    let emit = |family: &str, edits: &[(usize, usize, Text)], result: &mut Vec<(String, Text)>| {
        let mut text = source.to_vec();
        let mut sorted = edits.to_vec();
        sorted.sort();
        for (a, b, new) in sorted.into_iter().rev() {
            let mut t = text[..a.min(text.len())].to_vec();
            t.extend(new);
            t.extend_from_slice(slice_from(&text, b));
            text = t;
        }
        if text != source && !result.iter().any(|(f, t)| f == family && *t == text) { result.push((family.to_string(), text)); }
    };
    let count = |result: &Vec<(String, Text)>, f: &str| result.iter().filter(|(x, _)| x == f).count();
    let simple = p(r"(?:(?&)?<ID>(?:(?:->|\.)<ID>)*|(?:\([su](?:8|16|32)\))?(?:0x[0-9A-Fa-f]+|[0-9]+))");

    for call in finditer(&re(&p(r"\b(<ID>)\s*\(")), &body, 0, body.len()) {
        let callee = grp(&body, &call, 1).unwrap().to_vec();
        if ["if", "while", "for", "switch", "sizeof"].iter().any(|k| cs(k) == callee) { continue; }
        let Some(end) = close_paren(&body, call[1].unwrap() - 1) else { continue };
        let args = split_top_level(slice(&body, call[1].unwrap(), end - 1));
        let c: String = callee.iter().collect();
        if args.len() < 3 || args.len() > 8 || finditer(&re(&format!(r"\b{c}\s*\(")), &body, 0, body.len()).len() != 1 { continue; }
        let proto: Vec<Caps> = finditer(&re(&format!(r"\b(?:extern\s+)?(?:void|s32|u32|int|unsigned\s+int)\s+{c}\s*\(([^;{{}}]*)\)\s*;")), &clean, 0, opening);
        if proto.len() != 1 { continue; }
        let declaration = &proto[0];
        let dtext = grp(&clean, declaration, 1).unwrap().to_vec();
        let types: Vec<Text> = if strip(&dtext).is_empty() { vec![] } else { split_top_level(&dtext) };
        if !types.is_empty() && (types.len() != args.len() || dtext.windows(3).any(|w| w == ['.', '.', '.'])) { continue; }
        let (d1s, d1e) = span(declaration, 1);
        for n in 2..=3usize.min(args.len() - 1) {
            if !args[args.len() - n..].iter().all(|x| fm(&simple, strip(x))) { continue; }
            let kept = &args[..args.len() - n];
            let mut edits = vec![(opening + call[1].unwrap(), opening + end - 1, join(kept, ", "))];
            if !types.is_empty() { edits.push((d1s, d1e, join(&types[..types.len() - n], ", "))); }
            emit("call_arity", &edits, &mut result);
            if types.is_empty() && kept.iter().all(|x| fm(r"(?:0x[0-9a-fA-F]+|\d+)", strip(x))) {
                let mut more = edits.clone();
                more.push((d1s, d1e, join(&vec![cs("int"); kept.len()], ", ")));
                emit("call_arity", &more, &mut result);
            }
        }
        if count(&result, "call_arity") >= 4 { break; }
    }

    let structs: BTreeSet<Text> = finditer(&re(&p(r"\btypedef\s+struct(?:\s+\w+)?\s*\{[^{}]*\}\s*(<ID>)\s*;")), &clean, 0, clean.len())
        .iter().map(|m| grp(&clean, m, 1).unwrap().to_vec()).collect();
    for typ in &structs {
        let t: String = typ.iter().collect();
        let head = slice(&clean, 0, hi);
        let pointers: BTreeSet<Text> = finditer(&re(&p(&format!(r"\b{t}\s*\*\s*(<ID>)\b"))), head, 0, head.len())
            .iter().map(|m| grp(head, m, 1).unwrap().to_vec()).collect();
        let mut all_hits: Vec<(Text, Caps)> = vec![];
        for pointer in &pointers {
            let pn: String = pointer.iter().collect();
            for h in finditer(&re(&format!(r"\b{pn}\s*\+\s*(0x[0-9A-Fa-f]+|\d+)(?![\w.])")), &body, 0, body.len()) { all_hits.push((pointer.clone(), h)); }
        }
        if all_hits.is_empty() || all_hits.len() > 12 { continue; }
        for byte in ["unsigned char", "char"] {
            let edits: Vec<(usize, usize, Text)> = all_hits.iter().map(|(pointer, h)| {
                let pn: String = pointer.iter().collect();
                let k: String = grp(&body, h, 1).unwrap().iter().collect();
                (opening + h[0].unwrap(), opening + h[1].unwrap(), cs(&format!("(({byte} *){pn} + {k})")))
            }).collect();
            emit("struct_byte_offset", &edits, &mut result);
        }
        if count(&result, "struct_byte_offset") >= 4 { break; }
    }

    for sw in finditer(&re(r"\bswitch\s*\("), &body, 0, body.len()) {
        let cond_end = close_paren(&body, sw[1].unwrap() - 1);
        let brace = body[cond_end.unwrap_or(body.len())..].iter().position(|&c| c == '{').map(|i| i + cond_end.unwrap_or(body.len()));
        let (Some(cond_end), Some(brace)) = (cond_end, brace) else { continue };
        if !strip(&body[cond_end..brace]).is_empty() { continue; }
        let Some(end) = close(&body, brace, '{', '}') else { continue };
        let Some(tail) = re(&p(r"\s*([^;{}]+?)\b(<ID>)\s*\(([^;{}]*)\)\s*;")).match_at(&body[end..], 0) else { continue };
        let tb = &body[end..];
        if !grp(tb, &tail, 1).unwrap().contains(&'=') { continue; }
        let args = split_top_level(grp(tb, &tail, 3).unwrap());
        let inner = slice(&body, brace + 1, end - 1);
        let arms = finditer(&re(r"\b(?:case\s+[^:;{}]+|default)\s*:"), inner, 0, inner.len());
        if !(2..=8).contains(&arms.len()) || !arms.iter().any(|a| inner[a[0].unwrap()..].starts_with(&cs("default"))) { continue; }
        let mut edits: Vec<(usize, usize, Text)> = vec![];
        let mut variables: BTreeSet<Text> = BTreeSet::new();
        let mut valid = true;
        for (i, arm) in arms.iter().enumerate() {
            let start = brace + 1 + arm[1].unwrap();
            let stop = brace + 1 + if i + 1 < arms.len() { arms[i + 1][0].unwrap() } else { end - brace - 2 };
            let arm_text = slice(&body, start, stop);
            let pat = p(r"\s*((?:<ID>\s*=\s*&?<ID>\s*;\s*|<ID>\s*=\s*(?:0x[0-9A-Fa-f]+|\d+)\s*;\s*)+)break\s*;\s*");
            let Some(parsed) = fullmatch(&[&cs(&pat)], 0, arm_text) else { valid = false; break };
            let ptext = grp(arm_text, &parsed, 1).unwrap();
            let mut values: Vec<(Text, Text)> = vec![];
            for m in finditer(&re(&p(r"(<ID>)\s*=\s*(&?<ID>|0x[0-9A-Fa-f]+|\d+)\s*;")), ptext, 0, ptext.len()) {
                let (k, v) = (grp(ptext, &m, 1).unwrap().to_vec(), grp(ptext, &m, 2).unwrap().to_vec());
                match values.iter_mut().find(|x| x.0 == k) { Some(x) => x.1 = v, None => values.push((k, v)) }
            }
            for (k, _) in &values { variables.insert(k.clone()); }
            if !values.iter().all(|(k, _)| args.iter().any(|a| strip(a) == k.as_slice())) { valid = false; break; }
            let replaced: Vec<Text> = args.iter().map(|a| {
                let a = strip(a);
                values.iter().find(|x| x.0 == a).map_or(a.to_vec(), |x| x.1.clone())
            }).collect();
            let mut call_text = grp(tb, &tail, 1).unwrap().to_vec();
            call_text.extend_from_slice(grp(tb, &tail, 2).unwrap());
            call_text.push('(');
            call_text.extend(join(&replaced, ", "));
            call_text.extend(cs("); break;"));
            let mut rep = vec!['\n'];
            rep.extend(call_text);
            rep.push('\n');
            edits.push((opening + start, opening + stop, rep));
        }
        let after = slice_from(&body, end + tail[1].unwrap());
        if valid && !variables.iter().any(|v| re(&format!(r"\b{}\b", v.iter().collect::<String>())).search(after, 0).is_some()) {
            edits.push((opening + end, opening + end + tail[1].unwrap(), vec![]));
            emit("switch_call", &edits, &mut result);
        }
        if count(&result, "switch_call") >= 2 { break; }
    }
    result.into_iter().map(|(f, t)| (cs(&f), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "captured_repairs.variants" => {
            let mut v = variants(&text(a[0]), &text(a[1]));
            v.retain(|(f, _)| *f != cs("call_arity"));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
