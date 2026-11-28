//! narrow_wrap_loop_assign.py: a narrow local wrapped into range by a loop, written with its unsigned twin assigned in
//! the loop's test. Complete for every argument.
use super::csource::{rfind_char, strip};
use super::integer_repair_support::{edit, view, View, IDENT, NUMBER};
use super::pattern_repairs::{finditer, re, rstrip, span};
use super::wave3_m_util::grp;
use super::{cs, escape};
use crate::pyre::Regex;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;

const FAMILY: &str = "wrap_loop_test_assignment";
const LIMIT: usize = 8;
const UNSIGNED: [(&str, &str); 4] = [("s16", "u16"), ("short", "u16"), ("s8", "u8"), ("signed char", "u8")];

fn test() -> String {
    format!(r"(?P<name>{IDENT})\s*(?P<op><=|>=|<|>)\s*(?P<bound>-?\s*{NUMBER})")
}

fn step(compound: &str, plain: &str, step: &str) -> String {
    format!(r"(?P=name)\s*(?:(?P<{compound}>\+|-)=\s*|=\s*(?P=name)\s*(?P<{plain}>\+|-)\s*)(?P<{step}>{NUMBER})\s*;")
}

struct Loop {
    caps: Caps,
    regex: usize,
    declared: (usize, Text),
    before: Caps,
    local: Text,
    sign: Text,
    step: Text,
}

fn string(t: &[char]) -> String {
    t.iter().collect()
}

fn declaration(part: &View, name: &[char]) -> Option<(usize, Text)> {
    let kinds: Vec<&str> = UNSIGNED.iter().map(|k| k.0).collect();
    let hit = re(&format!(r"(?<![\w])(?P<kind>{})\s+{}\s*;", kinds.join("|"), string(&escape(name))))
        .search(&part.clean[part.opening..part.end], 0)?;
    let slice = &part.clean[part.opening..part.end];
    Some((hit[1].unwrap(), grp(slice, &hit, 1).unwrap().to_vec()))
}

fn loops(part: &View) -> Vec<Loop> {
    let t = test();
    let bare = step("bare_compound", "bare_plain", "bare_step");
    let while_re = re(&format!(r"(?<![\w.])while\s*\(\s*{t}\s*\)\s*(?:\{{\s*{}\s*\}}|{bare})", step("compound", "plain", "step")));
    let goto_re = re(&format!(r"(?<![\w.?:])(?P<label>{IDENT})\s*:\s*if\s*\(\s*{t}\s*\)\s*\{{\s*{}\s*goto\s+(?P=label)\s*;\s*\}}", step("compound", "plain", "step")));
    let set_re = re(&format!(r"(?<![\w.>*\]])(?P<name>{IDENT})\s*=(?!=)\s*(?P<value>[^;{{}}]+);\s*$"));
    let mut out = vec![];
    for (which, pattern) in [(0usize, &while_re), (1, &goto_re)] {
        for hit in finditer(pattern, &part.clean, part.opening, part.end) {
            let n = |s: &str| pattern.names.get(s).copied();
            let g = |s: &str| n(s).and_then(|k| grp(&part.clean, &hit, k)).map(|x| x.to_vec());
            let local = g("name").unwrap();
            let declared = declaration(part, &local);
            let hs = span(&hit, 0).0;
            let before = set_re.search(&part.clean[..hs], part.opening);
            let (Some(declared), Some(before)) = (declared, before) else { continue };
            if grp(&part.clean, &before, set_re.names["name"]).unwrap() != local.as_slice() {
                continue;
            }
            let prior = rstrip(&part.clean[..span(&before, 0).0]);
            if !matches!(prior.last(), Some(';' | '{' | '}')) {
                continue;
            }
            if which == 1 {
                let label = g("label").unwrap();
                let count = finditer(&re(&format!(r"\bgoto\s+{}\b", string(&label))), &part.clean, 0, part.clean.len()).len();
                if count != 1 {
                    continue;
                }
            }
            let sign = g("compound").or_else(|| g("plain")).or_else(|| g("bare_compound")).or_else(|| g("bare_plain")).unwrap_or_default();
            let st = g("step").or_else(|| g("bare_step")).unwrap_or_default();
            out.push(Loop { caps: hit.clone(), regex: which, declared, before: before.clone(), local, sign, step: st });
        }
    }
    out
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let t = test();
    let while_re: Regex = re(&format!(r"(?<![\w.])while\s*\(\s*{t}\s*\)\s*(?:\{{\s*{}\s*\}}|{})", step("compound", "plain", "step"), step("bare_compound", "bare_plain", "bare_step")));
    let goto_re: Regex = re(&format!(r"(?<![\w.?:])(?P<label>{IDENT})\s*:\s*if\s*\(\s*{t}\s*\)\s*\{{\s*{}\s*goto\s+(?P=label)\s*;\s*\}}", step("compound", "plain", "step")));
    let set_re = re(&format!(r"(?<![\w.>*\]])(?P<name>{IDENT})\s*=(?!=)\s*(?P<value>[^;{{}}]+);\s*$"));
    let mut out = vec![];
    for lp in loops(&part).into_iter().take(LIMIT / 2) {
        let pattern = if lp.regex == 0 { &while_re } else { &goto_re };
        let local = string(&lp.local);
        let twin = format!("wrap_{local}");
        if re(&format!(r"\b{twin}\b")).search(&part.clean, 0).is_some() {
            continue;
        }
        let (vs, ve) = (set_re.names["value"] * 2, set_re.names["value"] * 2 + 1);
        let value = string(strip(&part.source[lp.before[vs].unwrap()..lp.before[ve].unwrap()]));
        let (hs, he) = span(&lp.caps, 0);
        let line = rfind_char(&part.source, '\n', hs);
        let mut indent = string(&part.source[(line + 1) as usize..hs]);
        if !strip(&cs(&indent)).is_empty() {
            indent = "    ".into();
        }
        let bound: String = grp(&part.clean, &lp.caps, pattern.names["bound"]).unwrap().iter().filter(|c| !crate::scan::py_isspace(**c)).collect();
        let declare = part.opening + lp.declared.0;
        let op = string(grp(&part.clean, &lp.caps, pattern.names["op"]).unwrap());
        let sign = string(&lp.sign);
        let st = string(&lp.step);
        let kind = string(&lp.declared.1);
        let unsigned = UNSIGNED.iter().find(|k| k.0 == kind).unwrap().1;
        for step_line in [format!("{twin} = {local} {sign} {st};"), format!("{twin} {sign}= {st};")] {
            let lp_text = format!("while (({local} = {twin}) {op} {bound}) {{\n{indent}    {step_line}\n{indent}}}");
            let (bs, be) = span(&lp.before, 0);
            out.push((
                FAMILY.to_string(),
                edit(
                    &part.source,
                    &[
                        (declare, declare, cs(&format!("\n    {unsigned} {twin};"))),
                        (bs, be, cs(&format!("{twin} = {value};\n{indent}"))),
                        (hs, he, cs(&lp_text)),
                    ],
                ),
            ));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "narrow_wrap_loop_assign.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}
