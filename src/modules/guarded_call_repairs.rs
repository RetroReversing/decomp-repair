//! guarded_call_repairs.py: an equality's stable local value reused in calls inside its true arm.
//! `_c_subset` parses C with pycparser, which has no Rust twin: `variants_with` takes it as a closure, `variants` (the FFI/dispatch
//! entry) hands back (`ni`) whenever the parse would be asked (some group of edits was found); every answer that needs no parse
//! (no group) is complete. `variants_checked` is the same function with the parse's verdict as a fifth argument, for the
//! differential test (the generator's `WRAPPERS` patches `_c_subset` the same way).
use super::csource::{blank, strip};
use super::integer_abi::scalar;
use super::integer_repair_support::{edit, locals_for, View, IDENT, INTEGER};
use super::pattern_repairs::{close, close_paren, finditer, group, re, re_m, rstrip, slice, slice_from, span, Edit};
use super::repair_source_view::read;
use super::call_lifetime_repairs::block_path;
use super::wave3_m_util::fullmatch;
use super::{cs, escape};
use crate::scan::py_isspace;
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;

const FAMILY: &str = "guarded_call_value";
const MAX_GROUPS: usize = 8;
const MAX_CALLS: usize = 256;
const MAX_EDITS: usize = 32;

fn txt(t: &[char]) -> String {
    t.iter().collect()
}

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn strip_group(text: &[char]) -> Text {
    let mut t = strip(text).to_vec();
    while t.first() == Some(&'(') && close_paren(&t, 0) == Some(t.len()) {
        t = strip(&t[1..t.len() - 1]).to_vec();
    }
    t
}

/// `_python_last(text, operator)`: the text after the last top-level `operator`.
fn last_operand(text: &[char], operator: &str) -> Text {
    let op = cs(operator);
    let (mut depth, mut last, mut pos) = (0i64, 0usize, 0usize);
    while pos < text.len() {
        let c = text[pos];
        if "([{".contains(c) {
            depth += 1;
        } else if ")]}".contains(c) {
            depth -= 1;
        } else if depth == 0 && text[pos..].starts_with(&op) {
            last = pos + op.len();
            pos += op.len() - 1;
        }
        pos += 1;
    }
    text[last..].to_vec()
}

fn fact(condition: &[char]) -> Option<(Text, Text)> {
    let mut condition = condition.to_vec();
    let mut old: Option<Text> = None;
    while old.as_ref() != Some(&condition) {
        old = Some(condition.clone());
        condition = strip_group(&last_operand(&strip_group(&last_operand(&strip_group(&condition), ",")), "&&"));
    }
    let pattern = cs(&format!(r"({IDENT})\s*==\s*(.+)"));
    let m = super::rx(&[&cs("(?:"), &pattern, &cs(r")\Z")], crate::pyre::DOTALL).match_at(&condition, 0)?;
    Some((group(&condition, &m, 1).to_vec(), group(&condition, &m, 2).to_vec()))
}

fn writes(text: &[char], var: &[char]) -> bool {
    let w = esc(var);
    re(&format!(r"\b{w}(?:\s*\))*\s*(?:[+*/%&|^\-]?=(?!=)|<<=|>>=|\+\+|--)|(?:\+\+|--)\s*(?:\(\s*)*\b{w}\b")).search(text, 0).is_some()
}

fn binding(part: &View, var: &[char]) -> Option<Text> {
    let body = part.body();
    let v = esc(var);
    let decls: Vec<Vec<Option<usize>>> = re(&format!(r"(?:^|[;{{}}])\s*((?:{IDENT}\s+)+(?:\*\s*)*){v}\s*(?=[;=,\[])"))
        .find_all(body)
        .into_iter()
        .filter(|d| re(r"(?:return|goto|break|continue)\b").match_at(group(body, d, 1), 0).is_none())
        .collect();
    if decls.len() != 1
        || re(&format!(r"\bfor\s*\([^;{{}}]*\b{v}\s*[=;]")).search(body, 0).is_some()
        || re(&format!(r"\(\s*\*\s*{v}\b")).search(body, 0).is_some()
    {
        return None;
    }
    if re(&format!(r"(?<!&)&(?!&)\s*(?:\(\s*)*{v}\b")).search(body, 0).is_some() {
        return None;
    }
    Some(strip(group(body, &decls[0], 1)).to_vec())
}

fn operand(text: &[char], var: &[char]) -> bool {
    let mut text = strip_group(text);
    let cast = re(&format!(r"^\(\s*{INTEGER}\s*\)\s*"));
    loop {
        match cast.match_at(&text, 0) {
            None => return text == var,
            Some(c) => text = strip_group(slice_from(&text, c[1].unwrap())),
        }
    }
}

fn split_words(t: &[char]) -> Vec<&[char]> {
    t.split(|c| py_isspace(*c)).filter(|w| !w.is_empty()).collect()
}

fn join_words(t: &[char]) -> Text {
    let w = split_words(t);
    w.iter().map(|x| txt(x)).collect::<Vec<_>>().join(" ").chars().collect()
}

#[allow(clippy::too_many_arguments)]
fn constant_capture(part: &View, var: &[char], at: usize, macros: &BTreeSet<Text>, context: &[char], arch: Option<&[char]>) -> Option<Text> {
    let clean = &part.clean;
    if re(r"\b(?:for|while|do)\b").search(part.body(), 0).is_some() {
        return None;
    }
    let v = esc(var);
    let assignment = re(&format!(r"\b{v}\s*=(?!=)\s*([^;{{}}]+);"));
    let hits = finditer(&assignment, clean, part.opening + 1, at);
    let label = re(&format!(r"\b(?:case|default)\b|(?:^|[;{{}}])\s*{IDENT}\s*:(?!:)"));
    for hit in hits.iter().rev() {
        let (h0, h1) = span(hit, 0);
        let before = rstrip(slice(clean, part.opening + 1, h0));
        let between = slice(clean, h1, at);
        let path = block_path(part, h0);
        let at_path = block_path(part, at);
        if matches!(before.last(), Some(c) if !";{}".contains(*c)) || at_path.get(..path.len()) != Some(&path[..]) {
            continue;
        }
        if writes(between, var) || label.search(between, 0).is_some() || macros.iter().any(|m| re(&format!(r"\b{}\b", esc(m))).search(between, 0).is_some()) {
            continue;
        }
        let mut value = strip_group(group(clean, hit, 1));
        let cast = re(&format!(r"^\(\s*(void\s*\*|{INTEGER})\s*\)\s*"));
        while let Some(c) = cast.match_at(&value, 0) {
            let spelling = group(&value, &c, 1);
            let nospace: Text = spelling.iter().copied().filter(|x| *x != ' ').collect();
            if nospace != cs("void*") && scalar(spelling, context, arch, &[]).is_none() {
                break;
            }
            value = strip_group(slice_from(&value, c[1].unwrap()));
        }
        if fullmatch(&[&cs(r"(?:0|[1-9][0-9]?)")], 0, &value).is_some() {
            let mut out = cs("(");
            out.extend(binding(part, var)?);
            out.extend(cs(")("));
            out.extend(join_words(group(clean, hit, 1)));
            out.push(')');
            return Some(out);
        }
    }
    None
}

fn parameters(context: &[char], callee: &[char], arch: Option<&[char]>) -> Vec<Text> {
    let pattern = re_m(&format!(
        r"(?:^|(?<=[;{{}}]))\s*(?:(?:extern|static|inline)\s+)*(?:{INTEGER}|void|float|double|{IDENT})(?:(?:\s*\*)+\s*|\s+){}\s*\(([^()]*)\)\s*(?:;|{{)",
        esc(callee)
    ));
    let mut signatures: Vec<Vec<Text>> = vec![];
    for m in pattern.find_all(context) {
        let whole = group(context, &m, 0);
        let trimmed: &[char] = {
            let mut i = 0;
            while i < whole.len() && ";{}".contains(whole[i]) {
                i += 1;
            }
            &whole[i..]
        };
        if re(r"\s*(?:return|else|goto)\b").match_at(trimmed, 0).is_some() {
            continue;
        }
        let mut params = vec![];
        for spelling in group(context, &m, 1).split(|c| *c == ',') {
            let mut spelling = strip(spelling).to_vec();
            if scalar(&spelling, context, arch, &[]).is_none() && spelling.last() != Some(&'*') {
                if let Some(named) = fullmatch(&[&cs(&format!(r"(.+[\s*]){IDENT}"))], 0, &spelling) {
                    spelling = strip(group(&spelling, &named, 1)).to_vec();
                }
            }
            params.push(join_words(&spelling));
        }
        signatures.push(params);
    }
    let unique: BTreeSet<&Vec<Text>> = signatures.iter().collect();
    if !signatures.is_empty() && unique.len() == 1 { signatures[0].clone() } else { vec![] }
}

fn by_value(spelling: &[char], context: &[char], arch: Option<&[char]>) -> bool {
    scalar(spelling, context, arch, &[]).is_some()
        || fullmatch(&[&cs(&format!(r"(?:{IDENT}\s+)*{IDENT}\s*\*+(?:\s*\*)*"))], 0, spelling).is_some()
}

/// `variants(source, name, header='', arch=None)` with `_c_subset` given as `c_subset(raw)`.
pub fn variants_with(source: &[char], name: &[char], header: &[char], arch: Option<&[char]>, c_subset: &dyn Fn(&[char]) -> bool) -> Vec<(String, Text)> {
    if source.len() + header.len() > 256000 {
        return vec![];
    }
    let Some(part) = read(source, name) else { return vec![] };
    let clean = &part.clean;
    let pbody = part.body();
    if re(r"\b(?:volatile|_Atomic|asm|__asm__|setjmp|longjmp|__builtin_\w+|__auto_type|sizeof|typeof|__typeof__|decltype|_Generic)\b").search(pbody, 0).is_some() {
        return vec![];
    }
    let allowed = ["else", "return", "case", "goto"];
    if re(&format!(r"(?:^|[;{{}}])\s*({IDENT})\s+{IDENT}\s*\([^;{{}}]*\)\s*{{")).find_all(pbody).iter().any(|m| !allowed.contains(&txt(group(pbody, m, 1)).as_str())) {
        return vec![];
    }
    let mut raw = header.to_vec();
    raw.push('\n');
    raw.extend_from_slice(source);
    if re(r#"\bR""#).search(&raw, 0).is_some() {
        return vec![];
    }
    let context = blank(&raw);
    if re(r"\b(?:class|template|namespace|operator)\b|::").search(&context, 0).is_some()
        || re(r"\(\s*\{|\[[^]]*\]\s*(?:\([^;{}]*\)\s*)?(?:mutable\s*)?\{").search(pbody, 0).is_some()
        || re(&format!(r"\b{IDENT}\s*\**\s*&{{1,2}}\s*(?:{IDENT}\b|[),;])")).search(&context, 0).is_some()
    {
        return vec![];
    }
    if re(r"\\(?:\r\n?|\n)|\?\?|%:").search(&context, 0).is_some() {
        return vec![];
    }
    if re_m(r"^\s*#\s*(\w+)").find_all(&context).iter().any(|m| group(&context, m, 1) != cs("define")) {
        return vec![];
    }
    let definitions: Vec<(Text, Text)> = re_m(&format!(r"^\s*#\s*define\s+({IDENT})\b([^\n]*)"))
        .find_all(&context)
        .iter()
        .map(|m| (group(&context, m, 1).to_vec(), group(&context, m, 2).to_vec()))
        .collect();
    let macros: BTreeSet<Text> = definitions.iter().map(|(n, _)| n.clone()).collect();
    let reserved = ["if", "else", "case", "default", "goto", "switch", "do", "for", "while", "return", "void"];
    if reserved.iter().any(|r| macros.contains(&cs(r))) || definitions.iter().any(|(_, b)| b.contains(&'#')) {
        return vec![];
    }
    let mut locals_: BTreeMap<Text, (usize, usize)> = BTreeMap::new();
    for d in locals_for(&part) {
        locals_.insert(d.name(&part).to_vec(), d.type_span);
    }
    let calls = re(&format!(r"\b({IDENT})\s*\(")).find_all(pbody);
    if calls.len() > MAX_CALLS {
        return vec![];
    }
    let mut groups: Vec<Vec<Edit>> = vec![];
    let mut parameter_cache: BTreeMap<Text, Vec<Text>> = BTreeMap::new();
    let label = re(&format!(r"\b(?:case|default)\b|(?:^|[;{{}}])\s*{IDENT}\s*:(?!:)"));
    let numeric = cs(r"(?:0|[1-9][0-9]?)");
    for hit in re(r"\bif\s*\(").find_all(pbody) {
        let at = part.opening + 1 + hit[1].unwrap() - 1;
        let Some(stop) = close_paren(clean, at).filter(|&s| s != 0) else { continue };
        let Some(arm) = re(r"\s*\{").match_at(slice_from(clean, stop), 0) else { continue };
        let opening = stop + arm[1].unwrap() - 1;
        let end = close(clean, opening, '{', '}').filter(|&e| e != 0);
        let fact_ = fact(slice(clean, at + 1, stop - 1));
        let (Some(end), Some((var, rhs))) = (end, fact_) else { continue };
        let decl = locals_.get(&var);
        let abi = decl.and_then(|t| scalar(slice(clean, t.0, t.1), &context, arch, &[]));
        let body = slice(clean, opening + 1, end - 1);
        let cond_text = [body, slice(clean, at + 1, stop - 1)].concat();
        if macros.iter().any(|m| re(&format!(r"\b{}\b", esc(m))).search(&cond_text, 0).is_some()) {
            continue;
        }
        let Some(abi) = abi else { continue };
        if !(abi.0 == 8 || abi.0 == 16) || binding(&part, &var).is_none() || writes(body, &var) || label.search(body, 0).is_some() {
            continue;
        }
        let mut rhs = strip_group(&rhs);
        let mut dependencies: BTreeSet<Text> = BTreeSet::new();
        if fullmatch(&[&numeric], 0, &rhs).is_none() {
            let cast = fullmatch(&[&cs(&format!(r"\(\s*({INTEGER})\s*\)\s*\(*\s*({IDENT})\s*\)*"))], 0, &rhs);
            let Some(cast) = cast else { continue };
            let rhs_abi = scalar(group(&rhs, &cast, 1), &context, arch, &[]);
            if rhs_abi != Some((32, true)) || abi.1 {
                continue;
            }
            let dep = group(&rhs, &cast, 2).to_vec();
            let Some(bound) = binding(&part, &dep) else { continue };
            if bound.is_empty() {
                continue;
            }
            if fullmatch(&[&cs(r"void\s*\*")], 0, &bound).is_none() && scalar(&bound, &context, arch, &[]).is_none() {
                continue;
            }
            dependencies.insert(dep.clone());
            let captured = constant_capture(&part, &dep, stop, &macros, &context, arch);
            if let Some(captured) = captured {
                let mut t = cs("(");
                t.extend_from_slice(group(&rhs, &cast, 1));
                t.extend(cs(")("));
                t.extend(captured);
                t.push(')');
                rhs = t;
            }
        }
        if dependencies.iter().any(|w| writes(body, w)) {
            continue;
        }
        let var_type = slice(clean, decl.unwrap().0, decl.unwrap().1).to_vec();
        let mut values: Vec<(Text, Text, usize)> = vec![(var.clone(), var_type, 0)];
        if let Some(copy) = re(&format!(r"\s*({IDENT})\s*=\s*{}\s*;", esc(&var))).match_at(body, 0) {
            let target = group(body, &copy, 1).to_vec();
            if let Some(dt) = locals_.get(&target) {
                let dest_type = slice(clean, dt.0, dt.1).to_vec();
                if binding(&part, &target).is_some() && scalar(&dest_type, &context, arch, &[]) == Some(abi) && !writes(slice_from(body, copy[1].unwrap()), &target) {
                    match values.iter().position(|v| v.0 == target) {
                        Some(i) => values[i] = (target, dest_type, copy[1].unwrap()),
                        None => values.push((target, dest_type, copy[1].unwrap())),
                    }
                }
            }
        }
        let mut protected: BTreeSet<Text> = values.iter().map(|v| v.0.clone()).collect();
        protected.extend(dependencies.iter().cloned());
        let ident = re(IDENT);
        if definitions.iter().any(|(_, m)| ident.find_all(m).iter().any(|w| protected.contains(&m[w[0].unwrap()..w[1].unwrap()].to_vec()))) {
            continue;
        }
        if macros.iter().any(|m| protected.iter().any(|v| re(&format!(r"\b{}\s*\([^;{{}}]*\b{}\b", esc(m), esc(v))).search(pbody, 0).is_some())) {
            continue;
        }
        let mut edits: Vec<Edit> = vec![];
        let mut uncertain_call = false;
        for call in &calls {
            let callee = group(pbody, call, 1).to_vec();
            let cn = txt(&callee);
            if macros.contains(&callee) || ["if", "while", "for", "switch", "sizeof"].contains(&cn.as_str()) {
                continue;
            }
            let begin = part.opening + 1 + call[1].unwrap();
            let Some(finish) = close_paren(clean, begin - 1).filter(|&f| f != 0 && f <= part.end) else { continue };
            let mut args: Vec<(usize, usize)> = vec![];
            let (mut start, mut depth) = (begin, 0i64);
            for pos in begin..finish.saturating_sub(1) {
                let c = clean[pos];
                depth += "([{".contains(c) as i64 - ")]}".contains(c) as i64;
                if c == ',' && depth == 0 {
                    args.push((start, pos));
                    start = pos + 1;
                }
            }
            args.push((start, finish - 1));
            let params = parameter_cache.entry(callee.clone()).or_insert_with(|| parameters(&context, &callee, arch)).clone();
            for (index, &(a, b)) in args.iter().enumerate() {
                let arg = slice(clean, a, b);
                if protected.iter().any(|v| re(&format!(r"\b{}\b", esc(v))).search(arg, 0).is_some()) && (index >= params.len() || !by_value(&params[index], &context, arch)) {
                    uncertain_call = true;
                }
                if !(opening < a && a < b && b < end) {
                    continue;
                }
                for (value, typ, after) in &values {
                    if a < opening + 1 + after || !operand(arg, value) {
                        continue;
                    }
                    let Some(token) = re(&format!(r"\b{}\b", esc(value))).search(arg, 0) else { return vec![] };
                    let replacement: Text = if !rhs.is_empty() && rhs.iter().all(|c| c.is_ascii_digit()) {
                        rhs.clone()
                    } else {
                        cs(&format!("(({})({}))", txt(typ), txt(&join_words(&rhs))))
                    };
                    edits.push((a + token[0].unwrap(), a + token[1].unwrap(), replacement));
                }
            }
        }
        if !edits.is_empty() && !uncertain_call && edits.len() <= MAX_EDITS {
            let unique: BTreeSet<Edit> = edits.into_iter().collect();
            groups.push(unique.into_iter().collect());
            if groups.len() == MAX_GROUPS {
                break;
            }
        }
    }
    if groups.is_empty() || !c_subset(&raw) {
        return vec![];
    }
    let mut combined: Vec<Edit> = vec![];
    for g in &groups {
        for e in g {
            match combined.iter().position(|c| c.0 == e.0) {
                Some(i) => combined[i] = e.clone(),
                None => combined.push(e.clone()),
            }
        }
    }
    let mut choices: Vec<Vec<Edit>> = vec![combined];
    choices.extend(groups);
    let mut out: Vec<(String, Text)> = vec![];
    for changes in choices {
        if changes.is_empty() {
            continue;
        }
        let item = (FAMILY.to_string(), edit(source, &changes));
        if !out.contains(&item) {
            out.push(item);
        }
    }
    out.truncate(4);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let arch = |s: &str| if s == "none" { None } else { Some(text(s)) };
    match name {
        "guarded_call_repairs.variants" => {
            let asked = std::cell::Cell::new(false);
            let ar = arch(a[3]);
            let r = variants_with(&text(a[0]), &text(a[1]), &text(a[2]), ar.as_deref(), &|_| {
                asked.set(true);
                false
            });
            if asked.get() {
                return Some("ni".into());
            }
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        "guarded_call_repairs.variants_checked" => {
            let verdict = boolean(a[4]);
            let ar = arch(a[3]);
            let r = variants_with(&text(a[0]), &text(a[1]), &text(a[2]), ar.as_deref(), &|_| verdict);
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
