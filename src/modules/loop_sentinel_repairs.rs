//! loop_sentinel_repairs.py: give a guarded do-loop its own sentinel when MIPS compares two materializations.
//! Public: [`target_sentinels`]`(asm)`, [`variants`]`(source, name, header, arch, asm)`. Complete.
use super::call_lifetime_repairs::block_path;
use super::compiler_phase_repairs::{facts, fresh};
use super::csource::{splitlines, strip};
use super::integer_repair_support::edit;
use super::pattern_repairs::{close, finditer, group, re, slice};
use super::{cs, fmt};
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;

const FAMILY: &str = "loop_sentinel_placement";
const TEST: &str = r"!=\s*(0[xX][A-Fa-f0-9]+|[1-9][0-9]*)[uU]?\s*$";
const LOAD: &str = r"(\$\w+)\s*,\s*\$zero\s*,\s*(0[xX][A-Fa-f0-9]+|[1-9][0-9]*)";

/// `_number(text)`, saturating (a value that large never matches anything).
fn number(t: &[char]) -> u128 {
    let s: String = t.iter().collect();
    let (digits, radix) = if s.to_lowercase().starts_with("0x") { (&s[2..], 16) } else { (&s[..], 10) };
    digits.chars().fold(0u128, |a, c| a.saturating_mul(radix).saturating_add(c.to_digit(radix as u32).unwrap_or(0) as u128))
}

/// `_code(asm)`: the instructions `(op, args)` and the label -> instruction-index map.
fn code_of(asm: &[char]) -> (Vec<(String, Text)>, BTreeMap<Text, usize>) {
    let line_re = re(r"^\s*(?:/\*.*?\*/)?\s*([a-z][\w.]*)\s*([^\n]*)$");
    let label_re = re(r"(?:\s*([.\w]+):\s*)\Z");
    let (mut ins, mut labels) = (vec![], BTreeMap::new());
    for line in splitlines(asm) {
        if let Some(l) = label_re.match_at(line, 0) {
            labels.insert(group(line, &l, 1).to_vec(), ins.len());
        } else if let Some(m) = line_re.match_at(line, 0) {
            let op: String = group(line, &m, 1).iter().collect();
            if op != "glabel" && op != "endlabel" {
                ins.push((op, strip(group(line, &m, 2)).to_vec()));
            }
        }
    }
    (ins, labels)
}

/// `target_sentinels(asm)`: the constants the target materializes twice around a guarded loop.
pub fn target_sentinels(asm: &[char]) -> BTreeSet<u128> {
    let (ins, labels) = code_of(asm);
    let load = re(&format!(r"(?:{LOAD})\Z"));
    let (mut exits, mut loops): (Vec<(u128, Text, usize, usize)>, Vec<(u128, Text, usize, usize)>) = (vec![], vec![]);
    for (i, (opcode, args)) in ins.iter().enumerate() {
        let m = if opcode == "ori" || opcode == "addiu" { load.match_at(args, 0) } else { None };
        let Some(m) = m else { continue };
        let reg = group(args, &m, 1).to_vec();
        let value = number(group(args, &m, 2));
        if !(256..=(if opcode == "addiu" { 32767 } else { 65535 })).contains(&value) {
            continue;
        }
        for j in i + 1..(i + 17).min(ins.len()) {
            let (op, operands) = &ins[j];
            let fields: Vec<&[char]> = operands.split(|&c| c == ',').map(strip).collect();
            if (op == "beq" || op == "bne") && fields.len() == 3 && (fields[0] == &reg[..] || fields[1] == &reg[..]) {
                let dest = labels.get(fields[2]).copied();
                if let Some(d) = dest {
                    if op == "beq" && d > j {
                        exits.push((value, reg.clone(), j, d));
                    } else if op == "bne" && i < d && d < j {
                        loops.push((value, reg.clone(), i, j));
                    }
                }
                break;
            }
            if fields[0] == &reg[..] || ["jal", "jalr", "j", "jr"].contains(&op.as_str()) {
                break;
            }
        }
    }
    let mut out = BTreeSet::new();
    for (value, reg, branch, end) in &exits {
        for (lv, lreg, ld, back) in &loops {
            if value == lv && reg != lreg && branch + 1 < *ld && ld < back && back < end {
                out.insert(*value);
            }
        }
    }
    out
}

/// `variants(source, name, header, arch, asm)`.
pub fn variants(source: &[char], name: &[char], header: &[char], arch: Option<&[char]>, asm: &[char]) -> Vec<(String, Text)> {
    if arch != Some(&cs("mips")[..]) || asm.is_empty() {
        return vec![];
    }
    let values = target_sentinels(asm);
    if values.is_empty() {
        return vec![];
    }
    let Some(part) = facts(source, name, header, arch) else { return vec![] };
    let mut result: Vec<(String, Text)> = vec![];
    let base = part.opening + 1;
    let test = re(TEST);
    let label = re(r"(?:^|[;{}])\s*[A-Za-z_]\w*\s*:");
    let opening_re = re(r"\s*\{");
    let while_re = re(r"\s*while\s*\(");
    for guard in finditer(&re(r"\bif\s*\("), part.body(), 0, part.body().len()) {
        let condition = base + guard[1].unwrap() - 1;
        let Some(end) = close(&part.clean, condition, '(', ')').filter(|&e| e != 0) else { continue };
        let Some(outer) = test.search(slice(&part.clean, condition + 1, end - 1), 0) else { continue };
        let ctext = slice(&part.clean, condition + 1, end - 1);
        let value = number(group(ctext, &outer, 1));
        let Some(op) = opening_re.match_at(&part.clean, end) else { continue };
        if !values.contains(&value) {
            continue;
        }
        let brace = op[1].unwrap() - 1;
        let Some(limit) = close(&part.clean, brace, '{', '}').filter(|&e| e != 0) else { continue };
        let inside = slice(&part.clean, brace + 1, limit - 1);
        if label.search(inside, 0).is_some() {
            continue;
        }
        for lp in finditer(&re(r"\bdo\s*\{"), inside, 0, inside.len()) {
            let at = brace + lp[1].unwrap();
            let mut want = block_path(&part, brace);
            want.push(brace);
            if block_path(&part, at) != want {
                continue;
            }
            let tail = close(&part.clean, at, '{', '}').filter(|&e| e != 0);
            let tm = tail.and_then(|t| while_re.match_at(&part.clean, t));
            let (Some(tail), Some(tm)) = (tail, tm) else { continue };
            let start = tm[1].unwrap();
            let close_test = close(&part.clean, start - 1, '(', ')').filter(|&e| e != 0);
            let inner_text = close_test.map(|c| slice(&part.clean, start, c - 1));
            let inner = inner_text.and_then(|t| test.search(t, 0).map(|m| (t, m)));
            let Some((it, im)) = inner else { continue };
            if number(group(it, &im, 1)) == value {
                let token = fresh(source, header, "repair_sentinel");
                let lit = group(ctext, &outer, 1);
                let whole = &it[im[0].unwrap()..im[1].unwrap()];
                let u = matches!(strip_end(whole).last(), Some('u' | 'U')) as usize;
                let mut decl = cs("\n        unsigned ");
                decl.extend(cs(&token));
                decl.extend(cs(" = "));
                decl.extend_from_slice(lit);
                decl.push(';');
                let edits = vec![
                    (brace + 1, brace + 1, decl),
                    (start + im[2].unwrap(), start + im[3].unwrap() + u, cs(&token)),
                ];
                result.push((FAMILY.to_string(), edit(source, &edits)));
                if result.len() == 2 {
                    return result;
                }
            }
        }
    }
    result
}

fn strip_end(t: &[char]) -> &[char] {
    super::pattern_repairs::rstrip(t)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    match name {
        "loop_sentinel_repairs.target_sentinels" => {
            if a.len() != 1 || a[0] == "none" {
                return Some("ni".into());
            }
            let v: Vec<u128> = target_sentinels(&fmt::text(a[0])).into_iter().collect();
            Some(fmt::wire_set(&v, |x| x.to_string()))
        }
        "loop_sentinel_repairs.variants" => {
            if a.len() != 5 || a[0] == "none" || a[1] == "none" || a[2] == "none" {
                return Some("ni".into());
            }
            let arch = if a[3] == "none" { None } else { Some(fmt::text(a[3])) };
            let asm = if a[4] == "none" { vec![] } else { fmt::text(a[4]) };
            let v = variants(&fmt::text(a[0]), &fmt::text(a[1]), &fmt::text(a[2]), arch.as_deref(), &asm);
            Some(fmt::list(&v, |(f, t)| fmt::tuple(&[fmt::s(&cs(f)), fmt::s(t)])))
        }
        _ => None,
    }
}
