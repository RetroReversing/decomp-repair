//! Rust-only repair: one statement of a counted loop in a one-shot `do { } while (0);` fence, together with every
//! assignment of the loop's bound (`for (i = 0; i < h; i++)`: each `h = ...;`) fenced the same way.
//!
//! A fence adds a loop depth to the references inside it, and flow.c weights each reference by its depth
//! (`reg_n_refs += loop_depth`), so a fenced statement lifts the priority of the pseudos it names. Hypothesis
//! (gcc-2.7.2 flow.c and global.c read, one function measured): fencing a display-list command in a loop gives its
//! packet pointer the register the target has, but also lifts the loop-invariant operands it reads (a start
//! coordinate) past the loop bound; fencing the bound's assignments lifts the bound back above them. Either half alone
//! is worse, so a one-edit search never takes the step.
//!
//! The case: a gradient fill (KMC gcc 2.7.2 -O1, 1173 instructions) at 80, where the loop's `0x80000000` conversion
//! constant and the fill command's packet pointer had `$a1`/`$a3` exchanged: the fill command fenced alone was 220
//! (start coordinate and bound exchanged `$f14`/`$f12`), with both `h = scale * K;` fenced it was 1 (the jump table's
//! shared case labels, then 0).
//!
//! Children: for each simple statement of each counted loop with a plain bound, the statement and every assignment of
//! the bound fenced.
use super::integer_repair_support::view;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "loop_statement_bound_fence",
    families: &["loop_statement_bound_fence"],
    needs: &["source", "name"],
    order: 80,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "loop_statement_bound_fence";

fn is_ident(s: &str) -> bool {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) if c.is_ascii_alphabetic() || c == '_' => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// `for (V = ...; V < B; ...) {` on one line: B.
fn loop_bound(line: &str) -> Option<String> {
    let t = line.trim();
    let rest = t.strip_prefix("for")?.trim_start().strip_prefix('(')?;
    if !t.ends_with('{') {
        return None;
    }
    let parts: Vec<&str> = rest.splitn(3, ';').collect();
    if parts.len() != 3 {
        return None;
    }
    let var = parts[0].split('=').next()?.trim();
    let cond = parts[1].trim();
    for op in ["<=", "<", "!=", ">=", ">"] {
        if let Some((l, r)) = cond.split_once(op) {
            let (l, r) = (l.trim(), r.trim().trim_start_matches('='));
            let r = r.trim();
            if l == var && is_ident(r) && r != var {
                return Some(r.to_string());
            }
            return None;
        }
    }
    None
}

/// A one-line statement worth fencing: balanced parentheses, ends with `;`, no braces, not a control statement.
fn simple_statement(line: &str) -> bool {
    let t = line.trim();
    if !t.ends_with(';') || t.contains('{') || t.contains('}') {
        return false;
    }
    let first: String = t.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
    if ["do", "if", "for", "while", "return", "break", "continue", "goto", "switch", "else", "case", "default"]
        .contains(&first.as_str())
    {
        return false;
    }
    let mut depth = 0i64;
    for c in t.chars() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            _ => {}
        }
        if depth < 0 {
            return false;
        }
    }
    depth == 0
}

/// `B = ...;` on one line, not already fenced.
fn bound_assignment(line: &str, bound: &str) -> bool {
    let t = line.trim();
    if !t.ends_with(';') || t.starts_with("do ") || t.starts_with("do{") {
        return false;
    }
    match t.strip_prefix(bound) {
        Some(rest) => {
            let rest = rest.trim_start();
            rest.starts_with('=') && !rest.starts_with("==")
        }
        None => false,
    }
}

fn fence(line: &str) -> String {
    let t = line.trim_start();
    let indent = &line[..line.len() - t.len()];
    format!("{indent}do {{ {} }} while (0);", t.trim_end())
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let (start, end) = (part.opening + 1, part.end.saturating_sub(1));
    let body: String = source[start..end].iter().collect();
    let lines: Vec<String> = body.split('\n').map(|s| s.to_string()).collect();
    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    for (li, line) in lines.iter().enumerate() {
        let Some(bound) = loop_bound(line) else {
            continue;
        };
        let assigns: Vec<usize> = (0..lines.len()).filter(|&k| bound_assignment(&lines[k], &bound)).collect();
        if assigns.is_empty() {
            continue;
        }
        // The loop body's own lines (depth 1 inside its braces).
        let mut depth = 0i64;
        let mut members = vec![];
        for k in li..lines.len() {
            let opens = lines[k].matches('{').count() as i64;
            let closes = lines[k].matches('}').count() as i64;
            if k > li && depth == 1 && opens == 0 && closes == 0 && simple_statement(&lines[k]) {
                members.push(k);
            }
            depth += opens - closes;
            if depth <= 0 && k > li {
                break;
            }
        }
        for m in members {
            let mut new_lines = lines.clone();
            new_lines[m] = fence(&lines[m]);
            for &a in &assigns {
                if a != m {
                    new_lines[a] = fence(&lines[a]);
                }
            }
            let mut cand: Vec<char> = source[..start].to_vec();
            cand.extend(new_lines.join("\n").chars());
            cand.extend_from_slice(&source[end..]);
            if cand != source && seen.insert(cand.clone()) {
                out.push((cs(FAMILY), cand));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_statement_bound_fence.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn st(v: &[char]) -> String {
        v.iter().collect()
    }

    const FILLS: &str = "void func_80138CC0(Cmd **gfx)\n{\n    s32 i;\n    f32 h;\n\n    if (n == 1) {\n        h = scale * 216.0f;\n        for (i = 0; i < h; i++) {\n            COLOR(r, g, b);\n            FILL((*gfx)++, x, y + i, x + w - 1.0f, y + i);\n        }\n    } else {\n        h = scale * 108.0f;\n        for (i = 0; i < h; i++) {\n            FILL((*gfx)++, x, y + i, x + w - 1.0f, y + i);\n        }\n    }\n}\n";

    #[test]
    fn fences_the_fill_and_both_bound_assignments() {
        let res = variants(&cs(FILLS), &cs("func_80138CC0"));
        // Two statements in the first loop, one in the second (same bound): three children.
        assert_eq!(res.len(), 3);
        let want = FILLS
            .replacen("        h = scale * 216.0f;\n", "        do { h = scale * 216.0f; } while (0);\n", 1)
            .replacen("        h = scale * 108.0f;\n", "        do { h = scale * 108.0f; } while (0);\n", 1)
            .replacen(
                "            COLOR(r, g, b);\n            FILL((*gfx)++, x, y + i, x + w - 1.0f, y + i);\n",
                "            COLOR(r, g, b);\n            do { FILL((*gfx)++, x, y + i, x + w - 1.0f, y + i); } while (0);\n",
                1,
            );
        assert!(res.iter().any(|(f, t)| st(f) == FAMILY && st(t) == want));
    }

    #[test]
    fn needs_a_plain_bound_assigned_in_the_function() {
        let src = "void f(s32 n)\n{\n    s32 i;\n    for (i = 0; i < n; i++) {\n        g(i);\n    }\n}\n";
        assert!(variants(&cs(src), &cs("f")).is_empty());
    }
}
