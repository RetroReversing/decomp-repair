//! relocated_pointer_reloads.py: direct pointer reloads that a draft expresses as a global field.
//! `variants(source, name, header, rows, asm, resolve, flags)`: `resolve` is Python's callable symbol -> address, here an
//! `Option<&dyn Fn>` (the generator's `WRAPPERS` entry passes a dict's `.get`). `None` (`ni`): Python raises (a non-ASCII digit
//! after `$` in `asm`, a number beyond an `i128`).
use super::csource::{blank, find, splitlines, strip};
use super::field_struct_view_repairs;
use super::integer_repair_support::{edit, integer, view, IDENT};
use super::mips::abi_register_names;
use super::mips_addresses::resolved;
use super::pattern_repairs::{finditer, group, re, re_m, rstrip, span};
use super::sdk_io_repairs::instructions;
use super::{cs, escape};
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;
type Row = (Text, Text, Text);
pub type Resolve<'a> = Option<&'a dyn Fn(&[char]) -> Option<i128>>;

const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*";
const REG: &str = r"\$[a-z0-9]+";

fn fullmatch(p: &str, t: &[char]) -> Option<Vec<Option<usize>>> {
    re(&format!(r"(?:{p})\Z")).match_at(t, 0)
}
fn opt(l: &[char], m: &[Option<usize>], k: usize) -> Option<Text> {
    m[2 * k].map(|s| l[s..m[2 * k + 1].unwrap()].to_vec())
}
fn squeeze(t: &[char]) -> Text {
    let words: Vec<&[char]> = t.split(|c| py_isspace(*c)).filter(|w| !w.is_empty()).collect();
    words.join(&' ')
}
fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `target_call_arity_repairs._instructions(asm)`: `(op, stripped args)` of each instruction line.
fn op_lines(asm: &[char]) -> Vec<(Text, Text)> {
    let line_re = re(r"^\s*(?:/\*.*?\*/)?\s*([a-z][\w.]*)\s*([^\n]*)$");
    let mut out = vec![];
    for line in splitlines(asm) {
        let Some(m) = line_re.match_at(line, 0) else { continue };
        let stripped = strip(line);
        let skip = stripped.starts_with(&cs(".")) || stripped.starts_with(&cs("glabel")) || stripped.starts_with(&cs("endlabel"));
        let op = group(line, &m, 1);
        if !skip && !op.ends_with(&cs(":")) {
            out.push((op.to_vec(), strip(group(line, &m, 2)).to_vec()));
        }
    }
    out
}

/// `_early_halfword(rows)`.
fn early_halfword(rows: &[Row]) -> bool {
    let load = format!(r"lhu \$\w+, (?:0x[\da-fA-F]+|\d+)\(\$\w+\)");
    for (i, (tag, left, _)) in rows.iter().enumerate() {
        if tag[..] == [' '] || fullmatch(&load, left).is_none() {
            continue;
        }
        for j in i + 1..rows.len() {
            if rows[j].2 != *left {
                continue;
            }
            let middle = &rows[i + 1..j];
            if middle.iter().any(|r| r.1.starts_with(&cs("subu "))) && middle.iter().any(|r| r.1.starts_with(&cs("sw "))) {
                return true;
            }
        }
    }
    false
}

/// `variants(source, name, header, rows, asm, resolve, flags=())`.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[Row], asm: &[char], resolve: Resolve, flags: &[Text]) -> Option<Vec<(String, Text)>> {
    let Some(resolve) = resolve else { return Some(vec![]) };
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let mut context = header.to_vec();
    context.push('\n');
    context.extend_from_slice(source);
    let defs: Vec<Text> = finditer(&re_m(r"^\s*#\s*define\s+M2C_FIELD([^\n]*)"), &context, 0, context.len())
        .iter()
        .map(|h| group(&context, h, 1).to_vec())
        .collect();
    let squeezed: Text = defs.first().map(|d| d.iter().copied().filter(|c| !py_isspace(*c)).collect()).unwrap_or_default();
    if defs.len() != 1
        || squeezed != cs("(expr,type_ptr,offset)(*(type_ptr)((s8*)(expr)+(offset)))")
        || re_m(r"^\s*#\s*undef\s+M2C_FIELD\b").search(&context, 0).is_some()
    {
        return Some(vec![]);
    }
    let direct = format!(r"lw ({REG}), %lo\(({IDENT})\)\(({REG})\)");
    let indirect = format!(r"lw ({REG}), (?:0)?\(({REG})\)");
    let mut witnesses: Vec<((Text, Text, Text), usize)> = vec![];
    for (mark, left, right) in rows {
        let (Some(a), Some(b)) = (fullmatch(&direct, left), fullmatch(&indirect, right)) else { continue };
        if mark[..] == [' '] {
            continue;
        }
        let (value, symbol, base) = (opt(left, &a, 1).unwrap(), opt(left, &a, 2).unwrap(), opt(left, &a, 3).unwrap());
        let (bvalue, bbase) = (opt(right, &b, 1).unwrap(), opt(right, &b, 2).unwrap());
        if value != base || value != bvalue {
            continue;
        }
        let key = (symbol, value, bbase);
        match witnesses.iter_mut().find(|(k, _)| *k == key) {
            Some(e) => e.1 += 1,
            None => witnesses.push((key, 1)),
        }
    }
    let mut eligible: Vec<(Text, i128)> = vec![];
    for ((symbol, value, scratch), count) in &witnesses {
        let (sym, reg) = (esc(symbol), esc(scratch));
        let hi = format!(r"lui {reg}, %hi\({sym}\)");
        let lo = format!(r"addiu {reg}, {reg}, %lo\({sym}\)");
        if *count == 2 && rows.iter().any(|r| fullmatch(&hi, &r.2).is_some()) && rows.iter().any(|r| fullmatch(&lo, &r.2).is_some()) {
            if let Some(address) = resolve(symbol) {
                eligible.push((value.clone(), address));
            }
        }
    }
    if eligible.len() != 1 {
        return Some(vec![]);
    }
    let (value, address) = eligible[0].clone();
    let abi = abi_register_names(asm)?;
    let mut lines: Vec<Text> = vec![];
    for (op, args) in op_lines(&abi) {
        let mut l = op;
        l.push(' ');
        l.extend(squeeze(&args));
        lines.push(strip(&l).to_vec());
    }
    let words = instructions(asm);
    if lines.len() != words.len() {
        return Some(vec![]);
    }
    let v = esc(&value);
    let high = format!(r"lui {v}, %hi\(({IDENT})(?: \+ ({NUMBER}))?\)");
    let low = format!(r"lw {v}, %lo\(({IDENT})(?: \+ ({NUMBER}))?\)\({v}\)");
    let mut proven = 0;
    for i in 0..lines.len().saturating_sub(1) {
        let (Some(a), Some(b)) = (fullmatch(&high, &lines[i]), fullmatch(&low, &lines[i + 1])) else { continue };
        let (abase, aoff) = (opt(&lines[i], &a, 1), opt(&lines[i], &a, 2));
        let (bbase, boff) = (opt(&lines[i + 1], &b, 1), opt(&lines[i + 1], &b, 2));
        if (&abase, &aoff) != (&bbase, &boff) {
            continue;
        }
        let Some(base) = resolve(&abase.unwrap()) else { continue };
        let mut pair = words[i].to_be_bytes().to_vec();
        pair.extend_from_slice(&words[i + 1].to_be_bytes());
        if base.checked_add(integer(&aoff.unwrap_or_else(|| cs("0")))?)? == address {
            let got = resolved(&pair, true).iter().find(|(o, _)| *o == 4).map(|(_, v)| *v as i128);
            if words[i] >> 26 == 15 && words[i + 1] >> 26 == 35 && got == Some(address) {
                proven += 1;
            }
        }
    }
    if proven != 2 || !(0..=0xffff_ffff).contains(&address) || address % 4 != 0 {
        return Some(vec![]);
    }
    let blanked = blank(&context);
    let define = re_m(&format!(r"^\s*#\s*define\s+({IDENT})"));
    let macros: BTreeSet<Text> = finditer(&define, &blanked, 0, blanked.len()).iter().map(|h| group(&blanked, h, 1).to_vec()).collect();
    let field = re(&format!(r"M2C_FIELD\(\s*&\s*({IDENT})\s*,\s*void\s*\*\s*\*\s*,\s*({NUMBER})\s*\)"));
    let clean = &part.clean;
    let mut sites: Vec<(usize, usize)> = vec![];
    for hit in finditer(&field, clean, part.opening + 1, part.end - 1) {
        let base_name = group(clean, &hit, 1);
        if let Some(base) = resolve(base_name) {
            if !macros.contains(base_name) && base.checked_add(integer(group(clean, &hit, 2))?)? == address {
                sites.push(span(&hit, 0));
            }
        }
    }
    let alias = cs(&format!("D_{:08X}", address));
    if sites.len() != 2 || resolve(&alias) != Some(address) || re(&format!(r"\b{}\b", esc(&alias))).search(&context, 0).is_some() {
        return Some(vec![]);
    }
    let pos = find(source, name)?.0;
    let mut edits = vec![(pos, pos, cs(&format!("extern void *{};\n\n", alias.iter().collect::<String>())))];
    edits.extend(sites.iter().map(|&(a, b)| (a, b, alias.clone())));
    let fixed = edit(source, &edits);
    let mut out = vec![("direct_pointer_reloads".to_string(), fixed.clone())];
    if !flags.iter().any(|f| f[..] == cs("-fstrict-aliasing")[..]) && early_halfword(rows) {
        for (_, candidate) in field_struct_view_repairs::variants(&fixed, name) {
            out.push(("direct_pointer_reloads_with_field_view".to_string(), candidate));
        }
    }
    let _ = rstrip(&[]);
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "relocated_pointer_reloads.variants" => {
            if a.len() != 7 || a[..5].iter().any(|x| *x == "none") || !a[3].starts_with('[') || !a[6].starts_with('[') {
                return Some("ni".into());
            }
            let mut rows: Vec<Row> = vec![];
            for r in items(a[3]) {
                let p = items(r);
                if p.len() != 3 {
                    return Some("ni".into());
                }
                rows.push((text(p[0]), text(p[1]), text(p[2])));
            }
            let flags: Vec<Text> = items(a[6]).iter().map(|f| text(f)).collect();
            let table: Option<Vec<(Text, i128)>> = (a[5] != "none").then(|| {
                items(a[5])
                    .iter()
                    .map(|p| {
                        let q = items(p);
                        (text(q[0]), q[1].parse::<i128>().unwrap())
                    })
                    .collect()
            });
            let lookup = |k: &[char]| table.as_ref().and_then(|t| t.iter().find(|(n, _)| n == k).map(|(_, v)| *v));
            let r = variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows, &text(a[4]), table.as_ref().map(|_| &lookup as &dyn Fn(&[char]) -> Option<i128>), &flags);
            Some(r.map_or("ni".to_string(), |r| list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)]))))
        }
        _ => None,
    }
}
