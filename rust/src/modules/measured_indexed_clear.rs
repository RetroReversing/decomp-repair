//! measured_indexed_clear.py: stage a measured global base and displacement in a masked clearing loop.
//! Domain: `rows` are (marker, target, candidate) triples of str; a hexadecimal digit Python's `int` accepts that is not
//! ASCII, or an offset literal `int` refuses or that does not fit an `i128`, answers `None` (keep the Python).
use super::csource::{rfind_str, sub};
use super::integer_repair_support::{edit, integer, locals_for, view, IDENT, NUMBER};
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{close, group, re, re_m, rstrip, span};
use super::{cs, escape};

type Text = Vec<char>;
pub type Row = (Text, Text, Text);

const FAMILY: &str = "measured_indexed_clear";

fn esc(t: &[char]) -> String { escape(t).iter().collect() }

fn strip_empty(t: &[char]) -> bool { crate::modules::pattern_repairs::lstrip(rstrip(t)).is_empty() }

/// `variants(source, name, header, rows)`; `None` is "keep the Python".
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[Row]) -> Option<Vec<(String, Text)>> {
    let none = Some(vec![]);
    let Some(part) = view(source, name) else { return none };
    let mut context = source.to_vec();
    context.push('\n');
    context.extend_from_slice(header);
    if re(r"\b(?:volatile|asm|__asm__|goto|setjmp|longjmp)\b").search(&part.clean, 0).is_some()
        || re(r"\btypedef\b[^;]*\bvolatile\b[^;]*\b(?:s32|u32)\s*;").search(header, 0).is_some()
        || re("__repair_clear_").search(&context, 0).is_some()
    {
        return none;
    }
    let Some(end) = close(&part.clean, part.opening, '{', '}').filter(|&e| e != 0) else { return none };
    let body = &part.clean[part.opening + 1..end - 1];
    let lp = re(&format!(
        r"\s*(?P<counter>{IDENT})\s*=\s*0\s*;\s*do\s*(?P<open>\{{)\s*\*\s*\(\s*s32\s*\*\s*\)\s*\(\s*\(\s*\(\s*(?P=counter)\s*&\s*0[xX][fF][fF]\s*\)\s*\*\s*4\s*\)\s*\+\s*\(\s*\(\s*\(\s*(?P<slot>{IDENT})\s*&\s*0[xX][fF][fF]\s*\)\s*\*\s*{NUMBER}\s*\)\s*\+\s*(?P<global>{IDENT})\s*\+\s*(?P<offset>{NUMBER})\s*\)\s*\)\s*=\s*0\s*;\s*(?P=counter)\s*\+=\s*1\s*;\s*\}}\s*while\s*\(\s*\(\s*u32\s*\)\s*\(\s*(?P=counter)\s*&\s*0[xX][fF][fF]\s*\)\s*<\s*{NUMBER}\s*\)\s*;\s*"
    ));
    let Some(hit) = lp.search(body, 0) else { return none };
    let (hs, he) = span(&hit, 0);
    if !strip_empty(&body[he..]) { return none; }
    let n = |k: &str| lp.names[k];
    let (counter, slot, global) = (group(body, &hit, n("counter")), group(body, &hit, n("slot")), group(body, &hit, n("global")));
    if counter == slot || counter == global || slot == global { return none; }
    let mut ty: Option<Text> = None;
    for d in locals_for(&part) {
        if d.name(&part) == counter { ty = Some(d.type_(&part).to_vec()); }
    }
    let sig_start = rfind_str(&part.clean, name, part.opening);
    if sig_start < 0 { return None; }
    let signature = &part.clean[sig_start as usize..part.opening];
    let prefix = &body[..hs];
    let (c, sl, gl) = (esc(counter), esc(slot), esc(global));
    let st = part.opening + 1;
    let hit_src = &source[(st + hs).min(source.len())..(st + he).min(source.len())];
    if ty.as_deref() != Some(&cs("s32")[..])
        || !strip_empty(&sub(&re(&format!(r"\bs32\s+{c}\s*;")), prefix, &[]))
        || re(&format!(r"\bs32\s+{sl}\s*\)")).search(signature, 0).is_none()
        || re(&format!(r"\bextern\s+s32\s+{gl}\s*;")).search(&part.clean[..part.opening], 0).is_none()
        || re(&format!(r"\b{gl}\b")).search(header, 0).is_some()
        || re(r"/[*/]|#").search(hit_src, 0).is_some()
    {
        return none;
    }
    let macros = re_m(r"^\s*#\s*define[^\n]*").find_all(&context);
    for nm in [counter, slot, global] {
        let w = re(&format!(r"\b{}\b", esc(nm)));
        if macros.iter().any(|m| w.search(&context[m[0].unwrap()..m[1].unwrap()], 0).is_some()) { return none; }
    }
    let mut pairs: Vec<(Text, Text)> = vec![];
    for (_, a, b) in rows {
        let l = normalized_integer_lines(&[a.clone(), b.clone()])?;
        pairs.push((l[0].clone(), l[1].clone()));
    }
    let high = cs(&format!("lui $v1, %hi({})", global.iter().collect::<String>()));
    let load = cs(&format!("lw $v1, %lo({})($v1)", global.iter().collect::<String>()));
    let earlier: Vec<usize> = (0..pairs.len()).filter(|&i| pairs[i].0 == high && pairs[i].1.is_empty()).collect();
    let later: Vec<usize> = (0..pairs.len()).filter(|&i| pairs[i].1 == high && pairs[i].0.is_empty()).collect();
    let offset = integer(group(body, &hit, n("offset")))?;
    let (addiu, swz) = (cs(&format!("addiu $v1, $v0, {offset}")), cs(&format!("sw $zero, {offset}($v0)")));
    if earlier.len() != 1 || later.len() != 1 || later[0] <= earlier[0]
        || earlier[0] + 1 >= pairs.len() || pairs[earlier[0] + 1] != (load.clone(), vec![])
        || later[0] + 1 >= pairs.len() || pairs[later[0] + 1] != (vec![], load.clone())
        || !pairs.iter().any(|p| p.0 == addiu)
        || !pairs.iter().any(|p| p.1 == swz)
    {
        return none;
    }
    let (cstart, _) = span(&hit, n("counter"));
    let (_, open_end) = span(&hit, n("open"));
    let (gs, ge) = span(&hit, n("global"));
    let (os, oe) = span(&hit, n("offset"));
    let j = |parts: &[&[char]]| -> Text { parts.iter().flat_map(|p| p.iter().copied()).collect() };
    let changes = vec![
        (st, st, cs("\n    s32 __repair_clear_global;\n    s32 __repair_clear_offset;")),
        (st + cstart, st + cstart, j(&[&cs("__repair_clear_global = "), global, &cs(";\n    ")])),
        (st + open_end, st + open_end, j(&[&cs("\n        __repair_clear_offset = "), group(body, &hit, n("offset")), &cs(";")])),
        (st + gs, st + ge, cs("__repair_clear_global")),
        (st + os, st + oe, cs("__repair_clear_offset")),
    ];
    Some(vec![(FAMILY.to_string(), edit(source, &changes))])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_indexed_clear.variants" => {
            let rows: Vec<Row> = items(a[3]).iter().map(|r| { let p = items(r); (text(p[0]), text(p[1]), text(p[2])) }).collect();
            let Some(r) = variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows) else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
