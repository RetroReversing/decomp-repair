//! m2c_undeclared_drafts.py: declare what m2c's draft uses but never declares (jump-table reads, the stack frame).
//! `_scan.open_if` is the Python `_python_open` loop. `None` (keep the Python): the Python raises (an index past the end
//! after an earlier rewrite shrank the text, `int('010', 0)` in an `addiu` frame size) or a number does not fit 128 bits.
use super::{cs, escape, rx};
use crate::pyre::{Regex, MULTILINE};
use crate::scan::py_isspace;
use std::collections::{HashMap, HashSet};

type Text = Vec<char>;

fn grp<'a>(t: &'a [char], c: &[Option<usize>], n: usize) -> Option<&'a [char]> {
    match (c[2 * n], c[2 * n + 1]) {
        (Some(a), Some(b)) => Some(&t[a..b]),
        _ => None,
    }
}

fn slice(s: &[char], a: usize, b: usize) -> &[char] {
    let a = a.min(s.len());
    let b = b.min(s.len());
    if b < a { &[] } else { &s[a..b] }
}

fn join(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

fn strip(t: &[char]) -> &[char] {
    let a = t.iter().position(|&c| !py_isspace(c)).unwrap_or(t.len());
    let b = t.iter().rposition(|&c| !py_isspace(c)).map_or(a, |p| p + 1);
    &t[a..b]
}

/// Index of the `(` matching the `)` at `close`; Err when Python raises IndexError.
fn open(source: &[char], close: usize) -> Result<Option<usize>, ()> {
    if close >= source.len() {
        return Err(());
    }
    let mut depth = 0i32;
    for i in (0..=close).rev() {
        if source[i] == ')' {
            depth += 1;
        } else if source[i] == '(' {
            depth -= 1;
            if depth == 0 {
                return Ok(Some(i));
            }
        }
    }
    Ok(None)
}

fn definition(source: &[char], name: &[char]) -> Option<(usize, usize)> {
    let re = if name.is_empty() {
        rx(&[&cs(r"^[A-Za-z_][^\n;#]*\)[ \t]*\{[ \t]*$")], MULTILINE)
    } else {
        rx(&[&cs(r"^[A-Za-z_][^\n;#]*\b"), &escape(name), &cs(r"\([^;\n]*\)[ \t]*\{[ \t]*$")], MULTILINE)
    };
    re.search(source, 0).map(|m| (m[0].unwrap(), m[1].unwrap()))
}

pub fn table_reads(source: &[char], name: &[char]) -> Option<Text> {
    let re = rx(&[&cs(r"\) \+ &(jtbl_[0-9A-Fa-f]+)\)")], 0);
    // the matches (and their table names) are taken from the original text; each rewrite works on the shrinking copy
    let matches: Vec<(usize, usize, Text)> =
        re.find_all(source).iter().map(|m| (m[0].unwrap(), m[1].unwrap(), grp(source, m, 1).unwrap().to_vec())).collect();
    let mut source = source.to_vec();
    let mut tables: Vec<Text> = vec![];
    for (ms, me, tname) in matches.iter().rev() {
        let opening = match open(&source, *ms) {
            Ok(Some(o)) => o,
            Ok(None) => continue,
            Err(()) => return None,
        };
        if opening < 2 || slice(&source, opening - 2, opening) != ['*', '('] {
            continue;
        }
        let inner = slice(&source, opening + 1, *ms).to_vec();
        if !inner.ends_with(&cs(" * 4")) {
            continue;
        }
        source = join(&[
            slice(&source, 0, opening - 2),
            &cs("((s32 *)"),
            tname,
            &cs(")["),
            &inner[..inner.len() - 4],
            &cs("]"),
            slice(&source, *me, usize::MAX),
        ]);
        tables.push(tname.clone());
    }
    if tables.is_empty() {
        return Some(source);
    }
    let Some((fs, _)) = definition(&source, name) else { return Some(source) };
    let set: HashSet<Text> = tables.into_iter().collect();
    let mut sorted: Vec<Text> = set.into_iter().collect();
    sorted.sort();
    let mut lines: Text = vec![];
    for t in &sorted {
        lines.extend(join(&[&cs("extern s32 "), t, &cs("[];\n")]));
    }
    Some(join(&[&source[..fs], &lines, &source[fs..]]))
}

fn declared_re() -> Regex {
    rx(
        &[&cs(r"^[ \t]+((?!(?:return|goto|else|case)\b)[A-Za-z_][\w \t\*]*?)[ \t]*(\b(?:unksp|sp)[0-9A-F]+)(\[[^\]\n]*\])?;[^\n]*\n")],
        MULTILINE,
    )
}

fn int0(s: &[char]) -> Option<u128> {
    let st: String = s.iter().collect();
    if let Some(h) = st.strip_prefix("0x").or_else(|| st.strip_prefix("0X")) {
        return u128::from_str_radix(h, 16).ok();
    }
    if st.len() > 1 && st.starts_with('0') && st.chars().any(|c| c != '0') {
        return None;
    }
    st.parse::<u128>().ok()
}

fn frame_size(asm: &[char], slots: &[(Text, u128, Text, bool)]) -> Option<u128> {
    let re = rx(&[&cs(r"addiu\s+\$sp,\s*\$sp,\s*-(0x[0-9A-Fa-f]+|\d+)")], 0);
    if let Some(m) = re.search(asm, 0) {
        return int0(grp(asm, &m, 1).unwrap());
    }
    let top = slots.iter().map(|s| s.1).max().unwrap_or(0);
    Some((top + 8 + 7) / 8 * 8)
}

pub fn stack_frame(source: &[char], name: &[char], asm: &[char]) -> Option<Text> {
    let Some((fs, fe)) = definition(source, name) else { return Some(source.to_vec()) };
    let body = &source[fe..];
    let dre = declared_re();
    let dmatches = dre.find_all(body);
    let mut declared: HashMap<Text, (Text, bool)> = HashMap::new();
    for m in &dmatches {
        declared.insert(grp(body, m, 2).unwrap().to_vec(), (grp(body, m, 1).unwrap().to_vec(), m[6].is_some()));
    }
    let slot_re = rx(&[&cs(r"\b(unksp|sp)([0-9A-F]+)\b")], 0);
    let used: HashSet<Text> = slot_re.find_all(body).iter().map(|m| body[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
    let mut stripped: Text = vec![];
    let mut at = 0;
    for m in &dmatches {
        stripped.extend_from_slice(&body[at..m[0].unwrap()]);
        at = m[1].unwrap();
    }
    stripped.extend_from_slice(&body[at..]);
    let bare = rx(&[&cs(r"\bsp\b")], 0).search(&stripped, 0).is_some();
    let undeclared = used.iter().any(|u| !declared.contains_key(u));
    if !(undeclared || bare) || rx(&[&cs(r"^[ \t]+u8 sp\[")], MULTILINE).search(body, 0).is_some() {
        return Some(source.to_vec());
    }
    let mut names: Vec<&Text> = used.iter().collect();
    names.sort();
    let mut slots: Vec<(Text, u128, Text, bool)> = vec![];
    for slot in names {
        let m = slot_re.match_at(slot, 0).unwrap();
        let offset = u128::from_str_radix(&grp(slot, &m, 2).unwrap().iter().collect::<String>(), 16).ok()?;
        let decl = declared.get(slot);
        let kind: Text = match decl {
            Some((t, _)) => strip(t).to_vec(),
            None => cs("s32"),
        };
        let kind_s: String = kind.iter().collect();
        let kind = match kind_s.as_str() {
            "M2C_UNK" => cs("s32"),
            "M2C_UNK8" => cs("s8"),
            "M2C_UNK16" => cs("s16"),
            "M2C_UNK32" => cs("s32"),
            _ => kind,
        };
        let has_bracket = {
            let pat = join(&[slot, &cs("[")]);
            body.windows(pat.len()).any(|w| w == &pat[..])
        };
        let array = decl.map_or(false, |d| d.1) || has_bracket;
        slots.push((slot.clone(), offset, kind, array));
    }
    let mut ordered = slots.clone();
    ordered.sort_by_key(|s| s.1);
    let mut macros: Text = vec![];
    for (slot, offset, kind, array) in &ordered {
        let wh = cs(&format!("sp + 0x{offset:X}"));
        let rhs = if *array { join(&[&cs("(("), kind, &cs(" *)("), &wh, &cs("))")]) } else { join(&[&cs("(*("), kind, &cs(" *)("), &wh, &cs("))")]) };
        macros.extend(join(&[&cs("#define "), slot, &cs(" "), &rhs, &cs("\n")]));
    }
    let mut newbody: Text = vec![];
    let mut at = 0;
    for m in &dmatches {
        newbody.extend_from_slice(&body[at..m[0].unwrap()]);
        at = m[1].unwrap();
    }
    newbody.extend_from_slice(&body[at..]);
    let frame = cs(&format!("    u8 sp[{}];\n", frame_size(asm, &slots)?));
    let lead = newbody.iter().position(|&c| c != '\n').unwrap_or(newbody.len());
    Some(join(&[&source[..fs], &macros, &source[fs..fe], &cs("\n"), &frame, &newbody[lead..]]))
}

pub fn rewrite(source: &[char], name: &[char], asm: &[char]) -> Option<Option<Text>> {
    let t = table_reads(source, name)?;
    let out = stack_frame(&t, name, asm)?;
    Some(if out != source { Some(out) } else { None })
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let t = |x: &str| if x == "none" { vec![] } else { text(x) };
    match name {
        "m2c_undeclared_drafts.table_reads" => Some(table_reads(&text(a[0]), &t(a[1])).map_or("ni".into(), |v| s(&v))),
        "m2c_undeclared_drafts.stack_frame" => Some(stack_frame(&text(a[0]), &t(a[1]), &t(a[2])).map_or("ni".into(), |v| s(&v))),
        "m2c_undeclared_drafts.rewrite" => Some(rewrite(&text(a[0]), &t(a[1]), &t(a[2])).map_or("ni".into(), |r| opt(r, |v| s(&v)))),
        _ => None,
    }
}
