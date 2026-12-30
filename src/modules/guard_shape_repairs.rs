//! guard_shape_repairs.py: guard shapes m2c writes from the branch layout, where the original source stated them the other way
//! round. Complete for `opposite` and `variants`; `variants` answers `None` (the dispatch says `ni`) only for a function whose
//! clean text has no `}` before its end (the Python then slices from the end), which has no guards to rewrite anyway.
use super::csource::{rfind_char, splitlines};
use super::integer_repair_support::{edit, view, View};
use super::pattern_repairs::{close, lstrip, negate, re, re_m, slice, Edit};
use super::wave3_m_util::{fullmatch, strip, rfind_ch};
use super::branch_polarity_repairs::orders;
use super::cs;
use crate::pyre::DOTALL;
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "guard_shape";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

fn norm(t: &[char]) -> Text {
    let words: Vec<&[char]> = t.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()).collect();
    words.join(&' ')
}

fn fm(pat: &str, t: &[char]) -> Option<Vec<Option<usize>>> {
    fullmatch(&[&cs(pat)], 0, t)
}

fn grp<'a>(t: &'a [char], m: &[Option<usize>], n: usize) -> Option<&'a [char]> {
    Some(&t[m[2 * n]?..m[2 * n + 1]?])
}

/// `opposite(condition)`: the exact inverse of a single comparison, `x` or `!x`; `None` otherwise.
pub fn opposite(condition: &[char]) -> Option<Text> {
    let condition = strip(condition);
    if fm(r"!\s*\w+", condition).is_some() {
        return Some(strip(&condition[1..]).to_vec());
    }
    if fm(r"\w+", condition).is_some() {
        return Some(cat(&[&cs("!"), condition]));
    }
    negate(condition)
}

fn truthy(o: Option<Text>) -> Option<Text> {
    o.filter(|t| !t.is_empty())
}

/// The inverse that keeps the program: `!(a < b)` for an ordered comparison, since `a >= b` differs for a NaN.
fn exact(condition: &[char]) -> Option<Text> {
    let inverse = truthy(opposite(condition))?;
    let condition = strip(condition);
    if orders(condition) {
        return Some(cat(&[&cs("!("), condition, &cs(")")]));
    }
    Some(inverse)
}

/// Whether the last `return` of `text` is a statement of its own, not the body of an `if`, a loop or an `else`: moving
/// or dropping such a return would change which paths leave.
fn last_return_stands_alone(text: &[char]) -> bool {
    let Some(last) = re(r"\breturn\b").find_all(text).last().map(|m| m[0].unwrap()) else { return false };
    let before = super::wave3_m_util::rstrip(&text[..last]);
    matches!(before.last(), None | Some(';' | '{' | '}'))
}

struct Guard {
    start: usize,
    condition: Text,
    opening: usize,
    after: usize,
}

fn guards(part: &View) -> Vec<Guard> {
    let (clean, base) = (&part.clean, part.opening + 1);
    let mut out = vec![];
    for hit in re(r"\bif\s*\(").find_all(slice(clean, base, part.end)) {
        let start = base + hit[0].unwrap();
        let before = slice(clean, base, start);
        if before.iter().filter(|&&c| c == '{').count() != before.iter().filter(|&&c| c == '}').count() {
            continue;
        }
        let Some(end) = close(clean, base + hit[1].unwrap() - 1, '(', ')').filter(|&e| e != 0) else { continue };
        let Some(block) = re(r"\s*\{").match_at(&clean[end..], 0) else { continue };
        let opening = end + block[1].unwrap() - 1;
        if let Some(after) = close(clean, opening, '{', '}').filter(|&a| a != 0) {
            out.push(Guard { start, condition: slice(&part.source, base + hit[1].unwrap(), end - 1).to_vec(), opening, after });
        }
    }
    out
}

type Rewrite = (usize, usize, Text);

fn entry_tests(source: &[char], part: &View) -> Vec<Rewrite> {
    let clean = &part.clean;
    let mut result = vec![];
    for g in guards(part) {
        let (opening, after) = (g.opening, g.after);
        let arm = fm(r"\s*return(\s+[^;{}]+)?;\s*", slice(clean, opening + 1, after - 1));
        let loop_ = re(r"\s*do\s*\{").match_at(&clean[after..], 0);
        let inverse = truthy(opposite(&g.condition));
        let (Some(arm), Some(loop_), Some(inverse)) = (arm, loop_, inverse) else { continue };
        let body_open = after + loop_[1].unwrap() - 1;
        let body_end = close(clean, body_open, '{', '}').filter(|&e| e != 0);
        let tail = body_end.and_then(|b| re(r"\s*while\s*\(").match_at(&clean[b..], 0));
        let (Some(body_end), Some(tail)) = (body_end, tail) else { continue };
        let test_end = close(clean, body_end + tail[1].unwrap() - 1, '(', ')').filter(|&e| e != 0);
        let test: Text = match test_end {
            Some(te) => slice(source, body_end + tail[1].unwrap(), te - 1).to_vec(),
            None => vec![],
        };
        let finish = test_end.and_then(|te| re(r"\s*;\s*return(\s+[^;{}]+)?;").match_at(&clean[te..], 0).map(|m| (te, m)));
        let Some((test_end, finish)) = finish else { continue };
        if orders(&g.condition) && re(r"\b(?:f32|f64|float|double)\b|\d\.\d").search(clean, 0).is_some() {
            continue;
        }
        if norm(&test) != norm(&inverse) {
            continue;
        }
        let a = grp(slice(clean, opening + 1, after - 1), &arm, 1).unwrap_or(&[]);
        let f = grp(&clean[test_end..], &finish, 1).unwrap_or(&[]);
        if norm(a) != norm(f) {
            continue;
        }
        let text = cat(&[&cs("while ("), &test, &cs(") {"), slice(source, body_open + 1, body_end - 1), &cs("}")]);
        result.push((g.start, test_end + 1, text));
    }
    result
}

fn has_goto_or_label(text: &[char], tail_not_colon: bool) -> bool {
    let label = if tail_not_colon { r"^\s*(?!case\b|default\b)\w+\s*:(?!:)" } else { r"^\s*(?!case\b|default\b)\w+\s*:" };
    re(r"\bgoto\b").search(text, 0).is_some() || re_m(label).search(text, 0).is_some()
}

fn early_returns(source: &[char], part: &View, stop: usize) -> Vec<Rewrite> {
    let clean = &part.clean;
    let mut result = vec![];
    for g in guards(part) {
        let (opening, after) = (g.opening, g.after);
        let inverse = exact(&g.condition);
        let arm_src = slice(clean, opening + 1, after - 1);
        let arm = fullmatch(&[&cs(r"(.*?)\breturn\s*;\s*")], DOTALL, arm_src);
        let rest = slice(clean, after, stop);
        let (Some(inverse), Some(arm)) = (inverse, arm) else { continue };
        let arm1 = grp(arm_src, &arm, 1).unwrap();
        if strip(rest).is_empty() || re(r"\s*else\b").match_at(rest, 0).is_some() {
            continue;
        }
        if !last_return_stands_alone(arm_src) || re(r"\breturn\b").search(arm1, 0).is_some() || has_goto_or_label(&cat(&[rest, arm1]), false) {
            continue;
        }
        let arm_text = super::wave3_m_util::rstrip(slice(source, opening + 1, opening + 1 + arm1.len()));
        let mut body = super::wave3_m_util::rstrip(slice(source, after, stop)).to_vec();
        body.push('\n');
        let mut indented = vec![];
        let mut last = 0;
        for m in re_m(r"^(?=[ \t]*\S)").find_all(&body) {
            let p = m[0].unwrap();
            indented.extend_from_slice(&body[last..p]);
            indented.extend(cs("    "));
            last = p;
        }
        indented.extend_from_slice(&body[last..]);
        let mut text = cat(&[&cs("if ("), &inverse, &cs(") {"), &indented, &cs("    }")]);
        if !strip(arm_text).is_empty() {
            text.extend(cat(&[&cs(" else {"), arm_text, &cs("\n    }")]));
        }
        text.push('\n');
        result.push((g.start, stop, text));
    }
    result
}

fn value_returns(source: &[char], part: &View, stop: usize) -> Vec<Rewrite> {
    let clean = &part.clean;
    let mut result = vec![];
    for g in guards(part) {
        let (opening, after) = (g.opening, g.after);
        let inverse = exact(&g.condition);
        let tail_src = slice(clean, after, stop);
        let tail = fm(r"\s*return\s+([^;{}]+?)\s*;\s*", tail_src);
        let arm = slice(clean, opening + 1, after - 1);
        let (Some(inverse), Some(tail)) = (inverse, tail) else { continue };
        if re(r"\breturn\b[^;{}]*;\s*$").search(arm, 0).is_none() || !last_return_stands_alone(arm) || re(r"\bgoto\b").search(arm, 0).is_some() {
            continue;
        }
        let raw = slice(source, opening + 1, after - 1);
        let trimmed = {
            let (mut a, mut b) = (0, raw.len());
            while a < b && raw[a] == '\n' { a += 1; }
            while b > a && raw[b - 1] == '\n' { b -= 1; }
            &raw[a..b]
        };
        let lines: Vec<Text> = splitlines(trimmed)
            .into_iter()
            .map(|l| if l.starts_with(&cs("    ")) { l[4..].to_vec() } else { l.to_vec() })
            .collect();
        let body = super::wave3_m_util::rstrip(&lines.join(&'\n')).to_vec();
        let (vs, ve) = (tail[2].unwrap(), tail[3].unwrap());
        let value = slice(source, after + vs, after + ve);
        if re_m(r"^\s*#").search(value, 0).is_some() {
            continue;
        }
        let text = cat(&[&cs("if ("), &inverse, &cs(") {\n        return "), value, &cs(";\n    }\n"), &body, &cs("\n")]);
        result.push((g.start, stop, text));
    }
    result
}

fn return_type(part: &View) -> Option<Text> {
    let head = &part.clean[..part.opening];
    // re.sub(r'(?m)^[ \t]*#.*$', '', head)
    let mut stripped = vec![];
    let mut last = 0;
    for m in re_m(r"^[ \t]*#.*$").find_all(head) {
        stripped.extend_from_slice(&head[last..m[0].unwrap()]);
        last = m[1].unwrap();
    }
    stripped.extend_from_slice(&head[last..]);
    let head = stripped;
    let rf = |c: char| rfind_char(&head, c, head.len());
    let comment = (0..head.len().saturating_sub(1)).rev().find(|&i| head[i] == '*' && head[i + 1] == '/').map_or(-1, |i| i as isize);
    let cut = rf(';').max(rf('}')).max(if comment >= 0 { comment + 1 } else { -1 });
    let head = &head[(cut + 1) as usize..];
    let found = fullmatch(&[&cs(r"\s*((?:\w+\s+)*?\w+[\s*]*?)\s*\b\w+\s*\([^()]*\)\s*")], DOTALL, head)?;
    let k0 = &head[found[2].unwrap()..found[3].unwrap()];
    let mut kind = vec![];
    let mut last = 0;
    for m in re(r"\b(?:static|inline|extern|__inline__|__inline)\b").find_all(k0) {
        kind.extend_from_slice(&k0[last..m[0].unwrap()]);
        last = m[1].unwrap();
    }
    kind.extend_from_slice(&k0[last..]);
    let stars = kind.iter().filter(|&&c| c == '*').count();
    let spaced: Text = kind.iter().map(|&c| if c == '*' { ' ' } else { c }).collect();
    let kind = norm(&spaced);
    if kind.is_empty() || (kind == cs("void") && stars == 0) {
        return None;
    }
    let mut out = kind;
    if stars > 0 {
        out.push(' ');
        out.extend(std::iter::repeat('*').take(stars));
    } else {
        out.push(' ');
    }
    Some(out)
}

fn fresh(clean: &[char]) -> Text {
    let (mut name, mut n) = (cs("ret"), 1);
    while re(&format!(r"\b{}\b", st(&name))).search(clean, 0).is_some() {
        n += 1;
        name = cs(&format!("ret{n}"));
    }
    name
}

fn assigning(text: &[char], local: &[char], value: &[char], deeper: bool) -> Text {
    let (mut a, mut b) = (0, text.len());
    while a < b && text[a] == '\n' { a += 1; }
    while b > a && text[b - 1] == '\n' { b -= 1; }
    let mut lines: Vec<Text> = splitlines(&text[a..b]).into_iter().map(|l| l.to_vec()).collect();
    if deeper {
        lines = lines.into_iter().map(|l| if strip(&l).is_empty() { l } else { cat(&[&cs("    "), &l]) }).collect();
    }
    let kept: Vec<Text> = lines.into_iter().filter(|l| !strip(l).is_empty()).collect();
    let body = super::wave3_m_util::rstrip(&kept.join(&'\n')).to_vec();
    let mut out = if body.is_empty() { vec![] } else { cat(&[&body, &cs("\n")]) };
    out.extend(cat(&[&cs("        "), local, &cs(" = "), value, &cs(";")]));
    out
}

fn single_exits(source: &[char], part: &View, stop: usize) -> Vec<Text> {
    let clean = &part.clean;
    let Some(kind) = return_type(part) else { return vec![] };
    let exits = crate::pyre::Regex::new(&cs(r"\breturn\s+([^;{}]+?)\s*;\s*$"), DOTALL).unwrap();
    let mut result = vec![];
    for g in guards(part) {
        let (opening, after) = (g.opening, g.after);
        let inverse = exact(&g.condition);
        let (arm, rest) = (slice(clean, opening + 1, after - 1), slice(clean, after, stop));
        let (arm_exit, rest_exit) = (exits.search(arm, 0), exits.search(rest, 0));
        let (Some(inverse), Some(arm_exit), Some(rest_exit)) = (inverse, arm_exit, rest_exit) else { continue };
        if re(r"\s*else\b").match_at(rest, 0).is_some() {
            continue;
        }
        if !last_return_stands_alone(arm) || !last_return_stands_alone(rest) {
            continue;
        }
        let both = cat(&[arm, rest]);
        if re(r"\breturn\b").find_all(&both).len() != 2 || has_goto_or_label(&both, true) {
            continue;
        }
        let local = fresh(clean);
        let then = assigning(
            slice(source, opening + 1, opening + 1 + arm_exit[0].unwrap()), &local,
            slice(source, opening + 1 + arm_exit[2].unwrap(), opening + 1 + arm_exit[3].unwrap()), false,
        );
        let other = assigning(
            slice(source, after, after + rest_exit[0].unwrap()), &local,
            slice(source, after + rest_exit[2].unwrap(), after + rest_exit[3].unwrap()), true,
        );
        let declaration: Edit = (part.opening + 1, part.opening + 1, cat(&[&cs("\n    "), &kind, &local, &cs(";")]));
        let cond = strip(&g.condition).to_vec();
        for (test, first, second) in [(&cond, &then, &other), (&inverse, &other, &then)] {
            let text = cat(&[&cs("if ("), test, &cs(") {\n"), first, &cs("\n    } else {\n"), second, &cs("\n    }\n    return "), &local, &cs(";\n")]);
            result.push(edit(source, &[declaration.clone(), (g.start, stop, text)]));
        }
    }
    result
}

/// `variants(source, name)`; `None`: see the module comment.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let mut result: Vec<Text> = vec![];
    let stop = match rfind_ch(&part.clean, '}', 0, part.end.min(part.clean.len())) {
        Some(s) => s,
        None => return None,
    };
    let sets: [Vec<Rewrite>; 3] = [entry_tests(source, &part), early_returns(source, &part, stop), value_returns(source, &part, stop)];
    for set in sets {
        for (start, stop, text) in set {
            result.push(edit(source, &[(start, stop, text)]));
        }
    }
    let singles = single_exits(source, &part, stop);
    let mut out: Vec<(Text, Text)> = result.into_iter().take(4).map(|t| (cs(FAMILY), t)).collect();
    out.extend(singles.into_iter().take(4).map(|t| (cs(FAMILY), t)));
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "guard_shape_repairs.opposite" => Some(opt(opposite(&text(a[0])), |t| s(&t))),
        "guard_shape_repairs.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}
#[allow(dead_code)]
fn _unused() { let _ = lstrip; }

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f")).unwrap().into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn an_ordered_guard_is_turned_with_a_not() {
        let found = kids("void f(f32 a) {\n    if (a < 0) {\n        g();\n        return;\n    }\n    h();\n}\n");
        assert!(found.iter().any(|t| t.contains("if (!(a < 0)) {")), "{found:?}");
    }

    #[test]
    fn a_return_under_an_if_is_not_the_arm_s_exit() {
        assert!(kids("void f(s32 a) {\n    if (a) {\n        if (g()) return;\n    }\n    h();\n}\n").is_empty());
        assert!(kids("s32 f(s32 a) {\n    if (a) {\n        if (g()) return 2;\n    }\n    return 1;\n}\n").is_empty());
    }
}
