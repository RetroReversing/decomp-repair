//! balanced_reset_copy.py: compare a saved signed byte and recover the original stack reservation.
//! Public Python-named function: `variants(source, name, rows, *, header='', max_bytes=65536)`; `rows` are
//! `(mark, left, right)` triples. `None` (ni) where Python raises (`integer` of a literal past 128 bits).
use super::integer_repair_support::{edit, integer, locals_for, IDENT, NUMBER};
use super::operand_lifetime_repairs::visible;
use super::pattern_repairs::{close, finditer, group, re, re_m, slice};
use std::collections::HashSet;

type Text = Vec<char>;
type Row = (Text, Text, Text);

const FAMILY: &str = "balanced_signed_reset_copy";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn fm(pattern: &str, text: &str) -> Option<Vec<String>> {
    let t: Text = text.chars().collect();
    let m = re(&format!(r"(?:{pattern})\Z")).match_at(&t, 0)?;
    Some((0..m.len() / 2).map(|k| match (m[2 * k], m[2 * k + 1]) { (Some(a), Some(b)) => st(&t[a..b]), _ => String::new() }).collect())
}

fn int(t: &str) -> Option<i128> {
    integer(&t.chars().collect::<Vec<_>>())
}

/// `_witnesses(rows)`: `(count offset, sample offset, reset value, compare limit)` of each linked register flow.
fn witnesses(rows: &[Row]) -> Option<Vec<(i128, i128, i128, i128)>> {
    let linked: Vec<(String, String)> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| (st(&r.1), st(&r.2))).collect();
    let reset_re = format!(r"addiu \$v0, \$zero, ({NUMBER})");
    let count_re = format!(r"lb \$v0, ({NUMBER})(\(\$\w+\))");
    let sample_re = format!(r"lb \$v1, ({NUMBER})(\(\$\w+\))");
    let compare_re = format!(r"slti \$v1, \$v1, ({NUMBER})");
    let mut out = vec![];
    let end = linked.len().saturating_sub(7);
    for i in 2..end {
        let (expected, actual) = &linked[i];
        let reset = fm(&reset_re, expected);
        let sample = fm(&sample_re, &linked[i + 1].0);
        let count = fm(&count_re, &linked[i - 2].0);
        let cmp = fm(&compare_re, &linked[i + 4].0);
        let (guard, predicate) = (&linked[i - 1], &linked[i + 5]);
        let (Some(reset), Some(sample), Some(count), Some(cmp)) = (reset, sample, count, cmp) else { continue };
        if count[2] != sample[2]
            || *actual != format!("addiu $v1, $zero, {}", reset[1])
            || linked[i - 2].0 != linked[i - 2].1
            || !guard.0.starts_with("bgez $v0, ")
            || guard.0 != guard.1
        {
            continue;
        }
        let (c1, c2) = (&count[1], &count[2]);
        if linked[i + 1].1 == format!("lb $v0, {}{}", sample[1], sample[2])
            && linked[i + 2] == (format!("sb $v0, {c1}{c2}"), format!("sb $v1, {c1}{c2}"))
            && linked[i + 3] == ("move $v0, $v1".to_string(), "move $v1, $v0".to_string())
            && linked[i + 4].1 == format!("slti $v0, $v0, {}", cmp[1])
            && predicate.0.starts_with("beqz $v1, ")
            && predicate.1 == predicate.0.replacen("$v1", "$v0", 1)
            && linked[i + 6] == ("addiu $v0, $v0, 1".to_string(), "addiu $v0, $v1, 1".to_string())
            && linked[i + 7] == (format!("sb $v0, {}{}", sample[1], sample[2]), format!("sb $v0, {}{}", sample[1], sample[2]))
        {
            out.push((int(&count[1])?, int(&sample[1])?, int(&reset[1])?, int(&cmp[1])?));
        }
    }
    Some(out)
}

/// `_unused_trailing_word(part, macros)`: the one `volatile float word;` edit, or `None`.
fn unused_trailing_word(part: &super::integer_repair_support::View, macros: &HashSet<Text>) -> Option<(usize, usize, Text)> {
    let clean = &part.clean;
    let slot_re = re_m(&format!(r"^[ \t]*volatile\s+float\s+({IDENT})\s*;\s*\}}\s*({IDENT})\s*;"));
    let mut proposals = vec![];
    for field in finditer(&slot_re, clean, part.opening + 1, part.end) {
        let (word, holder) = (group(clean, &field, 1).to_vec(), group(clean, &field, 2).to_vec());
        let body = part.body();
        let w = st(&word);
        let h = st(&holder);
        if macros.contains(&word)
            || macros.contains(&holder)
            || re(&format!(r"\b{w}\b")).find_all(body).len() != 1
            || re(&format!(r"\b{h}\b(?!\s*\.)")).find_all(body).len() != 1
        {
            continue;
        }
        let fs = field[0].unwrap();
        let brace = clean[fs..].iter().position(|&c| c == '}').map(|p| p + fs)?;
        let region = slice(clean, part.opening, fs);
        let opens: Vec<usize> = re(r"\bstruct\s*\{").find_all(region).iter().map(|m| part.opening + m[1].unwrap() - 1).collect();
        if !opens.iter().any(|&o| close(clean, o, '{', '}') == Some(brace + 1)) {
            continue;
        }
        let Some(stop) = clean[fs..].iter().position(|&c| c == '\n').map(|p| p + fs) else { continue };
        let line = slice(clean, fs, stop);
        if re(&format!(r"[ \t]*volatile\s+float\s+{w}\s*;[ \t]*\Z")).match_at(line, 0).is_none() {
            continue;
        }
        proposals.push((fs, stop + 1, vec![]));
    }
    if proposals.len() == 1 { proposals.pop() } else { None }
}

fn run(source: &[char], name: &[char], rows: &[Row], header: &[char], max_bytes: i128) -> Option<Vec<(String, Text)>> {
    let w = witnesses(rows)?;
    let visible = if w.is_empty() { None } else { visible(source, name, header) };
    let Some((part, context)) = visible else { return Some(vec![]) };
    let clean = &part.clean;
    let macros: HashSet<Text> = re_m(&format!(r"^\s*#\s*(?:define|undef)\s+({IDENT})")).find_all(&context).iter().map(|m| group(&context, m, 1).to_vec()).collect();
    let kinds: [(&str, &[&str]); 3] = [("s8", &["signed char"]), ("u8", &["unsigned char"]), ("s16", &["signed short", "short", "signed short int", "short int"])];
    if kinds.iter().any(|(k, _)| macros.contains(&k.chars().collect::<Vec<_>>())) {
        return Some(vec![]);
    }
    for m in re(r"\btypedef\s+([^;{}]+?)\s+(s8|u8|s16)\s*;").find_all(&context) {
        let typ: Vec<String> = group(&context, &m, 1).split(|c| crate::scan::py_isspace(*c)).filter(|x| !x.is_empty()).map(st).collect();
        let typ = typ.join(" ");
        let alias = st(group(&context, &m, 2));
        let allowed = kinds.iter().find(|(k, _)| *k == alias).unwrap().1;
        if !allowed.contains(&typ.as_str()) {
            return Some(vec![]);
        }
    }
    let Some(word) = unused_trailing_word(&part, &macros) else { return Some(vec![]) };
    let decls: Vec<(Text, (Text, ()))> = locals_for(&part).iter().map(|d| (d.name(&part).to_vec(), (d.type_(&part).to_vec(), ()))).collect();
    let find = |n: &[char]| decls.iter().rev().find(|(k, _)| k == n).map(|(_, v)| v.0.clone());
    let helper = re(&format!(
        r"\b(?:static\s+inline|inline\s+static)\s+s8\s+({IDENT})\s*\(\s*char\s*\*\s*({IDENT})\s*,\s*int\s+({IDENT})\s*\)\s*\{{\s*return\s+\*\(\(s8\s*\*\)\s*\(\s*\2\s*\+\s*\3\s*\)\s*\);\s*\}}"
    ));
    let readers: HashSet<Text> = helper.find_all(&context).iter().map(|m| group(&context, m, 1).to_vec()).collect();
    let addr = r"\s*\(\(\(char\s*\*\)\s*\3\)\s*\+\s*";
    // groups: 1 sample 2 read 3 base 4 sample_offset 5 reset 6 reset_offset 7 value 8 copy_line 9 copy 10 comparison 11 other 12 limit 13 stored_offset
    let site_re = re_m(&format!(
        r"^[ \t]*({IDENT})\s*=\s*({IDENT})\(\s*\(char\s*\*\)\s*({IDENT})\s*,\s*({NUMBER})\s*\)\s*;\s*\n([ \t]*\*\(\(u8\s*\*\){addr}({NUMBER})\)\s*\))\s*=\s*({NUMBER})\s*;[ \t]*\n([ \t]*({IDENT})\s*=\s*\1\s*;[ \t]*\n)([ \t]*\1\s*=\s*\(\s*(\1)\s*<\s*({NUMBER})\s*\)\s*;[ \t]*\n)[ \t]*if\s*\(\s*\1\s*\)\s*\{{\s*\*\(\(s8\s*\*\){addr}({NUMBER})\)\s*\)\s*=\s*\(s8\)\s*\(\s*\9\s*\+\s*1\s*\)\s*;\s*\}}"
    ));
    let mut candidates: Vec<(String, Text)> = vec![];
    for site in finditer(&site_re, clean, part.opening + 1, part.end) {
        let g = |k: usize| group(clean, &site, k);
        let (sample, copy) = (find(g(1)), find(g(9)));
        let (Some(sample), Some(copy)) = (sample, copy) else { continue };
        let ss = st(&sample);
        let cs_ = st(&copy);
        if !(ss == "s8" || ss == "signed char") || !(cs_ == "s16" || cs_ == "short" || cs_ == "signed short") || !readers.contains(g(2)) {
            continue;
        }
        let whole = slice(clean, site[0].unwrap(), site[1].unwrap());
        if re(IDENT).find_all(whole).iter().any(|m| macros.contains(&whole[m[0].unwrap()..m[1].unwrap()].to_vec())) {
            continue;
        }
        let needed = (integer(g(6))?, integer(g(4))?, integer(g(7))?, integer(g(12))?);
        if !w.contains(&needed) || needed.1 != integer(g(13))? {
            continue;
        }
        let reset_start = site[2 * 5].unwrap();
        let copy_start = site[2 * 8].unwrap();
        let (compare_start, compare_end) = (site[2 * 10].unwrap(), site[2 * 10 + 1].unwrap());
        let (left, right) = (site[2 * 11].unwrap(), site[2 * 11 + 1].unwrap());
        let mut staged: Text = vec![];
        staged.extend_from_slice(slice(source, copy_start, compare_start));
        staged.extend_from_slice(slice(source, compare_start, left));
        staged.extend_from_slice(g(9));
        staged.extend_from_slice(slice(source, right, compare_end));
        staged.extend_from_slice(slice(source, reset_start, copy_start));
        let candidate = edit(source, &[word.clone(), (reset_start, compare_end, staged)]);
        let bytes: usize = candidate.iter().map(|c| c.len_utf8()).sum();
        if (bytes as i128) <= max_bytes {
            candidates.push((FAMILY.to_string(), candidate));
        }
    }
    Some(if candidates.len() == 1 { candidates } else { vec![] })
}

/// `variants(source, name, rows, *, header='', max_bytes=65536)`; `None` where Python raises.
pub fn variants(source: &[char], name: &[char], rows: &[(Text, Text, Text)], header: &[char], max_bytes: i128) -> Option<Vec<(String, Text)>> {
    run(source, name, rows, header, max_bytes)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let rows = |x: &str| -> Vec<Row> { items(x).iter().map(|r| { let p = items(r); (text(p[0]), text(p[1]), text(p[2])) }).collect() };
    match name {
        "balanced_reset_copy.variants" => {
            let Some(v) = variants(&text(a[0]), &text(a[1]), &rows(a[2]), &text(a[3]), a[4].parse().unwrap()) else { return Some("ni".into()) };
            Some(list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

use super::cs;
