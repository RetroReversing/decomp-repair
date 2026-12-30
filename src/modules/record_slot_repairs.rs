//! record_slot_repairs.py: a fixed-stride table of records as the source declared it (`Slot D[]` and `D[i].field`).
//! `variants(source, name)` is `None` (keep the Python) only where Python raises: a decimal stride with a leading zero
//! (`int('010', 0)` is a ValueError), a stride with a non-ASCII digit, or one beyond 128 bits.
use super::csource::{blank, find, grp, strip};
use super::integer_repair_support::edit;
use super::pattern_repairs::{close_paren, finditer, re, re_m, slice};
use super::wave3_m_util::{find_sub, int0};
use super::wave5_l_util::{answer, Text};
use super::cs;

const FAMILY: &str = "record_slot_table";

fn size_of(typ: &[char]) -> Option<u128> {
    let t: String = typ.iter().collect();
    match t.as_str() {
        "u8" | "s8" | "char" => Some(1),
        "u16" | "s16" | "short" => Some(2),
        "u32" | "s32" | "f32" => Some(4),
        _ => None,
    }
}

/// `int(text, 0)` for the stride group: `Err(())` when Python raises or the value is out of this port's domain.
fn stride_value(text: &[char]) -> Result<u128, ()> {
    if !text.iter().all(|c| c.is_ascii_alphanumeric()) {
        return Err(());
    }
    match int0(text) {
        Ok(Some(v)) => Ok(v),
        _ => Err(()),
    }
}

fn unwrap_parens(mut text: &[char]) -> &[char] {
    while text.first() == Some(&'(') && close_paren(text, 0) == Some(text.len()) {
        text = strip(&text[1..text.len() - 1]);
    }
    text
}

/// `_split(operand)`: `(e, stride)` or `None`; the outer `Err` is a Python exception.
fn split(operand: &[char]) -> Result<Option<(Text, u128)>, ()> {
    let text = unwrap_parens(strip(operand));
    let stride_re = re(r"(?s)(.+?)\s*\*\s*(0x[0-9A-Fa-f]+|\d+)\s*\Z");
    let Some(hit) = stride_re.match_at(text, 0) else { return Ok(None) };
    let left = unwrap_parens(strip(grp(text, &hit, 1).unwrap()));
    let stride = stride_value(grp(text, &hit, 2).unwrap())?;
    let depth_ok = left.iter().filter(|&&c| c == '(').count() == left.iter().filter(|&&c| c == ')').count();
    let plain = re(r"[\w\s()+\-*/%&|^~<>.\[\]]+\Z").match_at(left, 0).is_some()
        && re(r"\w\s*\(|\+\+|--|(?:^|[(+\-*/%&|^~<>!\[])\s*&|=").search(left, 0).is_none();
    Ok(if depth_ok && plain && stride >= 8 { Some((left.to_vec(), stride)) } else { None })
}

type Use = (usize, usize, Text, u128, Option<Text>);

/// Whether the index still has at the use what it had where `temp` was set from it: `temp` is set once, and between that
/// statement and the use no brace or label stands, and nothing sets `temp` or a name of the index, or calls.
fn holds(before: &[char], temp: &[char], index: &[char]) -> bool {
    let t: String = temp.iter().collect();
    let set = re(&format!(r"(?<![\w.>]){t}\s*=(?!=)[^;{{}}]*;"));
    let found: Vec<_> = set.find_all(before);
    if found.len() != 1 {
        return false;
    }
    let between = &before[found[0][1].unwrap()..];
    if re(r"[{}]|(?<![?:]):(?!:)|\bgoto\b|\breturn\b|\w\s*\((?!\s*[su](?:8|16|32)\s*\*)").search(between, 0).is_some() {
        return false;
    }
    let mut names: Vec<String> = re(r"(?<![\w.>])[A-Za-z_]\w*").find_all(index).iter().map(|m| index[m[0].unwrap()..m[1].unwrap()].iter().collect()).collect();
    names.push(t);
    let memory = re(r"->|\.[A-Za-z_]|\[").search(index, 0).is_some();
    // a load through the index can be written by any store in between
    if memory && between.contains(&'=') {
        return false;
    }
    names.iter().all(|n| {
        re(&format!(r"(?<![\w.>]){n}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{n}\b|\b{n}\s*(?:\+\+|--)|(?<![&\w])&\s*{n}\b")).search(between, 0).is_none()
    })
}

/// `_accesses`: every access of the table, `None` unless each mention of it is one.
fn accesses(source: &[char], clean: &[char], span: (usize, usize), table: &[char], temps: &[(Text, (Text, u128))]) -> Result<Option<Vec<Use>>, ()> {
    let body = &clean[span.0..span.1];
    let mut found: Vec<Use> = vec![];
    let t: String = table.iter().collect();
    let pattern = re(&format!(r"\*\s*(?:\(\s*(\w+)\s*\*\s*\)\s*)?\(\s*&?\s*{t}\s*\+"));
    for hit in pattern.find_all(body) {
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        let whole = &body[hs..he];
        let at = find_sub(whole, table, 0).unwrap();
        let lp = whole[..at].iter().rposition(|&c| c == '(').unwrap();
        let paren = span.0 + hs + lp;
        let stop = close_paren(clean, paren);
        let operand: &[char] = match stop {
            Some(s) if s > 0 => slice(source, span.0 + he, s - 1),
            Some(_) => &[],
            None => &[],
        };
        let key = strip(operand);
        let from_temp = temps.iter().rev().find(|(n, _)| n.as_slice() == key).map(|(_, s)| s.clone());
        let found_split = match from_temp {
            Some(s) if holds(&clean[span.0..span.0 + hs], key, &s.0) => Some(s),
            Some(_) => return Ok(None),
            None => split(operand)?,
        };
        let Some((index, stride)) = found_split else { return Ok(None) };
        found.push((span.0 + hs, stop.unwrap(), index, stride, grp(body, &hit, 1).map(|c| c.to_vec())));
    }
    let word = re(&format!(r"\b{t}\b")).find_all(body).len();
    Ok(if !found.is_empty() && found.len() == word { Some(found) } else { None })
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(span) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let body = &clean[span.0..span.1];
    let mut temps: Vec<(Text, (Text, u128))> = vec![];
    for t in re_m(r"^[ \t]*(\w+)\s*=\s*([^;{}]+);").find_all(body) {
        if let Some(s) = split(grp(body, &t, 2).unwrap()).ok()? {
            temps.push((grp(body, &t, 1).unwrap().to_vec(), s));
        }
    }
    let mut result: Vec<(String, Text)> = vec![];
    let decl_re = re_m(r"^[ \t]*extern\s+(M2C_UNK|u8|s8|char)\s+(D_[0-9A-Fa-f]{6,8})\s*(?:\[\s*\])?\s*;");
    let head = &clean[..span.0];
    for decl in decl_re.find_all(head) {
        let kind = grp(head, &decl, 1).unwrap();
        let table = grp(head, &decl, 2).unwrap();
        let Some(uses) = accesses(source, &clean, span, table, &temps).ok()? else { continue };
        let mut strides: Vec<u128> = uses.iter().map(|u| u.3).collect();
        strides.sort();
        strides.dedup();
        if strides.len() != 1 {
            continue;
        }
        let stride = uses[0].3;
        let mut casts: Vec<Option<Text>> = vec![];
        for u in &uses {
            if !casts.contains(&u.4) {
                casts.push(u.4.clone());
            }
        }
        let types: Vec<Text> = if casts.len() == 1 && casts[0].is_some() {
            vec![casts[0].clone().unwrap()]
        } else if casts.len() == 1 && kind != &cs("M2C_UNK")[..] {
            // a byte table read with no cast reads a byte
            vec![kind.to_vec()]
        } else if casts.len() == 1 {
            vec![cs("u16"), cs("u8"), cs("u32")]
        } else {
            // two widths, or a cast on some reads only: one member cannot be both
            continue;
        };
        for typ in types {
            let Some(size) = size_of(&typ) else { continue };
            if size >= stride {
                continue;
            }
            let table_s: String = table.iter().collect();
            let typ_s: String = typ.iter().collect();
            let slot = format!("Slot_{}", &table_s[2..]);
            let record = format!("typedef struct {{ {typ_s} f0; u8 pad[{}]; }} {slot};\nextern {slot} {table_s}[];", stride - size);
            let mut edits: Vec<(usize, usize, Text)> = vec![];
            for (a, b, index, _, _) in &uses {
                let mut r = cs(&format!("{table_s}["));
                r.extend_from_slice(index);
                r.extend(cs("].f0"));
                edits.push((*a, *b, r));
            }
            let (ds, de) = (decl[0].unwrap(), decl[1].unwrap());
            edits.push((ds, de, cs(&record)));
            result.push((FAMILY.to_string(), edit(source, &edits)));
        }
    }
    result.truncate(6);
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "record_slot_repairs.variants" => Some(answer(variants(&text(a[0]), &text(a[1])))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f")).unwrap().into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn a_table_is_rewritten_only_where_its_offsets_are_bytes_and_still_current() {
        let good = "extern u8 D_80001234[];\nvoid f(s32 i) {\n    s32 o;\n    o = i * 8;\n    *(&D_80001234 + o) = 0;\n}\n";
        assert_eq!(kids(good).len(), 1);
        assert!(kids(good)[0].contains("u8 f0"));
        assert!(kids(&good.replace("extern u8", "extern s32")).is_empty());
        assert!(kids(&good.replace("    *(&D", "    i += 1;\n    *(&D")).is_empty());
        assert!(kids(&good.replace("    *(&D", "    g();\n    *(&D")).is_empty());
    }
}
