//! callee_prototype_repairs.py: candidate-owned scalar callee prototypes (narrow formals widened, narrow or wide
//! returns respelled). Texts are `&[char]`, every index a code-point offset.
use super::csource::{find, sub};
use super::integer_repair_support::{calls, edit, split_args, view, INTEGER};
use super::pattern_repairs::{group, re, re_m, span};
use super::repair_preflight::proto_re;
use super::wave3_m_util::fullmatch;
use super::{cs, escape, rx};
use crate::pyre::{DOTALL, IGNORECASE};

type Text = Vec<char>;

const NARROW: [&str; 10] = ["s8", "u8", "s16", "u16", "char", "short", "signed char", "unsigned char", "signed short", "unsigned short"];

/// `' '.join(t.split())`.
fn norm(t: &[char]) -> String {
    t.split(|&c| crate::scan::py_isspace(c)).filter(|w| !w.is_empty()).map(|w| w.iter().collect::<String>()).collect::<Vec<_>>().join(" ")
}

fn esc(t: &[char]) -> String { escape(t).iter().collect() }

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let m2c = rx(&[&cs(r"#ifndef M2C_DEFINES.*?#endif")], DOTALL);
    let directives = sub(&m2c, &part.clean, &[]);
    if re_m(r"^\s*#").search(&directives, 0).is_some() { return vec![]; }
    let clean = &part.clean;
    let prototypes = proto_re().find_all(&clean[..part.opening]);
    let mut result: Vec<(String, Text)> = vec![];
    let in_narrow = |s: &str| NARROW.contains(&s);
    for proto in &prototypes {
        let (ps, pe) = span(proto, 0);
        let callee = group(clean, proto, 1);
        let (as_, ae) = span(proto, 2);
        let params_text = &clean[as_..ae];
        if callee == name || prototypes.iter().filter(|p| group(clean, p, 1) == callee).count() != 1 || find(source, callee).is_some() { continue; }
        let sites = calls(&part, callee);
        if sites.is_empty() || params_text.windows(3).any(|w| w == ['.', '.', '.']) { continue; }
        let mut without: Text = clean[..ps].to_vec();
        without.extend_from_slice(&clean[pe..]);
        let c = esc(callee);
        if re(&format!(r"\b{c}\b(?!\s*\()")).search(&without, 0).is_some() { continue; }
        let param_rx = format!(r"\s*({INTEGER})(?:\s+[A-Za-z_]\w*)?\s*");
        for (start, end) in split_args(params_text) {
            let param = &params_text[start..end];
            let Some(mt) = fullmatch(&[&cs(&param_rx)], 0, param) else { continue };
            let (is, ie) = span(&mt, 1);
            if !in_narrow(&norm(&param[is..ie])) { continue; }
            let offset = as_ + start;
            result.push(("callee_parameter_width".to_string(), edit(source, &[(offset + is, offset + ie, cs("int"))])));
            if result.len() >= 6 { break; }
        }
        let head = re(&format!(r"\s*(?:extern\s+)?({INTEGER})\s+{c}\s*\("));
        let proto_text = &clean[ps..pe];
        let narrow = head.match_at(proto_text, 0);
        let anchor = re(&format!(r"{c}\s*\($"));
        let tail = re(r"(?:[;{}]|\))\s*$|^\s*$");
        let control = re(r"\b(?:if|while)\s*\(\s*$");
        if let Some(n) = &narrow {
            let (ns, ne) = span(n, 1);
            if in_narrow(&norm(&proto_text[ns..ne])) {
                let used = sites.iter().any(|&(start, _)| {
                    let x = sub(&anchor, &clean[part.opening + 1..start], &[]);
                    tail.search(&x, 0).is_none() || control.search(&x, 0).is_some()
                });
                if used {
                    let offset = ps + ns;
                    result.push(("callee_return_wide".to_string(), edit(source, &[(offset, ps + ne, cs("s32"))])));
                    result.push(("callee_return_wide".to_string(), edit(source, &[(offset, ps + ne, cs("u32"))])));
                }
            }
        }
        if let Some(r) = head.match_at(proto_text, 0) {
            let (rs, re_) = span(&r, 1);
            let n = norm(&proto_text[rs..re_]);
            if ["s32", "u32", "int", "signed int", "unsigned int"].contains(&n.as_str()) {
                let assign = re(&format!(r"\b([A-Za-z_]\w*)\s*=\s*{c}\s*\($"));
                for &(start, _) in &sites {
                    let before = &clean[part.opening + 1..start];
                    let Some(a) = assign.search(before, 0) else { continue };
                    let mask_rx = rx(&[&cs(&format!(r"\b{}\s*&\s*0x(FF|FFFF)\b", esc(group(before, &a, 1))))], IGNORECASE);
                    let mut masks: Vec<Text> = vec![];
                    for m in mask_rx.find_all(part.body()) {
                        let g = group(part.body(), &m, 1).to_vec();
                        if !masks.contains(&g) { masks.push(g); }
                    }
                    for mask in &masks {
                        let types = if mask.len() == 2 { ["unsigned char", "signed char"] } else { ["unsigned short", "short"] };
                        for typ in types {
                            let offset = ps + rs;
                            result.push(("callee_return_width".to_string(), edit(source, &[(offset, ps + re_, cs(typ))])));
                        }
                    }
                    if !masks.is_empty() { break; }
                }
            }
        }
        if result.len() >= 10 { break; }
    }
    result.extend(unsigned_formals(source, name));
    let mut out: Vec<(String, Text)> = vec![];
    for item in result { if !out.contains(&item) { out.push(item); } }
    out.truncate(10);
    out
}

/// A callee handed a `u8`/`u16` local through `s32` or `()`: with a `u32` formal IDO passes the unsigned value
/// from the loop's own register instead of a signed copy of it.
fn unsigned_formals(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let mut edits: Vec<(usize, usize, Text)> = vec![];
    // the locals each edit's formal receives: callees handed the same one change together
    let mut handed: Vec<Vec<Text>> = vec![];
    let narrow = |arg: &[char]| {
        let arg: String = arg.iter().collect::<String>().trim().to_string();
        !arg.is_empty()
            && arg.chars().all(|c| c.is_alphanumeric() || c == '_')
            && re_m(&format!(r"(?:^|[;{{(,])\s*(?:u8|u16|unsigned\s+char|unsigned\s+short)\s+{arg}\s*[;,)=]"))
                .search(part.body(), 0)
                .is_some()
    };
    let proto = re_m(r"^[ \t]*(?:extern\s+)?(?:(?:unsigned|signed)\s+)?[A-Za-z_]\w*\s*\**\s*\b([A-Za-z_]\w*)\s*\(([^()]*)\)\s*;");
    for hit in proto.find_all(&clean[..part.opening]) {
        let callee = group(clean, &hit, 1);
        let (start, end) = span(&hit, 2);
        let sites = calls(&part, callee);
        if callee == name || sites.is_empty() {
            continue;
        }
        let passed: Vec<Vec<Text>> = sites
            .iter()
            .map(|&(from, to)| {
                let inside = &clean[from..to];
                split_args(inside).into_iter().map(|(a, b)| inside[a..b].to_vec()).collect()
            })
            .collect();
        let params = &clean[start..end];
        if params.iter().all(|c| c.is_whitespace()) {
            // only when every argument of every call is one of those locals: nothing else says the types
            let count = passed.first().map_or(0, |p| p.len());
            if count > 0 && passed.iter().all(|p| p.len() == count && p.iter().all(|a| narrow(a))) {
                edits.push((start, end, cs(&vec!["u32"; count].join(", "))));
                handed.push(passed.iter().flatten().map(|a| a.iter().filter(|c| !c.is_whitespace()).copied().collect()).collect());
            }
            continue;
        }
        for (position, (a, b)) in split_args(params).into_iter().enumerate() {
            let param = norm(&params[a..b]);
            let kind = param.split(' ').next().unwrap_or("");
            if matches!(kind, "s32" | "int") && passed.iter().any(|p| p.get(position).is_some_and(|x| narrow(x))) {
                let at = a + params[a..b].iter().take_while(|c| c.is_whitespace()).count();
                edits.push((start + at, start + at + kind.len(), cs("u32")));
                let mut locals: Vec<Text> = passed.iter().filter_map(|p| p.get(position)).filter(|x| narrow(x)).cloned().collect();
                for local in &mut locals {
                    local.retain(|c| !c.is_whitespace());
                }
                handed.push(locals);
            }
        }
    }
    edits.truncate(6);
    handed.truncate(6);
    let mut out = vec![];
    let mut grouped: Vec<Text> = vec![];
    for local in handed.iter().flatten() {
        if grouped.contains(local) {
            continue;
        }
        grouped.push(local.clone());
        let same: Vec<_> = edits.iter().zip(&handed).filter(|(_, h)| h.contains(local)).map(|(e, _)| e.clone()).collect();
        if same.len() > 1 && same.len() < edits.len() {
            out.push(("callee_parameter_width".to_string(), edit(source, &same)));
        }
    }
    if edits.len() > 1 {
        out.push(("callee_parameter_width".to_string(), edit(source, &edits)));
    }
    for one in &edits {
        out.push(("callee_parameter_width".to_string(), edit(source, std::slice::from_ref(one))));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "callee_prototype_repairs.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod unsigned_tests {
    use super::*;

    #[test]
    fn a_narrow_unsigned_argument_offers_u32_formals() {
        let source = cs("s32 active();\nu8 byte_of(s32);\nvoid f(void) {\n    u8 i;\n    for (i = 0; i < 9; i++) {\n        if (active(i)) byte_of(i);\n    }\n}\n");
        let out = variants(&source, &cs("f"));
        assert!(out.iter().any(|(_, t)| {
            let t: String = t.iter().collect();
            t.contains("s32 active(u32);") && t.contains("u8 byte_of(u32);")
        }));
    }
}
