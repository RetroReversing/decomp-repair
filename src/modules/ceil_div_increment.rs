//! A rounded-up quotient written in one statement, `n = a / b + (a % b != 0);`, spelled as the
//! quotient and a guarded increment, `n = a / b; if (a % b != 0) { n++; }`, and back.
//!
//! GCC 2.7.2's jump pass turns the guarded increment into the same `sltu; addu` as the one-line
//! sum (`mfhi; sltu $v0, $zero, $v0; addu $s7, $s7, $v0`), so the instructions agree, but the
//! variable gets two more references (the `++` reads and writes it). global.c ranks pseudos by
//! `floor_log2(refs) * refs / live length`, so the count rises from 7 to 9 references and takes a
//! saved register ahead of a loop invariant. A 740-instruction texture-rectangle builder (KMC GCC
//! 2.7.2 -O2) went 4495 -> 1185 with this spelling alone: the chunk count moved from a spill slot
//! to `$s7`, and the row-size spill took its place, as in the target.

use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "ceil_div_increment",
    families: &["ceil_div_increment"],
    needs: &["source", "name"],
    order: 180,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "ceil_div_increment";
const LIMIT: usize = 8;

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// A side-effect-free operand: an identifier, a member chain (`p->n`, `s.n`) or a number.
fn operand(s: &str) -> bool {
    let s = s.trim();
    !s.is_empty()
        && s.chars().next().is_some_and(|c| is_ident(c))
        && s.chars().all(|c| is_ident(c) || c == '.' || c == '-' || c == '>')
        && !s.contains("--")
        && s.split("->").all(|p| !p.is_empty())
}

fn ident(s: &str) -> bool {
    let s = s.trim();
    !s.is_empty() && s.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_') && s.chars().all(is_ident)
}

/// `a % b` (optionally in parentheses), compared with zero: `!= 0` or `> 0`, or bare.
fn remainder_test(s: &str) -> Option<(String, String)> {
    let mut t = s.trim();
    for suffix in ["!= 0", "> 0"] {
        if let Some(rest) = t.strip_suffix(suffix) {
            t = rest.trim_end();
            break;
        }
    }
    if t.starts_with('(') && t.ends_with(')') {
        t = t[1..t.len() - 1].trim();
    }
    let (a, b) = t.split_once('%')?;
    (operand(a) && operand(b)).then(|| (a.trim().to_string(), b.trim().to_string()))
}

/// `x = a / b + (a % b != 0);` -> the parts.
fn one_line(stmt: &str) -> Option<(String, String, String)> {
    let body = stmt.trim().strip_suffix(';')?;
    let (lhs, rhs) = body.split_once('=')?;
    if !ident(lhs) || rhs.starts_with('=') {
        return None;
    }
    let (quot, rest) = rhs.split_once('+')?;
    let (a, b) = quot.split_once('/')?;
    if !operand(a) || !operand(b) {
        return None;
    }
    let rest = rest.trim();
    let inner = rest.strip_prefix('(')?.strip_suffix(')')?;
    let (ra, rb) = remainder_test(inner)?;
    (ra == a.trim() && rb == b.trim()).then(|| (lhs.trim().to_string(), a.trim().to_string(), b.trim().to_string()))
}

/// One child per statement that has the other spelling.
pub fn variants(source: &[char], _name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let text: String = source.iter().collect();
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < lines.len() && out.len() < LIMIT {
        let line = lines[i];
        let indent: String = line.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
        let eol = if line.ends_with('\n') { "\n" } else { "" };
        if let Some((x, a, b)) = one_line(line) {
            let mut next: String = lines[..i].concat();
            next.push_str(&format!(
                "{indent}{x} = {a} / {b};\n{indent}if ({a} % {b} != 0) {{\n{indent}    {x}++;\n{indent}}}{eol}"
            ));
            next.push_str(&lines[i + 1..].concat());
            out.push((cs(FAMILY), next.chars().collect()));
        } else if i + 1 < lines.len() {
            // `x = a / b;` then `if (a % b != 0) {` `x++;` `}` (or `x += 1;`, or no braces)
            let first = line.trim();
            let parts = first.strip_suffix(';').and_then(|body| {
                let (lhs, rhs) = body.split_once('=')?;
                let (a, b) = rhs.split_once('/')?;
                (ident(lhs) && !rhs.starts_with('=') && operand(a) && operand(b))
                    .then(|| (lhs.trim().to_string(), a.trim().to_string(), b.trim().to_string()))
            });
            if let Some((x, a, b)) = parts {
                let cond = lines[i + 1].trim();
                let test = cond.strip_prefix("if (").and_then(|c| {
                    let (c, tail) = c.rsplit_once(')')?;
                    Some((c.to_string(), tail.trim().to_string()))
                });
                if let Some((c, tail)) = test {
                    let incs = [format!("{x}++;"), format!("++{x};"), format!("{x} += 1;")];
                    let same = remainder_test(&c).is_some_and(|(ra, rb)| ra == a && rb == b);
                    let mut end = None;
                    if same && tail == "{" && i + 3 < lines.len() + 1 {
                        if lines.get(i + 2).is_some_and(|l| incs.iter().any(|s| l.trim() == s))
                            && lines.get(i + 3).is_some_and(|l| l.trim() == "}")
                        {
                            end = Some(i + 4);
                        }
                    } else if same && incs.iter().any(|s| tail == *s) {
                        end = Some(i + 2);
                    } else if same && tail.is_empty() && lines.get(i + 2).is_some_and(|l| incs.iter().any(|s| l.trim() == s)) {
                        end = Some(i + 3);
                    }
                    if let Some(end) = end {
                        let last = lines[end - 1];
                        let eol = if last.ends_with('\n') { "\n" } else { "" };
                        let mut next: String = lines[..i].concat();
                        next.push_str(&format!("{indent}{x} = {a} / {b} + ({a} % {b} != 0);{eol}"));
                        next.push_str(&lines[end..].concat());
                        out.push((cs(FAMILY), next.chars().collect()));
                    }
                }
            }
        }
        i += 1;
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ceil_div_increment.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn one_line_becomes_guarded_increment() {
        let out = run("void f(s32 h, s32 rows) {\n    s32 n;\n\n    if (h > 8) {\n        n = h / rows + (h % rows != 0);\n    }\n    g(n);\n}\n");
        assert_eq!(
            out,
            vec!["void f(s32 h, s32 rows) {\n    s32 n;\n\n    if (h > 8) {\n        n = h / rows;\n        if (h % rows != 0) {\n            n++;\n        }\n    }\n    g(n);\n}\n"]
        );
    }

    #[test]
    fn guarded_increment_becomes_one_line() {
        let src = "void f(s32 h, s32 rows) {\n    s32 n;\n\n    n = h / rows;\n    if (h % rows != 0) {\n        n++;\n    }\n    g(n);\n}\n";
        assert_eq!(run(src), vec!["void f(s32 h, s32 rows) {\n    s32 n;\n\n    n = h / rows + (h % rows != 0);\n    g(n);\n}\n"]);
        let src = "void f(s32 h, s32 rows) {\n    s32 n;\n\n    n = h / rows;\n    if (h % rows) n += 1;\n    g(n);\n}\n";
        assert_eq!(run(src), vec!["void f(s32 h, s32 rows) {\n    s32 n;\n\n    n = h / rows + (h % rows != 0);\n    g(n);\n}\n"]);
    }

    #[test]
    fn round_trip() {
        let src = "void f(Obj *p, s32 b) {\n    s32 n;\n\n    n = p->h / b + ((p->h % b) != 0);\n    g(n);\n}\n";
        let once = run(src);
        assert_eq!(once.len(), 1);
        assert!(once[0].contains("n = p->h / b;\n    if (p->h % b != 0) {\n        n++;\n    }\n"));
        assert_eq!(run(&once[0]), vec!["void f(Obj *p, s32 b) {\n    s32 n;\n\n    n = p->h / b + (p->h % b != 0);\n    g(n);\n}\n"]);
    }

    #[test]
    fn leaves_other_shapes_alone() {
        assert!(run("void f(s32 a, s32 b, s32 c) {\n    n = a / b + (c % b != 0);\n    n = a / b + (a % c != 0);\n    n = g() / b + (g() % b != 0);\n    n = a / b;\n    if (a % b != 0) {\n        m++;\n    }\n    n == a / b + (a % b != 0);\n}\n").is_empty());
    }

    #[test]
    fn dispatch_answers_its_name() {
        assert!(dispatch("ceil_div_increment.variants", &["void f(s32 a, s32 b) { s32 n; n = a / b + (a % b != 0); }", "f"]).is_some());
        assert!(dispatch("other.variants", &["", ""]).is_none());
    }
}
