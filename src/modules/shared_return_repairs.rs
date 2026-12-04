//! shared_return_repairs.py: equal constant returns written once, the others jumping to it.
//! Public: `variants`, `global_guard_applies`, `rewrite_global_guard`, `result_copy_variants`. `None` (`ni`) only where the Python
//! raises (`int(text, 0)` rejecting a literal, a number beyond `i128`, or `abi_register_names` handing back).
use super::csource::{blank, find};
use super::integer_repair_support::{edit, locals_for, view, IDENT};
use super::measured_stack_drafts::lines_of;
use super::pattern_repairs::{close, finditer, group, re, re_m, slice, span};
use super::{cs, escape};
use crate::scan::py_isspace;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;

const FAMILY: &str = "shared_return";
const RESULT_COPY: &str = "shared_result_copy";

fn txt(t: &[char]) -> String { t.iter().collect() }
fn esc(t: &[char]) -> String { txt(&escape(t)) }
fn has(t: &[char], n: &str) -> bool { t.windows(n.chars().count()).any(|w| w.iter().copied().eq(n.chars())) }

fn full(p: &str, t: &[char]) -> Option<Caps> {
    re(&format!(r"(?:{p})\Z")).match_at(t, 0)
}

/// `int(text, 0)` for the texts `RETURN` matches; `None` where Python raises (or the value is beyond `i128`).
fn int0(t: &[char]) -> Option<i128> {
    let (neg, rest) = match t.first() { Some('-') => (true, &t[1..]), _ => (false, t) };
    let v: i128 = if rest.len() >= 2 && rest[0] == '0' && (rest[1] == 'x' || rest[1] == 'X') {
        let digits = &rest[2..];
        if digits.is_empty() || !digits.iter().all(|c| c.is_ascii_hexdigit()) { return None; }
        i128::from_str_radix(&txt(digits), 16).ok()?
    } else {
        if rest.is_empty() || !rest.iter().all(|c| c.is_ascii_digit()) { return None; }
        if rest.len() > 1 && rest[0] == '0' && rest.iter().any(|c| *c != '0') { return None; }
        txt(rest).parse().ok()?
    };
    Some(if neg { -v } else { v })
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(sp) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let lim = sp.1.min(clean.len());
    let opening = if sp.0 <= lim { clean[sp.0..lim].iter().position(|c| *c == '{').map(|p| p + sp.0) } else { None };
    let end = opening.and_then(|o| close(&clean, o, '{', '}')).filter(|e| *e != 0);
    let (Some(opening), Some(end)) = (opening, end) else { return Some(vec![]) };
    let ret = re(r"\breturn\s+(-?(?:0[xX][0-9A-Fa-f]+|\d+))\s*;");
    let mut groups: Vec<(i128, Vec<(usize, usize)>)> = vec![];
    for m in finditer(&ret, &clean, opening, end) {
        let value = int0(group(&clean, &m, 1))?;
        let sp_ = span(&m, 0);
        match groups.iter_mut().find(|(v, _)| *v == value) {
            Some((_, l)) => l.push(sp_),
            None => groups.push((value, vec![sp_])),
        }
    }
    let mut result: Vec<(String, Text)> = vec![];
    for (value, found) in &groups {
        if found.len() < 2 || found.len() > 4 { continue; }
        let label = format!("__shared_return_{}{}", value.abs(), if *value < 0 { "n" } else { "" });
        if has(&clean, &label) { continue; }
        for keep in [found[found.len() - 1], found[0]] {
            let mut text = source.to_vec();
            let mut ordered = found.clone();
            ordered.sort_by(|a, b| b.0.cmp(&a.0));
            for m in ordered {
                let mut out = text[..m.0].to_vec();
                if m == keep {
                    out.extend(cs(&format!("{label}:\n    ")));
                    out.extend_from_slice(&text[m.0..]);
                } else {
                    out.extend(cs(&format!("goto {label};")));
                    out.extend_from_slice(&text[m.1..]);
                }
                text = out;
            }
            if text != source && !result.iter().any(|(_, t)| *t == text) {
                result.push((FAMILY.to_string(), text));
            }
        }
    }
    Some(result)
}

fn global_guard(asm: &[char]) -> Option<Option<(Text, Text)>> {
    if !has(asm, "beqz") || !has(asm, "%hi(") { return Some(None); }
    let mut text: Text = vec![];
    let mut first = true;
    for line in lines_of(asm)? {
        if line.starts_with(&cs("glabel ")) || line.starts_with(&cs("endlabel ")) { continue; }
        if !first { text.push('\n'); }
        first = false;
        text.extend(line.split(|c| py_isspace(*c)).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(&' '));
    }
    let p = format!(
        r"lui \$v1, %hi\((?P<flag>[A-Za-z_]\w*)\)\nlw \$v1, %lo\((?P=flag)\)\(\$v1\)\nbeqz \$v1, (?P<exit>\.L\w+)\n(?:move \$v0, \$zero|addu \$v0, \$zero, \$zero)\nlui \$v0, %hi\((?P<value>[A-Za-z_]\w*)\)\nlw \$v0, %lo\((?P=value)\)\(\$v0\)\n(?P=exit):\njr \$ra\nnop"
    );
    Some(full(&p, &text).map(|m| (group(&text, &m, 1).to_vec(), group(&text, &m, 3).to_vec())))
}

/// `global_guard_applies(asm)`.
pub fn global_guard_applies(asm: &[char]) -> Option<bool> {
    Some(global_guard(asm)?.is_some())
}

/// `rewrite_global_guard(source, name, asm)`: expose the zero return on the branch that skips the value load. The outer `None` is `ni`.
pub fn rewrite_global_guard(source: &[char], name: &[char], asm: &[char]) -> Option<Option<Text>> {
    if !has(source, "return") { return Some(None); }
    let Some((flag, value)) = global_guard(asm)? else { return Some(None) };
    let Some(part) = view(source, name) else { return Some(None) };
    if re(&format!(r"\bs32\s+{}\s*\(\s*void\s*\)\s*$", esc(name))).search(&part.clean[..part.opening], 0).is_none() { return Some(None); }
    let (f, v) = (txt(&flag), txt(&value));
    let start = part.opening + 1;
    let end = part.clean[start..part.end.min(part.clean.len())].iter().rposition(|c| *c == '}').map(|p| p + start)?;
    let mut joined: Text = vec![];
    for w in part.clean[start..end].split(|c| py_isspace(*c)).filter(|w| !w.is_empty()) {
        if !joined.is_empty() { joined.push(' '); }
        joined.extend_from_slice(w);
    }
    let p = format!(r"s32 ({IDENT}); (?P=result) = 0; if \({f} != 0\) \{{ (?P=result) = {v}; \}} return (?P=result);")
        .replacen(&format!("({IDENT})"), &format!("(?P<result>{IDENT})"), 1);
    let Some(draft) = full(&p, &joined) else { return Some(None) };
    let result = group(&joined, &draft, 1);
    if result == flag.as_slice() || result == value.as_slice() { return Some(None); }
    let rep = cs(&format!("\n    if ({f} == 0) {{\n        return 0;\n    }}\n    return {v};\n"));
    Some(Some(edit(source, &[(start, end, rep)])))
}

/// `_result_copy_evidence(rows)`: the skipped-loop path and the loop exit copy the same register.
fn result_copy_evidence(rows: &[(Text, Text, Text)]) -> bool {
    let registers = r"\$(?:a[0-3]|s[0-7]|v[01])";
    let mv = format!(r"move ({registers}), ({registers}|\$zero)");
    let mut skipped: Vec<(Text, Text, Text)> = vec![];
    for (i, (_, target, candidate)) in rows.iter().enumerate() {
        let (Some(want), Some(actual)) = (full(&mv, target), full(&mv, candidate)) else { continue };
        let (w1, w2) = (group(target, &want, 1).to_vec(), group(target, &want, 2).to_vec());
        let (a1, a2) = (group(candidate, &actual, 1).to_vec(), group(candidate, &actual, 2).to_vec());
        if w1 == a1 { continue; }
        let zero = cs("$zero");
        if i > 0 && a2 == zero && w2 != zero && rows[i - 1].1 == rows[i - 1].2 && rows[i - 1].1.starts_with(&cs("beqz ")) {
            skipped.push((w1.clone(), w2.clone(), a1.clone()));
        }
        if i + 1 < rows.len() && w2 == a2 && a2 != zero {
            let (_, wanted_branch, actual_branch) = &rows[i + 1];
            let mut wp = cs("bnez ");
            wp.extend_from_slice(&w1);
            wp.extend(cs(", "));
            let mut ap = cs("bnez ");
            ap.extend_from_slice(&a1);
            ap.extend(cs(", "));
            if skipped.contains(&(w1.clone(), w2.clone(), a1.clone())) && wanted_branch.starts_with(&wp) && actual_branch.starts_with(&ap) {
                return true;
            }
        }
    }
    false
}

/// `result_copy_variants(source, name, rows)`: share the result copy after the outer guard when both skip paths agree.
/// `rows` are `(_, target, candidate)` texts.
pub fn result_copy_variants(source: &[char], name: &[char], rows: &[(Text, Text, Text)]) -> Option<Vec<(String, Text)>> {
    if !result_copy_evidence(rows) { return Some(vec![]); }
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let prefix = re(&format!(
        r"(?<=[;{{}}])\s*(?P<flag>{IDENT})\s*=\s*0\s*;\n[ \t]*if\s*\(\s*{IDENT}\s*!=\s*NULL\s*\)\s*\{{\s*(?P<result>{IDENT})\s*=\s*(?P=flag)\s*;\s*if\s*\(\s*M2C_FIELD\(\s*{IDENT}\s*,\s*void\s*\*\*\s*,\s*(?:0x[0-9a-fA-F]+|\d+)\s*\)\s*!=\s*NULL\s*\)\s*\{{"
    ));
    let locals = locals_for(&part);
    let clean = &part.clean;
    let find_local = |n: &[char]| locals.iter().rev().find(|d| d.name(&part) == n);
    let mut out: Vec<(String, Text)> = vec![];
    for entry in finditer(&prefix, clean, part.opening + 1, part.end) {
        let (es, ee) = span(&entry, 0);
        let (flag, result) = (group(clean, &entry, 1).to_vec(), group(clean, &entry, 2).to_vec());
        let ok = result != flag && [&result, &flag].iter().all(|k| find_local(k).is_some_and(|d| d.start < es));
        if !ok { continue; }
        let Some(end) = close(clean, ee - 1, '{', '}') else { continue };
        let (r, f) = (txt(&result), txt(&flag));
        let tail = &clean[end.min(clean.len())..];
        let copy_re = format!(
            r"(\s*\}})(\s*else\s*\{{)\s*({IDENT})\s*:(\s*){r}\s*=\s*{f}\s*;(\s*\}})\s*if\s*\(\s*{r}\s*==\s*0\s*\)"
        );
        let Some(ex) = re(&copy_re).match_at(tail, 0) else { continue };
        let label = txt(group(tail, &ex, 3));
        let goto = re(&format!(r"(?<=[;}}])\s*goto\s+{label}\s*;\s*\}}$"));
        if goto.search(slice(clean, ee, end), 0).is_none() { continue; }
        let mut edits = vec![];
        for k in [2usize, 5] {
            let (a, b) = span(&ex, k);
            edits.push((end + a, end + b, vec![]));
        }
        let outer = group(tail, &ex, 1);
        let line = match outer.iter().rposition(|c| *c == '\n') { Some(p) => &outer[p + 1..], None => outer };
        let indent: Text = line[..line.len() - 1].to_vec();
        let (a, b) = span(&ex, 4);
        let (cs_, ce) = (end + a, end + b);
        let ci = group(tail, &ex, 4);
        if slice(source, cs_, ce) == ci && ci.contains(&'\n') {
            let mut rep = cs("\n");
            rep.extend_from_slice(&indent);
            edits.push((cs_, ce, rep));
        }
        out.push((RESULT_COPY.to_string(), edit(source, &edits)));
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let enc = |v: Vec<(String, Text)>| list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)]));
    match name {
        "shared_return_repairs.variants" => variants(&text(a[0]), &text(a[1])).map(enc),
        "shared_return_repairs.global_guard_applies" => global_guard_applies(&text(a[0])).map(b),
        "shared_return_repairs.rewrite_global_guard" => rewrite_global_guard(&text(a[0]), &text(a[1]), &text(a[2])).map(|r| opt(r, |t| s(&t))),
        "shared_return_repairs.result_copy_variants" => {
            let rows: Vec<(Text, Text, Text)> = items(a[2]).iter().map(|r| { let it = items(r); (text(it[0]), text(it[1]), text(it[2])) }).collect();
            result_copy_variants(&text(a[0]), &text(a[1]), &rows).map(enc)
        }
        _ => None,
    }
}
