//! varargs_signature_repairs.py: a function m2c read as fixed parameters that the game wrote with `...`.
//! Public: `variants`, `store_widths`, `empty_home_leaf`. Each answers `None` (keep the Python) where Python raises:
//! `int(text, 0)` on a decimal literal with a leading zero in the assembly, or a parameter list that never closes.
use super::csource::{blank, find, splitlines, strip};
use super::integer_repair_support::{edit, view, IDENT};
use super::m2cfix::split_top_level;
use super::pattern_repairs::{close, close_paren, finditer, group, re, re_m, slice, slice_from, span};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "varargs_signature";
const STORE_FAMILY: &str = "raw_store_width";

/// `int(text, 0)` for the literals `0x..`/`\d+`.
fn int0(t: &[char]) -> Option<i128> {
    if t.len() > 1 && t[0] == '0' && (t[1] == 'x' || t[1] == 'X') {
        return super::pattern_repairs::py_int(t, 16);
    }
    if t.len() > 1 && t[0] == '0' && t.iter().any(|&c| c != '0') {
        return None;
    }
    super::pattern_repairs::py_int(t, 10)
}

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `_home_spills(asm)`.
fn home_spills(asm: &[char]) -> Option<Vec<u32>> {
    let stop = re(r"\baddiu\s+\$sp\s*,\s*\$sp\s*,\s*-");
    let spill = re(r"\bsw\s+\$a([1-3])\s*,\s*(0x[0-9a-fA-F]+|\d+)\(\$sp\)");
    let mut out = vec![];
    for line in splitlines(asm) {
        if stop.search(line, 0).is_some() {
            break;
        }
        if let Some(m) = spill.search(line, 0) {
            let reg = group(line, &m, 1)[0].to_digit(10).unwrap();
            if int0(group(line, &m, 2))? == 4 * reg as i128 {
                out.push(reg);
            }
        }
    }
    Some(out)
}

/// `clean.find('{', start, stop)` and its closing brace: `(opening, end)`.
fn braces(clean: &[char], sp: (usize, usize)) -> Option<(usize, usize)> {
    let region = slice(clean, sp.0, sp.1);
    let opening = sp.0 + region.iter().position(|&c| c == '{')?;
    Some((opening, close(clean, opening, '{', '}')?))
}

fn split_ws(t: &[char]) -> Vec<&[char]> {
    t.split(|&c| crate::scan::py_isspace(c)).filter(|w| !w.is_empty()).collect()
}

/// `_varargs(source, name, asm)`; `None`: Python raises.
fn varargs(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<(Text, Text)>> {
    let span_ = find(source, name);
    let spills = home_spills(asm)?;
    let Some(sp) = span_.filter(|_| !spills.is_empty()) else { return Some(vec![]) };
    let clean = blank(source);
    let Some((opening, end)) = braces(&clean, sp) else { return Some(vec![]) };
    let nf = super::pattern_repairs::find_text(&clean, name, sp.0)?;
    let paren = nf + clean[nf..].iter().position(|&c| c == '(')?;
    let closing = close_paren(&clean, paren)?;
    let params: Vec<Text> = split_top_level(slice(&clean, paren + 1, closing - 1)).iter().map(|p| strip(p).to_vec()).collect();
    let tail = re(&format!(r"{IDENT}\s*$"));
    let names: Vec<Text> = params.iter().map(|p| tail.search(p, 0).map_or(vec![], |m| strip(&p[m[0].unwrap()..m[1].unwrap()]).to_vec())).collect();
    let body = slice(&clean, opening, end);
    let first = spills.iter().map(|&k| k as usize).find(|&k| k < names.len() && re(&format!(r"(?&)\s*{}\b", esc(&names[k]).replace("\\", "\\"))).search(body, 0).is_some());
    let Some(first) = first else { return Some(vec![]) };
    if first < 1 || params.iter().any(|p| *p == ['.', '.', '.']) {
        return Some(vec![]);
    }
    let (unnamed, last) = (&names[first], &names[first - 1]);
    let Some(taken) = re(&format!(r"(?&)\s*{}\b", esc(unnamed))).search(body, 0) else { return Some(vec![]) };
    // `.replace('&' + unnamed, '')`
    let pat: Text = std::iter::once('&').chain(unnamed.iter().copied()).collect();
    let mut stripped: Text = vec![];
    let mut i = 0;
    while i < body.len() {
        if body[i..].starts_with(&pat) {
            i += pat.len();
        } else {
            stripped.push(body[i]);
            i += 1;
        }
    }
    for n in &names[first..] {
        if re(&format!(r"(?<![\w&]){}\b", esc(n))).search(&stripped, 0).is_some() {
            return Some(vec![]);
        }
    }
    let at = opening + taken[0].unwrap();
    let line_start = source[..at.min(source.len())].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    let indent: Text = slice_from(source, line_start).iter().copied().take_while(|&c| c == ' ' || c == '\t').collect();
    let mut text = slice(source, 0, at).to_vec();
    text.extend(cs("__repair_ap"));
    text.extend_from_slice(slice_from(source, opening + taken[1].unwrap()));
    let mut t2 = slice(&text, 0, line_start).to_vec();
    t2.extend_from_slice(&indent);
    t2.extend(cs("__repair_ap = (char *) __builtin_next_arg("));
    t2.extend_from_slice(last);
    t2.extend(cs(");\n"));
    t2.extend_from_slice(slice_from(&text, line_start));
    let mut t3 = slice(&t2, 0, opening + 1).to_vec();
    t3.extend(cs("\n    char *__repair_ap;"));
    t3.extend_from_slice(slice_from(&t2, opening + 1));
    let mut t4 = slice(&t3, 0, paren + 1).to_vec();
    for (k, p) in params[..first].iter().enumerate() {
        if k > 0 { t4.extend(cs(", ")); }
        t4.extend_from_slice(p);
    }
    if first > 0 { t4.extend(cs(", ")); }
    t4.extend(cs("..."));
    t4.extend_from_slice(slice_from(&t3, closing - 1));
    Some(vec![(cs(FAMILY), t4)])
}

/// `store_widths(source, name, asm)`; `None`: Python raises.
pub fn store_widths(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(sp) = find(source, name).filter(|_| !asm.is_empty()) else { return Some(vec![]) };
    let clean = blank(source);
    let Some((opening, end)) = braces(&clean, sp) else { return Some(vec![]) };
    let mut narrow: Vec<&str> = vec![];
    for m in re(r"\b(sb|sh)\s+\$\w+\s*,\s*0x0\(").find_all(asm) {
        let k = if group(asm, &m, 1) == ['s', 'b'] { "s8" } else { "s16" };
        if !narrow.contains(&k) { narrow.push(k); }
    }
    narrow.sort();
    let body = slice(&clean, opening, end);
    let mut result: Vec<(Text, Text)> = vec![];
    let star = re(r"\*\s*\(\s*s32\s*\*\s*\)\s*(?=\()");
    let assign = re(r"\s*=(?!=)");
    for kind in narrow {
        let mut text = source.to_vec();
        for m in star.find_all(body).iter().rev() {
            let (ms, me) = span(m, 0);
            let stmt_end = clean[(opening + me).min(clean.len())..].iter().position(|&c| c == ';').map(|p| opening + me + p);
            let Some(paren_end) = close_paren(&clean, opening + me) else { continue };
            let stop = stmt_end.map_or(0, |e| e + 1);
            if assign.match_at(slice(&clean, paren_end, stop), 0).is_none() {
                continue;
            }
            let mut t = slice(&text, 0, opening + ms).to_vec();
            t.extend(cs(&format!("*({kind} *)")));
            t.extend_from_slice(slice_from(&text, opening + me));
            text = t;
        }
        if text != source {
            result.push((cs(STORE_FAMILY), text));
        }
    }
    if re(r"\bsw\s+\$\w+\s*,\s*0x0\(").search(asm, 0).is_some() {
        let narrow_re = re_m(&format!(r"^[ \t]*(?:s8|u8|s16|u16|char|short)\s*\*\s*({IDENT})\s*;"));
        let ptrs: Vec<Text> = narrow_re.find_all(body).iter().map(|m| group(body, m, 1).to_vec()).collect();
        let store = re_m(&format!(r"^([ \t]*)\*({IDENT})\s*=\s*\(\s*s32\s*\)\s*"));
        for m in store.find_all(body) {
            let p = group(body, &m, 2);
            if !ptrs.iter().any(|q| q == p) {
                continue;
            }
            let (ms, me) = span(&m, 0);
            let mut text = slice(source, 0, opening + ms).to_vec();
            text.extend_from_slice(group(body, &m, 1));
            text.extend(cs("*(s32 *) "));
            text.extend_from_slice(p);
            text.extend(cs(" = "));
            text.extend_from_slice(slice_from(source, opening + me));
            if !result.iter().any(|(_, t)| *t == text) {
                result.push((cs(STORE_FAMILY), text));
            }
        }
    }
    result.truncate(6);
    Some(result)
}

/// `empty_home_leaf(source, name)`.
pub fn empty_home_leaf(source: &[char], name: &[char]) -> Option<Text> {
    let part = view(source, name)?;
    let last = part.clean[part.opening..part.end.min(part.clean.len())].iter().rposition(|&c| c == '}')? + part.opening;
    if !strip(slice(&part.clean, part.opening + 1, last)).is_empty() {
        return None;
    }
    let pattern = re(&format!(
        r"\bvoid\s+{}\s*\(\s*((?:s32|u32|M2C_UNK)\s+{IDENT})((?:\s*,\s*(?:s32|u32|M2C_UNK)\s+{IDENT}){{3}})\s*\)\s*$",
        esc(name)
    ));
    let sig = pattern.search(slice(&part.clean, 0, part.opening), 0)?;
    let (a, b) = span(&sig, 2);
    Some(edit(source, &[(a, b, cs(", ..."))]))
}

/// `variants(source, name, asm)`.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<(Text, Text)>> {
    let mut out = varargs(source, name, asm)?;
    out.extend(store_widths(source, name, asm)?);
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let asm = |k: usize| if a[k] == "none" { vec![] } else { text(a[k]) };
    match name {
        "varargs_signature_repairs.variants" => Some(match variants(&text(a[0]), &text(a[1]), &asm(2)) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
            None => "ni".into(),
        }),
        "varargs_signature_repairs.store_widths" => Some(match store_widths(&text(a[0]), &text(a[1]), &asm(2)) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
            None => "ni".into(),
        }),
        "varargs_signature_repairs.empty_home_leaf" => Some(opt(empty_home_leaf(&text(a[0]), &text(a[1])), |t| s(&t))),
        _ => Some("ni".into()),
    }
}
