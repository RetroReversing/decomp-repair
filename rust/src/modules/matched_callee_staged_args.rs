//! matched_callee_staged_args.py: stage nested call arguments when the target and a matched callee establish their widths.
//! Texts are `&[char]`, every index a code-point offset.
use super::csource::{splitlines, strip};
use super::integer_repair_support::{edit, split_args, view, IDENT};
use super::pattern_repairs::{close_paren, group, re, re_m, slice, slice_from, span};
use super::{cs, escape};

const FAMILY: &str = "matched_callee_staged_args";

type Text = Vec<char>;

fn esc(t: &[char]) -> String { escape(t).iter().collect() }

/// `re.fullmatch(p, text)`.
fn fullmatch(p: &str, text: &[char]) -> Option<Vec<Option<usize>>> {
    re(&format!(r"(?:{p})\Z")).match_at(text, 0)
}

/// `_target(asm, second)`: the target calls a helper, then `second`, keeps the first word across it and narrows it after.
pub fn target(asm: &[char], second: &[char]) -> bool {
    let comment = re(r"/\*.*?\*/");
    let ws = re(r"\s+");
    let lines: Vec<Text> = splitlines(asm)
        .iter()
        .map(|x| {
            let no_comment = super::csource::sub(&comment, x, &[]);
            super::csource::sub(&ws, strip(&no_comment), &[' '])
        })
        .collect();
    let sec = esc(second);
    let jal_second = format!(r"(?i:jal) {sec}");
    let any_jal = re(r"(?i:jal) \w+");
    for (i, line) in lines.iter().enumerate() {
        if fullmatch(&jal_second, line).is_none() { continue; }
        if !lines[i.saturating_sub(5)..i].iter().any(|x| any_jal.match_at(x, 0).is_some()) { continue; }
        let tail = &lines[(i + 1).min(lines.len())..(i + 8).min(lines.len())];
        let save_re = r"(?i:addu) (\$\w+),\s*\$v0,\s*\$zero";
        let Some((save, _)) = tail.iter().find_map(|x| fullmatch(save_re, x).map(|m| (group(x, &m, 1).to_vec(), ()))) else { continue };
        let shift_re = format!(r"(?i:sll) (\$\w+),\s*{},\s*(?:0x10|16)", esc(&save));
        let Some(reg) = tail.iter().find_map(|x| fullmatch(&shift_re, x).map(|m| group(x, &m, 1).to_vec())) else { continue };
        let sra = format!(r"(?i:sra) {r},\s*{r},\s*(?:0x10|16)", r = esc(&reg));
        if tail.iter().any(|x| fullmatch(&sra, x).is_some()) { return true; }
    }
    false
}

/// `variants(source, name, asm, callees='', header='')`.
pub fn variants(source: &[char], name: &[char], asm: &[char], callees: &[char], header: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let region = slice(&part.clean, part.opening, part.end);
    if callees.is_empty() || re(r"\b(?:volatile|goto|asm|__asm__)\b").search(region, 0).is_some() { return vec![]; }
    let mut result = vec![];
    let hits = super::pattern_repairs::finditer(&re_m(&format!(r"^([ \t]*)({IDENT})\s*\(")), region, 0, region.len());
    let semi = re(r"\s*;");
    for hit in hits {
        let (os, _) = span(&hit, 2);
        let start = part.opening + os;
        let arg_start = part.opening + hit[1].unwrap() - 1;
        let outer = group(region, &hit, 2).to_vec();
        let Some(stop) = close_paren(&part.clean, arg_start) else { continue };
        if semi.match_at(slice_from(&part.clean, stop), 0).is_none() { continue; }
        let text = slice(&part.clean, arg_start + 1, stop - 1);
        let spans = split_args(text);
        if spans.len() != 3 { continue; }
        let args: Vec<Text> = spans.iter().map(|&(a, b)| strip(slice(source, arg_start + 1 + a, arg_start + 1 + b)).to_vec()).collect();
        let first = fullmatch(&format!(r"({IDENT})\s*\(\s*{IDENT}\s*,\s*{IDENT}\s*\)"), &args[1]);
        let second = re(&format!(r"({IDENT})\s*\(")).match_at(&args[2], 0);
        let (Some(first), Some(second)) = (first, second) else { continue };
        let first_name = group(&args[1], &first, 1).to_vec();
        let second_name = group(&args[2], &second, 1).to_vec();
        if close_paren(&args[2], second[1].unwrap() - 1) != Some(args[2].len()) || !target(asm, &second_name) { continue; }
        if fullmatch(&format!(r"\(u8\s*\*\)\s*{IDENT}\s*\+\s*4"), &args[0]).is_none() { continue; }
        if re(r"\+\+|--|(?<![=!<>])=(?!=)").search(&args[2], 0).is_some() { continue; }
        let before = slice(&part.clean, 0, part.opening);
        let fe = esc(&first_name);
        let proto = re_m(&format!(r"^\s*s16(\s+){fe}\s*\([^;{{}}]*\)\s*;")).search(before, 0);
        let actual = re(&format!(r"\bs32\s+{fe}\s*\([^;{{}}]*\)\s*\{{")).search(callees, 0);
        let outer_decl = re_m(&format!(r"^\s*void\s+{}\s*\(\s*void\s*\*\s*,\s*s16\s*,\s*s32\s*\)\s*;", esc(&outer))).search(before, 0);
        let (Some(proto), Some(_), Some(_)) = (proto, actual, outer_decl) else { continue };
        if re(r"\b(?:volume|duration)\b").search(region, 0).is_some() { continue; }
        let mut ctx = source.to_vec();
        ctx.push('\n');
        ctx.extend_from_slice(header);
        if re_m(&format!(r"^\s*#\s*(?:define|undef)\s+(?:{fe}|{}|s16|s32|u8)\b", esc(&second_name))).search(&ctx, 0).is_some() { continue; }
        let mut rep = cs("{ s32 volume = ");
        rep.extend_from_slice(&args[1]);
        rep.extend(cs("; s32 duration = "));
        rep.extend_from_slice(&args[2]);
        rep.extend(cs("; "));
        rep.extend_from_slice(&outer);
        rep.push('(');
        rep.extend_from_slice(&args[0]);
        rep.extend(cs(", volume, duration); }"));
        let semi_end = stop + semi.match_at(slice_from(&part.clean, stop), 0).unwrap()[1].unwrap();
        let (ps, pe) = span(&proto, 0);
        let lead = part.clean[ps..pe].iter().take_while(|&&c| crate::scan::py_isspace(c)).count();
        let type_at = ps + lead;
        result.push((FAMILY.to_string(), edit(source, &[(type_at, type_at + 3, cs("s32")), (start, semi_end, rep)])));
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "matched_callee_staged_args.variants" => {
            let callees = if a.len() > 3 { text(a[3]) } else { vec![] };
            let header = if a.len() > 4 { text(a[4]) } else { vec![] };
            Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2]), &callees, &header), |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        "matched_callee_staged_args._target" => Some(b(target(&text(a[0]), &text(a[1])))),
        _ => None,
    }
}
