//! volatile_read_inline_repairs.py: a volatile read held in a local, read where its call uses it.
//! Texts are `&[char]`, every index a code-point offset.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{group, re, slice};
use super::{cs, escape};

const FAMILY: &str = "volatile_read_inline";

type Text = Vec<char>;

fn esc(t: &[char]) -> String { escape(t).iter().collect() }

/// The `_SIZE.get(type.replace('unsigned ', 'u'), default)` lookup.
fn size_of(ctype: &[char], default: i128) -> i128 {
    let t: String = ctype.iter().collect::<String>().replace("unsigned ", "u");
    match t.as_str() {
        "u8" | "s8" | "char" => 1,
        "u16" | "s16" | "short" => 2,
        "u32" | "s32" | "int" | "f32" | "float" | "unsigned" => 4,
        _ => default,
    }
}

/// `int(text, 0)` for text a pattern matched as `0[xX][0-9a-fA-F]+|\d+`: `Err` where Python raises (decimal with a leading
/// zero) or the value exceeds this port's integers.
pub fn int0(text: &[char]) -> Result<i128, ()> {
    let (digits, base): (&[char], u32) = if text.len() >= 2 && text[0] == '0' && (text[1] == 'x' || text[1] == 'X') { (&text[2..], 16) } else { (text, 10) };
    if base == 10 && digits.len() > 1 && digits[0] == '0' && digits.iter().any(|&c| c != '0') { return Err(()); }
    let mut v: i128 = 0;
    for &c in digits {
        let d = super::pattern_repairs::digit_value(c).or_else(|| c.to_digit(16)).ok_or(())?;
        v = v.checked_mul(base as i128).and_then(|x| x.checked_add(d as i128)).ok_or(())?;
    }
    Ok(v)
}

fn has_call(t: &[char]) -> bool { re(r"\b[A-Za-z_]\w*\s*\(").search(t, 0).is_some() }

/// The text after the first `=` (`text.split('=', 1)[1]`; the callers have matched one).
fn after_eq(t: &[char]) -> &[char] {
    let p = t.iter().position(|&c| c == '=').map_or(t.len(), |p| p + 1);
    &t[p..]
}

/// `_stays_clear(text, base, low, size)`; `Err`: Python would raise.
fn stays_clear(text: &[char], base: &[char], low: i128, size: i128) -> Result<bool, ()> {
    if re(r"\*[^;=]*=[^=]|->").search(text, 0).is_none() && re(r"^\s*(\w+)\s*=[^=]").match_at(text, 0).is_some() && !has_call(after_eq(text)) {
        return Ok(true);
    }
    let store = re(r"^\s*\(?\*\(\s*(?:volatile\s+)?((?:unsigned\s+)?\w+)\s*\*\)\(\(char\s*\*\)\(?(\w+)\)?\s*\+\s*(0[xX][0-9a-fA-F]+|\d+)\)\)?\s*=[^=]").match_at(text, 0);
    let Some(store) = store else { return Ok(false) };
    if group(text, &store, 2) != base || has_call(after_eq(text)) { return Ok(false); }
    let start = int0(group(text, &store, 3))?;
    Ok(start + size_of(group(text, &store, 1), 4) <= low || low + size <= start)
}

/// `variants(source, name)`; outer `None`: Python would raise (a decimal offset with a leading zero) or the offset is huge.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let mut result = vec![];
    let find_nl = |from: usize| source[from.min(source.len())..].iter().position(|&c| c == '\n').map(|p| p + from);
    let mut pos = find_nl(part.opening).map_or(0, |p| p + 1);
    let mut rows: Vec<(usize, usize, Text)> = vec![];
    while 0 < pos && pos + 1 < part.end {
        let mut end = find_nl(pos).map_or(usize::MAX, |p| p);
        end = if end == usize::MAX || end + 1 >= part.end || end >= part.end - 1 { part.end - 1 } else { end + 1 };
        let mut text = slice(&part.clean, pos, end).to_vec();
        while text.last() == Some(&'\n') { text.pop(); }
        rows.push((pos, end, text));
        pos = end;
    }
    let read = re(r"^([ \t]*)(\w+)\s*=\s*\*\(volatile\s+((?:unsigned\s+)?\w+)\s*\*\)\(\(char\s*\*\)\(?(\w+)\)?\s*\+\s*(0[xX][0-9a-fA-F]+|\d+)\)\s*;[ \t]*$");
    for index in 0..rows.len() {
        let (start, stop, ref text) = rows[index];
        let Some(hit) = read.match_at(text, 0) else { continue };
        let indent = group(text, &hit, 1).to_vec();
        let local = group(text, &hit, 2).to_vec();
        let ctype = group(text, &hit, 3).to_vec();
        let base = group(text, &hit, 4).to_vec();
        let offset = group(text, &hit, 5).to_vec();
        let low = int0(&offset).ok()?;
        let size = size_of(&ctype, 0);
        if size == 0 { continue; }
        let word = re(&format!(r"\b{}\b", esc(&local)));
        let mut users = vec![];
        for i in index + 1..rows.len() {
            for _ in word.find_all(&rows[i].2) { users.push(i); }
        }
        if users.len() != 1 { continue; }
        let use_ = users[0];
        let line = &rows[use_].2;
        if !has_call(line) || re(&format!(r"^\s*{}\s*=", esc(&local))).match_at(line, 0).is_some() || line.contains(&'{') || line.contains(&'}') { continue; }
        let mut ok = true;
        for i in index + 1..use_ {
            if !stays_clear(&rows[i].2, &base, low, size).ok()? { ok = false; break; }
        }
        if !ok { continue; }
        if (index + 1..use_).any(|i| rows[i].2.contains(&'{') || rows[i].2.contains(&'}')) { continue; }
        let spot = word.search(line, 0).unwrap();
        let place = rows[use_].0 + spot[0].unwrap();
        let mut plain = cs("*(");
        plain.extend_from_slice(&ctype);
        plain.extend(cs(" *)((char *)("));
        plain.extend_from_slice(&base);
        plain.extend(cs(") + "));
        plain.extend_from_slice(&offset);
        plain.push(')');
        let mut vol = cs("*(volatile ");
        vol.extend_from_slice(&ctype);
        vol.extend_from_slice(&plain[2 + ctype.len()..]);
        for rd in [&plain, &vol] {
            result.push((FAMILY.to_string(), edit(source, &[(place, place + local.len(), rd.clone()), (start, stop, vec![])])));
        }
        let before = rows[use_].0;
        let mut ins = indent;
        ins.extend_from_slice(&local);
        ins.extend(cs(" = "));
        ins.extend_from_slice(&plain);
        ins.extend(cs(";\n"));
        result.push((FAMILY.to_string(), edit(source, &[(start, stop, vec![]), (before, before, ins)])));
    }
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "volatile_read_inline_repairs.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            None => "ni".to_string(),
        }),
        _ => None,
    }
}
