//! macro_address_repairs.py: expose one proven byte-load macro address without expanding opaque macro effects.
use super::csource::{blank, find, sl};
use super::integer_abi;
use super::integer_repair_support::{split_args, IDENT, NUMBER};
use super::pattern_repairs::{close_paren, re};
use super::wave3_m_util::{finditer, fullmatch, grp, join};
use super::{cs, escape, rx};

const FAMILY: &str = "macro_byte_address_order";
const LIMIT: usize = 8;
type Text = Vec<char>;

fn types(t: &str) -> String {
    match t {
        "unsignedchar" => "unsigned char", "signedchar" => "signed char", "unsignedshort" => "unsigned short",
        "unsignedint" => "unsigned int", o => o,
    }.to_string()
}
fn esc(t: &[char]) -> String { escape(t).iter().collect() }
fn st(t: &[char]) -> String { t.iter().collect() }
fn strip(t: &[char]) -> &[char] { super::wave3_m_util::strip(t) }

/// One macro row: (pointer type, byte type, plain type, stars).
pub type Row = (String, String, String, usize);

/// `definitions(source, header, before)`: source-owned, unconditional, single-use load macros (`header` already blanked).
pub fn definitions(source: &[char], header: &[char], before: Option<usize>) -> Vec<(Text, Row)> {
    let mut rows: Vec<(Text, Row)> = vec![];
    let clean = blank(source);
    let line_re = rx(&[&cs(r"^[ \t]*#[^\n]*")], crate::pyre::MULTILINE);
    let define = format!(r"[ \t]*#[ \t]*define[ \t]+({IDENT})\(({IDENT}),\s*({IDENT})\)\s+(.+)");
    for hit in line_re.find_all(&clean) {
        let start = hit[0].unwrap();
        if let Some(b) = before { if start >= b { return vec![]; } }
        let line = &clean[start..hit[1].unwrap()];
        let Some(m) = fullmatch(&[&cs(&define)], 0, line) else { return vec![] };
        let body = grp(line, &m, 4).unwrap();
        if body.iter().any(|&c| c == '#' || c == '\\') { return vec![]; }
        let (name, base, offset) = (grp(line, &m, 1).unwrap(), grp(line, &m, 2).unwrap(), grp(line, &m, 3).unwrap());
        let header_def = rx(&[&cs(r"^\s*#\s*define\s+"), &escape(name), &cs(r"\b")], crate::pyre::MULTILINE);
        if rows.iter().any(|(n, _)| n == name) || base == offset || header_def.search(header, 0).is_some() { return vec![]; }
        let single = |p: &[char]| rx(&[&cs(r"\b"), &escape(p), &cs(r"\b")], 0).find_all(body).len() == 1;
        if !(single(base) && single(offset)) { continue; }
        let body: Text = {
            let ws = re(r"\s+");
            super::wave3_m_util::sub(&ws, &[], body, 0)
        };
        let typ = r"(?P<type>(?:char|signedchar|unsignedchar|short|unsignedshort|int|unsignedint|[su](?:8|16|32))\*{1,2})";
        let byte = r"(?P<byte>char|signedchar|unsignedchar|[su]8)";
        let pat = format!(r"\(\*\({typ}\)\(\({byte}\*\)\({}\)\+\({}\)\)\)", esc(base), esc(offset));
        if let Some(mm) = fullmatch(&[&cs(&pat)], 0, &body) {
            let cast = st(grp(&body, &mm, 1).unwrap());
            let plain = cast.trim_end_matches('*').to_string();
            let stars = cast.len() - plain.len();
            let row = (format!("{}{}", types(&plain), "*".repeat(stars)), st(grp(&body, &mm, 2).unwrap()), plain, stars);
            rows.push((name.to_vec(), row));
        }
    }
    rows
}

fn lookup<'a>(rows: &'a [(Text, Row)], name: &[char]) -> Option<&'a Row> {
    rows.iter().find(|(n, _)| n == name).map(|(_, r)| r)
}

/// `declarations(text, name)`: `(type, stars)` for each declaration of `name` in `text`.
pub fn declarations(text: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let pat = format!(
        r"(?:^|[;{{(,])\s*((?:(?:const|volatile|unsigned|signed|long|struct)\s+)*{IDENT})(?:\s*(\*+)\s*|\s+){}\s*(?=[=;,\)\[])",
        esc(name));
    let mut out = vec![];
    for m in re(&pat).find_all(text) {
        let ty = grp(text, &m, 1).unwrap().to_vec();
        let mut stars = grp(text, &m, 2).map(|x| x.to_vec()).unwrap_or_default();
        let tail = super::wave3_m_util::lstrip(&text[m[1].unwrap()..]);
        if tail.first() == Some(&'[') { stars.extend(cs("[]")); }
        out.push((ty, stars));
    }
    out
}

/// `invocation(text, macros)`: `(macro, [two args])` for a lone `name(a, b)` call of a known macro.
pub fn invocation(text: &[char], macros: &[(Text, Row)]) -> Option<(Text, Vec<Text>)> {
    let m = fullmatch(&[&cs(&format!(r"\s*({IDENT})\s*(\(.*\))\s*"))], crate::pyre::DOTALL, text)?;
    let name = grp(text, &m, 1).unwrap();
    let call = grp(text, &m, 2).unwrap();
    if lookup(macros, name).is_none() || close_paren(call, 0) != Some(call.len()) { return None; }
    let inner = &call[1..call.len() - 1];
    let args: Vec<Text> = split_args(inner).iter().map(|&(a, b)| strip(&inner[a..b]).to_vec()).collect();
    if args.len() == 2 { Some((name.to_vec(), args)) } else { None }
}

fn is_ident(t: &[char]) -> bool { fullmatch(&[&cs(IDENT)], 0, t).is_some() }
fn is_number(t: &[char]) -> bool { fullmatch(&[&cs(NUMBER)], 0, t).is_some() }

/// `variants(source, name, arch, flags, header)`. Returns `None` when `find` ends without a `{` (Python then slices from -1).
pub fn variants(source: &[char], name: &[char], arch: Option<&[char]>, flags: &[Text], header: &[char]) -> Option<Vec<(Text, Text)>> {
    let fl: Vec<String> = flags.iter().map(|f| st(f)).collect();
    let has = |xs: &[&str]| fl.iter().any(|f| xs.contains(&f.as_str()));
    let arch_ok = arch.map_or(false, |a| integer_abi::ARCHES.contains(&st(a).as_str()));
    if !arch_ok || !has(&["-mgp32", "-m32", "-mabi=32"]) || has(&["-m64", "-mgp64", "-mabi=64", "-mabi=n32"]) { return Some(vec![]); }
    let clean = blank(source);
    let mut context = blank(header);
    context.push('\n');
    context.extend_from_slice(&clean);
    let Some(span) = find(source, name) else { return Some(vec![]) };
    if re(r"\b(?:volatile|asm|__asm__|restrict|_Atomic)\b").search(&clean, 0).is_some() { return Some(vec![]); }
    if super::pattern_repairs::re_m(r"^\s*#\s*define\s+(?:int|char|signed|unsigned)\b").search(&context, 0).is_some() { return Some(vec![]); }
    let macros = definitions(source, &blank(header), Some(span.0));
    if macros.is_empty() || integer_abi::scalar(&cs("int"), &context, arch, &[]) != Some((32, true)) { return Some(vec![]); }
    let opening = match (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{') { Some(o) => o, None => return None };
    let func = sl(&clean, span.0, span.1);
    let ok_bits = |t: &str| { let v = integer_abi::scalar(&cs(t), &context, arch, &[]); v == Some((8, true)) || v == Some((8, false)) };
    let word32 = |t: &[char]| { let v = integer_abi::scalar(t, &context, arch, &[]); v == Some((32, true)) || v == Some((32, false)) };
    let call_re = rx(&[&cs(&format!(r"\b({IDENT})\s*\("))], 0);
    let region = sl(&clean, opening, span.1);
    let mut result: Vec<(Text, Text)> = vec![];
    for hit in call_re.find_all(region) {
        let macro_name = grp(region, &hit, 1).unwrap();
        let Some(mrow) = lookup(&macros, macro_name) else { continue };
        let start = opening + hit[0].unwrap();
        let open_paren = opening + hit[1].unwrap() - 1;
        let Some(end) = close_paren(&clean, open_paren) else { continue };
        if end > span.1 { continue; }
        let a0 = opening + hit[1].unwrap();
        let text = &clean[a0..end - 1];
        let args: Vec<Text> = split_args(text).iter().map(|&(a, b)| strip(&text[a..b]).to_vec()).collect();
        if args.len() != 2 || !is_ident(&args[1]) { continue; }
        let Some((inner, parts)) = invocation(&args[0], &macros) else { continue };
        let irow = lookup(&macros, &inner).unwrap();
        if irow.3 != 2 || !is_ident(&parts[0]) || !is_number(&parts[1]) { continue; }
        if !["char", "signedchar", "unsignedchar", "u8", "s8"].contains(&irow.2.as_str()) { continue; }
        let index_types = declarations(func, &args[1]);
        let base_types = declarations(func, &parts[0]);
        if index_types.is_empty() || index_types.iter().any(|(t, stars)| !stars.is_empty() || !word32(t)) { continue; }
        if base_types.is_empty() || base_types.iter().any(|(t, stars)| *stars != cs("*") || (st(t) != "char" && !ok_bits_t(t, &context, arch))) { continue; }
        let mut broke = false;
        for typ in [&mrow.1, &irow.1] {
            if typ != "char" && !ok_bits(&types(typ)) { broke = true; break; }
        }
        if broke { continue; }
        let raw = &source[a0.min(source.len())..(end - 1).min(source.len())];
        let ra: Vec<Text> = split_args(raw).iter().map(|&(a, b)| strip(&raw[a..b]).to_vec()).collect();
        if ra.len() < 2 { return None; }
        let mut replacement = join(&[&cs(&format!("(*({})(", mrow.0)), &ra[1], &cs(" + (int)("), &ra[0], &cs(")))")]);
        let orig_nl = sl(source, start, end).iter().filter(|&&c| c == '\n').count();
        let rep_nl = replacement.iter().filter(|&&c| c == '\n').count();
        for _ in 0..orig_nl.saturating_sub(rep_nl) { replacement.push('\n'); }
        let candidate = join(&[sl(source, 0, start), &replacement, sl(source, end, source.len())]);
        result.push((cs(FAMILY), candidate));
        if result.len() == LIMIT { break; }
    }
    let mut out: Vec<(Text, Text)> = vec![];
    for r in result { if !out.contains(&r) { out.push(r); } }
    Some(out)
}

fn ok_bits_t(t: &[char], context: &[char], arch: Option<&[char]>) -> bool {
    let v = integer_abi::scalar(t, context, arch, &[]);
    v == Some((8, true)) || v == Some((8, false))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "macro_address_repairs.variants" => {
            let arch = if a[2] == "none" { None } else { Some(text(a[2])) };
            let flags: Vec<Text> = items(a[3]).into_iter().map(text).collect();
            let r = variants(&text(a[0]), &text(a[1]), arch.as_deref(), &flags, &text(a[4]));
            Some(match r { None => "ni".to_string(), Some(r) => list(&r, |(f, t)| tuple(&[s(f), s(t)])) })
        }
        _ => None,
    }
}
