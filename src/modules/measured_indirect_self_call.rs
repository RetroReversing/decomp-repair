//! measured_indirect_self_call.py: a no-argument callback hypothesis for a target's self-register call.
//! `variants(source, name, header, rows, asm, resolve)`: `resolve` is Python's callable symbol -> address, here an
//! `Option<&dyn Fn>` (the generator's `WRAPPERS` entry passes a dict's `.get`). `None` result (`ni`): Python raises
//! (a non-ASCII digit after `$` in `asm`, a number beyond an `i128`): keep the Python.
use super::csource::{blank, splitlines, strip};
use super::integer_repair_support::{edit, integer, view, IDENT};
use super::mips::abi_register_names;
use super::mips_addresses::resolved;
use super::pattern_repairs::{finditer, group, re, re_m, rstrip, slice, span};
use super::sdk_io_repairs::instructions;
use super::cs;
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;
type Row = (Text, Text, Text);
pub type Resolve<'a> = Option<&'a dyn Fn(&[char]) -> Option<i128>>;

const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*";

fn fullmatch(p: &str, t: &[char]) -> Option<Vec<Option<usize>>> {
    re(&format!(r"(?:{p})\Z")).match_at(t, 0)
}

fn squeeze(t: &[char]) -> Text {
    let words: Vec<&[char]> = t.split(|c| py_isspace(*c)).filter(|w| !w.is_empty()).collect();
    words.join(&' ')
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

/// `target_memory_repairs._statement(part, position)`.
fn statement(clean: &[char], opening: usize, position: usize) -> bool {
    let prefix = rstrip(slice(clean, opening + 1, position));
    match prefix.last() {
        None => true,
        Some(c) if ";{}".contains(*c) => true,
        _ => re(&format!(r"(?:^|[;{{}}])\s*{IDENT}\s*:$")).search(prefix, 0).is_some(),
    }
}

/// `variants(source, name, header, rows, asm, resolve)`.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[Row], asm: &[char], resolve: Resolve) -> Option<Vec<(String, Text)>> {
    let Some(resolve) = resolve else { return Some(vec![]) };
    let mv = re(r"move \$a0, \$\w+\Z");
    if !rows.iter().any(|(m, a, b)| m[..] != [' '] && a[..] == cs("nop")[..] && mv.match_at(b, 0).is_some()) {
        return Some(vec![]);
    }
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let mut context = header.to_vec();
    context.push('\n');
    context.extend_from_slice(source);
    let defs: Vec<Text> = finditer(&re_m(r"^\s*#\s*define\s+M2C_FIELD([^\n]*)"), &context, 0, context.len())
        .iter()
        .map(|h| group(&context, h, 1).to_vec())
        .collect();
    if defs.len() != 1
        || squeeze_all(&defs[0]) != cs("(expr,type_ptr,offset)(*(type_ptr)((s8*)(expr)+(offset)))")
        || re_m(r"^\s*#\s*undef\s+M2C_FIELD\b").search(&context, 0).is_some()
    {
        return Some(vec![]);
    }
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
    let high_re = format!(r"lui \$a0, %hi\(({IDENT})(?: \+ ({NUMBER}))?\)");
    let low_re = format!(r"lw \$a0, %lo\(({IDENT})(?: \+ ({NUMBER}))?\)\(\$a0\)");
    let mut witnesses: BTreeSet<i128> = BTreeSet::new();
    let sp_re = r"addiu \$sp, \$sp, -?\w+";
    let at_re = r"lui \$at, .+";
    let sw_re = r"sw \$(?!a0\b)\w+, .+";
    for i in 0..lines.len().saturating_sub(2) {
        let (Some(high), Some(low)) = (fullmatch(&high_re, &lines[i]), fullmatch(&low_re, &lines[i + 1])) else { continue };
        let opt = |l: &[char], m: &[Option<usize>], k: usize| m[2 * k].map(|s| l[s..m[2 * k + 1].unwrap()].to_vec());
        let (hb, ho) = (opt(&lines[i], &high, 1), opt(&lines[i], &high, 2));
        let (lb, lo) = (opt(&lines[i + 1], &low, 1), opt(&lines[i + 1], &low, 2));
        if (&hb, &ho) != (&lb, &lo) {
            continue;
        }
        let Some(base) = resolve(&hb.unwrap()) else { continue };
        let address = base.checked_add(integer(&ho.unwrap_or_else(|| cs("0")))?)?;
        let mut pair = words[i].to_be_bytes().to_vec();
        pair.extend_from_slice(&words[i + 1].to_be_bytes());
        let got = resolved(&pair, true).iter().find(|(o, _)| *o == 4).map(|(_, v)| *v as i128);
        if words[i] >> 26 != 15 || words[i + 1] >> 26 != 35 || got != Some(address) {
            continue;
        }
        for j in i + 2..lines.len().saturating_sub(1) {
            if lines[j] == cs("jalr $a0") && lines[j + 1] == cs("nop") {
                witnesses.insert(address);
                break;
            }
            if !(fullmatch(sp_re, &lines[j]).is_some() || fullmatch(at_re, &lines[j]).is_some() || fullmatch(sw_re, &lines[j]).is_some()) {
                break;
            }
        }
    }
    if witnesses.is_empty() {
        return Some(vec![]);
    }
    let blanked = blank(&context);
    let define = re_m(&format!(r"^\s*#\s*define\s+({IDENT})"));
    let macros: BTreeSet<Text> = finditer(&define, &blanked, 0, blanked.len()).iter().map(|h| group(&blanked, h, 1).to_vec()).collect();
    let field = format!(
        r"M2C_FIELD\(\s*&\s*({IDENT})\s*,\s*M2C_UNK\s*\(\s*\*\s*\*\s*\)\s*\(\s*M2C_UNK\s*\)\s*,\s*({NUMBER})\s*\)"
    );
    // The Python pattern repeats the whole field with a backreference to group 1: here the pyre engine's `\1`.
    let call = re(&format!(r"({field})\s*\(\s*\1\s*\)\s*;"));
    let clean = &part.clean;
    let mut out = vec![];
    for hit in finditer(&call, clean, part.opening + 1, part.end - 1) {
        // groups: 1 field, 2 base, 3 offset
        let base_name = group(clean, &hit, 2);
        let offset = group(clean, &hit, 3);
        let (s, e) = span(&hit, 0);
        if !statement(clean, part.opening, s) || macros.contains(base_name) {
            continue;
        }
        let Some(base) = resolve(base_name) else { continue };
        if !witnesses.contains(&base.checked_add(integer(offset)?)?) {
            continue;
        }
        let mut r = cs("M2C_FIELD(&");
        r.extend_from_slice(base_name);
        r.extend(cs(", void (**)(void), "));
        r.extend_from_slice(offset);
        r.extend(cs(")();"));
        out.push(("indirect_self_call_void_hypothesis".to_string(), edit(source, &[(s, e, r)])));
    }
    out.truncate(1);
    Some(out)
}

/// `re.sub(r'\s+', '', text)`.
fn squeeze_all(t: &[char]) -> Text {
    t.iter().copied().filter(|c| !py_isspace(*c)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_indirect_self_call.variants" => {
            if a.len() != 6 || a[..5].iter().any(|x| *x == "none") || !a[3].starts_with('[') {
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
            let r = variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows, &text(a[4]), table.as_ref().map(|_| &lookup as &dyn Fn(&[char]) -> Option<i128>));
            Some(r.map_or("ni".to_string(), |r| list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)]))))
        }
        _ => None,
    }
}
