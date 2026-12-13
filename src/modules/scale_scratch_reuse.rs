//! scale_scratch_reuse.py: a scaled index split into `x = count; x <<= k;` on a scratch int that a byte test also holds.
//! Complete; `variants` answers `Err(Ni)` where Python's `int(literal, 0)` raises (a decimal literal with a leading
//! zero), or the literal is too large for the port's integers, or no `{` follows the function's start.
use super::csource::{blank, find};
use super::pattern_repairs::{close, finditer, group, re, re_m, slice};
use super::{cs, escape};
use crate::scan::py_isspace;

type Text = Vec<char>;
pub struct Ni;

const FAMILY: &str = "scale_scratch_reuse";
const LIMIT: usize = 24;
const DECLARATION_PATTERN: &str = r"^(?P<indent>[ \t]*)(?P<type>(?!(?:return|goto|else|case|default|break|continue)\b)[A-Za-z_][\w \t]*?[ \t*]+)(?P<name>[A-Za-z_]\w*)[ \t]*;[ \t]*\n";
const READ: &str = r"(?:\*\s*\([^()]*\*\)\s*\([^()]*\)|[A-Za-z_]\w*(?:(?:->|\.)\w+|\[[^][;]*\])+)";
const TYPES: [&str; 6] = ["s32", "u32", "int", "unsigned int", "unsigned", "long"];

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn squeeze(t: &[char]) -> String {
    let words: Vec<String> = t.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()).map(|w| w.iter().collect()).collect();
    words.join(" ")
}

/// `int(lit, 0)` for a literal the patterns accept (`Err(Ni)` where Python raises or the value is huge).
fn int0(lit: &[char]) -> Result<u128, Ni> {
    let hex = lit.len() > 1 && lit[0] == '0' && (lit[1] == 'x' || lit[1] == 'X');
    let digits = if hex { &lit[2..] } else { lit };
    if !hex && digits.len() > 1 && digits[0] == '0' && digits.iter().any(|&c| c != '0') {
        return Err(Ni);
    }
    let trimmed: &[char] = {
        let k = digits.iter().take_while(|&&c| c == '0').count();
        &digits[k..]
    };
    if trimmed.len() > 30 {
        return Err(Ni);
    }
    let mut v: u128 = 0;
    for &c in trimmed {
        v = v.checked_mul(if hex { 16 } else { 10 }).and_then(|v| v.checked_add(c.to_digit(16)? as u128)).ok_or(Ni)?;
    }
    Ok(v)
}

/// `_shift(op, k)`.
fn shift_of(op: &[char], k: &[char]) -> Result<Option<u128>, Ni> {
    let value = int0(k)?;
    if op == &cs("<<")[..] {
        return Ok(Some(value));
    }
    Ok(if value > 1 && value & (value - 1) == 0 { Some(127 - value.leading_zeros() as u128) } else { None })
}

/// `variants(source, name)`: `[(FAMILY, source)]`.
pub fn variants(source: &[char], name: &[char]) -> Result<Vec<(String, Text)>, Ni> {
    let Some(span) = find(source, name) else { return Ok(vec![]) };
    let Some(brace) = (span.0..source.len()).find(|&i| source[i] == '{') else { return Err(Ni) };
    let clean = blank(source);
    let Some(end) = close(&clean, brace, '{', '}') else { return Ok(vec![]) };
    let declaration = re_m(DECLARATION_PATTERN);
    let mut types: Vec<(Text, String)> = vec![];
    for m in finditer(&declaration, source, brace, end) {
        let n = group(source, &m, 3).to_vec();
        let k = squeeze(group(source, &m, 2));
        match types.iter_mut().find(|t| t.0 == n) {
            Some(t) => t.1 = k,
            None => types.push((n, k)),
        }
    }
    let type_of = |n: &[char]| types.iter().find(|t| t.0 == n).map(|t| t.1.as_str());
    let is_int = |n: &[char]| type_of(n).is_some_and(|t| TYPES.contains(&t));
    let scale = re_m(&format!(
        r"^([ \t]*)([A-Za-z_]\w*)[ \t]*=[ \t]*({READ})[ \t]*(\*|<<)[ \t]*(0[xX][0-9a-fA-F]+|\d+);"
    ));
    let test_re = re_m(&format!(
        r"^([ \t]*)if[ \t]*\([ \t]*({READ}|[A-Za-z_]\w*)[ \t]*(==|!=)[ \t]*('\\?.'|-?(?:0[xX][0-9a-fA-F]+|\d+))[ \t]*\)"
    ));
    let line_decl = re_m(DECLARATION_PATTERN);
    let mut out: Vec<(String, Text)> = vec![];
    for site in finditer(&scale, source, brace, end) {
        let (ss, se) = (site[0].unwrap(), site[1].unwrap());
        let var = group(source, &site, 2).to_vec();
        let Some(shift) = shift_of(group(source, &site, 4), group(source, &site, 5))? else { continue };
        let v = esc(&var);
        if !is_int(&var) || re(&format!(r"(?&)\s*{v}\b")).search(slice(&clean, brace, end), 0).is_some() {
            continue;
        }
        let (ind, x): (String, String) = (group(source, &site, 1).iter().collect(), group(source, &site, 3).iter().collect());
        let vs: String = var.iter().collect();
        let split = cs(&format!("{ind}{vs} = {x};\n{ind}{vs} <<= {shift};"));
        let mut uses: Vec<usize> = vec![];
        for m in re(&format!(r"(?<![\w.])(?<!->){v}\b")).find_all(slice(&clean, brace, end)) {
            let at = brace + m[0].unwrap();
            let line = source[..at.min(source.len())].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
            if line_decl.match_at(source, line).is_none() {
                uses.push(at);
            }
        }
        if uses.is_empty() {
            continue;
        }
        for test in finditer(&test_re, source, brace, end) {
            let read = group(source, &test, 2).to_vec();
            let structural = read.iter().any(|&c| c == '[' || c == '*') || slice(&read, 0, read.len()).windows(2).any(|w| w == ['-', '>']);
            if !structural && !is_int(&read) {
                continue;
            }
            let at = test[0].unwrap();
            if !(at < uses[0] || at > uses[uses.len() - 1]) || var == read {
                continue;
            }
            let (tind, rs, cmp, c): (String, String, String, String) = (
                group(source, &test, 1).iter().collect(),
                read.iter().collect(),
                group(source, &test, 3).iter().collect(),
                group(source, &test, 4).iter().collect(),
            );
            let holder = cs(&format!("{tind}{vs} = {rs};\n{tind}if ({vs} {cmp} {c})"));
            let mut edits = vec![(ss, se, split.clone()), (test[0].unwrap(), test[1].unwrap(), holder)];
            edits.sort();
            let mut child = source.to_vec();
            for (lo, hi, text) in edits.iter().rev() {
                let mut next = slice(&child, 0, *lo).to_vec();
                next.extend_from_slice(text);
                next.extend_from_slice(slice(&child, *hi, child.len()));
                child = next;
            }
            out.push((FAMILY.to_string(), child));
            if out.len() >= LIMIT {
                return Ok(out);
            }
        }
        let mut child = source[..ss].to_vec();
        child.extend_from_slice(&split);
        child.extend_from_slice(&source[se..]);
        out.push((FAMILY.to_string(), child));
    }
    out.truncate(LIMIT);
    Ok(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "scale_scratch_reuse.variants" => match variants(&text(a[0]), &text(a[1])) {
            Ok(r) => Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
            Err(Ni) => Some("ni".to_string()),
        },
        _ => None,
    }
}
