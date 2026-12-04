//! range_case_switch_repairs.py: m2c's range test and empty arm for a `switch` whose low cases share one body, written back
//! as the `switch` (plus the joined, bounded and discrete mode switches). `variants(source, name, asm='')`.
//! `None`: Python raises (`int('010', 0)` of a leading-zero offset in the assembly or source) or reads non-ASCII digits.
use super::csource::{blank, find, splitlines};
use super::integer_repair_support::{locals_for, view};
use super::mips_returns::instructions;
use super::pattern_repairs::{close, close_paren, re, re_m};
use super::switch_default_tail_repairs::has_outer_break;
use super::wave3_m_util::{finditer, fullmatch, grp, int0, lstrip, rstrip, strip};
use super::{cs, escape};
use crate::pyre::Regex;
use std::collections::BTreeSet;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;
type Out = Vec<(&'static str, Text)>;
type R<T> = Result<T, ()>;

const FAMILY: &str = "range_case_switch";
const JOINED_FAMILY: &str = "joined_range_case_switch";
const BOUNDED_FAMILY: &str = "bounded_mode_switch";
const DISCRETE_FAMILY: &str = "discrete_mode_switch";
const IDENT: &str = r"[A-Za-z_]\w*";
const DECIMAL: &str = r"(?:0|[1-9]\d*)";

fn t(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}
fn sl(x: &[char], a: usize, b: usize) -> &[char] {
    let b = b.min(x.len());
    if a >= b { &[] } else { &x[a..b] }
}
fn s_of(x: &[char]) -> String {
    x.iter().collect()
}

struct M<'a> {
    re: Regex,
    c: Caps,
    t: &'a [char],
}
impl<'a> M<'a> {
    fn g(&self, n: &str) -> &'a [char] {
        grp(self.t, &self.c, self.re.names[n]).unwrap()
    }
    fn start(&self, n: &str) -> usize {
        self.c[2 * self.re.names[n]].unwrap()
    }
    fn end(&self, n: &str) -> usize {
        self.c[2 * self.re.names[n] + 1].unwrap()
    }
    fn s(&self) -> usize {
        self.c[0].unwrap()
    }
    fn e(&self) -> usize {
        self.c[1].unwrap()
    }
}
fn find_in<'a>(r: &Regex, text: &'a [char], pos: usize, end: usize) -> Vec<M<'a>> {
    finditer(r, text, pos, end).into_iter().map(|c| M { re: r.clone(), c, t: text }).collect()
}

/// `int(text)` of `\d+` text: ASCII only (`Err`: Python reads other digits), and `strict` refuses beyond 30 digits.
fn dec(x: &[char], strict: bool) -> R<i128> {
    if x.is_empty() || !x.iter().all(|c| c.is_ascii_digit()) {
        return Err(());
    }
    if x.len() > 30 {
        return if strict { Err(()) } else { Ok(i128::MAX / 4) };
    }
    s_of(x).parse::<i128>().map_err(|_| ())
}

/// `int(text, 0)`.
fn int_auto(x: &[char]) -> R<i128> {
    if !x.iter().all(|c| c.is_ascii()) {
        return Err(());
    }
    int0(x)?.filter(|&v| v < (1u128 << 100)).map(|v| v as i128).ok_or(())
}

fn body_text(text: &[char], indent: &[char]) -> Text {
    let mut out = vec![];
    for line in splitlines(strip(text)) {
        let l = strip(line);
        if l.is_empty() {
            continue;
        }
        out.extend(t(&[indent, &cs("    "), l, &cs("\n")]));
    }
    out.extend(t(&[indent, &cs("    break;\n")]));
    out
}

fn declared_map(source: &[char], name: &[char]) -> Vec<(Text, usize)> {
    match view(source, name) {
        Some(part) => locals_for(&part).iter().map(|d| (d.name(&part).to_vec(), d.start)).collect(),
        None => vec![],
    }
}
fn declared_get(map: &[(Text, usize)], name: &[char], default: usize) -> usize {
    map.iter().rev().find(|(n, _)| n == name).map_or(default, |e| e.1)
}

fn joined_jump(source: &[char], clean: &[char], start: usize) -> Option<(Text, usize, Option<Text>)> {
    let jump = re(&format!(r"\s*\{{\s*goto\s+({IDENT})\s*;\s*\}}"));
    if let Some(plain) = jump.match_at(clean, start) {
        return Some((grp(clean, &plain, 1).unwrap().to_vec(), plain[1].unwrap(), None));
    }
    let duplicate = re(r"if\s*\(").match_at(clean, start)?;
    let cond = close_paren(clean, duplicate[1].unwrap() - 1)?;
    let first = jump.match_at(clean, cond)?;
    let otherwise = re(r"\s*else").match_at(clean, first[1].unwrap())?;
    let other = jump.match_at(clean, otherwise[1].unwrap())?;
    if grp(clean, &first, 1) == grp(clean, &other, 1) {
        return Some((
            grp(clean, &first, 1).unwrap().to_vec(),
            other[1].unwrap(),
            Some(sl(source, duplicate[1].unwrap(), cond - 1).to_vec()),
        ));
    }
    None
}

fn joined_variants(source: &[char], name: &[char], clean: &[char], opening: usize, end: usize) -> R<Out> {
    let shape = re_m(&format!(
        r"^(?P<indent>[ \t]*)if\s*\(\s*(?P<x>{IDENT})\s*<\s*(?P<hi>{DECIMAL})\s*\)\s*\{{\s*if\s*\(\s*(?P=x)\s*<\s*(?P<lo>{DECIMAL})\s*\)\s*\{{\s*if\s*\(\s*(?P=x)\s*!=\s*(?P<lower>{DECIMAL})\s*\)\s*\{{\s*\}}\s*else\s*"
    ));
    let middle_re = re(r"\s*\}\s*else\s*\{");
    let upper_re = re(&format!(r"\s*\}}\s*else\s*if\s*\(\s*({IDENT})\s*==\s*({DECIMAL})\s*\)\s*\{{"));
    let label_re = re(&format!(r"\s*({IDENT})\s*:(?!:)"));
    let mut out = vec![];
    let mut declared: Option<Vec<(Text, usize)>> = None;
    for hit in find_in(&shape, clean, opening, end) {
        let decl = declared.get_or_insert_with(|| declared_map(source, name));
        if declared_get(decl, hit.g("x"), end) >= hit.s() {
            continue;
        }
        let (low, high, lower) = (dec(hit.g("lo"), true)?, dec(hit.g("hi"), true)?, dec(hit.g("lower"), true)?);
        if lower != low - 1 || !(1..=4).contains(&(high - low)) {
            continue;
        }
        let Some(jump) = joined_jump(source, clean, hit.e()) else { continue };
        let Some(middle) = middle_re.match_at(clean, jump.1) else { continue };
        let Some(middle_end) = close(clean, middle[1].unwrap() - 1, '{', '}') else { continue };
        let Some(upper) = upper_re.match_at(clean, middle_end) else { continue };
        let Some(upper_end) = close(clean, upper[1].unwrap() - 1, '{', '}') else { continue };
        if upper_end > end || grp(clean, &upper, 1).unwrap() != hit.g("x") || dec(grp(clean, &upper, 2).unwrap(), true)? != high {
            continue;
        }
        let Some(join) = label_re.match_at(clean, upper[1].unwrap()) else { continue };
        if grp(clean, &join, 1).unwrap() != &jump.0[..] || re(r"\s*else\b").match_at(sl(clean, upper_end, clean.len()), 0).is_some() {
            continue;
        }
        let middle_code = sl(clean, middle[1].unwrap(), middle_end - 1);
        let upper_code = sl(clean, join[1].unwrap(), upper_end - 1);
        if strip(middle_code).is_empty() || strip(upper_code).is_empty() {
            continue;
        }
        let hash = re_m(r"^\s*#");
        if [middle_code, upper_code].iter().any(|b| has_outer_break(b) || hash.search(b, 0).is_some()) {
            continue;
        }
        let indent = hit.g("indent");
        let mut middle_labels = vec![];
        for n in low..high {
            middle_labels.extend(t(&[indent, &cs(&format!("    case {n}:\n"))]));
        }
        let condition = match &jump.2 {
            Some(c) => t(&[indent, &cs("        (void)("), c, &cs(");\n")]),
            None => vec![],
        };
        let upper_arm = t(&[
            indent, &cs(&format!("    case {lower}:\n")), &condition, indent, &cs(&format!("    case {high}: {{")),
            rstrip(sl(source, upper[1].unwrap(), upper_end - 1)), &cs("\n"), indent, &cs("        break;\n"), indent, &cs("    }\n"),
        ]);
        let middle_arm = t(&[
            &middle_labels[..middle_labels.len() - 1], &cs(" {"), rstrip(sl(source, middle[1].unwrap(), middle_end - 1)), &cs("\n"),
            indent, &cs("        break;\n"), indent, &cs("    }\n"),
        ]);
        for arms in [t(&[&upper_arm, &middle_arm]), t(&[&middle_arm, &upper_arm])] {
            let text = t(&[indent, &cs("switch ("), hit.g("x"), &cs(") {\n"), &arms, indent, &cs("}")]);
            out.push((JOINED_FAMILY, t(&[sl(source, 0, hit.s()), &text, sl(source, upper_end, source.len())])));
        }
    }
    Ok(out)
}

fn bounded_variants(source: &[char], name: &[char], clean: &[char], opening: usize, end: usize) -> R<Out> {
    let Some(_part) = view(source, name) else { return Ok(vec![]) };
    let declared = declared_map(source, name);
    let guard = re_m(&format!(
        r"^(?P<indent>[ \t]*)if\s*\(\s*\(\s*\(\s*(?P<name>{IDENT})\s*>=\s*0\s*\)\s*&&\s*\(\s*(?P=name)\s*>=\s*(?P<low>[1-8])\s*\)\s*\)\s*&&\s*\(\s*(?P=name)\s*<\s*(?P<high>[2-9])\s*\)\s*\)\s*\{{"
    ));
    let mut out = vec![];
    for hit in find_in(&guard, clean, opening, end) {
        if declared_get(&declared, hit.g("name"), end) >= hit.s() {
            continue;
        }
        let (low, high) = (dec(hit.g("low"), true)?, dec(hit.g("high"), true)?);
        if !(1..=4).contains(&(high - low)) {
            continue;
        }
        let body_at = hit.e() - 1;
        let Some(body_end) = close(clean, body_at, '{', '}') else { continue };
        if re(r"\s*else\b").match_at(sl(clean, body_end, end), 0).is_some() {
            continue;
        }
        let body = sl(clean, body_at + 1, body_end - 1);
        if strip(body).is_empty() || has_outer_break(body) || re(r"\b(?:case|default)\b").search(body, 0).is_some() {
            continue;
        }
        let indent = hit.g("indent");
        let lower = (0..low).map(|v| format!("case {v}:")).collect::<Vec<_>>().join(" ");
        let active = (low..high).map(|v| format!("case {v}:")).collect::<Vec<_>>().join(" ");
        let region = t(&[
            indent, &cs("switch ("), hit.g("name"), &cs(") {\n"), indent, &cs(&format!("    {lower} break;\n")), indent,
            &cs(&format!("    {active} {{")), sl(source, body_at + 1, body_end - 1), &cs("} break;\n"), indent,
            &cs("    default: break;\n"), indent, &cs("}"),
        ]);
        out.push((BOUNDED_FAMILY, t(&[sl(source, 0, hit.s()), &region, sl(source, body_end, source.len())])));
    }
    Ok(out)
}

fn discrete_targets(rows: &[Text]) -> R<BTreeSet<(i128, i128)>> {
    let mut out = BTreeSet::new();
    for w in rows.windows(4) {
        let (load, beqz, literal, bne) = (&w[0], &w[1], &w[2], &w[3]);
        let access = fullmatch(&[&cs(r"(lh|lhu)\s+(\$\w+),\s*(0[xX][0-9a-fA-F]+|\d+)\(\$\w+\)")], 0, load);
        let other = fullmatch(&[&cs(r"addiu\s+(\$\w+),\s*\$zero,\s*(0[xX][0-9a-fA-F]+|\d+)")], 0, literal);
        let (Some(access), Some(other)) = (access, other) else { continue };
        let reg = s_of(&escape(grp(load, &access, 2).unwrap()));
        if re(&format!(r"beqz\s+{reg}\s*,")).match_at(beqz, 0).is_none() {
            continue;
        }
        let lit = s_of(&escape(grp(literal, &other, 1).unwrap()));
        if re(&format!(r"bne\s+{reg}\s*,\s*{lit}\s*,")).match_at(bne, 0).is_some() {
            out.insert((int_auto(grp(load, &access, 3).unwrap())?, int_auto(grp(literal, &other, 2).unwrap())?));
        }
    }
    Ok(out)
}

fn discrete_variants(source: &[char], name: &[char], clean: &[char], opening: usize, end: usize, asm: &[char]) -> R<Out> {
    let targets = if asm.is_empty() { BTreeSet::new() } else { discrete_targets(&instructions(asm))? };
    if targets.is_empty() {
        return Ok(vec![]);
    }
    let declared = declared_map(source, name);
    let pat = re_m(&format!(
        r"^(?P<indent>[ \t]*)(?P<selector>{IDENT})\s*=\s*(?P<load>[^;{{}}]+);\s*(?P<guard>if\s*\(\s*\(\s*(?P=selector)\s*==\s*0\s*\)\s*\|\|\s*\(\s*(?P=selector)\s*==\s*(?P<case>{DECIMAL})\s*\)\s*\)\s*\{{)"
    ));
    let halfword = re(&format!(r"\*(?:s16|u16)\*char\*{IDENT}\+(0[xX][0-9a-fA-F]+|\d+)"));
    let mut out = vec![];
    for hit in find_in(&pat, clean, opening, end) {
        let value = dec(hit.g("case"), true)?;
        if value == 0 || declared_get(&declared, hit.g("selector"), end) >= hit.s() {
            continue;
        }
        let squeezed: Text = hit.g("load").iter().filter(|&&c| c != '(' && c != ')' && !crate::scan::py_isspace(c)).copied().collect();
        let Some(load) = fullmatch(&[&cs(&format!(r"\*(?:s16|u16)\*char\*{IDENT}\+(0[xX][0-9a-fA-F]+|\d+)"))], 0, &squeezed) else { continue };
        let _ = &halfword;
        if !targets.contains(&(int_auto(grp(&squeezed, &load, 1).unwrap())?, value)) {
            continue;
        }
        let body_at = hit.e() - 1;
        let Some(body_end) = close(clean, body_at, '{', '}') else { continue };
        if re(r"\s*else\b").match_at(sl(clean, body_end, end), 0).is_some() {
            continue;
        }
        let body = sl(clean, body_at + 1, body_end - 1);
        if strip(body).is_empty() || has_outer_break(body) || re(r"\b(?:case|default)\b").search(body, 0).is_some() {
            continue;
        }
        let indent = hit.g("indent");
        let candidate = t(&[
            &cs("switch ("), hit.g("selector"), &cs(") {\n"), indent, &cs(&format!("    case 0: case {value}: {{")),
            sl(source, body_at + 1, body_end - 1), &cs("} break;\n"), indent, &cs("}"),
        ]);
        out.push((DISCRETE_FAMILY, t(&[sl(source, 0, hit.start("guard")), &candidate, sl(source, body_end, source.len())])));
    }
    Ok(out)
}

/// `variants(source, name, asm='')`.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<(Text, Text)>> {
    run(source, name, asm).ok().map(|o| o.into_iter().map(|(f, x)| (cs(f), x)).collect())
}

fn run(source: &[char], name: &[char], asm: &[char]) -> R<Out> {
    let Some(span) = find(source, name) else { return Ok(vec![]) };
    let clean = blank(source);
    let Some(opening) = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{') else { return Ok(vec![]) };
    let Some(end) = close(&clean, opening, '{', '}') else { return Ok(vec![]) };
    let shape = re_m(&format!(
        r"^(?P<indent>[ \t]*)if\s*\(\s*(?P<x>{IDENT})\s*>=\s*(?P<k>\d+)[uU]\s*\)\s*\{{\s*\n[ \t]*if\s*\(\s*(?P=x)\s*!=\s*(?P=k)[uU]?\s*\)\s*\{{\s*\}}\s*else\s*\{{(?P<b>[^{{}}]*)\}}\s*\n[ \t]*\}}\s*else\s*\{{(?P<a>[^{{}}]*)\}}[ \t]*\n"
    ));
    let mut result: Out = vec![];
    for hit in find_in(&shape, &clean, opening, end) {
        let k = dec(hit.g("k"), false)?;
        if !(1..=8).contains(&k) {
            continue;
        }
        let indent = hit.g("indent");
        let a = sl(source, hit.start("a"), hit.end("a"));
        let b = sl(source, hit.start("b"), hit.end("b"));
        let low = (0..k).map(|i| format!("case {i}:")).collect::<Vec<_>>().join(" ");
        let text = t(&[
            indent, &cs("switch ("), hit.g("x"), &cs(") {\n"), indent, &cs(&low), &cs("\n"), &body_text(a, indent), indent,
            &cs(&format!("case {k}:\n")), &body_text(b, indent), indent, &cs("}\n"),
        ]);
        result.push((FAMILY, t(&[sl(source, 0, hit.s()), &text, sl(source, hit.e(), source.len())])));
    }
    let mut discrete = discrete_variants(source, name, &clean, opening, end, asm)?;
    let mut bounded = bounded_variants(source, name, &clean, opening, end)?;
    let mut joined = joined_variants(source, name, &clean, opening, end)?;
    discrete.truncate(4);
    bounded.truncate(4);
    joined.truncate(4);
    let _ = lstrip(&[]);
    let mut out = discrete;
    out.extend(bounded);
    out.extend(result);
    out.extend(joined);
    Ok(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "range_case_switch_repairs.variants" => {
            let asm = a.get(2).map_or(vec![], |x| if *x == "none" { vec![] } else { text(x) });
            Some(variants(&text(a[0]), &text(a[1]), &asm).map_or("ni".to_string(), |r| list(&r, |(f, t)| tuple(&[s(f), s(t)]))))
        }
        _ => None,
    }
}
