//! loop_storage_shapes.py (partly): `fresh`, `copy_setup_applies`, and `variants` on the inputs where it must answer `[]`.
//!
//! `variants` and `measured_copy_setup` read `local_flow.analyze`, `repair_localisation`, `allocator_call_guards`,
//! `integer_repair_support` and `pattern_repairs`, none of which is ported yet. `variants` only offers a child for a `do {` loop or a
//! `goto` label, so a source with neither text answers `[]` whatever those siblings say; any other source answers `None`
//! ("keep the Python"). `measured_copy_setup` is left to Python entirely.
use super::csource::splitlines;
use super::mips::abi_register_names;
use super::{cs, escape, rx};
use crate::scan::py_isspace;

/// `fresh(source, header, stem)`.
pub fn fresh(source: &[char], header: &[char], stem: &[char]) -> Vec<char> {
    let mut stem = stem.to_vec();
    let both: Vec<char> = source.iter().chain(['\n'].iter()).chain(header.iter()).copied().collect();
    while rx(&[&cs(r"\b"), &escape(&stem), &cs(r"\b")], 0).search(&both, 0).is_some() { stem.push('_'); }
    stem
}

/// `variants(source, name, header='', arch=None)`: `Some(vec![])` for a source with no `do {` and no `goto`, else `None`.
pub fn variants(source: &[char]) -> Option<Vec<(Vec<char>, Vec<char>)>> {
    let has_goto = source.windows(4).any(|w| w == ['g', 'o', 't', 'o']);
    if !has_goto && rx(&[&cs(r"\bdo\s*\{")], 0).search(source, 0).is_none() { Some(vec![]) } else { None }
}

/// `copy_setup_applies(asm)`. `None`: a numeric register the Python reads in its own way.
pub fn copy_setup_applies(asm: &[char]) -> Option<bool> {
    let contains = |n: &str| { let n: Vec<char> = n.chars().collect(); asm.windows(n.len()).any(|w| w == n.as_slice()) };
    if !contains("slti") || !contains("bnez") { return Some(false); }
    let named = abi_register_names(asm)?;
    let comment = rx(&[&cs(r"/\*.*?\*/|#.*")], 0);
    let lines: Vec<Vec<char>> = splitlines(&named).iter().filter_map(|raw| {
        let cleaned = super::wave3_m_util::sub(&comment, &[], raw, 0);
        let t = super::wave3_m_util::strip(&cleaned).to_vec();
        if t.is_empty() { None } else { Some(t) }
    }).collect();
    let joined: Vec<Vec<char>> = lines.iter().map(|l| {
        let mut out = vec![];
        for w in l.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()) {
            if !out.is_empty() { out.push(' '); }
            out.extend_from_slice(w);
        }
        out
    }).collect();
    let text: Vec<char> = joined.join(&'\n');
    let mv = rx(&[&cs(r"^addu (\$\w+), (\$\w+), \$zero$")], crate::pyre::MULTILINE);
    let text = super::csource::sub_with(&mv, &text, |t, m| {
        let g = |n: usize| t[m[2 * n].unwrap()..m[2 * n + 1].unwrap()].to_vec();
        [cs("move "), g(1), cs(", "), g(2)].concat()
    });
    const NUM: &str = r"(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*";
    let prefix = rx(&[&cs(&format!(
        r"^move (\$t\d), \$a0\nlw \$v0, ({NUM})\(\1\)\nsw \$v0, ({NUM})\(\$a1\)\nlw \$v0, ({NUM})\(\1\)\nmove (\$t\d), \$zero\nsw \$v0, ({NUM})\(\$a1\)\nlw \$v0, ({NUM})\(\1\)\nmove \$a3, \1\nmove \$a2, \$a1\nsw \$v0, ({NUM})\(\$a1\)\n(\.L\w+):$"))], crate::pyre::MULTILINE);
    let Some(p) = prefix.search(&text, 0) else { return Some(false) };
    let g = |n: usize| -> Vec<char> { text[p[2 * n].unwrap()..p[2 * n + 1].unwrap()].to_vec() };
    if g(1) == g(5) { return Some(false); }
    let (count, label) = (escape(&g(5)), escape(&g(9)));
    let rest = &text[p[1].unwrap()..];
    let lp = rx(&[&cs(r"^addiu "), &count, &cs(", "), &count, &cs(&format!(r", (?:0x1|1)\naddiu \$a3, \$a3, (?:0x4|4)\nsw \$v0, {NUM}\(\$a2\)\nslti \$v0, ")), &count,
        &cs(&format!(r", ({NUM})\nbnez \$v0, ")), &label, &cs(r"\naddiu \$a2, \$a2, (?:0x4|4)$")], crate::pyre::MULTILINE);
    Some(lp.search(rest, 0).is_some())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_storage_shapes.fresh" => Some(s(&fresh(&text(a[0]), &text(a[1]), &text(a[2])))),
        "loop_storage_shapes.copy_setup_applies" => Some(copy_setup_applies(&text(a[0])).map_or("ni".into(), b)),
        "loop_storage_shapes.variants" => {
            let Some(r) = variants(&text(a[0])) else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
