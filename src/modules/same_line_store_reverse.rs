//! Rust-only repair: a run of adjacent independent assignments joined onto one source line, in source order and in
//! reverse order.
//!
//! Hypothesis (IDO 7.1 -O2, measured on twelve functions, not read in the compiler): the scheduler keeps the order of
//! stores written on separate source lines but emits the stores of one line in reverse, while the registers that hold
//! their constants are still numbered in the order the source writes them. So a target that stores 0xA6 before 0x9C
//! but holds 0x9C's constant in the lower register (`li $t7,0x1E9; li $t8,1; sh $t8,0xA6; sh $t7,0x9C`) is
//! `p->x9C = 0x1E9; p->xA6 = 1;` on one line. Swapping the two lines swaps the registers too (score 20 -> 30), and
//! constant locals, chains and comma forms all miss it.
//!
//! The cases: an N64 IDO game's object initialisers (sixteen halfword and float stores through `arg0`, 18-25
//! instructions), stuck at 20 or 30 with only the store order wrong: joining two, three or four lines (reversed for
//! the 30s) was exact for all twelve.
//!
//! Children: for each run of 2-4 adjacent `LHS = RHS;` lines at one indent, the run joined in source order and, when
//! no right-hand side reads another statement's left-hand side (so the reversed program computes the same values),
//! joined in reverse order.
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "same_line_store_reverse",
    families: &["same_line_store_reverse"],
    needs: &["source", "name"],
    order: 180,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "same_line_store_reverse";
const MAX_RUN: usize = 4;
const MAX_CHILDREN: usize = 48;

/// `LHS = RHS;` on one line: (indent, lhs, rhs).
fn assignment(line: &str) -> Option<(String, String, String)> {
    let body = line.trim_end();
    let stmt = body.trim_start();
    let indent = body[..body.len() - stmt.len()].to_string();
    if indent.is_empty() {
        return None;
    }
    let stmt = stmt.strip_suffix(';')?;
    if stmt.contains(';') || stmt.contains('{') || stmt.contains('}') || stmt.contains("//") || stmt.contains("/*") {
        return None;
    }
    for kw in ["return", "if", "while", "for", "switch", "case", "goto", "do", "else"] {
        if stmt.starts_with(kw) && !stmt[kw.len()..].starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_') {
            return None;
        }
    }
    // the first `=` that is not part of `==`, `<=`, `>=`, `!=` or a compound operator
    let chars: Vec<char> = stmt.chars().collect();
    let mut depth = 0i32;
    for i in 0..chars.len() {
        match chars[i] {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '=' if depth == 0 => {
                let prev = if i > 0 { chars[i - 1] } else { ' ' };
                let next = chars.get(i + 1).copied().unwrap_or(' ');
                if next == '=' || "=<>!+-*/%&|^".contains(prev) {
                    return None;
                }
                let lhs: String = chars[..i].iter().collect();
                let rhs: String = chars[i + 1..].iter().collect();
                let (lhs, rhs) = (lhs.trim().to_string(), rhs.trim().to_string());
                if lhs.is_empty() || rhs.is_empty() || rhs.contains('=') || rhs.contains("++") || rhs.contains("--") {
                    return None;
                }
                return Some((indent, lhs, rhs));
            }
            _ => {}
        }
    }
    None
}

fn squash(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).collect()
}

/// Reversing is safe when no statement's right-hand side mentions another's left-hand side, no left-hand side is
/// written twice and nothing calls a function (a call could read any of them).
fn reversible(run: &[(String, String, String)]) -> bool {
    let lhs: Vec<String> = run.iter().map(|(_, l, _)| squash(l)).collect();
    for (i, l) in lhs.iter().enumerate() {
        if lhs[i + 1..].contains(l) {
            return false;
        }
    }
    run.iter().all(|(_, _, r)| {
        let r = squash(r);
        !lhs.iter().any(|l| r.contains(l.as_str())) && !looks_like_call(&r)
    })
}

fn looks_like_call(r: &str) -> bool {
    let c: Vec<char> = r.chars().collect();
    (1..c.len()).any(|i| c[i] == '(' && (c[i - 1].is_ascii_alphanumeric() || c[i - 1] == '_'))
}

pub fn variants(source: &[char], _name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let text: String = source.iter().collect();
    let lines: Vec<&str> = text.split('\n').collect();
    let parsed: Vec<Option<(String, String, String)>> = lines.iter().map(|l| assignment(l)).collect();
    let mut out: Vec<(Vec<char>, Vec<char>)> = Vec::new();
    for start in 0..lines.len() {
        for len in 2..=MAX_RUN {
            if start + len > lines.len() || out.len() >= MAX_CHILDREN {
                break;
            }
            let run: Option<Vec<(String, String, String)>> = parsed[start..start + len].iter().cloned().collect();
            let Some(run) = run else { break };
            if run.iter().any(|(ind, _, _)| ind != &run[0].0) {
                break;
            }
            let stmts: Vec<String> = lines[start..start + len].iter().map(|l| l.trim().to_string()).collect();
            let mut orders = vec![stmts.clone()];
            if reversible(&run) {
                orders.push(stmts.iter().rev().cloned().collect());
            }
            for order in orders {
                let joined = format!("{}{}", run[0].0, order.join(" "));
                let mut new_lines: Vec<String> = lines[..start].iter().map(|s| s.to_string()).collect();
                new_lines.push(joined);
                new_lines.extend(lines[start + len..].iter().map(|s| s.to_string()));
                let candidate: Vec<char> = new_lines.join("\n").chars().collect();
                if candidate != source && !out.iter().any(|(_, c)| c == &candidate) {
                    out.push((cs(FAMILY), candidate));
                }
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "same_line_store_reverse.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(src: &str) -> Vec<String> {
        variants(&src.chars().collect::<Vec<_>>(), &cs("f")).into_iter().map(|(_, c)| c.into_iter().collect()).collect()
    }

    #[test]
    fn joins_stores_in_source_order() {
        // func_8031CABC: target stores 0xA6 before 0x9C with 0x1E9 in the lower register
        let src = "void f(void *arg0) {\n    M2C_FIELD(arg0, s16 *, 0) = 7;\n    M2C_FIELD(arg0, s16 *, 0x9C) = 0x1E9;\n    M2C_FIELD(arg0, s16 *, 0xA6) = 1;\n    M2C_FIELD(arg0, s16 *, 0x98) = 0x40;\n}\n";
        let out = kids(src);
        assert!(out.iter().any(|c| c.contains("\n    M2C_FIELD(arg0, s16 *, 0x9C) = 0x1E9; M2C_FIELD(arg0, s16 *, 0xA6) = 1;\n")));
    }

    #[test]
    fn joins_stores_reversed() {
        // func_8031DACC: stores written in target order, registers want the reverse
        let src = "void f(void *arg0) {\n    M2C_FIELD(arg0, s16 *, 0) = 0x17;\n    M2C_FIELD(arg0, s16 *, 0xA4) = 1;\n    M2C_FIELD(arg0, s16 *, 0xA6) = 0xC;\n    M2C_FIELD(arg0, s16 *, 0x9C) = 0x18D;\n}\n";
        let out = kids(src);
        assert!(out.iter().any(|c| c.contains("    M2C_FIELD(arg0, s16 *, 0x9C) = 0x18D; M2C_FIELD(arg0, s16 *, 0xA6) = 0xC; M2C_FIELD(arg0, s16 *, 0xA4) = 1;\n")));
    }

    #[test]
    fn never_reverses_dependent_statements() {
        let src = "void f(int *p) {\n    p[0] = 1;\n    p[1] = p[0] + 2;\n}\n";
        let out = kids(src);
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("p[0] = 1; p[1] = p[0] + 2;"));
    }

    #[test]
    fn leaves_control_flow_alone() {
        let src = "void f(int *p) {\n    if (p) return;\n    x == 1;\n}\n";
        assert!(kids(src).is_empty());
    }
}
