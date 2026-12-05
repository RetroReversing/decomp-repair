//! restart_flag_label_sink: a restart label above the flag a `while` tests
//! (`restart: again = 1; while (again) { again = 0; .. goto restart; .. }`), written with the label below the
//! flag's set and the set copied before each `goto` (`again = 1; restart: while (again) { .. again = 1; goto
//! restart; .. }`). The program is the same: every way into the loop sets the flag first.
//!
//! KMC GCC 2.7.2 -O1, an 884-instruction N64 collision sweep that restarts its entry scan after each push: the
//! target's `j` lands on `li t0, 1; sb t0, flag; lbu v0, flag; beqz v0, exit`, a set followed by a test it does
//! not fold. With the label above the set, every path reaching the `while` knows the flag is 1, so the entry test
//! is folded away and the loop's layout changes (6614 against 0). With the label below the set, the label is a
//! join the flag's value is not known at, the test stays, and the final jump pass cross-jumps the copies of
//! `again = 1;` in front of each `goto` into the one above the label (the target's shape). No family moved a label
//! past a statement or copied a set into the jumps to it.
use super::{cs, RustRepairMeta};

const FAMILY: &str = "restart_flag_label_sink";
const LIMIT: usize = 8;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 158,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn ident_at(s: &[char], at: usize) -> Option<(String, usize)> {
    if at >= s.len() || !(s[at].is_ascii_alphabetic() || s[at] == '_') {
        return None;
    }
    let mut end = at;
    while end < s.len() && is_ident_char(s[end]) {
        end += 1;
    }
    Some((s[at..end].iter().collect(), end))
}

fn skip_ws(s: &[char], mut at: usize) -> usize {
    while at < s.len() && s[at].is_whitespace() {
        at += 1;
    }
    at
}

fn line_start(s: &[char], at: usize) -> usize {
    s[..at].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1)
}

/// `(family, child)` for each `L: f = K; while (f)` whose label has at least one `goto L;`.
pub fn variants(source: &[char], _name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let text: String = source.iter().collect();
    let mut out = vec![];
    let mut at = 0;
    while at < source.len() && out.len() < LIMIT {
        // a label alone at the start of a line: `   name:`
        let ls = line_start(source, at);
        let first = skip_ws(source, ls);
        if first != at || source[ls..first].contains(&'\n') {
            at += 1;
            continue;
        }
        let Some((label, after)) = ident_at(source, at) else {
            at += 1;
            continue;
        };
        let colon = skip_ws(source, after);
        if source.get(colon) != Some(&':') || source.get(colon + 1) == Some(&':') || label == "default" {
            at = after.max(at + 1);
            continue;
        }
        // `flag = value;`
        let set_at = skip_ws(source, colon + 1);
        let Some((flag, flag_end)) = ident_at(source, set_at) else {
            at = after;
            continue;
        };
        let eq = skip_ws(source, flag_end);
        if source.get(eq) != Some(&'=') || source.get(eq + 1) == Some(&'=') {
            at = after;
            continue;
        }
        let Some(semi) = (eq..source.len()).find(|&i| source[i] == ';') else { break };
        let value: String = source[eq + 1..semi].iter().collect::<String>().trim().to_string();
        if value.is_empty() || value.contains(&flag) || value.contains('(') || value.contains('{') {
            at = after;
            continue;
        }
        // `while (flag)` next
        let w = skip_ws(source, semi + 1);
        let Some((kw, kw_end)) = ident_at(source, w) else {
            at = after;
            continue;
        };
        let open = skip_ws(source, kw_end);
        if kw != "while" || source.get(open) != Some(&'(') {
            at = after;
            continue;
        }
        let Some(shut) = (open..source.len()).find(|&i| source[i] == ')') else { break };
        let tested: String = source[open + 1..shut].iter().collect::<String>().split_whitespace().collect();
        if tested != flag && tested != format!("{flag}!=0") {
            at = after;
            continue;
        }
        let goto = format!("goto {label};");
        if !text.contains(&goto) {
            at = after;
            continue;
        }
        // child: `flag = value;` above the label; before every `goto label;` the same set
        let set_line = line_start(source, set_at);
        let while_line = line_start(source, w);
        if set_line <= line_start(source, at) || while_line <= semi {
            at = after;
            continue;
        }
        let set_indent: String = source[set_line..set_at].iter().collect();
        let label_line = line_start(source, at);
        let label_indent: String = source[label_line..at].iter().collect();
        let mut head: String = source[..label_line].iter().collect();
        head.push_str(&format!("{set_indent}{flag} = {value};\n{label_indent}{label}:\n"));
        let tail: String = source[while_line..].iter().collect();
        // copy the set before each goto, at the goto's own indentation
        let mut rebuilt = String::new();
        let mut rest = tail.as_str();
        while let Some(pos) = rest.find(&goto) {
            let before = &rest[..pos];
            let ok_boundary = pos == 0 || !rest[..pos].ends_with(|c: char| is_ident_char(c));
            let line_begin = before.rfind('\n').map_or(0, |p| p + 1);
            let indent = &before[line_begin..];
            rebuilt.push_str(before);
            if ok_boundary && indent.chars().all(char::is_whitespace) {
                rebuilt.push_str(&format!("{flag} = {value};\n{indent}{goto}"));
            } else {
                rebuilt.push_str(&goto);
            }
            rest = &rest[pos + goto.len()..];
        }
        rebuilt.push_str(rest);
        let child = format!("{head}{rebuilt}");
        if child != text {
            out.push((cs(FAMILY), cs(&child)));
        }
        at = after;
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "restart_flag_label_sink.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn sinks_the_label_and_copies_the_set() {
        let src = "void f(void) {\n    u8 again;\nrestart:\n    again = 1;\n    while (again) {\n        again = 0;\n        if (g()) {\n            h();\n            goto restart;\n        }\n    }\n}\n";
        let out = one(src);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0], "void f(void) {\n    u8 again;\n    again = 1;\nrestart:\n    while (again) {\n        again = 0;\n        if (g()) {\n            h();\n            again = 1;\n            goto restart;\n        }\n    }\n}\n");
    }

    #[test]
    fn needs_a_goto_and_the_tested_flag() {
        assert!(one("void f(void) {\nrestart:\n    again = 1;\n    while (again) {\n        again = 0;\n    }\n}\n").is_empty());
        assert!(one("void f(void) {\nrestart:\n    again = 1;\n    while (other) {\n        goto restart;\n    }\n}\n").is_empty());
        assert!(one("void f(void) {\nrestart:\n    again = g();\n    while (again) {\n        goto restart;\n    }\n}\n").is_empty());
    }
}
