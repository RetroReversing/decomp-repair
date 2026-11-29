//! pointer_run_helper.py: the statements that work on one freshly built pointer, written as a `static inline` helper that
//! takes it. `variants(source, name)` answers `Err(())` (`ni`) where the Python raises inside `repeated_run_helper`'s
//! `_variants` (the same hand-backs as that module).
use super::csource::{find, rfind_char, rfind_str, strip};
use super::integer_repair_support::{view, IDENT};
use super::pattern_repairs::{find_text, finditer, group, re, re_m, rstrip, slice, slice_from};
use super::repeated_run_helper::{blocks, variants_for};
use super::switch_arm_return_helpers::{declared, parameters, Entry};
use super::wave3_m_util::{fullmatch, sub};
use super::{cs, escape};
use std::collections::BTreeMap;

type Text = Vec<char>;
type R<T> = Result<T, ()>;
const FAMILY: &str = "pointer_run_helper";
const POINTERS: usize = 3;
const STATEMENTS: usize = 3;

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn mentions(text: &[char], word: &[char]) -> Option<Vec<Option<usize>>> {
    re(&format!(r"(?<![\w.>]){}\b", esc(word))).search(text, 0)
}

fn made_first(run: &[char], word: &[char]) -> bool {
    match mentions(run, word) {
        Some(first) => re(r"\s*=(?!=)").match_at(run, first[1].unwrap()).is_some(),
        None => false,
    }
}

/// `_last`: the index of the last statement of the run that starts at `first`, `None` when the pointer is not read.
fn last_of(clean: &[char], rows: &[(usize, usize)], first: usize, pointer: &[char], locals_: &BTreeMap<Text, Vec<Entry>>) -> Option<usize> {
    let reads: Vec<usize> = (first..rows.len()).filter(|&n| mentions(slice(clean, rows[n].0, rows[n].1), pointer).is_some()).collect();
    let end_read = *reads.last()?;
    if re(&format!(r"{}\s*=(?!=)", esc(pointer))).match_at(slice(clean, rows[end_read].0, rows[end_read].1), 0).is_some() {
        return None;
    }
    let mut last = end_read;
    let mut n = last + 1;
    while n < rows.len() {
        let text = slice(clean, rows[n].0, rows[n].1);
        let run = slice(clean, rows[first].0, rows[last].1);
        let carried: Vec<&Text> = locals_.keys().filter(|w| w.as_slice() != pointer && made_first(run, w)).collect();
        let used: Vec<&Text> = carried.into_iter().filter(|w| mentions(text, w).is_some()).collect();
        let all = used.iter().all(|w| {
            let ws = esc(w);
            re(&format!(r"{ws}\s*=(?!=)(?![^;]*\b{ws}\b)")).match_at(text, 0).is_some()
        });
        if !used.is_empty() && !all {
            last = n;
        } else if !used.is_empty() {
            break;
        }
        n += 1;
    }
    Some(last)
}

#[allow(clippy::too_many_arguments)]
fn children_of(
    source: &[char],
    name: &[char],
    clean: &[char],
    span: (usize, usize),
    part: &super::integer_repair_support::View,
    assignment: (usize, usize),
    run: (usize, usize),
    pointer: &[char],
    kind: &[char],
    value: &[char],
    params: &[(Text, Text)],
    locals_: &BTreeMap<Text, Vec<Entry>>,
) -> R<Vec<Text>> {
    let made = variants_for(source, name, clean, span, part, &[run], params, locals_, "void")?;
    let Some(child) = made.first() else { return Ok(vec![]) };
    let mut child = child.clone();
    let mut helper: Option<Text> = None;
    for m in re(&format!(r"static inline void ({IDENT})\(")).find_all(&child) {
        let h = group(&child, &m, 1).to_vec();
        if re(&format!(r"\b{}\b", esc(&h))).search(source, 0).is_none() {
            helper = Some(h);
            break;
        }
    }
    let Some(helper) = helper else { return Ok(vec![]) };
    let call = finditer(&re(&format!(r"(?<!void )\b{}\(([^()]*)\);", esc(&helper))), &child, 0, child.len()).pop();
    let Some(call) = call else { return Ok(vec![]) };
    let mut arguments: Vec<Text> = group(&child, &call, 1).split(|&c| c == ',').map(|a| strip(a).to_vec()).collect();
    if !arguments.iter().any(|a| a == pointer) || arguments.iter().any(|a| a.first() == Some(&'&')) {
        return Ok(vec![]);
    }
    let at_arg = arguments.iter().position(|a| a == pointer).unwrap();
    arguments[at_arg] = value.to_vec();
    let join_args = |args: &[Text]| -> Text {
        let mut out = helper.clone();
        out.push('(');
        for (k, a) in args.iter().enumerate() {
            if k > 0 {
                out.extend(cs(", "));
            }
            out.extend(a.iter().copied());
        }
        out.extend(cs(");"));
        out
    };
    let new_call = join_args(&arguments);
    let mut next = slice(&child, 0, call[0].unwrap()).to_vec();
    next.extend(&new_call);
    next.extend(slice_from(&child, call[1].unwrap()));
    child = next;
    let original = slice(source, assignment.0, assignment.1);
    let Some(body) = find_text(&child, &new_call, 0) else { return Err(()) };
    let at = rfind_str(&child, original, body);
    if at < 0 {
        return Ok(vec![]);
    }
    let mut at = at as usize;
    let line = (rfind_char(&child, '\n', at) + 1) as usize;
    let mut finish = at + original.len();
    if strip(slice(&child, line, at)).is_empty() && slice(&child, finish, finish + 1) == ['\n'] {
        at = line;
        finish += 1;
    }
    let mut next = slice(&child, 0, at).to_vec();
    next.extend(slice_from(&child, finish));
    child = next;
    let Some(opening) = view(&child, name) else { return Ok(vec![]) };
    let kind_core: Text = {
        let mut k = kind.to_vec();
        while matches!(k.last(), Some('*') | Some(' ')) {
            k.pop();
        }
        k
    };
    let declaration = re_m(&format!(r"^[ \t]*{}\s*\*+\s*{}\s*;[ \t]*\n", esc(&kind_core), esc(pointer)));
    if let Some(found) = declaration.search(&child, opening.opening) {
        let count = re(&format!(r"(?<![\w.>]){}\b", esc(pointer))).find_all(slice(&child, opening.opening, opening.end)).len();
        if count == 1 {
            let mut next = slice(&child, 0, found[0].unwrap()).to_vec();
            next.extend(slice_from(&child, found[1].unwrap()));
            child = next;
        }
    }
    let definition = re(&format!(r"static inline void {}\((?P<signature>[^()]*)\)\n\{{\n", esc(&helper)));
    let Some(def) = definition.search(&child, 0) else { return Ok(vec![]) };
    let si = definition.names["signature"];
    let (ss, se) = (def[2 * si].unwrap(), def[2 * si + 1].unwrap());
    let mut inner = pointer.to_vec();
    inner.extend(cs("_in"));
    let signature = sub(&re(&format!(r"\b{}\b", esc(pointer))), &inner, slice(&child, ss, se), 0);
    let mut copy = cs("  ");
    copy.extend(kind);
    if kind.last() != Some(&'*') {
        copy.push(' ');
    }
    copy.extend(pointer);
    copy.extend(cs(" = "));
    copy.extend(&inner);
    copy.extend(cs(";\n"));
    let mut copied = slice(&child, 0, ss).to_vec();
    copied.extend(signature);
    copied.extend(slice(&child, se, def[1].unwrap()));
    copied.extend(copy);
    copied.extend(slice_from(&child, def[1].unwrap()));
    Ok(vec![copied, child])
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> R<Vec<(String, Text)>> {
    let (Some(part), Some(span)) = (view(source, name), find(source, name)) else { return Ok(vec![]) };
    let clean = &part.clean;
    if re(&format!(r"\b{}\s*\(", esc(name))).search(slice(clean, span.0, part.opening), 0).is_none() {
        return Ok(vec![]);
    }
    let params = parameters(clean, span.0, part.opening, name);
    let locals_ = declared(slice(clean, part.opening, part.end));
    let mut results: Vec<(String, Text)> = vec![];
    let mut offered = 0;
    let assign = cs(&format!(r"(?P<p>{IDENT})\s*=(?!=)\s*(?P<e>[^;{{}}]+?)\s*;"));
    for rows in blocks(clean, part.opening, part.end) {
        for (n, &(start, stop)) in rows.iter().enumerate() {
            let Some(made) = fullmatch(&[&assign], 0, slice(clean, start, stop)) else { continue };
            let pointer = group(slice(clean, start, stop), &made, 1).to_vec();
            let Some(entries) = locals_.get(&pointer) else { continue };
            if entries.len() != 1 || rstrip(&entries[0].0).last() != Some(&'*') {
                continue;
            }
            let expr = group(slice(clean, start, stop), &made, 2).to_vec();
            let value = slice(source, start + made[4].unwrap(), start + made[5].unwrap()).to_vec();
            if re(&format!(r"(?<![\w])(?!sizeof\b){IDENT}\s*\(")).search(&expr, 0).is_some()
                || mentions(&expr, &pointer).is_some()
                || re(r"\+\+|--|(?<![=!<>])=(?!=)").search(&expr, 0).is_some()
            {
                continue;
            }
            let Some(last) = last_of(clean, &rows, n + 1, &pointer, &locals_) else { continue };
            if last - n < STATEMENTS {
                continue;
            }
            let (low, high) = (rows[n + 1].0, rows[last].1);
            let mut rest = slice(clean, part.opening, start).to_vec();
            rest.extend(slice(clean, stop, low));
            rest.extend(slice(clean, high, part.end));
            let rest = sub(&re(&format!(r"(?<![\w.>]){}\s*;", esc(&pointer))), &[], &rest, 1);
            if mentions(&rest, &pointer).is_some() {
                continue;
            }
            let kind = strip(&entries[0].0).to_vec();
            let children = children_of(source, name, clean, span, &part, (start, stop), (low, high), &pointer, &kind, &value, &params, &locals_)?;
            offered += !children.is_empty() as usize;
            results.extend(children.into_iter().map(|c| (FAMILY.to_string(), c)));
            if offered == POINTERS {
                return Ok(results);
            }
        }
    }
    Ok(results)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "pointer_run_helper.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Ok(r) => list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            Err(()) => "ni".into(),
        }),
        _ => None,
    }
}
