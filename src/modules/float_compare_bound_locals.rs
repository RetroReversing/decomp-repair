//! float_compare_bound_locals: the bounds an overlap test compares (`cx - r`, `ex + 25.6f`) become locals of their
//! own, each set right after the statement that gives its last input its value, before the chain of tests.
//!
//! A box-overlap test written `if (!(ex + 25.6f < cx - r) & !(cx + r < ex - 25.6f)) { if (...y...) { if (...z...) {`
//! makes KMC GCC 2.7.2 compute each bound inside its own test, after the loads of every axis. A game that computed all
//! twelve bounds first (`aminx = cx - r; amaxx = cx + r; ...`) keeps them in callee-saved float registers and
//! schedules each subtraction beside the load that feeds it: 2425 -> 0 on a 140-instruction debris-overlap loop. The
//! single hoists one at a time each made it worse (the permuter's `temporary_hoist` children); only the whole set,
//! placed after its inputs and with each subtraction before its addition, matches. A local already set from such a
//! sum (`top = cz + 25.6f;`) moves up beside the other bounds of its inputs.
//!
//! Children: bounds after their inputs with subtractions first, the same in the order the tests use them, and every
//! bound just before the first test.
use super::csource::find;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "float_compare_bound_locals",
    families: &["float_compare_bound_locals"],
    needs: &["source", "name"],
    order: 1441,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "float_compare_bound_locals";

fn indent(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

fn is_ident_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_'
}

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// A float literal such as `25.6f`, `1.0`, `3.f`.
fn float_literal(t: &str) -> bool {
    let body = t.strip_suffix('f').or_else(|| t.strip_suffix('F')).unwrap_or(t);
    body.contains('.') && !body.is_empty() && body.chars().all(|c| c.is_ascii_digit() || c == '.') && body.chars().filter(|&c| c == '.').count() == 1
}

/// The float locals the function declares (`f32 a, b;`, `float c;`).
fn float_locals(body: &[String]) -> Vec<String> {
    let mut out = vec![];
    for line in body {
        let t = line.trim();
        let rest = if let Some(r) = t.strip_prefix("f32 ") { r } else if let Some(r) = t.strip_prefix("float ") { r } else { continue };
        let Some(rest) = rest.strip_suffix(';') else { continue };
        for part in rest.split(',') {
            let name = part.trim();
            if !name.is_empty() && name.chars().next().is_some_and(is_ident_start) && name.chars().all(is_ident) {
                out.push(name.to_string());
            }
        }
    }
    out
}

/// An operand `a + b` / `a - b` of two float locals or a float local and a float literal: (text, inputs, minus).
fn bound_operand(t: &str, floats: &[String]) -> Option<(String, Vec<String>, bool)> {
    let mut t = t.trim();
    while t.starts_with('(') && t.ends_with(')') && balanced(&t[1..t.len() - 1]) {
        t = t[1..t.len() - 1].trim();
    }
    let at = t.find(|c| c == '+' || c == '-')?;
    if at == 0 {
        return None;
    }
    let (left, op, right) = (t[..at].trim(), &t[at..at + 1], t[at + 1..].trim());
    let mut inputs = vec![];
    for part in [left, right] {
        if floats.iter().any(|f| f == part) {
            inputs.push(part.to_string());
        } else if !float_literal(part) {
            return None;
        }
    }
    if inputs.is_empty() {
        return None;
    }
    Some((format!("{left} {op} {right}"), inputs, op == "-"))
}

fn balanced(t: &str) -> bool {
    let mut depth = 0i32;
    for c in t.chars() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth < 0 {
                    return false;
                }
            }
            _ => {}
        }
    }
    depth == 0
}

/// The condition of a one-line `if (COND) {`.
fn condition(line: &str) -> Option<&str> {
    let t = line.trim();
    let rest = t.strip_prefix("if (")?;
    let rest = rest.strip_suffix(") {")?;
    balanced(rest).then_some(rest)
}

/// Every operand of a `<`, `>`, `<=` or `>=` in the condition that is a bound: the text between the comparison and
/// the nearest enclosing parenthesis, `&`, `|` or `!`.
fn operands(cond: &str, floats: &[String]) -> Vec<(String, Vec<String>, bool)> {
    let chars: Vec<char> = cond.chars().collect();
    let mut found = vec![];
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if (c == '<' || c == '>') && chars.get(i + 1) != Some(&c) && (i == 0 || chars[i - 1] != c) {
            let op_end = if chars.get(i + 1) == Some(&'=') { i + 2 } else { i + 1 };
            // Left operand: walk back to an unmatched `(` or a logical operator at depth 0.
            let (mut j, mut depth) = (i, 0i32);
            while j > 0 {
                let d = chars[j - 1];
                if d == ')' {
                    depth += 1;
                } else if d == '(' {
                    if depth == 0 {
                        break;
                    }
                    depth -= 1;
                } else if depth == 0 && matches!(d, '&' | '|' | '!' | ',' | '?' | ':') {
                    break;
                }
                j -= 1;
            }
            let (mut k, mut depth) = (op_end, 0i32);
            while k < chars.len() {
                let d = chars[k];
                if d == '(' {
                    depth += 1;
                } else if d == ')' {
                    if depth == 0 {
                        break;
                    }
                    depth -= 1;
                } else if depth == 0 && matches!(d, '&' | '|' | ',' | '?' | ':') {
                    break;
                }
                k += 1;
            }
            for side in [&chars[j..i], &chars[op_end..k]] {
                let s: String = side.iter().collect();
                if let Some(op) = bound_operand(&s, floats) {
                    found.push(op);
                }
            }
            i = op_end;
            continue;
        }
        i += 1;
    }
    found
}

/// The local a statement `NAME = ...;` assigns, if any.
fn assigned(line: &str) -> Option<&str> {
    let t = line.trim();
    let end = t.find(|c: char| !is_ident(c))?;
    if end == 0 || !t.chars().next().is_some_and(is_ident_start) {
        return None;
    }
    let rest = t[end..].trim_start();
    (rest.starts_with('=') && !rest.starts_with("==")).then(|| &t[..end])
}

fn mentions(line: &str, name: &str) -> bool {
    let b = line.as_bytes();
    let mut from = 0;
    while let Some(at) = line[from..].find(name) {
        let s = from + at;
        let e = s + name.len();
        let before = s == 0 || !is_ident(b[s - 1] as char);
        let after = e >= b.len() || !is_ident(b[e] as char);
        if before && after {
            return true;
        }
        from = e;
    }
    false
}

#[derive(Clone, Copy, PartialEq)]
enum Place {
    AfterInputsMinusFirst,
    AfterInputs,
    BeforeTests,
}

fn rewrite(source: &[char], name: &[char], place: Place) -> Option<String> {
    let (start, end) = find(source, name)?;
    let text: String = source[start..end].iter().collect();
    let prefix: String = source[..start].iter().collect();
    let suffix: String = source[end..].iter().collect();
    let lines: Vec<String> = text.split('\n').map(str::to_string).collect();
    let open = lines.iter().position(|l| l.contains('{'))?;
    let floats = float_locals(&lines);
    if floats.is_empty() {
        return None;
    }
    // The first `if` whose condition (or a directly nested one's) compares a bound.
    for first in 0..lines.len() {
        let Some(cond) = condition(&lines[first]) else { continue };
        let mut chain = vec![first];
        let mut ops = operands(cond, &floats);
        let mut at = first;
        while let Some(next) = lines.get(at + 1) {
            match condition(next) {
                Some(c) if indent(next) > indent(&lines[at]) => {
                    ops.extend(operands(c, &floats));
                    chain.push(at + 1);
                    at += 1;
                }
                _ => break,
            }
        }
        let mut unique: Vec<(String, Vec<String>, bool)> = vec![];
        for op in ops {
            if !unique.iter().any(|u| u.0 == op.0) {
                unique.push(op);
            }
        }
        if unique.len() < 2 {
            continue;
        }
        let level = indent(&lines[first]);
        // The block the first test sits in: back to the line that opened it.
        let mut block = first;
        while block > open + 1 && (lines[block - 1].trim().is_empty() || indent(&lines[block - 1]) >= level) {
            block -= 1;
        }
        let pad = " ".repeat(level);
        // Existing `local = a +/- b;` statements of this block that only feed the tests: they move too.
        let mut moved: Vec<(usize, String, Vec<String>, bool)> = vec![];
        for i in block..first {
            if indent(&lines[i]) != level {
                continue;
            }
            let Some(local) = assigned(&lines[i]) else { continue };
            if !floats.iter().any(|f| f == local) {
                continue;
            }
            let rhs = lines[i].trim().split_once('=').map(|(_, r)| r.trim().trim_end_matches(';').to_string())?;
            if let Some((_, inputs, minus)) = bound_operand(&rhs, &floats) {
                moved.push((i, local.to_string(), inputs, minus));
            }
        }
        let anchor_of = |inputs: &[String], before: usize| -> Option<usize> {
            (block..before).rev().find(|&i| indent(&lines[i]) == level && assigned(&lines[i]).is_some_and(|a| inputs.iter().any(|x| x == a)))
        };
        // New locals' names.
        let mut names = vec![];
        let mut n = 0;
        while names.len() < unique.len() {
            let candidate = format!("bound{n}");
            n += 1;
            if !lines.iter().any(|l| mentions(l, &candidate)) {
                names.push(candidate);
            }
        }
        // Where each statement goes: (anchor line or None for before the tests, rank, text).
        let mut inserts: Vec<(Option<usize>, usize, String)> = vec![];
        let mut drop = vec![];
        for (k, (expr, inputs, minus)) in unique.iter().enumerate() {
            let anchor = if place == Place::BeforeTests { None } else { anchor_of(inputs, first) };
            let rank = if place == Place::AfterInputsMinusFirst { (!minus as usize) * 1000 + k } else { k };
            inserts.push((anchor, rank, format!("{pad}{} = {expr};", names[k])));
        }
        for (i, local, inputs, minus) in &moved {
            let anchor = anchor_of(inputs, *i);
            if place == Place::BeforeTests || anchor.is_none() {
                continue;
            }
            let a = anchor.unwrap();
            // Only when nothing between its new and old place reads or writes the local.
            if (a + 1..*i).any(|j| mentions(&lines[j], local)) {
                continue;
            }
            drop.push(*i);
            let rank = 5000 + if place == Place::AfterInputsMinusFirst { (!minus as usize) * 1000 } else { 0 } + i;
            inserts.push((Some(a), rank, lines[*i].clone()));
        }
        // Rewrite the tests.
        let mut out_lines = lines.clone();
        for &c in &chain {
            let mut line = out_lines[c].clone();
            for (k, (expr, _, _)) in unique.iter().enumerate() {
                line = replace_operand(&line, expr, &names[k]);
            }
            out_lines[c] = line;
        }
        let mut result = vec![];
        for (i, line) in out_lines.iter().enumerate() {
            if i == first {
                let mut here: Vec<&(Option<usize>, usize, String)> = inserts.iter().filter(|x| x.0.is_none()).collect();
                here.sort_by_key(|x| x.1);
                result.extend(here.iter().map(|x| x.2.clone()));
            }
            if !drop.contains(&i) {
                result.push(line.clone());
            }
            let mut here: Vec<&(Option<usize>, usize, String)> = inserts.iter().filter(|x| x.0 == Some(i)).collect();
            here.sort_by_key(|x| x.1);
            result.extend(here.iter().map(|x| x.2.clone()));
        }
        // Declare them after the opening brace.
        let decl_pad = lines.get(open + 1).map(|l| " ".repeat(indent(l))).filter(|p| !p.is_empty()).unwrap_or_else(|| "    ".to_string());
        result.insert(open + 1, format!("{decl_pad}f32 {};", names.join(", ")));
        let body = result.join("\n");
        if body == text {
            return None;
        }
        return Some(format!("{prefix}{body}{suffix}"));
    }
    None
}

/// Replace the operand `a op b` (with any spacing or one layer of parentheses) by the local's name.
fn replace_operand(line: &str, expr: &str, local: &str) -> String {
    let parts: Vec<&str> = expr.split(' ').collect();
    let (a, op, b) = (parts[0], parts[1], parts[2]);
    let mut out = line.to_string();
    for form in [format!("({a} {op} {b})"), format!("({a}{op}{b})"), format!("{a} {op} {b}"), format!("{a}{op}{b}")] {
        let mut from = 0;
        while let Some(at) = out[from..].find(&form) {
            let s = from + at;
            let e = s + form.len();
            let ob = out.as_bytes();
            let ok_before = s == 0 || !(is_ident(ob[s - 1] as char) || ob[s - 1] == b'.');
            let ok_after = e >= ob.len() || !(is_ident(ob[e] as char) || ob[e] == b'.');
            if ok_before && ok_after {
                out = format!("{}{}{}", &out[..s], local, &out[e..]);
                from = s + local.len();
            } else {
                from = e;
            }
        }
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    for place in [Place::AfterInputsMinusFirst, Place::AfterInputs, Place::BeforeTests] {
        if let Some(t) = rewrite(source, name, place) {
            let t = cs(&t);
            if !out.iter().any(|(_, o)| *o == t) {
                out.push((cs(FAMILY), t));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_compare_bound_locals.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BEFORE: &str = "void *f(void *e, f32 r0) {
    f32 r;
    f32 cx, cz;
    f32 ex, ez;
    f32 top;

    cx = *(f32 *)e;
    r = r0;
    cz = *(f32 *)((u8 *)e + 8);
    ex = *(f32 *)((u8 *)e + 0x68);
    ez = *(f32 *)((u8 *)e + 0x70);
    top = cz + 25.6f;
    if (!(ex + 25.6f < cx - r) & !(cx + r < ex - 25.6f)) {
        if (!(ez + 38.4f < cz - 102.4f) & !(top < ez)) {
            return e;
        }
    }
    return 0;
}
";

    fn child(i: usize) -> String {
        variants(&cs(BEFORE), &cs("f"))[i].1.iter().collect()
    }

    #[test]
    fn bounds_follow_their_inputs_subtraction_first() {
        let t = child(0);
        let want = "    r = r0;
    bound1 = cx - r;
    bound2 = cx + r;
    cz = *(f32 *)((u8 *)e + 8);
    bound5 = cz - 102.4f;
    top = cz + 25.6f;
    ex = *(f32 *)((u8 *)e + 0x68);
    bound3 = ex - 25.6f;
    bound0 = ex + 25.6f;
    ez = *(f32 *)((u8 *)e + 0x70);
    bound4 = ez + 38.4f;
    if (!(bound0 < bound1) & !(bound2 < bound3)) {
        if (!(bound4 < bound5) & !(top < ez)) {";
        assert!(t.contains(want), "{t}");
        assert!(t.contains("    f32 bound0, bound1, bound2, bound3, bound4, bound5;\n    f32 r;"), "{t}");
        assert_eq!(t.matches("top = cz + 25.6f;").count(), 1);
    }

    #[test]
    fn other_orders_and_before_the_tests() {
        let all = variants(&cs(BEFORE), &cs("f"));
        assert_eq!(all.len(), 3);
        let order: String = all[1].1.iter().collect();
        assert!(order.contains("    bound0 = ex + 25.6f;\n    bound3 = ex - 25.6f;"), "{order}");
        let before: String = all[2].1.iter().collect();
        assert!(before.contains("    top = cz + 25.6f;\n    bound0 = ex + 25.6f;\n    bound1 = cx - r;"), "{before}");
    }

    #[test]
    fn integer_or_single_tests_are_left_alone() {
        let src = "s32 g(s32 a, s32 b) {\n    s32 c;\n\n    c = a;\n    if (!(a + 1 < b - 2) & !(c < b)) {\n        return 1;\n    }\n    return 0;\n}\n";
        assert!(variants(&cs(src), &cs("g")).is_empty());
    }
}
