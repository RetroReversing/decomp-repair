//! nested_test_switch.py: two tests of one value that m2c nested inside each other, written as the `switch` they came from.
//!
//! The first may compare with a local that an enclosing test fixes: GCC knows `s` is 1 where `s == 1` holds and reuses its
//! register for the constant, so m2c writes `if (s != 1) { .. } else { t = E; if (t != s) { if (t == 2) { b } } else { a } }`.
//! That is `case 1:` (a two-direction state machine, KMC GCC 2.7.2 -g: 1295 -> 225).
use super::integer_repair_support::{edit, view, IDENT, NUMBER};
use super::pattern_repairs::{close, group, re, rstrip, slice, span, Edit};
use super::wave3_m_util::{lstrip, strip};

type Text = Vec<char>;

const FAMILY: &str = "nested_test_switch";

/// `_own_breaks(text)`: a `break`/`continue` that is not inside a switch or loop of its own.
fn own_breaks(text: &[char]) -> bool {
    let do_re = re(r"\bdo$");
    let switch_re = re(r"\bswitch\s*\([^{}]*\)$");
    let loop_re = re(r"\b(?:for|while)\s*\([^{}]*\)$");
    for hit in re(r"\b(?:break|continue)\b").find_all(text) {
        let (s, e) = span(&hit, 0);
        let is_break = e - s == 5;
        let mut depth = 0;
        let mut inside = false;
        for pos in (0..s).rev() {
            if text[pos] == '}' {
                depth += 1;
            } else if text[pos] == '{' {
                if depth > 0 {
                    depth -= 1;
                    continue;
                }
                let head = rstrip(&text[..pos]);
                if do_re.search(head, 0).is_some()
                    || (is_break && switch_re.search(head, 0).is_some())
                    || loop_re.search(head, 0).is_some()
                {
                    inside = true;
                    break;
                }
            }
        }
        if !inside {
            return true;
        }
    }
    false
}

/// `_block(clean, at)`: `(opening, end)` of the block starting at or after whitespace from `at`.
fn block(clean: &[char], at: usize) -> Option<(usize, usize)> {
    let brace = re(r"\s*\{").match_at(clean, at)?;
    let opening = brace[1].unwrap() - 1;
    let end = close(clean, opening, '{', '}')?;
    Some((opening, end))
}

fn else_at(clean: &[char], at: usize) -> Option<usize> {
    re(r"\s*else\b").match_at(clean, at).map(|m| m[1].unwrap())
}

/// `_reindent(text, indent)`.
fn reindent(text: &[char], indent: &[char]) -> Text {
    let mut lines: Vec<Text> = text.split(|&c| c == '\n').map(|l| rstrip(l).to_vec()).collect();
    while lines.first().is_some_and(|l| strip(l).is_empty()) {
        lines.remove(0);
    }
    while lines.last().is_some_and(|l| strip(l).is_empty()) {
        lines.pop();
    }
    let width = lines
        .iter()
        .filter(|l| !strip(l).is_empty())
        .map(|l| l.len() - lstrip(l).len())
        .min()
        .unwrap_or(0);
    let mut out: Vec<Text> = vec![];
    for line in &lines {
        if strip(line).is_empty() {
            out.push(vec![]);
        } else {
            let mut t = indent.to_vec();
            t.extend_from_slice(&line[width.min(line.len())..]);
            out.push(t);
        }
    }
    out.join(&'\n')
}

/// The number `local` has at `at`: some block round it is the arm where a test found it equal, and sets it nowhere.
fn fixed(clean: &[char], from: usize, at: usize, local: &[char]) -> Option<Text> {
    let v: String = super::escape(local).iter().collect();
    let sets = re(&format!(r"\b{v}\s*(?:(?:[-+*/%&|^]|<<|>>)?=(?!=)|\+\+|--)|(?:\+\+|--|(?&))\s*{v}\b"));
    let equal = re(&format!(r"\bif\s*\(\s*{v}\s*==\s*({NUMBER})\s*\)\Z"));
    let other = re(&format!(r"\bif\s*\(\s*{v}\s*!=\s*({NUMBER})\s*\)\Z"));
    let last_else = re(r"\}\s*else\Z");
    let mut depth = 0;
    for pos in (from + 1..at).rev() {
        match clean[pos] {
            '}' => depth += 1,
            '{' if depth > 0 => depth -= 1,
            '{' => {
                let end = close(clean, pos, '{', '}')?;
                if sets.search(&clean[pos..end], 0).is_some() {
                    return None;
                }
                let head = rstrip(&clean[from..pos]);
                if let Some(m) = equal.search(head, 0) {
                    return Some(group(head, &m, 1).to_vec());
                }
                if let Some(m) = last_else.search(head, 0) {
                    // the `if` whose block ends at this `}`
                    let (mut k, mut inside) = (m[0].unwrap(), 0);
                    loop {
                        match head[k] {
                            '}' => inside += 1,
                            '{' => inside -= 1,
                            _ => {}
                        }
                        if inside == 0 {
                            break;
                        }
                        k = k.checked_sub(1)?;
                    }
                    let head = rstrip(&head[..k]);
                    if let Some(m) = other.search(head, 0) {
                        return Some(group(head, &m, 1).to_vec());
                    }
                }
            }
            _ => {}
        }
    }
    None
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let mut results = vec![];
    let mut every: Vec<Edit> = vec![];
    let whole = &clean[part.opening..part.end];
    for outer in re(&format!(r"\bif\s*\(\s*({IDENT})\s*!=\s*({NUMBER}|{IDENT})\s*\)")).find_all(whole) {
        let start = part.opening + outer[0].unwrap();
        let variable = group(whole, &outer, 1).to_vec();
        let mut first = group(whole, &outer, 2).to_vec();
        if !first[0].is_ascii_digit() && first[0] != '-' {
            let Some(value) = fixed(clean, part.opening, start, &first) else { continue };
            first = value;
        }
        let Some(then) = block(clean, part.opening + outer[1].unwrap()) else { continue };
        let Some(otherwise) = else_at(clean, then.1) else { continue };
        let Some(other) = block(clean, otherwise) else { continue };
        let inside = &clean[then.0 + 1..then.1 - 1];
        let v: String = super::escape(&variable).iter().collect();
        let Some(inner) = re(&format!(r"\bif\s*\(\s*{v}\s*(!=|==)\s*({NUMBER})\s*\)")).search(inside, 0) else { continue };
        let prefix = &inside[..inner[0].unwrap()];
        if prefix.contains(&'{')
            || prefix.contains(&'}')
            || re(r"\b(?:if|while|for|do|switch|goto|return|break|continue)\b").search(prefix, 0).is_some()
            || re(&format!(r"\b{v}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)")).search(prefix, 0).is_some()
        {
            continue;
        }
        let op = group(inside, &inner, 1);
        let inner_value = group(inside, &inner, 2).to_vec();
        if inner_value == first {
            continue;
        }
        let base = then.0 + 1;
        let Some(inner_then) = block(clean, base + inner[1].unwrap()) else { continue };
        let (second, tail);
        if op == ['!', '='] {
            if !strip(&clean[inner_then.0 + 1..inner_then.1 - 1]).is_empty() {
                continue;
            }
            let Some(inner_else) = else_at(clean, inner_then.1) else { continue };
            let Some(s) = block(clean, inner_else) else { continue };
            second = s;
            tail = s.1;
        } else {
            second = inner_then;
            tail = second.1;
            if else_at(clean, tail).is_some() {
                continue;
            }
        }
        if !strip(slice(clean, tail, then.1 - 1)).is_empty() {
            continue;
        }
        let first_body = &source[other.0 + 1..other.1 - 1];
        let second_body = &source[second.0 + 1..second.1 - 1];
        if own_breaks(&clean[other.0 + 1..other.1 - 1]) || own_breaks(&clean[second.0 + 1..second.1 - 1]) {
            continue;
        }
        let shared = strip(&source[base..base + inner[0].unwrap()]).to_vec();
        let line_start = source[..start].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let indent: Text = source[line_start..].iter().copied().take_while(|&c| c == ' ' || c == '\t').collect();
        let s = |t: &str| -> Text { t.chars().collect() };
        let ind: String = indent.iter().collect();
        let deeper: Text = s(&format!("{ind}    "));
        let mut lines: Vec<Text> = vec![
            [s("switch ("), variable.clone(), s(")")].concat(),
            s(&format!("{ind}{{")),
            [s(&format!("{ind}  case ")), first.clone(), s(":")].concat(),
            reindent(first_body, &deeper),
            s(&format!("{ind}    break;")),
            vec![],
            [s(&format!("{ind}  case ")), inner_value.clone(), s(":")].concat(),
        ];
        if !shared.is_empty() {
            lines.push(reindent(&shared, &deeper));
        }
        lines.push(reindent(second_body, &deeper));
        lines.push(s(&format!("{ind}    break;")));
        if !shared.is_empty() {
            lines.push(vec![]);
            lines.push(s(&format!("{ind}  default:")));
            lines.push(reindent(&shared, &deeper));
            lines.push(s(&format!("{ind}    break;")));
        }
        lines.push(s(&format!("{ind}}}")));
        let edits: Vec<Edit> = vec![(start, other.1, lines.join(&'\n'))];
        results.push((FAMILY.to_string(), edit(source, &edits)));
        // (a site inside one already taken goes with a later step)
        if every.last().is_none_or(|last| last.1 <= start) {
            every.extend(edits);
        }
    }
    // every site at once: a menu setter with 22 of them took 22 steps, each judging all the others again
    if every.len() > 1 {
        results.insert(0, (FAMILY.to_string(), edit(source, &every)));
    }
    results
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "nested_test_switch.variants" => {
            Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_function_with_many_sites_gets_one_child_with_all_of_them() {
        let site = |v: &str| format!("    if ({v} != 1) {{\n        if ({v} == 2) {{\n            f(0);\n        }}\n    }} else {{\n        f(1);\n    }}\n");
        let children = |body: String| {
            let source: Text = format!("void setter(void) {{\n{body}}}\n").chars().collect();
            let name: Text = "setter".chars().collect();
            variants(&source, &name).into_iter().map(|(_, t)| t.into_iter().collect::<String>()).collect::<Vec<_>>()
        };
        let out = children(site("gA") + &site("gB") + &site("gC"));
        assert_eq!(out.len(), 4);
        assert_eq!(out[0].matches("switch (").count(), 3);
        assert!(out[0].find("switch (gA)") < out[0].find("switch (gC)") && !out[0].contains("!= 1"));
        assert!(out[1..].iter().all(|c| c.matches("switch (").count() == 1));
        // one site has the one child it always had
        assert_eq!(children(site("gA")).len(), 1);
    }

    #[test]
    fn a_local_an_enclosing_test_fixes_is_its_case() {
        let children = |body: &str| {
            let source: Text = format!("void step(u8 *p) {{\n{body}}}\n").chars().collect();
            let name: Text = "step".chars().collect();
            variants(&source, &name).into_iter().map(|(_, t)| t.into_iter().collect::<String>()).collect::<Vec<_>>()
        };
        let inner = "        t = p[1];\n        if (t != s) {\n            if (t == 2) {\n                f(0);\n            }\n        } else {\n            f(1);\n        }\n";
        let out = children(&format!("    s = p[0];\n    if (s != 1) {{\n        f(3);\n    }} else {{\n{inner}    }}\n"));
        assert_eq!(out.len(), 1);
        let (one, two) = (out[0].find("case 1:").unwrap(), out[0].find("case 2:").unwrap());
        assert!(one < out[0].find("f(1)").unwrap() && out[0].find("f(1)").unwrap() < two && two < out[0].find("f(0)").unwrap(), "{}", out[0]);
        assert_eq!(children(&format!("    s = p[0];\n    if (s == 1) {{\n{inner}    }}\n")).len(), 1);
        // the other arm, a local set again, one no test fixes
        assert!(children(&format!("    s = p[0];\n    if (s != 1) {{\n{inner}    }}\n")).is_empty());
        assert!(children(&format!("    s = p[0];\n    if (s == 1) {{\n        s = p[2];\n{inner}    }}\n")).is_empty());
        assert!(children(&format!("    s = p[0];\n{inner}")).is_empty());
    }
}
