//! A label before an `if` in an `else` arm, kept alive through cse2 by a dead back edge placed after the whole
//! `if`/`else`: `shared_tail:` before the `if`, and `do { once = 0; } while (0); if (once) goto shared_tail;` after the
//! `else` arm's closing brace (with `s32 once;` declared). The program is unchanged: `once` is zero, the goto never runs.
//!
//! Why it changes the code (GCC 2.8 cse.c and toplev.c, read in the source): cse ends an extended basic block at
//! every CODE_LABEL that still has a jump to it, so code after the label is cse'd without what the arm's earlier
//! statements computed (here the target rebuilt `%hi(count)` and `&table` in both arms of an `if` that followed an
//! `else` arm's stores, where one `if`/`else` gave the shared registers). The first cse pass stops at the fence's
//! NOTE_INSN_LOOP_END, so it cannot see `once = 0` at the goto and keeps the jump; the second (rerun) cse ignores loop
//! notes, folds the goto away, and jump_optimize deletes the label before flow, so nothing of it reaches the output:
//! no extra test and no extra block for local-alloc. A redundant `if (flag)` around the arm gave the same block
//! boundary but cost a test the target lacks. A 1006-instruction asset loader (SN64 GCC 2.8.1) went 485 -> 25 with it
//! (its palette arms; 775 -> 25 together with the `else` arm's fenced counter update).
//!
//! The same boundary after an `if` without `else` (a join): cse follows a jump around a skipped block (skip-blocks,
//! AROUND) only into a label with one use, so a second use from a dead back edge at the end of the enclosing block
//! makes the code after the join start without what was known before the `if`. Guards repeated through a function
//! (`if (flag == 0) { start(); flag = 1; }` before each screen) are offered all together first: a 2433-instruction
//! menu drawer (SN64 GCC 2.8.1) went 2401 -> 20 with all six joins labelled (its fresh `li 1`, `&sp40` and `%hi`
//! after each), while any single one was worse.
use super::integer_repair_support::view;
use super::{cs, RustRepairMeta};

const FAMILY: &str = "dead_backedge_label";
const LABEL: &str = "shared_tail";
const FLAG: &str = "once";
const MAX_CANDIDATES: usize = 10;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 174,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

/// The closing line of the block that encloses line `i` (the first `}` that leaves it), or `None` for the body.
fn enclosing_close(clean: &[&str], i: usize) -> Option<usize> {
    let mut depth = 0;
    for (k, l) in clean.iter().enumerate().skip(i + 1) {
        for c in l.chars() {
            match c {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth < 0 {
                        return Some(k);
                    }
                }
                _ => {}
            }
        }
    }
    None
}

/// The closing line of the `{` opened on line `i`.
fn own_close(clean: &[&str], i: usize) -> Option<usize> {
    let mut depth = 0;
    for (k, l) in clean.iter().enumerate().skip(i) {
        for c in l.chars() {
            match c {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(k);
                    }
                }
                _ => {}
            }
        }
    }
    None
}

const MAX_JOINS: usize = 12;

/// Joins after `if (c) { ... }` with no `else`: label each and add a dead back edge before the enclosing block's
/// end (before its last `return;`). Repeated conditions all together first, then each alone.
fn joins(lines: &[&str], clean: &[&str], emit: &mut dyn FnMut(Vec<String>)) {
    let mut sites: Vec<(String, usize, usize)> = Vec::new(); // (condition, if line, insertion line for the goto)
    for (i, line) in clean.iter().enumerate() {
        let t = line.trim();
        if !(t.starts_with("if (") && t.ends_with('{')) {
            continue;
        }
        let Some(close) = own_close(clean, i) else { continue };
        if clean[close].trim() != "}" || clean.get(close + 1).map(|n| n.trim().starts_with("else")).unwrap_or(true) {
            continue;
        }
        let end = enclosing_close(clean, close).unwrap_or(clean.len() - 1);
        let mut at = end;
        while at > close + 1 && clean[at - 1].trim().is_empty() {
            at -= 1;
        }
        if at > close + 1 && clean[at - 1].trim() == "return;" {
            at -= 1;
        }
        // something must follow the join inside the block, or there is nothing to cse
        if !(close + 1..at).any(|k| !clean[k].trim().is_empty()) {
            continue;
        }
        sites.push((t.to_string(), close, at));
    }
    let render = |chosen: &[usize]| -> Vec<String> {
        let mut inserts: Vec<(usize, u8, String)> = Vec::new();
        for (n, &s) in chosen.iter().enumerate() {
            let (_, close, at) = &sites[s];
            inserts.push((close + 1, 0, format!("join_{n}:")));
            let indent: String = lines[*at].chars().take_while(|c| c.is_whitespace()).collect();
            let indent = if indent.is_empty() { "    ".to_string() } else { indent };
            inserts.push((*at, 1, format!("{indent}do {{ once_{n} = 0; }} while (0); if (once_{n}) goto join_{n};")));
        }
        let decl = format!("    s32 {};", (0..chosen.len()).map(|n| format!("once_{n}")).collect::<Vec<_>>().join(", "));
        let mut all: Vec<String> = Vec::new();
        for (k, line) in lines.iter().enumerate() {
            if k == 1 {
                all.push(decl.clone());
            }
            let mut here: Vec<&(usize, u8, String)> = inserts.iter().filter(|(a, _, _)| *a == k).collect();
            here.sort_by_key(|(_, kind, _)| *kind);
            for (_, _, text) in here {
                all.push(text.clone());
            }
            all.push(line.to_string());
        }
        all
    };
    let mut groups: Vec<(String, Vec<usize>)> = Vec::new();
    for (s, (cond, _, _)) in sites.iter().enumerate() {
        match groups.iter_mut().find(|(c, _)| c == cond) {
            Some(g) => g.1.push(s),
            None => groups.push((cond.clone(), vec![s])),
        }
    }
    for (_, members) in groups.iter().filter(|(_, m)| m.len() > 1) {
        emit(render(members));
    }
    for s in 0..sites.len().min(MAX_JOINS) {
        emit(render(&[s]));
    }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let body: String = part.body().iter().collect();
    let original: String = source[part.opening + 1..part.end - 1].iter().collect();
    let lines: Vec<&str> = original.split('\n').collect();
    let clean: Vec<&str> = body.split('\n').collect();
    let has_word = |w: &str| body.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).any(|x| x == w);
    if lines.len() != clean.len() || lines.len() < 3 || has_word(LABEL) || has_word(FLAG) || body.contains("join_") || body.contains("once_") {
        return vec![];
    }
    // (if line, closing line of its else arm, preceded by a fenced statement)
    let mut found: Vec<(usize, usize, bool)> = Vec::new();
    for (i, line) in clean.iter().enumerate() {
        if !line.trim().starts_with("if (") {
            continue;
        }
        // the enclosing block's opening line
        let mut depth = 0;
        let mut open = None;
        'back: for j in (0..i).rev() {
            for c in clean[j].chars().rev() {
                match c {
                    '}' => depth += 1,
                    '{' if depth == 0 => {
                        open = Some(j);
                        break 'back;
                    }
                    '{' => depth -= 1,
                    _ => {}
                }
            }
        }
        let Some(open) = open else { continue };
        if !clean[open].trim().ends_with("else {") {
            continue;
        }
        // its closing line
        let mut depth = 0;
        let mut close = None;
        'fwd: for (j, l) in clean.iter().enumerate().skip(open) {
            let start = if j == open { l.rfind('{').unwrap_or(0) } else { 0 };
            for c in l[start..].chars() {
                match c {
                    '{' => depth += 1,
                    '}' => {
                        depth -= 1;
                        if depth == 0 {
                            close = Some(j);
                            break 'fwd;
                        }
                    }
                    _ => {}
                }
            }
        }
        let Some(close) = close else { continue };
        if close <= i || clean[close].trim() != "}" {
            continue;
        }
        let fenced = i > 0 && clean[i - 1].trim().ends_with("} while (0);");
        found.push((i, close, fenced));
    }
    // statements after a fence first: that is where the measured boundary was
    found.sort_by_key(|&(i, _, fenced)| (!fenced, i));
    found.truncate(MAX_CANDIDATES);
    let mut output = Vec::new();
    joins(&lines, &clean, &mut |child_lines: Vec<String>| {
        let mut child: Vec<char> = source[..part.opening + 1].to_vec();
        child.extend(child_lines.join("\n").chars());
        child.extend(source[part.end - 1..].iter());
        output.push((cs(FAMILY), child));
    });
    for (i, close, _) in found {
        let indent: String = lines[close].chars().take_while(|c| c.is_whitespace()).collect();
        let mut all: Vec<String> = Vec::new();
        for (k, line) in lines.iter().enumerate() {
            if k == 1 {
                all.push(format!("    s32 {FLAG};"));
            }
            if k == i {
                all.push(format!("{LABEL}:"));
            }
            all.push(line.to_string());
            if k == close {
                all.push(format!("{indent}do {{ {FLAG} = 0; }} while (0);"));
                all.push(format!("{indent}if ({FLAG}) goto {LABEL};"));
            }
        }
        let mut child: Vec<char> = source[..part.opening + 1].to_vec();
        child.extend(all.join("\n").chars());
        child.extend(source[part.end - 1..].iter());
        output.push((cs(FAMILY), child));
    }
    output
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "dead_backedge_label.variants" if args.len() == 2 => {
            let children = variants(&text(args[0]), &text(args[1]));
            Some(list(&children, |(family, child)| tuple(&[s(family), s(child)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "void f(s32 a) {\n    s32 n;\n    n = g(a);\n    if (a == 0) {\n        T[C].x = 1;\n    } else {\n        T[C].x = 2;\n        do { D += n; } while (0);\n        if (n == 0) {\n            T[C].p = h();\n        } else {\n            T[C].p = 3;\n        }\n    }\n    k(a);\n}\n";

    #[test]
    fn labels_the_if_after_a_fence_and_adds_the_dead_back_edge_after_the_else_arm() {
        let texts: Vec<String> = variants(&cs(SOURCE), &cs("f")).iter().map(|(_, c)| c.iter().collect()).collect();
        assert_eq!(texts.len(), 1, "{}", texts.join("\n--\n"));
        let t = &texts[0];
        assert!(t.starts_with("void f(s32 a) {\n    s32 once;\n    s32 n;\n"), "{t}");
        assert!(t.contains("        do { D += n; } while (0);\nshared_tail:\n        if (n == 0) {\n"), "{t}");
        assert!(t.contains("        }\n    }\n    do { once = 0; } while (0);\n    if (once) goto shared_tail;\n    k(a);\n"), "{t}");
    }

    #[test]
    fn labels_repeated_guard_joins_together_first() {
        let src = "void f(s32 a) {\n    if (a == 1) {\n        if (F == 0) {\n            s(3);\n            F = 1;\n        }\n        g(1);\n        return;\n    }\n    if (F == 0) {\n        s(3);\n        F = 1;\n    }\n    g(2);\n}\n";
        let texts: Vec<String> = variants(&cs(src), &cs("f")).iter().map(|(_, c)| c.iter().collect()).collect();
        assert!(texts.len() >= 3, "{}", texts.join("\n--\n"));
        let t = &texts[0];
        assert!(t.starts_with("void f(s32 a) {\n    s32 once_0, once_1;\n"), "{t}");
        assert!(t.contains("        }\njoin_0:\n        g(1);\n        do { once_0 = 0; } while (0); if (once_0) goto join_0;\n        return;\n    }\n"), "{t}");
        assert!(t.contains("    }\njoin_1:\n    g(2);\n    do { once_1 = 0; } while (0); if (once_1) goto join_1;\n}"), "{t}");
    }

    #[test]
    fn declines_ifs_outside_else_arms_and_taken_names() {
        let plain = "void f(s32 a) {\n    if (a) {\n        g();\n    } else {\n        k();\n    }\n}\n";
        assert!(variants(&cs(plain), &cs("f")).is_empty());
        let taken = SOURCE.replace("s32 n;", "s32 n, once;");
        assert!(variants(&cs(&taken), &cs("f")).is_empty());
    }
}
