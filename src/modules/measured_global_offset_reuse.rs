//! measured_global_offset_reuse.py: fold an equivalent global address temporary into its generated field accesses.
//! `variants` is complete except where Python raises (`int` of an oversized literal) or a sibling hands over: `None` (keep the Python).
use super::frame_padding_repairs;
use super::integer_repair_support::{edit, integer, view, IDENT, NUMBER};
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{finditer, re, re_m, Edit};
use super::wave3_m_util::{fullmatch, grp};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILIES: [&str; 2] = ["measured_global_offset_reuse", "global_offset_with_frame"];

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn findall_whole(pattern: &str, t: &[char]) -> Vec<Text> {
    re_m(pattern).find_all(t).iter().map(|m| t[m[0].unwrap()..m[1].unwrap()].to_vec()).collect()
}

/// `variants(source, name, header, rows, asm)`; `rows` are `(marker, target, candidate)` triples (only the last two are read).
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[(Text, Text, Text)], asm: &[char]) -> Option<Vec<(Text, Text)>> {
    let none: Option<Vec<(Text, Text)>> = Some(vec![]);
    let Some(part) = view(source, name) else { return none };
    let mut context = source.to_vec();
    context.push('\n');
    context.extend_from_slice(header);
    if re(r"\b(?:volatile|asm|__asm__|setjmp|longjmp)\b").search(&part.clean, 0).is_some() {
        return none;
    }
    let definitions = findall_whole(r"^\s*#\s*(?:define|undef)\s+M2C_FIELD\b[^\n]*", &context);
    let want = cs(r"\s*#\s*define\s+M2C_FIELD\(expr,\s*type_ptr,\s*offset\)\s*\(\*\(type_ptr\)\(\(s8\s*\*\)\(expr\)\s*\+\s*\(offset\)\)\)\s*");
    if definitions.len() != 1 || fullmatch(&[&want], 0, &definitions[0]).is_none() {
        return none;
    }
    let pattern = re(&format!(r"\b({IDENT})\s*=\s*\(\s*(?:char|s8)\s*\*\s*\)\s*&\s*({IDENT})\s*\+\s*({NUMBER})\s*;"));
    let hits = finditer(&pattern, &part.clean, part.opening + 1, part.end);
    if hits.len() != 1 {
        return none;
    }
    let hit = &hits[0];
    let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
    let local = grp(&part.clean, hit, 1).unwrap().to_vec();
    let global = grp(&part.clean, hit, 2).unwrap().to_vec();
    let hit_offset = grp(&part.clean, hit, 3).unwrap().to_vec();
    let prefix = super::wave3_m_util::rstrip(&part.clean[part.opening + 1..hs]);
    let (l, g) = (st(&escape(&local)), st(&escape(&global)));
    let body = part.body();
    let comment_or_hash = re(r"/[*/]|#");
    let stop = ";{}".chars().collect::<Vec<_>>();
    let before: &[char] = &part.clean[..part.opening];
    if local == global
        || (!prefix.is_empty() && !stop.contains(prefix.last().unwrap()))
        || prefix.iter().filter(|&&c| c == '{').count() != prefix.iter().filter(|&&c| c == '}').count()
        || re(r"\bgoto\b").search(prefix, 0).is_some()
        || comment_or_hash.search(&source[hs..he], 0).is_some()
        || re(&format!(r"\bvoid\s*\*\s*{l}\s*;")).find_all(body).len() != 1
        || re(&format!(r"\b(?:static|extern|const)\s+void\s*\*\s*{l}\b")).search(body, 0).is_some()
        || re(&format!(r"\bextern\s+M2C_UNK\s+{g}\s*;")).search(before, 0).is_none()
        || re(&format!(r"\b{IDENT}\s+\**\s*{g}\s*(?=[;=,\[])")).search(body, 0).is_some()
    {
        return none;
    }
    for line in findall_whole(r"^\s*#\s*define[^\n]*", &context) {
        for n in [&l, &g] {
            if re(&format!(r"\b{n}\b")).search(&line, 0).is_some() {
                return none;
            }
        }
    }
    let field = re(&format!(r"M2C_FIELD\(\s*{l}\s*,\s*({IDENT}\s*\*+)\s*,\s*({NUMBER})\s*\)"));
    let uses = finditer(&field, &part.clean, he, part.end);
    if !(2..=8).contains(&uses.len()) || re(&format!(r"\b{l}\b")).find_all(body).len() != uses.len() + 2 {
        return none;
    }
    let base = integer(&hit_offset)?;
    let mut offsets = vec![];
    for u in &uses {
        offsets.push(integer(grp(&part.clean, u, 2).unwrap())?);
    }
    if offsets.iter().any(|o| base + o > 0x7FFF_FFFF) {
        return none;
    }
    let mut lines = vec![];
    for (_, a, b) in rows {
        let n = normalized_integer_lines(&[a.clone(), b.clone()])?;
        lines.push((n[0].clone(), n[1].clone()));
    }
    let lui_t = cs(r"lui (\$v0), %hi\(([^)]+)\)");
    let lui_c = cs(r"lui (\$s[0-7]), %hi\(([^)]+)\)");
    let mut matched = false;
    if lines.len() >= 3 {
        for i in 0..lines.len() - 2 {
            let (Some(left), Some(right)) = (fullmatch(&[&lui_t], 0, &lines[i].0), fullmatch(&[&lui_c], 0, &lines[i].1)) else { continue };
            let lsym = grp(&lines[i].0, &left, 2).unwrap();
            let rsym = grp(&lines[i].1, &right, 2).unwrap();
            if lsym != rsym {
                continue;
            }
            let reg = grp(&lines[i].1, &right, 1).unwrap().to_vec();
            let symbol = escape(lsym);
            let r = escape(&reg);
            let t_pat = cs(&format!(r"addiu \$v0, \$v0, %lo\({}\)", st(&symbol)));
            let c_pat = cs(&format!(r"addiu {0}, {0}, %lo\({1}\)", st(&r), st(&symbol)));
            if fullmatch(&[&t_pat], 0, &lines[i + 1].0).is_some()
                && fullmatch(&[&c_pat], 0, &lines[i + 1].1).is_some()
                && lines[i + 2].0 == cs("lw $s0, ($v0)")
                && lines[i + 2].1 == cs(&format!("lw $s0, ({})", st(&reg)))
                && lines[i + 3..].iter().any(|(a, b)| a == &cs("move $s2, $v0") && b == &cs(&format!("move $s3, {}", st(&reg))))
            {
                matched = true;
                break;
            }
        }
    }
    if !matched {
        return none;
    }
    let mut changes: Vec<Edit> = vec![(hs, he, vec![])];
    for (u, off) in uses.iter().zip(&offsets) {
        let (us, ue) = (u[0].unwrap(), u[1].unwrap());
        if comment_or_hash.search(&source[us..ue], 0).is_some() {
            return none;
        }
        let typ = grp(&part.clean, u, 1).unwrap();
        let mut t = cs("M2C_FIELD(&");
        t.extend_from_slice(&global);
        t.extend(cs(", "));
        t.extend_from_slice(typ);
        t.extend(cs(&format!(", 0x{:X})", base + off)));
        changes.push((us, ue, t));
    }
    let moved = edit(source, &changes);
    let mut result = vec![(cs(FAMILIES[0]), moved.clone())];
    if re(r"\bscratch(?:_word)?\b").search(header, 0).is_none() {
        for (_, c) in frame_padding_repairs::variants(&moved, name, asm)? {
            result.push((cs(FAMILIES[1]), c));
        }
    }
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_global_offset_reuse.variants" => {
            let rows: Vec<(Text, Text, Text)> = items(a[3])
                .iter()
                .map(|r| {
                    let p = items(r);
                    (text(p[0]), text(p[1]), text(p[2]))
                })
                .collect();
            variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows, &text(a[4]))
                .map(|v| list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
