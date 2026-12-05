//! zero_store_shared_constant.py: a store of `0` where the target stores the register that also holds another store's constant.
//! Complete; `asm` may be `none`. `Err(Ni)` where Python's `int(text, 0)` raises (a decimal literal with a leading zero) or the
//! number does not fit 128 bits.
use super::csource::{blank, find, strip};
use super::pattern_repairs::{close, finditer, group, re, re_m, slice, slice_from};
use super::wave3_m_util::fullmatch;
use super::cs;

type Text = Vec<char>;
pub struct Ni;

const FAMILY: &str = "zero_store_shared_constant";
const LIMIT: usize = 8;
const NUM: &str = r"-?(?:0[xX][0-9a-fA-F]+|\d+)";

/// `int(text, 0)` for `NUM` (an optional minus, then a hex or decimal literal).
fn number(t: &[char]) -> Result<i128, Ni> {
    if t.iter().any(|c| !c.is_ascii()) {
        return Err(Ni);
    }
    let (neg, digits) = if t.first() == Some(&'-') { (true, &t[1..]) } else { (false, t) };
    let v = match super::wave3_m_util::int0(digits) {
        Ok(Some(v)) if v <= i128::MAX as u128 => v as i128,
        _ => return Err(Ni),
    };
    Ok(if neg { -v } else { v })
}

fn spell(k: i128) -> Text {
    if k.abs() > 9 {
        cs(&if k < 0 { format!("-0x{:x}", -k) } else { format!("0x{:x}", k) })
    } else {
        cs(&k.to_string())
    }
}

/// `target_stores(asm)`: (zero stores, {constant: stores of the register holding it}).
fn target_stores(asm: &[char]) -> Result<(usize, Vec<(i128, usize)>), Ni> {
    let line = re_m(r"^\s*(?:/\*.*?\*/\s*)?(?P<op>[a-z][\w.]*)\s+(?P<args>[^#\n]*)$");
    let load = cs(&format!(r"\$(?P<rd>\w+)\s*,\s*\$zero\s*,\s*(?P<k>{NUM})\s*"));
    let store = re(r"^\$(\w+)\s*,");
    let reg = re(r"\$(\w+)");
    let mut held: Vec<(Text, i128)> = vec![];
    let mut zero = 0;
    let mut per: Vec<(i128, usize)> = vec![];
    for m in line.find_all(asm) {
        let op = group(asm, &m, 1).to_vec();
        let args = strip(group(asm, &m, 2)).to_vec();
        let ops: String = op.iter().collect();
        if ["sb", "sh", "sw"].contains(&ops.as_str()) {
            if let Some(h) = store.match_at(&args, 0) {
                let rt = group(&args, &h, 1);
                if rt == &cs("zero")[..] {
                    zero += 1;
                } else if let Some(k) = held.iter().find(|e| e.0 == rt).map(|e| e.1) {
                    match per.iter_mut().find(|e| e.0 == k) {
                        Some(e) => e.1 += 1,
                        None => per.push((k, 1)),
                    }
                }
            }
            continue;
        }
        if ["addiu", "ori", "addi", "daddiu"].contains(&ops.as_str()) {
            if let Some(h) = fullmatch(&[&load], 0, &args) {
                let rd = group(&args, &h, 1).to_vec();
                let k = number(group(&args, &h, 2))?;
                match held.iter_mut().find(|e| e.0 == rd) {
                    Some(e) => e.1 = k,
                    None => held.push((rd, k)),
                }
                continue;
            }
        }
        let no_dest = ["sb", "sh", "sw", "swc1", "sd", "beq", "bne", "beql", "bnel", "bgez", "bgtz", "blez", "bltz", "j", "jr", "nop"];
        if no_dest.contains(&ops.as_str()) || ops.starts_with('b') || ops.starts_with('j') {
            if ops == "jal" || ops == "jalr" {
                held.retain(|e| e.0.first() == Some(&'s'));
            }
            continue;
        }
        if let Some(r) = reg.match_at(&args, 0) {
            let n = group(&args, &r, 1).to_vec();
            held.retain(|e| e.0 != n);
        }
    }
    Ok((zero, per))
}

/// `variants(source, name, asm='')`.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Result<Vec<(Text, Text)>, Ni> {
    let Some(span) = find(source, name) else { return Ok(vec![]) };
    if asm.is_empty() {
        return Ok(vec![]);
    }
    let clean = blank(source);
    let Some(opening) = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{') else { return Ok(vec![]) };
    let end = match close(&clean, opening, '{', '}') {
        Some(e) if e != 0 => e,
        _ => return Ok(vec![]),
    };
    let (zero_t, per_t) = target_stores(asm)?;
    if per_t.is_empty() {
        return Ok(vec![]);
    }
    let declaration = re_m(r"^(?P<indent>[ \t]*)(?P<type>(?!(?:return|goto|else|case|default|break|continue)\b)[A-Za-z_][\w \t]*?[ \t*]+)(?P<name>[A-Za-z_]\w*)[ \t]*;[ \t]*\n");
    let mut locals: Vec<Text> = finditer(&declaration, &clean, opening + 1, end).iter().map(|d| group(&clean, d, 3).to_vec()).collect();
    let head = slice(&clean, span.0, opening).to_vec();
    locals.extend(re(r"[A-Za-z_]\w*").find_all(&head).iter().map(|m| group(&head, m, 0).to_vec()));
    let store = re_m(&format!(r"(?:^|(?<=[;{{}}]))(?P<lead>[ \t]*)(?P<lhs>[^;{{}}=\n]+?)\s*=\s*(?P<k>{NUM})[uUlL]*\s*;"));
    let mut zero_sites: Vec<(usize, usize)> = vec![];
    let mut per_s: Vec<(i128, usize)> = vec![];
    for m in finditer(&store, &clean, opening + 1, end) {
        let lhs = strip(group(&clean, &m, 2)).to_vec();
        if fullmatch(&[&cs(r"[A-Za-z_]\w*")], 0, &lhs).is_some() && locals.contains(&lhs) {
            continue;
        }
        if re(r"(?:return|goto|else|case|default)\b").match_at(&lhs, 0).is_some() || lhs.first() == Some(&'#') || lhs.first() == Some(&'/') {
            continue;
        }
        let k = number(group(&clean, &m, 3))?;
        if k == 0 {
            zero_sites.push((m[6].unwrap(), m[7].unwrap()));
        } else {
            match per_s.iter_mut().find(|e| e.0 == k) {
                Some(e) => e.1 += 1,
                None => per_s.push((k, 1)),
            }
        }
    }
    if zero_sites.len() <= zero_t {
        return Ok(vec![]);
    }
    let have = |k: i128| per_s.iter().find(|e| e.0 == k).map_or(0, |e| e.1);
    let mut wanted: Vec<(i128, i128)> = per_t.iter().filter(|e| e.1 > have(e.0)).map(|e| ((e.1 - have(e.0)) as i128, e.0)).collect();
    wanted.sort();
    wanted.reverse();
    let mut out: Vec<(Text, Text)> = vec![];
    for (_, k) in wanted {
        for &(a, b) in &zero_sites {
            let mut text = slice(source, 0, a).to_vec();
            text.extend(spell(k));
            text.extend_from_slice(slice_from(source, b));
            out.push((cs(FAMILY), text));
        }
    }
    Ok(out.into_iter().filter(|(_, t)| t != source).take(LIMIT).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "zero_store_shared_constant.variants" => {
            let asm = if a.len() < 3 || a[2] == "none" { vec![] } else { text(a[2]) };
            match variants(&text(a[0]), &text(a[1]), &asm) {
                Ok(r) => Some(list(&r, |(f, t)| tuple(&[s(f), s(t)]))),
                Err(Ni) => Some("ni".to_string()),
            }
        }
        _ => None,
    }
}
