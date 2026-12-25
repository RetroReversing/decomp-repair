//! assignment_use_repairs.py: an assignment m2c wrote where the value was first available, written where it is first used.
use super::csource::{blank, find, strip, sub};
use super::pattern_repairs::{close, finditer, re, re_m};
use super::cs;

const FAMILY: &str = "assignment_at_use";
const IDENT: &str = r"[A-Za-z_]\w*";
type S = Vec<char>;

fn assigned(name: &[char], text: &[char]) -> bool {
    let n: String = name.iter().collect();
    re(&format!(
        r"(?<![\w.>]){n}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{n}\b|\b{n}\s*(?:\+\+|--)|(?&)\s*{n}\b"
    ))
    .search(text, 0)
    .is_some()
}

fn word(name: &str) -> crate::pyre::Regex {
    re(&format!(r"\b{name}\b"))
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(S, S)> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let hi = span.1.min(clean.len());
    let opening = clean[span.0.min(hi)..hi].iter().position(|&c| c == '{').map(|p| p + span.0);
    let end = match opening {
        Some(o) => close(&clean, o, '{', '}'),
        None => None,
    };
    let (Some(opening), Some(end)) = (opening, end) else { return vec![] };
    let body = &clean[opening..end];
    let declared: Vec<S> = finditer(&re_m(&format!(r"^[ \t]*(?:register\s+)?(?:[\w ]+?)[\s*]+({IDENT})\s*;")), body, 0, usize::MAX)
        .iter()
        .map(|m| body[m[2].unwrap()..m[3].unwrap()].to_vec())
        .collect();
    let assign = re_m(&format!(r"^([ \t]*)({IDENT})\s*=(?!=)\s*([^;{{}}]+);[ \t]*\n"));
    let m2c = re(r"\bM2C_FIELD\s*\(");
    let call = re(&format!(r"{IDENT}\s*\("));
    let lines = re_m(r"^([ \t]*)([^\n]*)\n");
    let flow = re(r"\b(?:goto|return|case|default)\b|^\w+:");
    let hex = re(r"\b0[xX][0-9a-fA-F]+\b");
    let ident = re(&format!(r"(?<![\w.>]){IDENT}"));
    let mut result: Vec<(S, S)> = vec![];
    for hit in finditer(&assign, &clean, opening + 1, end) {
        let g = |k: usize| clean[hit[2 * k].unwrap()..hit[2 * k + 1].unwrap()].to_vec();
        let (indent, var, value) = (g(1), g(2), g(3));
        let vs: String = var.iter().collect();
        if !declared.contains(&var)
            || call.search(&sub(&m2c, &value, &cs("(")), 0).is_some()
            || word(&vs).search(&value, 0).is_some()
        {
            continue;
        }
        let line_start = hit[1].unwrap();
        let region = &clean[line_start..end];
        let mut used: Option<(usize, usize)> = None;
        for line in finditer(&lines, region, 0, usize::MAX) {
            let li = &region[line[2].unwrap()..line[3].unwrap()];
            let text = &region[line[4].unwrap()..line[5].unwrap()];
            if strip(text).is_empty() {
                continue;
            }
            let lstripped = &text[text.iter().position(|&c| !crate::scan::py_isspace(c)).unwrap_or(text.len())..];
            if li.len() < indent.len() || lstripped.first() == Some(&'}') {
                break;
            }
            if word(&vs).search(text, 0).is_some() {
                if li.len() == indent.len() {
                    used = Some((line_start + line[0].unwrap(), line_start + line[1].unwrap()));
                }
                break;
            }
            if li.len() != indent.len() || flow.search(text, 0).is_some() {
                used = None;
                break;
            }
        }
        let Some(used) = used else { continue };
        let between = &clean[hit[1].unwrap()..used.0];
        let stripped = sub(&hex, &value, &[]);
        let mut names: Vec<S> = vec![];
        for m in finditer(&ident, &stripped, 0, usize::MAX) {
            let n = stripped[m[0].unwrap()..m[1].unwrap()].to_vec();
            if n != cs("char") && n != cs("s32") && !names.contains(&n) {
                names.push(n);
            }
        }
        if !names.contains(&var) {
            names.push(var.clone());
        }
        if names.iter().any(|n| assigned(n, between)) {
            continue;
        }
        let statement = &source[hit[0].unwrap()..hit[1].unwrap()];
        if !strip(between).is_empty() {
            let mut moved: S = source[..hit[0].unwrap()].to_vec();
            moved.extend_from_slice(&source[hit[1].unwrap()..used.0]);
            moved.extend_from_slice(statement);
            moved.extend_from_slice(&source[used.0..]);
            result.push((cs(FAMILY), moved));
        }
        let line = &clean[used.0..used.1];
        // a loop's head runs the assignment again on every pass, and a `for` that sets the variable itself wants no other value
        let first = re(&format!(r"(?<![\w.>]){vs}\b(?!\s*=(?!=))"))
            .search(line, 0)
            .filter(|_| re(r"\s*(?:for|while)\b").match_at(line, 0).is_none());
        if let Some(f) = first {
            let at = used.0 + f[0].unwrap();
            let mut text: S = source[..hit[0].unwrap()].to_vec();
            text.extend_from_slice(&source[hit[1].unwrap()..at]);
            text.push('(');
            text.extend(&var);
            text.extend(cs(" = "));
            text.extend(strip(&value));
            text.push(')');
            text.extend_from_slice(&source[at + var.len()..]);
            result.push((cs(FAMILY), text));
        }
        if result.len() >= 6 {
            break;
        }
    }
    result.truncate(6);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "assignment_use_repairs.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_assignment_is_not_written_into_a_loops_head() {
        let children = |line: &str| -> Vec<String> {
            let source = format!("void f(s32 p) {{\n    s32 i;\n    s32 n;\n    i = 1;\n    n = 2;\n    {line}\n}}\n");
            variants(&cs(&source), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
        };
        assert!(children("g(i);").iter().any(|s| s.contains("g((i = 1));")));
        for line in ["for (i = 0; i < p; i++) g(p);", "for (; i < p; i++) g(p);", "while (i < p) i++;"] {
            assert!(children(line).iter().all(|s| !s.contains("(i = 1)")), "{line}");
            assert!(children(line).iter().any(|s| s.contains("    n = 2;\n    i = 1;\n")), "{line}");
        }
    }
}
