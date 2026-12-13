//! constant_pointer_repairs.py: separate an invariant pointer field argument from the pointer's later lifetime.
use super::csource::{blank, find, splitlines_keep, sub_with};
use super::integer_repair_support::{edit, IDENT};
use super::pattern_repairs::{finditer, group, lstrip, re, re_m, span};
use super::{cs, escape, rx};
use crate::pyre::{Regex, DOTALL};
use std::collections::BTreeSet;

const FAMILY: &str = "constant_pointer_capture_timing";
type S = Vec<char>;

fn chars(s: &str) -> S {
    s.chars().collect()
}

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `_conditional_ranges(text)`.
fn conditional_ranges(text: &[char]) -> Vec<(usize, usize)> {
    let directive = re(r"\s*#\s*(if|ifdef|ifndef|elif|else|endif)\b");
    let (mut result, mut depth, mut offset) = (vec![], 0usize, 0usize);
    for line in splitlines_keep(text) {
        let d = directive.match_at(line, 0);
        if depth > 0 || d.is_some() {
            result.push((offset, offset + line.len()));
        }
        if let Some(d) = d {
            match st(group(line, &d, 1)).as_str() {
                "if" | "ifdef" | "ifndef" => depth += 1,
                "endif" => depth = depth.saturating_sub(1),
                _ => {}
            }
        }
        offset += line.len();
    }
    result
}

/// `_unique_binding(function, name)`.
fn unique_binding(function: &[char], name: &[char]) -> bool {
    let n = esc(name);
    let decls = re(&format!(r"\b{IDENT}\s+\**\s*{n}\s*(?=[,;)=\[])")).find_all(function).len();
    decls == 1 && re(&format!(r",\s*\**\s*{n}\s*(?=[;=\[])")).search(function, 0).is_none()
}

fn full(p: &str, flags: u32) -> Regex {
    rx(&[&cs(&format!(r"(?:{p})\Z"))], flags)
}

fn rfind_in(t: &[char], ch: char, lo: usize, hi: usize) -> isize {
    let hi = hi.min(t.len());
    for i in (lo..hi).rev() {
        if t[i] == ch {
            return i as isize;
        }
    }
    -1
}

fn sl(t: &[char], a: usize, b: usize) -> &[char] {
    super::pattern_repairs::slice(t, a, b)
}

/// `variants(source, name, header='', arch=None)`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(S, S)> {
    let Some(sp) = find(source, name) else { return vec![] };
    let mut hs = header.to_vec();
    hs.push('\n');
    let mut both = hs.clone();
    both.extend_from_slice(source);
    let context = blank(&both);
    let source_offset = hs.len();
    let mut result: Vec<(S, S)> = vec![];
    let clean0 = blank(source);
    let clean = sub_with(&re_m(r"^[ \t]*#.*$"), &clean0, |_, m| vec![' '; m[1].unwrap() - m[0].unwrap()]);
    let function = sl(&clean, sp.0, sp.1).to_vec();
    let protected = conditional_ranges(&context);
    let guarded = |start: usize, end: usize| protected.iter().any(|&(a, b)| start < b && end > a);
    let ident = re(IDENT);
    let define_re = re_m(&format!(r"^\s*#\s*define\s+({IDENT})\b"));
    let macros: BTreeSet<S> = finditer(&define_re, &context, 0, context.len()).iter().map(|m| group(&context, m, 1).to_vec()).collect();
    let in_function: BTreeSet<S> = ident.find_all(&function).iter().map(|m| function[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
    if macros.intersection(&in_function).next().is_some() {
        return vec![];
    }
    let mut volatile_types: BTreeSet<S> = finditer(
        &re(&format!(r"\btypedef\s+volatile\b[^{{}}]*\{{[^{{}}]*\}}\s*({IDENT})\s*;")),
        &context,
        0,
        context.len(),
    )
    .iter()
    .map(|m| group(&context, m, 1).to_vec())
    .collect();
    let aliases = finditer(&re(&format!(r"\btypedef\s+([^;]+?)\b({IDENT})\s*;")), &context, 0, context.len());
    let vol_word = re(r"\bvolatile\b");
    for _ in &aliases {
        for alias in &aliases {
            let a1 = group(&context, alias, 1);
            let idents: BTreeSet<S> = ident.find_all(a1).iter().map(|m| a1[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
            if vol_word.search(a1, 0).is_some() || idents.intersection(&volatile_types).next().is_some() {
                volatile_types.insert(group(&context, alias, 2).to_vec());
            }
        }
    }
    let definition = re(&format!(
        r"\bstatic\s+(?:(?:static|inline|__inline__)\s+)*(?:struct\s+)?({IDENT})\s*\*\s*({IDENT})\s*\(\s*void\s*\*\s*({IDENT})\s*\)\s*\{{([^{{}}]*)\}}"
    ));
    let conditional_text: S = protected.iter().flat_map(|&(a, b)| sl(&context, a, b).to_vec()).collect();
    let defined = |token: &[char]| re_m(&format!(r"^\s*#\s*define\s+{}\b", esc(token))).search(&context, 0).is_some();
    for helper in finditer(&definition, &clean, 0, clean.len()) {
        let (h0, h1) = span(&helper, 0);
        let pointer_type = group(&clean, &helper, 1).to_vec();
        let helper_name = group(&clean, &helper, 2).to_vec();
        let param = group(&clean, &helper, 3).to_vec();
        let body = group(&clean, &helper, 4).to_vec();
        if guarded(source_offset + h0, source_offset + h1) {
            continue;
        }
        if re(&format!(r"\btypedef\b[^;{{}}]*(?:\{{[^{{}}]*\}}\s*)?\b{}\s*;", esc(&pointer_type))).search(&conditional_text, 0).is_some() {
            continue;
        }
        let direct = full(&format!(r"\s*return\s+({IDENT});\s*"), 0);
        let mut base: Option<S> = None;
        if let Some(d) = direct.match_at(&body, 0) {
            base = Some(group(&body, &d, 1).to_vec());
        } else {
            let pat = format!(
                r"\s*(?:struct\s+)?{}\s*\*\s*({IDENT});\s*int\s+({IDENT})\s*=\s*0;\s*if\s*\(\s*{}\s*\)\s*\1\s*=\s*({IDENT});\s*else\s*\1\s*=\s*\3\s*\+\s*\2;\s*return\s+\1;\s*",
                esc(&pointer_type),
                esc(&param)
            );
            if let Some(id) = full(&pat, 0).match_at(&body, 0) {
                let g = [group(&body, &id, 1), group(&body, &id, 2), group(&body, &id, 3), param.as_slice()];
                let distinct: BTreeSet<&[char]> = g.iter().cloned().collect();
                if distinct.len() == 4 {
                    base = Some(g[2].to_vec());
                }
            }
        }
        let Some(base) = base.filter(|b| !b.is_empty() && *b != param) else { continue };
        let array = re(&format!(r"\bextern\s+(?:struct\s+)?({IDENT})\s+{}\s*\[\s*\]\s*;", esc(&base))).search(&context, 0);
        let Some(array) = array else { continue };
        let a1 = group(&context, &array, 1).to_vec();
        if volatile_types.contains(&a1) || a1 != pointer_type || guarded(array[0].unwrap(), array[1].unwrap()) {
            continue;
        }
        if re(&format!(r"\b{IDENT}\s+\**\s*{}\s*(?:[;=,\[])", esc(&base))).search(&function, 0).is_some() {
            continue;
        }
        let pattern = re(&format!(
            r"\(\s*({IDENT})\s*=\s*{}\s*\(\s*({IDENT})\s*\)\s*\)\s*->\s*({IDENT})",
            esc(&helper_name)
        ));
        for capture in finditer(&pattern, &function, 0, function.len()) {
            let (c0, c1) = span(&capture, 0);
            let (start, end) = (sp.0 + c0, sp.0 + c1);
            let var = group(&function, &capture, 1).to_vec();
            let arg = group(&function, &capture, 2).to_vec();
            let field = group(&function, &capture, 3).to_vec();
            if !unique_binding(&function, &var) || !unique_binding(&function, &arg) {
                continue;
            }
            if guarded(source_offset + start, source_offset + end) {
                continue;
            }
            let prefix = &function[..c0];
            let local = re(&format!(r"\b(?:struct\s+)?({IDENT})\s*\*\s*{}\s*;", esc(&var))).search(prefix, 0);
            let Some(local) = local else { continue };
            if volatile_types.contains(group(prefix, &local, 1)) || group(prefix, &local, 1) != pointer_type.as_slice() {
                continue;
            }
            if guarded(source_offset + sp.0 + local[0].unwrap(), source_offset + sp.0 + local[1].unwrap()) {
                continue;
            }
            let argument = re(&format!(r"\b(?:struct\s+)?({IDENT})\s*\*\s*{}\s*(?=[,);=])", esc(&arg))).search(prefix, 0);
            let Some(argument) = argument else { continue };
            if volatile_types.contains(group(prefix, &argument, 1)) {
                continue;
            }
            if guarded(source_offset + sp.0 + argument[0].unwrap(), source_offset + sp.0 + argument[1].unwrap()) {
                continue;
            }
            if re(&format!(r"(?&)\s*\(*\s*{}\b(?!\s*(?:->|\[))", esc(&arg))).search(&function, 0).is_some() {
                continue;
            }
            if re(&format!(r"(?&)\s*\(*\s*{}\b", esc(&var))).search(&function, 0).is_some() {
                continue;
            }
            let helper_text = &clean[h0..h1];
            let mut tokens: BTreeSet<S> = ident.find_all(helper_text).iter().map(|m| helper_text[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
            for t in [&base, &var, &arg, &field] {
                tokens.insert(t.clone());
            }
            if tokens.iter().any(|t| defined(t)) {
                continue;
            }
            let mut before = (rfind_in(&clean, ';', sp.0, start) + 1) as usize;
            before = before.max((rfind_in(&clean, '{', sp.0, start) + 1) as usize).max((rfind_in(&clean, '}', sp.0, start) + 1) as usize);
            let Some(after) = (end..sp.1.min(clean.len())).find(|&i| clean[i] == ';') else { continue };
            let statement = sl(&clean, before, after);
            let mut replaced = sl(statement, 0, start.saturating_sub(before)).to_vec();
            replaced.extend_from_slice(&base);
            replaced.extend(chars("[0]."));
            replaced.extend_from_slice(&field);
            replaced.extend_from_slice(super::pattern_repairs::slice_from(statement, end.saturating_sub(before)));
            let call = full(&format!(r"\s*({IDENT})\s*\((.*)\)\s*"), DOTALL).match_at(&replaced, 0);
            let Some(call) = call else { continue };
            let args = group(&replaced, &call, 2);
            if re(&format!(r"\b{IDENT}\s*\(")).search(args, 0).is_some() || re(r"\+\+|--|(?<![=!<>])=(?!=)").search(args, 0).is_some() {
                continue;
            }
            if ident.find_all(&replaced).iter().any(|m| defined(&replaced[m[0].unwrap()..m[1].unwrap()])) {
                continue;
            }
            if re(&format!(r"\b{}\b", esc(&var))).search(&replaced, 0).is_some()
                || re(&format!(r"\bvolatile\b[^;{{}}]*\b(?:{}|{})\b", esc(&var), esc(&arg))).search(&context, 0).is_some()
            {
                continue;
            }
            let assign = re(&format!(
                r"\b{}\s*=\s*{}\s*\(\s*{}\s*\)\s*;",
                esc(&var),
                esc(&helper_name),
                esc(&arg)
            ));
            if assign.search(sl(&clean, sp.0, before), 0).is_none() {
                continue;
            }
            let lead = statement.len() - lstrip(statement).len();
            let upto = sl(source, 0, before + lead);
            let spacing: S = match re(r"\n([ \t]*)[^\n]*$").search(upto, 0) {
                Some(m) => group(upto, &m, 1).to_vec(),
                None => chars("    "),
            };
            let mut new_ref = base.clone();
            new_ref.extend(chars("[0]."));
            new_ref.extend_from_slice(&field);
            let mut ins = chars("\n");
            ins.extend_from_slice(&spacing);
            ins.extend_from_slice(&var);
            ins.extend(chars(" = "));
            ins.extend_from_slice(&helper_name);
            ins.push('(');
            ins.extend_from_slice(&arg);
            ins.extend(chars(");"));
            let updated = edit(source, &[(start, end, new_ref), (after + 1, after + 1, ins)]);
            result.push((chars(FAMILY), updated));
            if result.len() >= 2 {
                return result;
            }
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "constant_pointer_repairs.variants" => {
            let header = if a.len() > 2 { text(a[2]) } else { vec![] };
            Some(list(&variants(&text(a[0]), &text(a[1]), &header), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
