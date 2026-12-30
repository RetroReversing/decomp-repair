//! Rust-only repair: the statements around a one-statement `if`/`else` written whole in each arm.
//!
//! The compiler cross-jumps the common rest, and the test stays ahead of the first statement. An N64 palette load on SN
//! GCC 2.7.2: 8545 -> 737.
use super::integer_repair_support::view;
use super::mirror_local_drop::{unseen_local, unseen_value};
use super::pattern_repairs::{re, re_m};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "surrounding_run_into_arms",
    families: &["surrounding_run_into_arms"],
    needs: &["source", "name"],
    order: 213,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "surrounding_run_into_arms";

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let end = part.end.min(part.clean.len());
    let body = &part.clean[part.opening..end];
    let text = |a: usize, b: usize| source[part.opening + a..part.opening + b].iter().collect::<String>();
    let shape = re_m(r"^([ \t]*)if \([^\n]*\) \{\n([ \t]+[^\n{}]+;\n)\1\} else \{\n([ \t]+[^\n{}]+;\n)\1\}\n");
    let mut out: Vec<(Text, Text)> = vec![];
    for m in shape.find_all(body).iter().take(4) {
        let indent = text(m[2].unwrap(), m[3].unwrap());
        let plain = |line: &str| {
            line.strip_prefix(&indent).is_some_and(|l| !l.starts_with([' ', '\t', '}']) && !l.contains('{') && l.ends_with(';') && !l.starts_with("return") && !l.starts_with("break"))
        };
        // starts of the plain statements above, nearest first
        // a statement that sets what the test reads must stay ahead of it
        let test = re(r"[A-Za-z_]\w*");
        let condition = text(m[0].unwrap(), m[4].unwrap()).chars().collect::<Text>();
        let tested: Vec<String> = test.find_all(&condition).iter().map(|h| condition[h[0].unwrap()..h[1].unwrap()].iter().collect()).collect();
        let writes = |line: &str| {
            let line: Text = line.chars().collect();
            let Some(op) = re(r"(?<![=!<>])(?:[-+*/%&|^]|<<|>>)?=(?!=)|\+\+|--|\(\s*&").search(&line, 0) else { return false };
            let (start, stop) = (op[0].unwrap(), op[1].unwrap());
            let target = if start == 0 || line[start] == '(' { &line[stop..] } else { &line[..start] };
            test.find_all(target).iter().any(|h| tested.contains(&target[h[0].unwrap()..h[1].unwrap()].iter().collect()))
        };
        // a statement moved into the arms runs after the test: not past a call the test makes, and a call not past a
        // test that reads memory
        let spelled: String = condition.iter().collect();
        let test_line = spelled.split(" {").next().unwrap_or("");
        let inside = test_line.trim_start().strip_prefix("if").unwrap_or(test_line);
        let calls = |line: &str| {
            let line: Text = line.chars().collect();
            re(r"(?<!\w)(?!(?:M2C_FIELD|M2C_BITWISE|sizeof|if)\b)[A-Za-z_]\w*\s*\(").search(&line, 0).is_some()
        };
        let test_calls = calls(inside);
        let test_reads = ["M2C_FIELD", "->", "D_"].iter().any(|p| inside.contains(p));
        // a local nothing can see, set from such values, may cross a call the test makes, when the test sets nothing
        let sets = re(r"(?<![=!<>])=(?!=)|<<=|>>=|\+\+|--").search(&inside.chars().collect::<Text>(), 0).is_some();
        let private = |line: &str| {
            let line: Text = line.trim().chars().collect();
            let Some(a) = re(r"([A-Za-z_]\w*)\s*=(?!=)").match_at(&line, 0) else { return false };
            !sets && unseen_local(&part, &line[a[2].unwrap()..a[3].unwrap()]) && unseen_value(&part, &line[a[1].unwrap()..])
        };
        let mut above = vec![];
        let mut at = m[0].unwrap();
        while at > 1 && above.len() < 8 {
            let start = body[..at - 1].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
            if !plain(&text(start, at - 1)) || writes(&text(start, at - 1)) || test_reads && calls(&text(start, at - 1))
                || test_calls && !private(&text(start, at - 1))
            {
                break;
            }
            above.push(start);
            at = start;
        }
        let mut below = vec![m[1].unwrap()];
        let mut at = m[1].unwrap();
        while below.len() < 3 {
            let Some(stop) = body[at..].iter().position(|&c| c == '\n').map(|p| at + p) else { break };
            if !plain(&text(at, stop)) {
                break;
            }
            at = stop + 1;
            below.push(at);
        }
        let deeper = |block: String| block.lines().map(|l| format!("    {l}\n")).collect::<String>();
        for &start in above.iter().rev() {
            for &stop in &below {
                let before = deeper(text(start, m[0].unwrap()));
                let after = deeper(text(m[1].unwrap(), stop));
                let first = text(m[0].unwrap(), m[4].unwrap());
                let otherwise = text(m[5].unwrap(), m[6].unwrap());
                let block = format!("{first}{before}{}{after}{otherwise}{before}{}{after}{indent}}}\n", text(m[4].unwrap(), m[5].unwrap()), text(m[6].unwrap(), m[7].unwrap()));
                let mut child = source.to_vec();
                child.splice(part.opening + start..part.opening + stop, block.chars());
                out.push((cs(FAMILY), child));
            }
        }
    }
    out.truncate(32);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "surrounding_run_into_arms.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_run_goes_into_both_arms() {
        let out = variants(&cs("void f(void) {\n    a();\n    if (x) {\n        b(1);\n    } else {\n        b(2);\n    }\n    c();\n}\n"), &cs("f"));
        assert!(out.iter().any(|(_, t)| t.iter().collect::<String>() == "void f(void) {\n    if (x) {\n        a();\n        b(1);\n        c();\n    } else {\n        a();\n        b(2);\n        c();\n    }\n}\n"), "{}", out.len());
    }

    #[test]
    fn a_value_the_test_reads_stays_ahead_of_it() {
        let out = variants(&cs("void f(void) {\n    p = q + 1;\n    a();\n    if (p[0] & 1) {\n        b(1);\n    } else {\n        b(2);\n    }\n}\n"), &cs("f"));
        assert!(out.iter().all(|(_, t)| t.iter().collect::<String>().contains("p = q + 1;\n    if (")), "{}", out.len());
        assert!(!out.is_empty());
    }
    #[test]
    fn nothing_crosses_a_call_in_the_test_or_a_call_crosses_a_read() {
        let moved = |above: &str, test: &str| {
            let src = format!("void f(void) {{\n    {above}\n    if ({test}) {{\n        b(1);\n    }} else {{\n        b(2);\n    }}\n}}\n");
            variants(&cs(&src), &cs("f")).iter().any(|(_, t)| !t.iter().collect::<String>().contains(&format!("    {above}\n    if (")))
        };
        assert!(moved("*p = 0;", "x"));
        assert!(!moved("*p = 0;", "(g() << 0x18) != 0"));
        assert!(!moved("a();", "D_1 != 0"));
    }
    #[test]
    fn a_private_local_crosses_a_call_in_the_test() {
        let moved = |more: &str| {
            let src = format!("void f(s32 a) {{\n    s32 v;\n\n    v = a;\n    if (g()) {{\n        b(v);\n    }} else {{\n        b({more});\n    }}\n}}\n");
            variants(&cs(&src), &cs("f")).len()
        };
        assert!(moved("2") > 0);
        assert_eq!(moved("&v"), 0);
    }
}
