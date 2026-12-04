//! field_load_repairs.py: stage ordinary field loads in an order actually present in the MIPS target (`variants`).
//! `field_load_repairs` and `target_local_repairs` import each other: this one reads `target_local_repairs::part`, and
//! `target_local_repairs::variants` calls [`variants`] here. Complete for every argument; the Python's `integer` of an
//! offset beyond 128 bits is handed back (`ni`).
use super::inferred_layout_repairs::accesses;
use super::integer_repair_support::{edit, integer, IDENT};
use super::pattern_repairs::{close_paren, re, slice};
use super::target_local_repairs;
use super::wave21a_util::*;
use super::wave3_m_util::{fullmatch, grp, strip, sub};
use super::cs;

/// `re.findall(r'/\*[^\n]*?\*/[ \t]*(\w+)[ \t]*([^\n]*)', asm or '')`: `(mnemonic, operands)` per instruction.
pub fn instructions(asm: &[char]) -> Vec<(Text, Text)> {
    re(r"/\*[^\n]*?\*/[ \t]*(\w+)[ \t]*([^\n]*)")
        .find_all(asm)
        .iter()
        .map(|m| (grp(asm, m, 1).unwrap().to_vec(), grp(asm, m, 2).unwrap().to_vec()))
        .collect()
}

/// `variants(source, name, arch, asm)`.
pub fn variants(source: &[char], name: &[char], arch: Option<&[char]>, asm: &[char]) -> Result<Vec<(&'static str, Text)>, Bail> {
    let Some(part) = target_local_repairs::part(source, name) else { return Ok(vec![]) };
    if arch != Some(&cs("mips")[..]) || re(r"\b(?:volatile|restrict|asm|__asm__)\b").search(&part.clean, 0).is_some() {
        return Ok(vec![]);
    }
    let insns = instructions(asm);
    let mut pairs: Vec<(i128, i128)> = vec![];
    let load = cs(r"\$\w+,\s*(0x[\dA-Fa-f]+|\d+)\(\$(\w+)\)");
    for w in insns.windows(2) {
        let (left, right) = (&w[0], &w[1]);
        let (ls, rs) = (strip(&left.1), strip(&right.1));
        let (a, b) = (fullmatch(&[&load], 0, ls), fullmatch(&[&load], 0, rs));
        if let (Some(a), Some(b)) = (a, b) {
            if left.0 == cs("lw") && right.0 == cs("lw") && grp(ls, &a, 2) == grp(rs, &b, 2) && grp(ls, &a, 1) != grp(rs, &b, 1) {
                let x = integer(grp(ls, &a, 1).unwrap()).ok_or(Bail)?;
                let y = integer(grp(rs, &b, 1).unwrap()).ok_or(Bail)?;
                if !pairs.contains(&(x, y)) {
                    pairs.push((x, y));
                }
            }
        }
    }
    let mut result: Vec<(&'static str, Text)> = vec![];
    let body = part.body();
    let hits = accesses(body, &[]);
    let o1 = part.opening + 1;
    let tail_re = re(&format!(r"\b({IDENT})\s*=\s*([^;{{}}]+);\s*$"));
    let strip_casts = re(r"\([^()]*\*[^()]*\)");
    let reject = re(&format!(r"\+\+|--|(?<![=!<>])=(?!=)|[,?]|\b{IDENT}\s*\("));
    for cond in re(r"\bif\s*\(").find_all(body) {
        let opening = cond[1].unwrap() - 1;
        let Some(end) = close_paren(body, opening) else { continue };
        // Calls, assignments and comma expressions would move effects across control flow.
        let expression = slice(body, opening + 1, end - 1);
        if reject.search(&sub(&strip_casts, &[], expression, 0), 0).is_some() {
            continue;
        }
        let inside: Vec<_> = hits.iter().filter(|h| opening < h.0 && h.0 < end && (h.3 == "unsigned int" || h.3 == "int")).collect();
        let head = &body[..cond[0].unwrap()];
        let preceding = tail_re.search(head, 0);
        let before: Vec<_> = match &preceding {
            Some(p) => hits.iter().filter(|h| p[0].unwrap() < h.0 && h.0 < p[1].unwrap()).collect(),
            None => vec![],
        };
        for (a, b, base, typ, offset) in inside.iter().map(|h| (h.0, h.1, &h.2, &h.3, h.4)) {
            let linked = |other: u128| match (i128::try_from(offset), i128::try_from(other)) {
                (Ok(x), Ok(y)) => pairs.contains(&(x, y)),
                _ => false,
            };
            let others = inside.iter().chain(before.iter()).any(|h| h.2 == *base && h.4 != offset && linked(h.4));
            if !others {
                continue;
            }
            let fresh = format!("__repair_load_{offset:X}");
            if re(&format!(r"\b{fresh}\b")).search(&part.clean, 0).is_some() {
                continue;
            }
            let original = st(&source[o1 + a..o1 + b]);
            // One variant immediately before the condition, another before its preceding simple local assignment.
            let mut positions = vec![cond[0].unwrap()];
            if let Some(p) = &preceding {
                if !before.is_empty() || strip(grp(head, p, 2).unwrap()) == ['0'] {
                    positions.insert(0, p[0].unwrap());
                }
            }
            for pos in positions {
                let edits = vec![
                    (o1 + a, o1 + b, cs(&fresh)),
                    (o1 + pos, o1 + pos, cs(&format!("{fresh} = {original};\n"))),
                    (o1, o1, cs(&format!("\n{typ} {fresh};"))),
                ];
                result.push(("target_field_load_order", edit(source, &edits)));
                if result.len() >= 8 {
                    return Ok(result);
                }
            }
        }
    }
    Ok(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::text;
    if name != "field_load_repairs.variants" || a.len() < 4 || a[0] == "none" || a[1] == "none" {
        return Some("ni".into());
    }
    let asm = if a[3] == "none" { vec![] } else { text(a[3]) };
    Some(match variants(&text(a[0]), &text(a[1]), arch_of(a[2]).as_deref(), &asm) {
        Ok(r) => encode(&r),
        Err(_) => "ni".into(),
    })
}
