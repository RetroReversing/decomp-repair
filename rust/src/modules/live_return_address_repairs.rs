//! live_return_address_repairs.py: a global store of the live `$ra` read through `__builtin_mips_live_return_address()`.
//! `variants` is `None` ("keep the Python") only when `mips_live_return_address::stores` is (a program counter wider than 128 bits).
use super::constant_initializer_staging;
use super::csource::{blank, strip};
use super::integer_abi::scalar;
use super::integer_repair_support::{edit, view, IDENT, INTEGER};
use super::mips_live_return_address::stores;
use super::pattern_repairs::{finditer, re, re_m, rstrip, slice};
use super::wave3_m_util::{grp, span, sub};
use super::cs;

type Text = Vec<char>;

const FAMILY: &str = "live_return_address";
const BUNDLE: &str = "live_return_address_initializers";
const LIMIT: usize = 4;

fn cat(parts: &[&str]) -> String { parts.concat() }

fn is32(ctype: &[char], context: &[char], arch: &[char]) -> bool {
    matches!(scalar(ctype, context, Some(arch), &[]), Some((32, _)))
}

/// `variants(source, name, arch='', asm='', header='')`.
pub fn variants(source: &[char], name: &[char], arch: &[char], asm: &[char], header: &[char]) -> Option<Vec<(Text, Text)>> {
    if arch != cs("mips").as_slice() { return Some(vec![]); }
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let addresses = stores(asm, false)?;
    if addresses.is_empty() { return Some(vec![]); }
    let mut joined = header.to_vec();
    joined.push('\n');
    joined.extend_from_slice(source);
    let context = blank(&joined);
    let body = part.body().to_vec();
    if re_m(r"^\s*#|\b(?:asm|__asm__|setjmp|longjmp)\b").search(&body, 0).is_some() { return Some(vec![]); }
    let mut result: Vec<(Text, Text)> = vec![];

    let define_check = |dest: &str| {
        re_m(&cat(&[r"^\s*#\s*define[^\n]*\b(?:", dest, r"|__builtin_return_address|__builtin_mips_live_return_address)\b"])).search(&context, 0).is_some()
    };
    let declared = |dest: &str| -> bool {
        let rx = re(&cat(&[r"\bextern\s+(void\s*\*|", INTEGER, r"\s+)(?:\s*", IDENT, r"\s*,)*\s*", dest, r"\s*(?:,\s*", IDENT, r"\s*)*;"]));
        let Some(m) = rx.search(&context, 0) else { return false };
        let ctype = strip(grp(&context, &m, 1).unwrap()).to_vec();
        (ctype.contains(&'*') || is32(&ctype, &context, arch))
            && !(re(&cat(&[r"\b(?:", INTEGER, r"|void)\s*\**\s*", dest, r"\b"])).search(&body, 0).is_some() || define_check(dest))
    };
    let wrapped = |a: &[Option<usize>]| -> bool {
        re(r"\bdo\s*\{\s*$").search(&body[..a[0].unwrap()], 0).is_some()
            && re(r"\s*\}\s*while\s*\(\s*0\s*\)\s*;").match_at(&body[a[1].unwrap()..], 0).is_some()
    };
    let hex = |d: &[char]| i64::from_str_radix(&d[2..].iter().collect::<String>(), 16).unwrap();

    'outer: for decl in finditer(&re(&cat(&[r"\b(?:void\s*\*|", INTEGER, r"\s+)\s*(", IDENT, r")\s*;"])), &body, 0, body.len()) {
        let prefix = rstrip(&body[..decl[0].unwrap()]);
        if let Some(&last) = prefix.last() { if !";{}".contains(last) { continue; } }
        let variable: String = grp(&body, &decl, 1).unwrap().iter().collect();
        if finditer(&re(&cat(&[r"\b", &variable, r"\b"])), &body, 0, body.len()).len() != 2 { continue; }
        let pattern = re(&cat(&[r"\b(D_[0-9A-Fa-f]{8})\s*=\s*(", &variable, r")\s*;"]));
        for assignment in finditer(&pattern, &body, 0, body.len()) {
            let dest = grp(&body, &assignment, 1).unwrap().to_vec();
            if !addresses.contains(&hex(&dest)) { continue; }
            let dest_s: String = dest.iter().collect();
            let rx = re(&cat(&[r"\bextern\s+(void\s*\*|", INTEGER, r"\s+)\s*", &dest_s, r"\s*;"]));
            let Some(declaration) = rx.search(&context, 0) else { continue };
            let ctype = strip(grp(&context, &declaration, 1).unwrap()).to_vec();
            if !ctype.contains(&'*') && !is32(&ctype, &context, arch) { continue; }
            if re(&cat(&[r"\b(?:", INTEGER, r"|void)\s*\**\s*", &dest_s, r"\b"])).search(&body, 0).is_some() { continue; }
            if re_m(&cat(&[r"^\s*#\s*define[^\n]*\b(?:", &dest_s, "|", &variable, r")\b"])).search(&context, 0).is_some() { continue; }
            let (s2, e2) = span(&assignment, 2);
            let (start, end) = (part.opening + 1 + s2, part.opening + 1 + e2);
            let mut value: Text = if ctype.contains(&'*') { vec![] } else { let mut v = cs("("); v.extend_from_slice(&ctype); v.push(')'); v };
            value.extend(cs("__builtin_mips_live_return_address()"));
            result.push((cs(FAMILY), edit(source, &[(start, end, value)])));
            if result.len() >= LIMIT { break; }
        }
        if result.len() >= LIMIT { break 'outer; }
    }

    let called_addresses = stores(asm, true)?;
    let entry_re = re(&cat(&[r"\b(D_[0-9A-Fa-f]{8})\s*=\s*(?:\(\s*", INTEGER, r"\s*\)\s*)?__builtin_return_address\s*\(\s*0\s*\)\s*;"]));
    let mut entry_bundles: Vec<(Text, Text)> = vec![];
    for (index, assignment) in finditer(&entry_re, &body, 0, body.len()).iter().enumerate() {
        if index >= LIMIT { break; }
        let dest = grp(&body, assignment, 1).unwrap().to_vec();
        if !called_addresses.contains(&hex(&dest)) { continue; }
        if !declared(&dest.iter().collect::<String>()) { continue; }
        let (start, end) = (part.opening + 1 + assignment[0].unwrap(), part.opening + 1 + assignment[1].unwrap());
        let fixed = sub(&re(r"__builtin_return_address\s*\(\s*0\s*\)"), &cs("__builtin_mips_live_return_address()"), slice(source, start, end), 0);
        result.push((cs(FAMILY), edit(source, &[(start, end, fixed.clone())])));
        if !wrapped(assignment) {
            let mut w = cs("do { ");
            w.extend(fixed);
            w.extend(cs(" } while (0);"));
            entry_bundles.push((cs(BUNDLE), edit(source, &[(start, end, w)])));
        }
        if entry_bundles.len() >= LIMIT { break; }
    }
    let mut bases: Vec<Text> = result.iter().map(|(_, t)| t.clone()).collect();
    let direct_re = re(&cat(&[r"\b(D_[0-9A-Fa-f]{8})\s*=\s*(?:\(\s*", INTEGER, r"\s*\)\s*)?__builtin_mips_live_return_address\s*\(\s*\)\s*;"]));
    for (index, assignment) in finditer(&direct_re, &body, 0, body.len()).iter().enumerate() {
        if index >= LIMIT { break; }
        let dest = grp(&body, assignment, 1).unwrap().to_vec();
        if !addresses.contains(&hex(&dest)) || !declared(&dest.iter().collect::<String>()) { continue; }
        bases.push(source.to_vec());
        if called_addresses.contains(&hex(&dest)) && !wrapped(assignment) {
            let (start, end) = (part.opening + 1 + assignment[0].unwrap(), part.opening + 1 + assignment[1].unwrap());
            let mut w = cs("do { ");
            w.extend_from_slice(&source[start..end]);
            w.extend(cs(" } while (0);"));
            entry_bundles.push((cs(BUNDLE), edit(source, &[(start, end, w)])));
        }
        if entry_bundles.len() >= LIMIT { break; }
    }
    let mut bundles = entry_bundles;
    for base in &bases {
        for text in constant_initializer_staging::variants(base, name, header, Some(arch)) {
            bundles.push((cs(BUNDLE), text));
        }
    }
    bundles.truncate(LIMIT);
    let mut out: Vec<(Text, Text)> = vec![];
    for item in result.into_iter().chain(bundles) {
        if !out.contains(&item) { out.push(item); }
    }
    Some(out)
}

/// `hint(asm, arch)`.
pub fn hint(asm: &[char], arch: &[char]) -> Option<String> {
    if arch != cs("mips").as_slice() { return Some(String::new()); }
    if stores(asm, false)?.is_empty() { return Some(String::new()); }
    Some(concat!(
        "The target stores the current live MIPS return-address register to an absolute global. ",
        "A preceding callback changes it: __builtin_return_address(0) reads the entry caller instead. ",
        "The registered KMC pack supports fixed __builtin_mips_live_return_address(); try the ",
        "live_return_address family for an uninitialized draft placeholder or a target-backed entry-caller builtin workaround. It is hardware context, ",
        "not a reason to sweep compiler flags or invent a normal local value. The live_return_address_initializers ",
        "bundle tests a bounded one-shot statement boundary, or preserves existing scopes and initializer evaluation order while testing declaration staging; ",
        "the intermediate hardware-only change can score worse. If it remains a near miss, test the same ",
        "candidate with a separately verified neighbouring compiler profile. Deep permuter can test ",
        "multiple match-ranked profiles per variant when explicitly selected; one profile keeps its ",
        "default-only meaning. Do not apply a neighbour profile without an exact source/profile verdict. ",
        "Exact byte judging remains required.").to_string())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "live_return_address_repairs.variants" => Some(match variants(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3]), &text(a[4])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
            None => "ni".to_string(),
        }),
        "live_return_address_repairs.hint" => Some(match hint(&text(a[0]), &text(a[1])) {
            Some(h) => s(&cs(&h)),
            None => "ni".to_string(),
        }),
        _ => None,
    }
}
