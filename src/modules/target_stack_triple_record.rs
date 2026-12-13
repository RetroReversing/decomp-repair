//! target_stack_triple_record.py: recover three stack locals passed as one target-proved small record.
//! Returns `None` (`"ni"`) when `header` is `None` (`"none"`, Python `TypeError` on `source + '\n' + header`),
//! or when an `asm` stack offset fails Python `int(..., 0)` (e.g. octal `010` or >4300 digits).
use super::arm_block_support::brace_pairs;
use super::c_scan::normal;
use super::cs;
use super::csource::{decimal_value, splitlines, strip, sub};
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{re, re_m, slice};
use crate::pyre::Regex;
use crate::unicode::isdecimal;
use std::collections::BTreeSet;
use std::sync::OnceLock;

type Text = Vec<char>;
const FAMILY: &str = "target_stack_triple_record";
const LIMIT: usize = 4;

fn esc(t: &[char]) -> String {
    super::escape(t).iter().collect()
}

fn context_bad_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\b(?:__LINE__|__COUNTER__)\b"))
}
fn volatile_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\bvolatile\b"))
}
fn context_macro_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re_m(r"^\s*#\s*(?:define|undef)\s+(?:s16|s8|u8|first|second|third)\b"))
}
fn typedef_volatile_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\btypedef\b[^;]*\bvolatile\b[^;]*\b(?:s16|s8|u8)\s*;"))
}
fn comment_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"/\*.*?\*/"))
}
fn store_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"(?:(sh|sb) \$\w+,\s*(0[xX][0-9a-fA-F]+|\d+)\(\$sp\))\Z"))
}
fn address_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"(?:addiu \$a1,\s*\$sp,\s*(0[xX][0-9a-fA-F]+|\d+))\Z"))
}
fn jal_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"jal\s+\w+"))
}
fn triple_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\b__repair_triple\b"))
}
fn assign_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\s*=(?!=)"))
}
fn addr_prefix_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"(?&)\s*$"))
}

fn parse_off(chars: &[char]) -> Result<u128, ()> {
    if chars.is_empty() {
        return Err(());
    }
    let is_hex = chars.len() >= 2 && chars[0] == '0' && (chars[1] == 'x' || chars[1] == 'X');
    if is_hex {
        if chars.len() == 2 {
            return Err(());
        }
        let mut val: u128 = 0;
        for &c in &chars[2..] {
            let d = c.to_digit(16).ok_or(())? as u128;
            val = val.saturating_mul(16).saturating_add(d);
        }
        return Ok(val);
    }
    if chars.len() > 4300 {
        return Err(());
    }
    for &c in chars {
        if !isdecimal(c) {
            return Err(());
        }
    }
    if chars.len() > 1
        && decimal_value(chars[0]) == 0
        && chars.iter().any(|&c| decimal_value(c) != 0)
    {
        return Err(());
    }
    let mut val: u128 = 0;
    for &c in chars {
        let d = decimal_value(c) as u128;
        val = val.saturating_mul(10).saturating_add(d);
    }
    Ok(val)
}

pub fn variants(
    source: &[char],
    name: &[char],
    asm: &[char],
    header: Option<&[char]>,
) -> Option<Vec<(String, Text)>> {
    let part = view(source, name);
    let header = header?;
    let mut context = Vec::with_capacity(source.len() + 1 + header.len());
    context.extend_from_slice(source);
    context.push('\n');
    context.extend_from_slice(header);
    let Some(part) = part else { return Some(vec![]) };
    if context_bad_re().search(&context, 0).is_some()
        || volatile_re().search(part.body(), 0).is_some()
        || context_macro_re().search(&context, 0).is_some()
        || typedef_volatile_re().search(&context, 0).is_some()
    {
        return Some(vec![]);
    }

    let c_re = comment_re();
    let lines: Vec<Text> = splitlines(asm)
        .into_iter()
        .map(|l| normal(&sub(c_re, l, &[])))
        .collect();
    let s_re = store_re();
    let a_re = address_re();
    let mut stores: BTreeSet<(bool, u128)> = BTreeSet::new();
    let mut bases: Vec<u128> = vec![];
    let mut seen_bases: BTreeSet<u128> = BTreeSet::new();
    let mut addr_offs: Vec<Option<u128>> = Vec::with_capacity(lines.len());
    for line in &lines {
        if let Some(m) = s_re.match_at(line, 0) {
            let op_is_sh = &line[m[2].unwrap()..m[3].unwrap()] == cs("sh").as_slice();
            let off_chars = &line[m[4].unwrap()..m[5].unwrap()];
            let Ok(off) = parse_off(off_chars) else { return None };
            stores.insert((op_is_sh, off));
        }
        if let Some(m) = a_re.match_at(line, 0) {
            let off_chars = &line[m[2].unwrap()..m[3].unwrap()];
            let Ok(off) = parse_off(off_chars) else { return None };
            if seen_bases.insert(off) {
                bases.push(off);
            }
            addr_offs.push(Some(off));
        } else {
            addr_offs.push(None);
        }
    }

    let j_re = jal_re();
    let mut result = vec![];
    for base in bases {
        let has_call = addr_offs.iter().enumerate().any(|(at, &off)| {
            off == Some(base)
                && (lines[at.saturating_sub(2)..at]
                    .iter()
                    .chain(lines[at + 1..(at + 3).min(lines.len())].iter()))
                .any(|nearby| j_re.match_at(nearby, 0).is_some())
        });
        if !has_call {
            continue;
        }
        if base < 16
            || base > 128
            || base % 4 != 0
            || !stores.contains(&(true, base))
            || !stores.contains(&(true, base + 2))
            || !stores.contains(&(false, base + 4))
        {
            continue;
        }
        let names = [
            format!("sp{:X}", base),
            format!("sp{:X}", base + 2),
            format!("sp{:X}", base + 4),
        ];
        let names_cs = [cs(&names[0]), cs(&names[1]), cs(&names[2])];
        if names_cs.iter().any(|n| {
            re_m(&format!(r"^\s*#\s*(?:define|undef)\s+{}\b", esc(n)))
                .search(&context, 0)
                .is_some()
        }) {
            continue;
        }
        let mut declarations: Vec<(usize, usize)> = vec![];
        let src_region = slice(source, part.opening, part.end);
        for (local, kind) in names_cs.iter().zip(["s16", "s16", "s8"].iter()) {
            let matches = re_m(&format!(r"^[ \t]*{kind}\s+{}\s*;[^\n]*\n", esc(local))).find_all(src_region);
            if matches.len() != 1 {
                break;
            }
            declarations.push((
                part.opening + matches[0][0].unwrap(),
                part.opening + matches[0][1].unwrap(),
            ));
        }
        if declarations.len() != 3 {
            continue;
        }
        let Some(Some(pairs)) = brace_pairs(&part.clean, part.opening as isize, part.end as isize) else {
            continue;
        };
        if pairs.is_empty() {
            continue;
        }
        let scopes: Vec<isize> = declarations
            .iter()
            .map(|&(start, _)| {
                pairs
                    .iter()
                    .filter(|&&(a, b)| a < start && start < b)
                    .map(|&(a, _)| a as isize)
                    .max()
                    .unwrap_or(-1)
            })
            .collect();
        if scopes[0] < 0 || scopes.iter().any(|&s| s != scopes[0]) {
            continue;
        }
        let scope_start = scopes[0] as usize;
        let scope_end = pairs.iter().find(|&&(a, _)| a == scope_start).unwrap().1;
        let clean_region = slice(&part.clean, part.opening, part.end);
        if names_cs.iter().any(|local| {
            re(&format!(r"\b{}\b", esc(local)))
                .find_all(clean_region)
                .iter()
                .any(|r| {
                    let pos = part.opening + r[0].unwrap();
                    !(scope_start < pos && pos < scope_end)
                })
        }) {
            continue;
        }
        let addr_0 = re(&format!(r"(?&)\s*{}\b", esc(&names_cs[0]))).find_all(part.body());
        if addr_0.len() != 1
            || names_cs[1..]
                .iter()
                .any(|n| re(&format!(r"(?&)\s*{}\b", esc(n))).search(part.body(), 0).is_some())
        {
            continue;
        }
        let mut safe = true;
        for (idx, (local, &(a, b))) in names_cs.iter().zip(declarations.iter()).enumerate() {
            for r in re(&format!(r"\b{}\b", esc(local))).find_all(clean_region) {
                let start = part.opening + r[0].unwrap();
                if (a <= start && start < b)
                    || (idx == 0 && addr_prefix_re().search(slice(&part.clean, part.opening, start), 0).is_some())
                {
                    continue;
                }
                if assign_re()
                    .match_at(slice(&part.clean, start + local.len(), part.end), 0)
                    .is_none()
                {
                    safe = false;
                    break;
                }
            }
            if !safe {
                break;
            }
        }
        if !safe {
            continue;
        }
        let third_re = re(&format!(r"\b{}\s*=\s*([^;,)]+)", esc(&names_cs[2])));
        let third_writes = third_re.find_all(part.body());
        let zero = cs("0");
        if third_writes.is_empty()
            || third_writes
                .iter()
                .any(|m| strip(&part.body()[m[2].unwrap()..m[3].unwrap()]) != zero.as_slice())
        {
            continue;
        }
        if triple_re().search(&context, 0).is_some() {
            continue;
        }
        let fresh = "__repair_triple";
        let mut changes: Vec<(usize, usize, Text)> = declarations[1..]
            .iter()
            .map(|&(a, b)| (a, b, vec![]))
            .collect();
        changes.push((
            declarations[0].0,
            declarations[0].1,
            cs(&format!("    struct {{ s16 first; s16 second; u8 third; }} {fresh};\n")),
        ));
        for (local, field) in names_cs.iter().zip(["first", "second", "third"].iter()) {
            for r in re(&format!(r"\b{}\b", esc(local))).find_all(clean_region) {
                let start = part.opening + r[0].unwrap();
                if !declarations.iter().any(|&(a, b)| a <= start && start < b) {
                    changes.push((start, start + local.len(), cs(&format!("{fresh}.{field}"))));
                }
            }
        }
        result.push((FAMILY.to_string(), edit(source, &changes)));
        if result.len() >= LIMIT {
            break;
        }
    }
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "target_stack_triple_record.variants" => {
            let asm = if a.len() > 2 && a[2] != "none" {
                text(a[2])
            } else {
                vec![]
            };
            let header = if a.len() <= 3 {
                Some(vec![])
            } else if a[3] == "none" {
                None
            } else {
                Some(text(a[3]))
            };
            Some(match variants(&text(a[0]), &text(a[1]), &asm, header.as_deref()) {
                Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
                None => "ni".to_string(),
            })
        }
        _ => None,
    }
}
