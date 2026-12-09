//! sentinel_row_scan_index: m2c's guarded pointer walk over a table of fixed-size rows that ends at a negative first
//! word, written as the indexed `for` loop over the rows it was.
//!
//! ```text
//!     if (D_tab < 0) {                      for (scan_i = 0; ((s32 (*)[7]) &D_tab)[scan_i][0] >= 0; scan_i++) {
//!         goto done;                            if (((s32 (*)[7]) &D_tab)[scan_i][0] == key) {
//!     }                                             o->row = ((s32 (*)[7]) &D_tab)[scan_i];
//!     p = &D_tab;                               }
//! loop:                            ->       }
//!     if (*p != key) {
//!         goto next;
//!     }
//!     o->row = p;
//! next:
//!     p += 7;
//!     if (*p >= 0) {
//!         goto loop;
//!     }
//! done:
//! ```
//!
//! GCC's loop optimiser strength-reduces `tab[i][0]` into the row pointer m2c shows, and its loop inversion adds the
//! first-row test in front. Written back as the pointer, the walk is a user variable with its own pseudo and the
//! entry test is the source's own, so the registers and the test's layout move. The table is usually declared as
//! one word (`extern s32 D_tab;`), hence the row view cast. An 1100-instruction N64 game-object state handler (KMC
//! GCC 2.7.2, `-O2 -mips3`) looked up its record row this way (with the next edits of that session: 5270 -> 4970 in
//! the chain). The rows' element type is the pointer's; the loop's test must be the negation of the guard's, the
//! body plain statements that read the pointer only as a value, and the pointer must appear nowhere else. A fresh
//! `s32` index is declared. Offered with the key test as an `if`, and (for a body without one) as written.
//! Proposals; the byte judge decides.

use super::integer_repair_support::view;
use super::{cs, RustRepairMeta};

const FAMILY: &str = "sentinel_row_scan_index";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 179,
    lanes: &["beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

fn is_ident(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') && !s.starts_with(|c: char| c.is_ascii_digit())
}

fn words(s: &str, w: &str) -> Vec<usize> {
    let b = s.as_bytes();
    let wordc = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    s.match_indices(w)
        .map(|(k, _)| k)
        .filter(|&k| (k == 0 || !wordc(b[k - 1])) && (k + w.len() >= b.len() || !wordc(b[k + w.len()])))
        .collect()
}

fn replace_word(s: &str, w: &str, by: &str) -> String {
    let mut out = s.to_string();
    for at in words(s, w).into_iter().rev() {
        out.replace_range(at..at + w.len(), by);
    }
    out
}

/// `if (C) goto L;` or the three-line braced form starting at `at`: (C, L, lines used).
fn guard_goto(clean: &[&str], at: usize) -> Option<(String, String, usize)> {
    let t = clean.get(at)?.trim();
    let rest = t.strip_prefix("if (")?;
    let mut depth = 1;
    let mut close = None;
    for (i, c) in rest.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    close = Some(i);
                    break;
                }
            }
            _ => {}
        }
    }
    let close = close?;
    let cond = rest[..close].trim().to_string();
    let after = rest[close + 1..].trim();
    let goto_label = |s: &str| s.strip_prefix("goto ").and_then(|g| g.strip_suffix(';')).map(|g| g.trim().to_string()).filter(|g| is_ident(g));
    if let Some(l) = goto_label(after) {
        return Some((cond, l, 1));
    }
    if after == "{" && clean.get(at + 2).map(|l| l.trim()) == Some("}") {
        return Some((cond, goto_label(clean.get(at + 1)?.trim())?, 3));
    }
    None
}

/// `LHS OP RHS` split at its one comparison operator: (lhs, op, rhs).
fn comparison(c: &str) -> Option<(String, &'static str, String)> {
    for op in ["!=", "==", ">=", "<=", "<", ">"] {
        if let Some((l, r)) = c.split_once(&format!(" {op} ")) {
            if !l.contains(" == ") && !r.contains(" == ") && !r.contains("&&") && !r.contains("||") && !l.contains("&&") && !l.contains("||") {
                return Some((l.trim().to_string(), op, r.trim().to_string()));
            }
        }
    }
    None
}

fn negate(op: &str) -> &'static str {
    match op {
        "<" => ">=",
        ">=" => "<",
        ">" => "<=",
        "<=" => ">",
        "==" => "!=",
        _ => "==",
    }
}

fn label_line(clean: &[&str], at: usize, label: &str) -> bool {
    clean.get(at).map(|l| l.trim()) == Some(&format!("{label}:") as &str)
}

fn plain(line: &str) -> bool {
    let t = line.trim();
    if !t.ends_with(';') || t.contains('{') || t.contains('}') {
        return false;
    }
    let first = t.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).next().unwrap_or("");
    !matches!(first, "if" | "for" | "while" | "do" | "switch" | "case" | "default" | "goto" | "return" | "break" | "continue")
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let body: String = part.body().iter().collect();
    let original: String = source[part.opening + 1..part.end - 1].iter().collect();
    let lines: Vec<&str> = original.split('\n').collect();
    let clean: Vec<&str> = body.split('\n').collect();
    if lines.len() != clean.len() {
        return vec![];
    }
    let index = ["scan_i", "row_i", "i"].into_iter().find(|n| words(&body, n).is_empty() && words(&source.iter().collect::<String>(), n).is_empty());
    let Some(index) = index else { return vec![] };
    let mut out = Vec::new();
    for g in 0..clean.len() {
        // the first-row guard
        let Some((gcond, done, gused)) = guard_goto(&clean, g) else { continue };
        let Some((sym, gop, bound)) = comparison(&gcond) else { continue };
        if !is_ident(&sym) {
            continue;
        }
        // `p = &SYM;`
        let a = g + gused;
        let Some(assign) = clean.get(a).map(|l| l.trim()) else { continue };
        let Some(p) = assign.strip_suffix(&format!(" = &{sym};")) else { continue };
        if !is_ident(p) {
            continue;
        }
        let Some(loop_label) = clean.get(a + 1).and_then(|l| l.trim().strip_suffix(':')).filter(|l| is_ident(l)) else { continue };
        let deref = format!("*{p}");
        // the key test, if any: `if (*p != KEY) goto next;`
        let mut k = a + 2;
        let mut key: Option<(&'static str, String, String)> = None;
        if let Some((kc, next, kused)) = guard_goto(&clean, k) {
            let Some((l, op, r)) = comparison(&kc) else { continue };
            if l != deref || !words(&r, p).is_empty() {
                continue;
            }
            key = Some((negate(op), r, next));
            k += kused;
        }
        let body_start = k;
        while k < clean.len() && plain(clean[k]) && !clean[k].contains(&format!("{p} +=")) {
            k += 1;
        }
        let body_end = k;
        if let Some((_, _, next)) = &key {
            if !label_line(&clean, k, next) {
                continue;
            }
            k += 1;
        }
        // `p += N;` and the loop test
        let Some(step) = clean.get(k).and_then(|l| l.trim().strip_prefix(&format!("{p} += "))).and_then(|s| s.strip_suffix(';')) else { continue };
        if step.is_empty() || !step.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        let Some((lcond, back, lused)) = guard_goto(&clean, k + 1) else { continue };
        if back != loop_label {
            continue;
        }
        let Some((ll, lop, lr)) = comparison(&lcond) else { continue };
        if ll != deref || lr != bound || lop != negate(gop) {
            continue;
        }
        let end = k + 1 + lused; // the line after the loop test
        if !label_line(&clean, end, &done) {
            continue;
        }
        // p appears nowhere else but its declaration; the labels have no other jumps
        let own = |m: usize| m >= a && m < end;
        let elsewhere = clean.iter().enumerate().any(|(m, l)| {
            !own(m) && !words(l, p).is_empty() && !{
                let t = l.trim().trim_end_matches(';');
                t.rsplit(|c: char| c.is_whitespace() || c == '*').next() == Some(p) && !t.contains('=')
            }
        });
        if elsewhere || body_end == body_start && key.is_none() {
            continue;
        }
        let jumps = |label: &str| body.matches(&format!("goto {label};")).count();
        if jumps(loop_label) != 1 || key.as_ref().is_some_and(|(_, _, n)| jumps(n) != 1) {
            continue;
        }
        // the element type from `T *p;`
        let Some(elem) = clean.iter().find_map(|l| {
            let t = l.trim().strip_suffix(';')?;
            let (ty, v) = t.rsplit_once('*')?;
            (v.trim() == p && !ty.contains('=')).then(|| ty.trim().to_string())
        }) else {
            continue;
        };
        if elem.is_empty() || elem.contains('(') {
            continue;
        }
        let row_plain = format!("(({elem} (*)[{step}]) &{sym})[{index}]");
        let first = format!("{row_plain}[0]");
        let indent: String = lines[g].chars().take_while(|c| c.is_whitespace()).collect();
        let stmts: Vec<String> = (body_start..body_end)
            .map(|m| {
                let t = lines[m].trim();
                replace_word(&t.replace(&deref, &first), p, &row_plain)
            })
            .collect();
        let mut new: Vec<String> = Vec::new();
        new.push(format!("{indent}for ({index} = 0; {first} {lop} {bound}; {index}++) {{"));
        match &key {
            Some((op, r, _)) => {
                new.push(format!("{indent}    if ({first} {op} {r}) {{"));
                new.extend(stmts.iter().map(|s| format!("{indent}        {s}")));
                new.push(format!("{indent}    }}"));
            }
            None => new.extend(stmts.iter().map(|s| format!("{indent}    {s}"))),
        }
        new.push(format!("{indent}}}"));
        let keep_done = jumps(&done) > 1;
        let mut text: Vec<String> = Vec::new();
        // the index's declaration first in the body
        let decl_at = clean.iter().position(|l| !l.trim().is_empty()).unwrap_or(0);
        for (m, l) in lines.iter().enumerate() {
            if m == decl_at {
                let di: String = lines[m].chars().take_while(|c| c.is_whitespace()).collect();
                text.push(format!("{di}s32 {index};"));
            }
            if m == g {
                text.extend(new.iter().cloned());
            }
            if m >= g && m < end || m == end && !keep_done {
                continue;
            }
            text.push(l.to_string());
        }
        out.push(text.join("\n"));
    }
    out.into_iter()
        .map(|b| {
            let mut child: Vec<char> = source[..part.opening + 1].to_vec();
            child.extend(b.chars());
            child.extend(source[part.end - 1..].iter());
            (cs(FAMILY), child)
        })
        .collect()
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "sentinel_row_scan_index.variants" if args.len() == 2 => {
            let children = variants(&text(args[0]), &text(args[1]));
            Some(list(&children, |(family, child)| tuple(&[s(family), s(child)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "extern s32 D_tab;\nvoid f(s32 **o, s16 key) {\n    s32 *var_a0;\n    if (D_tab < 0) {\n        goto block_33;\n    }\n    var_a0 = &D_tab;\nloop_30:\n    if (*var_a0 != key) {\n        goto block_32;\n    }\n    *o = var_a0;\nblock_32:\n    var_a0 += 7;\n    if (*var_a0 >= 0) {\n        goto loop_30;\n    }\nblock_33:\n    g();\n}\n";

    fn texts(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).iter().map(|(_, c)| c.iter().collect()).collect()
    }

    #[test]
    fn writes_the_walk_as_an_indexed_for() {
        let t = texts(SOURCE);
        assert_eq!(t.len(), 1, "{}", t.join("\n--\n"));
        let want = "    s32 scan_i;\n    s32 *var_a0;\n    for (scan_i = 0; ((s32 (*)[7]) &D_tab)[scan_i][0] >= 0; scan_i++) {\n        if (((s32 (*)[7]) &D_tab)[scan_i][0] == key) {\n            *o = ((s32 (*)[7]) &D_tab)[scan_i];\n        }\n    }\n    g();\n";
        assert!(t[0].contains(want), "{}", t[0]);
    }

    #[test]
    fn keeps_a_done_label_with_other_jumps() {
        let src = SOURCE.replace("    g();\n", "    g();\n    if (key) goto block_33;\n");
        let t = texts(&src);
        assert!(t[0].contains("    }\nblock_33:\n    g();\n"), "{}", t[0]);
    }

    #[test]
    fn declines_a_pointer_read_after_the_loop() {
        let src = SOURCE.replace("    g();\n", "    g(var_a0);\n");
        assert!(texts(&src).is_empty());
    }

    #[test]
    fn declines_a_test_that_is_not_the_guard_negated() {
        let src = SOURCE.replace("if (*var_a0 >= 0)", "if (*var_a0 > 0)");
        assert!(texts(&src).is_empty());
    }
}
