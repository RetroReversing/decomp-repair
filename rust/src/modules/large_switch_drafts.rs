//! large_switch_drafts.py: make m2c's draft of a large switch-heavy function compile.
//!
//! Domain: a switch number with more than 128 bits answers `ni` in `cross_switch_cases` (Python keeps big ints).
use super::csource::sub_with;
use super::wave3_m_util::*;
use super::{cs, rx};
use crate::pyre::MULTILINE;
use crate::scan::py_isspace;

/// `_python_arguments(source, start)`: (argument count, index after the `)`), None if unbalanced.
fn arguments(source: &[char], start: usize) -> Option<(usize, usize)> {
    let (mut depth, mut count, mut saw) = (0i64, 0usize, false);
    for (i, &c) in source.iter().enumerate().skip(start) {
        if c == '(' {
            depth += 1;
            if depth == 1 { continue; }
        } else if c == ')' {
            depth -= 1;
            if depth == 0 { return Some((if saw { count + 1 } else { 0 }, i + 1)); }
        } else if c == ',' && depth == 1 {
            count += 1;
        }
        if depth >= 1 && !py_isspace(c) { saw = true; }
    }
    None
}

/// `unprototyped_externs(source)`.
pub fn unprototyped_externs(source: &[char]) -> Vec<char> {
    let ext = rx(&[&cs(r"^(?P<ret>[^\n;()]*?\b)(?P<name>\w+)\((?P<params>[^()\n]*)\);(?P<tail>[ \t]*/\* extern \*/)$")], MULTILINE);
    let mut edits: Vec<((usize, usize), Vec<char>)> = vec![];
    for m in ext.find_all(source) {
        let (ms, me) = span(&m, 0);
        let name = grp(source, &m, 2).unwrap();
        let call = rx(&[&cs(r"\b"), name, &cs(r"\s*\(")], 0);
        let rest = &source[me..];
        let mut counts: Vec<usize> = vec![];
        for c in call.find_all(rest) {
            if let Some(f) = arguments(source, me + c[1].unwrap() - 1) {
                if !counts.contains(&f.0) { counts.push(f.0); }
            }
        }
        if counts.len() > 1 {
            edits.push(((ms, me), join(&[grp(source, &m, 1).unwrap(), name, &cs("();"), grp(source, &m, 4).unwrap()])));
        }
    }
    edits.sort_by(|a, b| b.0.cmp(&a.0));
    let mut out = source.to_vec();
    for ((a, b), t) in edits { out = join(&[&out[..a], &t, &out[b..]]); }
    out
}

/// `cross_switch_cases(source)`; `None`: a switch number too large for the Rust (keep the Python).
pub fn cross_switch_cases(source: &[char]) -> Option<Vec<char>> {
    let switch = r"\bswitch\s*\(.*\)\s*\{\s*/\* switch (\d+)(?:; irregular)? \*/";
    let label = r"^(?P<indent>[ \t]*)(?P<label>case (?P<value>[^:\n]+)|default):[ \t]*/\* switch (?P<n>\d+) \*/[ \t]*$";
    let tokens = rx(&[&cs(&format!(r"[{{}}]|{switch}|{label}"))], MULTILINE);
    // groups: 1 switch number, 2 indent, 3 label, 4 value, 5 n
    let num = |t: &[char]| -> Option<u128> { t.iter().collect::<String>().parse().ok() };
    let mut stack: Vec<(u128, i64)> = vec![];
    let mut depth = 0i64;
    let mut opened: Vec<(u128, usize)> = vec![];
    struct Mv { start: usize, end: usize, number: u128, label: Vec<char>, value: Option<Vec<char>> }
    let mut moves: Vec<Mv> = vec![];
    for m in tokens.find_all(source) {
        let (ms, me) = span(&m, 0);
        let text = &source[ms..me];
        if text.starts_with(&cs("switch")) {
            let number = num(grp(source, &m, 1).unwrap())?;
            depth += 1;
            stack.push((number, depth));
            opened.retain(|o| o.0 != number);
            opened.push((number, me));
        } else if text == ['{'] {
            depth += 1;
        } else if text == ['}'] {
            while stack.last().is_some_and(|s| s.1 == depth) { stack.pop(); }
            depth -= 1;
        } else if grp(source, &m, 5).is_some_and(|x| !x.is_empty()) {
            let number = num(grp(source, &m, 5).unwrap())?;
            let inner = stack.last().map(|s| s.0);
            if inner != Some(number) {
                moves.push(Mv { start: ms, end: me, number, label: grp(source, &m, 3).unwrap().to_vec(), value: grp(source, &m, 4).map(|v| v.to_vec()) });
            }
        }
    }
    if moves.is_empty() { return Some(source.to_vec()); }
    let mut inserts: Vec<(usize, Vec<char>)> = vec![];
    let mut edits: Vec<(usize, usize, Vec<char>)> = vec![];
    let nonword = rx(&[&cs(r"\W")], 0);
    for mv in &moves {
        let Some(&(_, at)) = opened.iter().find(|o| o.0 == mv.number) else { return Some(source.to_vec()) };
        let tail: Vec<char> = if mv.label == cs("default") { cs("default") } else {
            let v = sub(&nonword, &cs("_"), strip(mv.value.as_ref().unwrap()), 0);
            let a = v.iter().position(|&c| c != '_').unwrap_or(v.len());
            let b = v.iter().rposition(|&c| c != '_').map_or(a, |p| p + 1);
            v[a..b].to_vec()
        };
        let name = join(&[&cs(&format!("switch_{}_", mv.number)), &tail]);
        edits.push((mv.start, mv.end, join(&[&name, &cs(":")])));
        let ins = join(&[&cs("\n"), &mv.label, &cs(": goto "), &name, &cs(";")]);
        match inserts.iter_mut().find(|i| i.0 == at) {
            Some(i) => i.1.extend(ins),
            None => inserts.push((at, ins)),
        }
    }
    for (at, t) in inserts { edits.push((at, at, t)); }
    edits.sort_by(|a, b| b.cmp(a));
    let mut out = source.to_vec();
    for (a, b, t) in edits { out = join(&[&out[..a], &t, &out[b..]]); }
    Some(out)
}

/// `float_loads(source)`: `(f32) *(expr)` becomes `*(f32 *)(expr)`.
pub fn float_loads(source: &[char]) -> Vec<char> {
    let re = rx(&[&cs(r"\((f32|f64)\) \*\(")], 0);
    sub_with(&re, source, |t, m| join(&[&cs("*("), super::csource::grp(t, m, 1).unwrap(), &cs(" *)(")]))
}

/// `placeholder_arguments(source)`.
pub fn placeholder_arguments(source: &[char]) -> Vec<char> {
    sub(&rx(&[&cs(r",\s*nanf\b(?=\s*[,)])")], 0), &[], source, 0)
}

/// `float_pointer_arguments(source)`.
pub fn float_pointer_arguments(source: &[char]) -> Vec<char> {
    let re = rx(&[&cs(r"M2C_BITWISE\(void \*, (\w+)\)")], 0);
    sub_with(&re, source, |t, m| join(&[&cs("*(void **)&"), super::csource::grp(t, m, 1).unwrap()]))
}

/// `rewrite(source, name='', asm='', header='')`: the outer `None` is "keep the Python"; the inner `None` is Python's `None`.
pub fn rewrite(source: &[char]) -> Option<Option<Vec<char>>> {
    let mut out = cross_switch_cases(source)?;
    out = unprototyped_externs(&out);
    out = float_loads(&out);
    out = placeholder_arguments(&out);
    out = float_pointer_arguments(&out);
    Some(if out != source { Some(out) } else { None })
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let ok = |v: Option<Vec<char>>| match v { Some(v) => s(&v), None => "ni".into() };
    match name {
        "large_switch_drafts.unprototyped_externs" => Some(s(&unprototyped_externs(&text(a[0])))),
        "large_switch_drafts.cross_switch_cases" => Some(ok(cross_switch_cases(&text(a[0])))),
        "large_switch_drafts.float_loads" => Some(s(&float_loads(&text(a[0])))),
        "large_switch_drafts.placeholder_arguments" => Some(s(&placeholder_arguments(&text(a[0])))),
        "large_switch_drafts.float_pointer_arguments" => Some(s(&float_pointer_arguments(&text(a[0])))),
        "large_switch_drafts.rewrite" => Some(match rewrite(&text(a[0])) {
            Some(r) => opt(r, |v| s(&v)),
            None => "ni".into(),
        }),
        _ => None,
    }
}
