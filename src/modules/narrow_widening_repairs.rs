//! narrow_widening_repairs.py: a narrow local or parameter m2c typed from one access, as the `int` the source had.
//! `variants(source, name)`.
use super::csource::{blank, decimal_value, find};
use super::pattern_repairs::close;
use super::wave3_m_util::{finditer, grp, span};
use super::{cs, rx};
use crate::pyre::Regex;
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;
const FAMILY: &str = "narrow_widening";
const CONSTANT_MODE_FAMILY: &str = "narrow_constant_mode";
const NARROW: &str = r"(?:s8|u8|s16|u16|signed\s+char|unsigned\s+char|short|unsigned\s+short|char)";
const IDENT: &str = r"[A-Za-z_]\w*";

fn re(p: &str) -> Regex {
    rx(&[&cs(p)], 0)
}
fn sl(t: &[char], a: usize, b: usize) -> &[char] {
    let (a, b) = (a.min(t.len()), b.min(t.len()));
    if a >= b { &t[0..0] } else { &t[a..b] }
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn count(t: &[char], c: char) -> isize {
    t.iter().filter(|&&x| x == c).count() as isize
}
/// `' '.join(text.split())`.
fn squeeze(t: &[char]) -> Text {
    let words: Vec<&[char]> = t.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()).collect();
    words.join(&' ')
}

fn constant_modes(clean: &[char], opening: usize, end: usize) -> Vec<(usize, usize)> {
    let body = sl(clean, opening, end);
    if re(r"\b(?:asm|__asm__|sizeof|typeof|__typeof__|_Generic)\b|(?m:^\s*#)").search(body, 0).is_some() {
        return vec![];
    }
    let mut result = vec![];
    let declarations = re(&format!(r"(?m)^[ \t]*(u8)\s+({IDENT})\s*;"));
    let write = re(r"\s*(?:[+*/%&|^-]=|<<=|>>=|\+\+|--|=(?!=))");
    let constant = re(r"\s*=\s*([0-9]|0[xX][0-9A-Fa-f])\s*;");
    let before_re = re(r"(?:\.|->|&\s*\(*|\+\+|--|\b(?:u8|s8|int|char|short|float|double|u32|s32))\s*$");
    for d in finditer(&declarations, clean, opening, end) {
        let start = d[0].unwrap();
        let prefix = sl(clean, opening, start);
        if count(prefix, '{') - count(prefix, '}') != 1 {
            continue;
        }
        let name = st(grp(clean, &d, 2).unwrap());
        let mut values: BTreeSet<u32> = BTreeSet::new();
        let mut valid = true;
        for hit in re(&format!(r"\b{name}\b")).find_all(body) {
            let (hs, he) = span(&hit, 0);
            let (before, after) = (&body[..hs], &body[he..]);
            if before_re.search(before, 0).is_some() && opening + hs != d[4].unwrap() {
                valid = false;
                break;
            }
            if write.match_at(after, 0).is_some() {
                let Some(lit) = constant.match_at(after, 0) else {
                    valid = false;
                    break;
                };
                let l = grp(after, &lit, 1).unwrap();
                values.insert(if l.len() == 1 { l[0].to_digit(10).unwrap() } else { l[2].to_digit(16).unwrap() });
            }
        }
        let compare = re(&format!(r"\b{name}\s*(?:!=|==)\s*\(+\s*\*\s*\(+\s*(?:u8|unsigned\s+char)\s*\*"));
        if valid && values.len() >= 2 && compare.search(body, 0).is_some() {
            result.push(span(&d, 1));
        }
    }
    result.truncate(4);
    result
}

fn replace(t: &[char], a: usize, b: usize, with: &str) -> Text {
    let mut out = sl(t, 0, a).to_vec();
    out.extend(with.chars());
    out.extend_from_slice(if b <= t.len() { &t[b..] } else { &[] });
    out
}

/// `_widened_with_casts`: `None` where Python returns `None`.
fn widened_with_casts(source: &[char], clean: &[char], opening: usize, end: usize, start: usize, stop: usize) -> Option<Text> {
    let kind = st(&squeeze(sl(clean, start, stop)));
    let declared = re(&format!(r"\s+({IDENT})\s*;")).match_at(clean, stop)?;
    let name = st(grp(clean, &declared, 1).unwrap());
    let region = sl(clean, opening, end);
    if re(&format!(r"(?&)\s*{name}\b|(?:\+\+|--)\s*{name}\b|\b{name}\s*(?:\+\+|--|[-+*/%&|^]=|<<=|>>=)")).search(region, 0).is_some() {
        return None;
    }
    let mut covered = vec![];
    let cast_re = re(&format!(r"\(\s*{}\s*\)\s*\(", kind.replace(' ', r"\s+")));
    for c in cast_re.find_all(region) {
        let at = opening + c[1].unwrap() - 1;
        if let Some(closing) = close(clean, at, '(', ')') {
            if closing != 0 {
                covered.push((at, closing));
            }
        }
    }
    let mut reads = vec![];
    let read_re = re(&format!(r"(?<![\w.>]){name}\b"));
    let eq = re(r"\s*=(?!=)");
    let kind_before = re(&format!(r"\(\s*{kind}\s*\)\s*$"));
    let nlen = name.chars().count();
    for hit in read_re.find_all(region) {
        let at = opening + hit[0].unwrap();
        let before = sl(clean, opening, at);
        let after = sl(clean, at + nlen, end);
        if declared[2] == Some(at)
            || eq.match_at(after, 0).is_some()
            || kind_before.search(before, 0).is_some()
            || covered.iter().any(|&(a, b)| a < at && at < b)
        {
            continue;
        }
        reads.push(at);
    }
    if reads.is_empty() {
        return None;
    }
    let mut text = source.to_vec();
    reads.sort();
    for &at in reads.iter().rev() {
        let mut t = sl(&text, 0, at).to_vec();
        t.extend(format!("(({kind}) {name})").chars());
        t.extend_from_slice(if at + nlen <= text.len() { &text[at + nlen..] } else { &[] });
        text = t;
    }
    Some(replace(&text, start, stop, "s32"))
}

/// `s16 v = G;` where `G` is a file-scope `s16` (or `s8`, the same type) and `v` is never written again: the local only
/// holds the global's value, and an `int` holding it reads the same everywhere (every use of an `s16` is promoted to
/// `int`, and storing it back truncates to the same halfword). GCC 2.7.2 loads the global for a narrow local that is
/// only stored back with `lhu`, for an `s32` one with `lh` (#e200: a menu routine of an N64 game saves three `s16`
/// globals this way and restores them at its end; each widened alone moved 600 to 400, all three to 0).
fn saved_global_copies(clean: &[char], opening: usize, end: usize) -> Vec<(usize, usize)> {
    let body = sl(clean, opening, end);
    if re(r"\b(?:asm|__asm__|sizeof|typeof|__typeof__|_Generic)\b|(?m:^\s*#)").search(body, 0).is_some() {
        return vec![];
    }
    let copies = re(&format!(r"(?m)^[ \t]*(s16|s8|short|signed\s+char)\s+({IDENT})\s*=\s*({IDENT})\s*;"));
    let mut out = vec![];
    for c in finditer(&copies, clean, opening, end) {
        let start = c[0].unwrap();
        let prefix = sl(clean, opening, start);
        // Only the function's own top-level declarations: an inner block's copy may be declared afresh each time round.
        if count(prefix, '{') - count(prefix, '}') != 1 {
            continue;
        }
        let kind = st(&squeeze(grp(clean, &c, 1).unwrap()));
        let local = st(grp(clean, &c, 2).unwrap());
        let global = st(grp(clean, &c, 3).unwrap());
        // The global's own file-scope declaration, of the same type, before the function; a local or parameter of that
        // name would be another object.
        let declared = re(&format!(r"(?m)^[ \t]*(?:extern\s+)?(?:volatile\s+)?({NARROW})\s+{global}\s*;"));
        let Some(d) = finditer(&declared, clean, 0, opening).pop() else { continue };
        let signature = sl(clean, clean[..opening].iter().rposition(|&ch| ch == '(').unwrap_or(opening), opening);
        if st(&squeeze(grp(clean, &d, 1).unwrap())) != kind
            || re(&format!(r"\b{global}\b")).search(signature, 0).is_some()
            || re(&format!(r"(?m)^[ \t]*(?!return\b)[A-Za-z_][\w \t*]*\b{global}\s*(?:\[|;|=)")).search(sl(clean, opening + 1, end), 0).is_some()
        {
            continue;
        }
        // Never written after its declaration, never addressed.
        let after_decl = c[1].unwrap();
        let writes = re(&format!(
            r"(?&)\s*{local}\b|(?:\+\+|--)\s*{local}\b|(?<![\w.>]){local}\s*(?:\+\+|--|[-+*/%&|^]=|<<=|>>=|=(?!=))"
        ));
        if writes.search(sl(clean, after_decl, end), 0).is_some() {
            continue;
        }
        out.push(span(&c, 1));
    }
    out.truncate(8);
    out
}

/// Where some narrow locals are a call's outputs (`load(id, &width, &height)`), what the children above miss: a callee stores
/// those at their own width, so they stay as they are. Each other local the first eight places left out, then all the others
/// together. A 530-instruction N64 screen reads twelve such outputs before its one narrow row counter: only the child that
/// widens every local reached the counter, with sixteen bytes of stack too many (5823 -> 889, and 877 with the outputs kept).
fn unaddressed_locals(source: &[char], clean: &[char], opening: usize, end: usize, found: &[(usize, usize)], locals: &[(usize, usize)]) -> Vec<(String, Text)> {
    let body = sl(clean, opening, end);
    let named = re(&format!(r"\s+({IDENT})"));
    let plain: Vec<(usize, usize)> = locals
        .iter()
        .copied()
        .filter(|&(_, stop)| {
            let Some(m) = named.match_at(clean, stop) else { return false };
            let local = st(grp(clean, &m, 1).unwrap());
            re(&format!(r"(?:[(,=?:]|\*\s*\)|\breturn)\s*&\s*{local}\b")).search(body, 0).is_none()
        })
        .collect();
    if plain.len() == locals.len() {
        return vec![];
    }
    let late = found.iter().skip(8).filter(|place| plain.contains(place)).take(8);
    let mut out: Vec<(String, Text)> = late.map(|&(a, b)| (FAMILY.to_string(), replace(source, a, b, "s32"))).collect();
    if plain.len() > 1 {
        let text = plain.iter().rev().fold(source.to_vec(), |text, &(a, b)| replace(&text, a, b, "s32"));
        out.push((FAMILY.to_string(), text));
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(sp) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = (sp.0..sp.1.min(clean.len())).find(|&i| clean[i] == '{') else { return vec![] };
    let Some(end) = close(&clean, opening, '{', '}') else { return vec![] };
    if end == 0 {
        return vec![];
    }
    let sig = (sp.0..opening.min(clean.len())).rev().find(|&i| clean[i] == '(');
    let mut found: Vec<(usize, usize)> = vec![];
    if let Some(sig) = sig {
        let m_re = re(&format!(r"(?<![\w*])({NARROW})\s+({IDENT})\s*(?=[,)])"));
        for m in m_re.find_all(sl(&clean, sig, opening)) {
            let (a, b) = span(&m, 1);
            found.push((sig + a, sig + b));
        }
    }
    let local_re = re(&format!(r"(?m)^[ \t]*(?:register\s+)?({NARROW})\s+({IDENT})\s*;"));
    for m in local_re.find_all(sl(&clean, opening, end)) {
        let (a, b) = span(&m, 1);
        found.push((opening + a, opening + b));
    }
    let modes = constant_modes(&clean, opening, end);
    let mut result: Vec<(String, Text)> = modes.iter().map(|&(a, b)| (CONSTANT_MODE_FAMILY.to_string(), replace(source, a, b, "s32"))).collect();
    let param_re = re(&format!(r"\s+({IDENT})\b"));
    for &(start, stop) in found.iter().take(8) {
        if modes.contains(&(start, stop)) {
            continue;
        }
        let kind = st(&squeeze(sl(&clean, start, stop)));
        let param = if start < opening { param_re.match_at(sl(&clean, stop, opening), 0).map(|m| (stop, m)) } else { None };
        let width: Option<u128> = match kind.as_str() {
            "u8" | "unsigned char" => Some(8),
            "u16" | "unsigned short" => Some(16),
            _ => None,
        };
        if let (Some((base, m)), Some(width)) = (&param, width) {
            let _ = base;
            let pname = st(grp(sl(&clean, stop, opening), &m, 1).unwrap());
            let shift = re(&format!(r"\b{}\s*>>\s*(0[xX][0-9a-fA-F]+|\d+)", super::escape(&cs(&pname)).iter().collect::<String>()));
            let region = sl(&clean, opening, end);
            let mut any = false;
            for h in shift.find_all(region) {
                let v = grp(region, &h, 1).unwrap();
                let hex = v.len() > 1 && v[0] == '0' && (v[1] == 'x' || v[1] == 'X');
                let (digits, radix) = if hex { (&v[2..], 16u128) } else { (v, 10u128) };
                let mut val: u128 = 0;
                for &c in digits {
                    let d = if hex { c.to_digit(16).unwrap() } else { decimal_value(c) } as u128;
                    val = val.saturating_mul(radix).saturating_add(d);
                }
                if val >= width {
                    any = true;
                }
            }
            if any {
                result.push((FAMILY.to_string(), replace(source, start, stop, "u32")));
            }
        }
        let text = replace(source, start, stop, "s32");
        if text != source {
            result.push((FAMILY.to_string(), text));
        }
    }
    let locals: Vec<(usize, usize)> = found.iter().copied().filter(|&(a, _)| a > opening).collect();
    for &(start, stop) in &locals {
        if let Some(cast) = widened_with_casts(source, &clean, opening, end, start, stop) {
            if !cast.is_empty() {
                result.push((FAMILY.to_string(), cast));
            }
        }
    }
    if locals.len() > 1 {
        let mut text = source.to_vec();
        let mut sorted = locals.clone();
        sorted.sort();
        for &(a, b) in sorted.iter().rev() {
            text = replace(&text, a, b, "s32");
        }
        result.push((FAMILY.to_string(), text));
    }
    result.extend(unaddressed_locals(source, &clean, opening, end, &found, &locals));
    let copies = saved_global_copies(&clean, opening, end);
    for &(start, stop) in &copies {
        result.push((FAMILY.to_string(), replace(source, start, stop, "s32")));
    }
    if copies.len() > 1 {
        let mut text = source.to_vec();
        for &(a, b) in copies.iter().rev() {
            text = replace(&text, a, b, "s32");
        }
        result.push((FAMILY.to_string(), text));
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "narrow_widening_repairs.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[super::fmt::s(&f.chars().collect::<Vec<_>>()), super::fmt::s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    const GLOBALS: &str = "extern s16 gA;\nextern s16 gB;\nextern u16 gU;\n";

    #[test]
    fn a_narrow_copy_that_saves_a_global_of_its_type_is_widened() {
        let source = format!("{GLOBALS}void f(void) {{\n    s16 a = gA;\n    s16 b = gB;\n\n    gA = 3;\n    g(a + 1);\n    gA = a;\n    gB = b;\n}}\n");
        let got = run(&source);
        assert_eq!(got.len(), 3);
        assert_eq!(got[0], source.replacen("s16 a = gA", "s32 a = gA", 1));
        assert_eq!(got[1], source.replacen("s16 b = gB", "s32 b = gB", 1));
        assert_eq!(got[2], source.replacen("s16 a = gA", "s32 a = gA", 1).replacen("s16 b = gB", "s32 b = gB", 1));
    }

    #[test]
    fn a_local_a_call_fills_keeps_its_width() {
        let outputs: String = (0..8).map(|i| format!("    s16 o{i};\n")).collect();
        let reads: String = (0..8).map(|i| format!("    load(&o{i});\n")).collect();
        let source = format!("void f(void) {{\n{outputs}    s16 y;\n    u8 a;\n    y = 72;\n    a = g(y);\n{reads}    h(y & a);\n}}\n");
        let got = run(&source);
        let (y, a) = (source.replace("s16 y;", "s32 y;"), source.replace("u8 a;", "s32 a;"));
        assert!(got.contains(&y) && got.contains(&a));
        assert_eq!(got.last().unwrap(), &y.replace("u8 a;", "s32 a;"));
        // none filled by a call: the children are the older ones alone
        let own = source.replace("&o", "o");
        assert!(!run(&own).contains(&own.replace("s16 y;", "s32 y;")));
    }

    #[test]
    fn a_copy_written_again_or_of_another_type_is_kept() {
        // (a plain `s16 gA;` local or parameter is narrow_widening's older case, widened on its own)
        let none = |body: &str| assert!(run(&format!("{GLOBALS}void f(void) {{\n{body}}}\n")).iter().all(|t| !t.contains("s32 a")), "{body}");
        // written again: an `int` would keep the bits an `s16` drops
        none("    s16 a = gA;\n    a = a + 1;\n    gA = a;\n");
        none("    s16 a = gA;\n    a++;\n    gA = a;\n");
        none("    s16 a = gA;\n    a += 2;\n    gA = a;\n");
        none("    s16 a = gA;\n    h(&a);\n    gA = a;\n");
        // a global of another type, an undeclared one, one a local shadows, and a copy in an inner block
        none("    s16 a = gU;\n    gU = a;\n");
        none("    s16 a = gZ;\n    gZ = a;\n");
        none("    s16 gA;\n    s16 a = gA;\n    g(a);\n");
        none("    if (c) {\n        s16 a = gA;\n        gA = a;\n    }\n");
        // a parameter of that name
        assert!(run(&format!("{GLOBALS}void f(s16 gA) {{\n    s16 a = gA;\n    g(a);\n}}\n")).iter().all(|t| !t.contains("s32 a")));
    }
}
