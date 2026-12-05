//! masked_select_steps.py: a one-expression select written step by step into the same local, and a loaded narrow value
//! re-narrowed in a call loop. Complete for every argument except where `int(x, 0)` is beyond 128 bits (treated as
//! nonzero, which is what the Python would see); where the Python raises (`int('010', 0)`) the answer is `ni`.
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{close, finditer, re, re_m, slice, slice_from};
use super::wave3_m_util::int0;
use super::{cs, escape, rx};
use crate::pyre::DOTALL;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;
type R<T> = Result<T, ()>;
type Site = (usize, usize, Text);

const MAX_SITES: usize = 6;
const NUMBER: &str = r"0[xX][0-9a-fA-F]+|\d+";
const WIDE: &str = r"(?:s32|u32|int|unsigned(?:\s+int)?)";

fn grp<'a>(t: &'a [char], c: &Caps, k: usize) -> &'a [char] { &t[c[2 * k].unwrap()..c[2 * k + 1].unwrap()] }
fn cat(parts: &[&[char]]) -> Text { parts.iter().flat_map(|p| p.iter().copied()).collect() }
fn lit(t: &str) -> Text { cs(t) }
fn join_s(t: &[char]) -> String { t.iter().collect() }

fn wide(clean: &[char], name: &[char]) -> bool {
    re(&format!(r"\b{WIDE}\s+{}\s*[;=]", join_s(&escape(name)))).search(clean, 0).is_some()
}

/// `_steps(out, condition)`.
fn steps(out: &[char], condition: &[char]) -> R<Option<Vec<Text>>> {
    let cond = super::csource::strip(condition);
    let compare = rx(&[&lit(&format!(r"^(.+?)\s*(==|!=)\s*({NUMBER})$"))], DOTALL);
    let Some(c) = compare.match_at(cond, 0) else { return Ok(None) };
    let left = super::csource::strip(grp(cond, &c, 1));
    let (op, right) = (grp(cond, &c, 2), grp(cond, &c, 3));
    let masked = re(&format!(r"^\(\s*([^()&|]+(?:\[[^\[\]]*(?:\[[^\[\]]*\])?[^\[\]]*\])?)\s*&\s*({NUMBER})\s*\)$")).match_at(left, 0);
    let zero = int0(right)? == Some(0);
    let o = out;
    let first: Vec<Text> = if zero {
        match masked {
            Some(m) => vec![
                cat(&[o, &lit(" = "), super::csource::strip(grp(left, &m, 1)), &lit(";")]),
                cat(&[o, &lit(" &= "), grp(left, &m, 2), &lit(";")]),
            ],
            None => vec![cat(&[o, &lit(" = "), left, &lit(";")])],
        }
    } else {
        vec![cat(&[o, &lit(" = "), left, &lit(" ^ "), right, &lit(";")])]
    };
    let mut all = first;
    all.push(cat(&[o, &lit(" = "), o, &lit(" "), op, &lit(" 0;")]));
    all.push(cat(&[o, &lit(" = -"), o, &lit(";")]));
    all.push(cat(&[o, &lit(" = (u8) "), o, &lit(";")]));
    Ok(Some(all))
}

/// `_selects(source, part)`.
fn selects(source: &[char], part: &View) -> R<Vec<Site>> {
    let mut found = vec![];
    let tail_re = re(&format!(r"\s*\|\s*({NUMBER})\s*;"));
    for hit in finditer(&re_m(&format!(r"^([ \t]*)({IDENT})\s*=\s*\(\s*u8\s*\)\s*-\s*\(")), &part.clean, part.opening, part.end) {
        let opening = hit[1].unwrap() - 1;
        let out = grp(&part.clean, &hit, 2);
        let Some(mut closing) = close(&part.clean, opening, '(', ')') else { continue };
        if !wide(&part.clean, out) { continue; }
        if part.clean.get(closing - 1) != Some(&')') { closing += 1; }
        let Some(tail) = tail_re.match_at(&part.clean, closing) else { continue };
        let Some(mut st) = steps(out, slice(source, opening + 1, closing - 1))? else { continue };
        if re(&format!(r"\b{}\b", join_s(out))).search(slice(&part.clean, opening, closing), 0).is_some() { continue; }
        st.push(cat(&[out, &lit(" |= "), grp(&part.clean, &tail, 1), &lit(";")]));
        let lead = grp(&part.clean, &hit, 1);
        let sep = cat(&[&lit("\n"), lead]);
        let mut text = lead.to_vec();
        for (k, line) in st.iter().enumerate() {
            if k > 0 { text.extend_from_slice(&sep); }
            text.extend_from_slice(line);
        }
        found.push((hit[0].unwrap(), tail[1].unwrap(), text));
    }
    Ok(found)
}

/// `_call_loops(part)`: braced loop bodies that call something.
fn call_loops(part: &View) -> Vec<(usize, usize)> {
    let clean = &part.clean;
    let mut found = vec![];
    let call = re(&format!(r"\b(?!if\b|for\b|while\b|switch\b){IDENT}\s*\("));
    for lp in finditer(&re(r"\b(?:for|while)\s*\(|\bdo\s*\{"), clean, part.opening, part.end) {
        let mut brace = lp[1].unwrap() - 1;
        if clean[brace] != '{' {
            let Some(header) = close(clean, brace, '(', ')') else { continue };
            let lo = header - 1;
            let hi = (header + 4).min(clean.len());
            match (lo..hi).find(|&i| clean[i] == '{') { Some(b) => brace = b, None => continue }
        }
        if let Some(end) = close(clean, brace, '{', '}') {
            if call.search(slice(clean, brace, end), 0).is_some() { found.push((brace, end)); }
        }
    }
    found
}

/// `_narrows(source, part, header)`.
fn narrows(source: &[char], part: &View, header: &[char]) -> Vec<Site> {
    let mut context = source.to_vec();
    context.push('\n');
    context.extend_from_slice(header);
    let mut found: std::collections::BTreeMap<usize, Site> = Default::default();
    let load_re = re_m(&format!(r"^([ \t]*)({IDENT})\s*=\s*({IDENT})\s*\[[^;{{}}]*\]\s*;"));
    for (start, end) in call_loops(part) {
        for load in finditer(&load_re, &part.clean, 0, end) {
            let out = grp(&part.clean, &load, 2);
            if load[0].unwrap() < start || !wide(&part.clean, out) { continue; }
            let table = join_s(grp(&part.clean, &load, 3));
            if let Some(w) = re(&format!(r"\bextern\s+(u8|u16)\s+{table}\s*\[")).search(&context, 0) {
                let e = load[1].unwrap();
                let text = cat(&[&lit("\n"), grp(&part.clean, &load, 1), out, &lit(" = ("), grp(&context, &w, 1), &lit(") "), out, &lit(";")]);
                found.insert(e, (e, e, text));
            }
        }
    }
    found.into_values().collect()
}

/// `variants(source, name, header='')`; `None` when the Python raises.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let mut sel = selects(source, &part).ok()?;
    sel.truncate(MAX_SITES);
    let mut nar = narrows(source, &part, header);
    nar.truncate(MAX_SITES);
    let mut out = vec![];
    let _ = slice_from;
    if !sel.is_empty() {
        out.push((lit("masked_select_steps"), edit(source, &sel)));
        if sel.len() > 1 {
            for site in &sel { out.push((lit("masked_select_steps"), edit(source, std::slice::from_ref(site)))); }
        }
    }
    for site in &nar {
        out.push((lit("loop_narrow_self_reassign"), edit(source, std::slice::from_ref(site))));
        if !sel.is_empty() {
            let mut all = sel.clone();
            all.push(site.clone());
            out.push((lit("loop_narrow_self_reassign"), edit(source, &all)));
        }
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "masked_select_steps.variants" => {
            let Some(v) = variants(&text(a[0]), &text(a[1]), &text(a[2])) else { return Some("ni".into()) };
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
