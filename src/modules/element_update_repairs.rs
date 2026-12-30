//! element_update_repairs.py: an array element updated in place, and a one-line reader helper expanded at its call sites.
//! Complete for every argument.
use super::csource::{blank, sub};
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{finditer, group, lstrip, re, re_m, rstrip, slice, span};
use super::{cs, escape};

type Text = Vec<char>;
const FAMILY_COMPOUND: &str = "element_pointer_compound";
const FAMILY_UNWRAP: &str = "index_helper_unwrap";
const FAMILY_BOTH: &str = "element_update_shape";

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn strip(t: &[char]) -> &[char] {
    lstrip(rstrip(t))
}

fn helper_re() -> crate::pyre::Regex {
    re(&format!(
        r"(?:static\s+inline|inline\s+static)\s+({IDENT}(?:\s+{IDENT})?)\s+({IDENT})\s*\(\s*[\w\s*]+?\b({IDENT})\s*\)\s*{{\s*return\s+([^;{{}}]+);\s*}}"
    ))
}

fn compound(source: &[char], part: &View) -> Option<Text> {
    let mut edits = vec![];
    let helpers: Vec<Text> = finditer(&helper_re(), &part.clean, 0, part.clean.len()).iter().map(|h| group(&part.clean, h, 2).to_vec()).collect();
    let pattern = re(&format!(
        r"({IDENT})\s*=\s*&\s*([^;{{}}]+?);\s*\*\s*\1\s*([-+*|&^]|<<|>>)=\s*([^;{{}}]+);"
    ));
    let region = slice(&part.clean, part.opening, part.end);
    let casts = re(r"\(\s*[\w\s]+\*+\s*\)");
    let sizeof = re(r"\bsizeof\b");
    let called_re = re(&format!(r"(?<![\w])({IDENT})\s*\("));
    for hit in finditer(&pattern, &part.clean, part.opening, part.end) {
        let pointer = group(&part.clean, &hit, 1);
        let p = esc(pointer);
        let uses = re(&format!(r"(?<![\w.>]){p}\b")).find_all(region).len();
        let pointee = re(&format!(r"\b({IDENT})\s*\*\s*{p}\s*;"));
        let declaration = pointee.search(region, 0);
        let declared = declaration.is_some();
        let lvalue = group(&part.clean, &hit, 2);
        if uses != if declared { 3 } else { 2 } || re(&format!(r"\b{p}\b")).search(lvalue, 0).is_some() {
            continue;
        }
        let removed = sub(&casts, lvalue, &[]);
        let removed = sub(&sizeof, &removed, &[]);
        if called_re.find_all(&removed).iter().any(|c| !helpers.contains(&group(&removed, c, 1).to_vec())) {
            continue;
        }
        let (l0, l1) = span(&hit, 2);
        let (v0, v1) = span(&hit, 4);
        let op: String = group(&part.clean, &hit, 3).iter().collect();
        let lv: String = strip(slice(source, l0, l1)).iter().collect();
        let val: String = strip(slice(source, v0, v1)).iter().collect();
        // Written in place, the element has to be updated at the pointer's width: cast unless its own type shows it.
        let place = match &declaration {
            Some(d) => {
                let ty: String = group(region, d, 1).iter().collect();
                let root: String = lv.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
                let same = lv.starts_with("M2C_FIELD(") && re(&format!(r",\s*{ty}\s*\*\s*,")).search(&cs(&lv), 0).is_some()
                    || lv.ends_with(']') && !root.is_empty() && re(&format!(r"\b{ty}\s+{root}\s*\[")).search(&part.clean, 0).is_some();
                if same { lv.clone() } else { format!("*({ty} *) &{lv}") }
            }
            None => lv.clone(),
        };
        edits.push((hit[0].unwrap(), hit[1].unwrap(), cs(&format!("{place} {op}= {val};"))));
    }
    if edits.is_empty() { None } else { Some(edit(source, &edits)) }
}

fn unwrap(source: &[char], part: &View) -> Option<Text> {
    let mut edits = vec![];
    let clean = blank(source);
    let region = slice(&part.clean, part.opening, part.end);
    for helper in finditer(&helper_re(), &clean, 0, clean.len()) {
        let ret = strip(group(&clean, &helper, 1));
        let name = group(&clean, &helper, 2);
        let param = group(&clean, &helper, 3);
        let raw_expr = group(&clean, &helper, 4);
        let expression = strip(raw_expr);
        let n = esc(name);
        if helper[0].unwrap() > part.opening || re(&format!(r"\b{n}\s*\(|\b{n}\s*=")).search(raw_expr, 0).is_some() {
            continue;
        }
        let cast = if re(&format!(r"\bField_{}\b", esc(ret))).search(expression, 0).is_some() { String::new() } else { format!("({}) ", ret.iter().collect::<String>()) };
        let call_re = re(&format!(r"(?<![\w.>]){n}\s*\(\s*({IDENT})\s*\)"));
        let param_re = re(&format!(r"(?<![\w.>]){}\b", esc(param)));
        for call in call_re.find_all(region) {
            let arg = group(region, &call, 1);
            let body = sub(&param_re, expression, arg);
            let body: String = body.iter().collect();
            let rep = if cast.is_empty() { body } else { format!("{cast}({body})") };
            edits.push((part.opening + call[0].unwrap(), part.opening + call[1].unwrap(), cs(&rep)));
        }
    }
    if edits.is_empty() { None } else { Some(edit(source, &edits)) }
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re_m(r"\b(?:asm|__asm__|setjmp|longjmp)\b|^\s*#").search(part.body(), 0).is_some() {
        return vec![];
    }
    let compound_ = compound(source, &part);
    let unwrapped = unwrap(source, &part);
    let mut result = vec![];
    if let Some(c) = &compound_ {
        result.push((cs(FAMILY_COMPOUND), c.clone()));
    }
    if let Some(u) = &unwrapped {
        result.push((cs(FAMILY_UNWRAP), u.clone()));
    }
    if let (Some(c), Some(_)) = (&compound_, &unwrapped) {
        if let Some(bp) = view(c, name) {
            if let Some(both) = unwrap(c, &bp) {
                result.push((cs(FAMILY_BOTH), both));
            }
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "element_update_repairs.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod audit14_tests {
    use super::*;

    #[test]
    fn the_update_keeps_the_pointers_width() {
        let src = "void f(s32 i) {\n    s32 a[4];\n    s16 *p;\n    p = &a[i];\n    *p -= 3;\n}\n";
        let out: String = variants(&cs(src), &cs("f"))[0].1.iter().collect();
        assert!(out.contains("*(s16 *) &a[i] -= 3;"), "{out}");
    }
}
