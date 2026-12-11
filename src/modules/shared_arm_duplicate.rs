//! A nested negative test joining the next arm through a goto can use the same duplication.
//!
//! shared_arm_duplicate: m2c's chains into one shared block written as one else-if arm per term, each with its own
//! copy of the block (`if ((a == 0) || (b == 0)) { S }` -> `if (a == 0) { S } else if (b == 0) { S }`, and
//! `if ((a != 0) && (b != 0)) { R } else { goto L; }` with `L: S` -> `if (a == 0) { S } else if (b == 0) { S } else { R }`).
//!
//! SN GCC 2.8.1 (a 2337-instruction N64 name classifier, 461 `strCompare` calls whose matches jump to a few store
//! blocks `*kind = 0; *flag = 1;`): the target keeps the two out-parameters in $s1/$s2 and two cached string addresses
//! in $s3/$s4, ours the reverse. global.c orders allocnos by floor_log2(refs) * refs / live length; with one shared
//! store block the parameters have 8 and 3 references over thousands of insns and rank below the strings (3 refs over
//! 42 insns). Written one arm per name, every copy is a reference until jump2 cross-jumps the identical tails after
//! allocation (and threads `bnez next; j S` into `beqz S`), so the code is the same and the parameters have 134 and 65
//! references: 125 -> 0, all nine chains at once (one chain alone left the ranks unchanged). The first child expands
//! every chain and drops labels no goto names any more; the rest expand one chain each.
use super::csource::{blank, find};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "shared_arm_duplicate";
const LIMIT: usize = 24;
const MAX_BODY: usize = 4;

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

struct Line {
    text: String,
    clean: String,
}

fn indent(t: &str) -> String {
    t.chars().take_while(|c| *c == ' ' || *c == '\t').collect()
}

fn is_label(t: &str) -> Option<String> {
    let s = t.trim();
    let name = s.strip_suffix(':')?;
    if !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') && name != "default" {
        Some(name.to_string())
    } else {
        None
    }
}

fn simple_stmt(clean: &str) -> bool {
    let s = clean.trim();
    s.ends_with(';') && !s.contains('{') && !s.contains('}') && s.matches(';').count() == 1
        && !s.starts_with("goto ") && !s.starts_with("return") && !s.starts_with("break") && !s.starts_with("continue")
}

/// Split `cond` (strings blanked) at depth-0 occurrences of `op`; every part must be one parenthesised term.
/// Returns each term's inner text, sliced from `raw` (the same text with its strings, at the same positions).
fn terms(cond: &str, raw: &str, op: &str) -> Option<Vec<String>> {
    let c: Vec<char> = cond.chars().collect();
    let r: Vec<char> = raw.chars().collect();
    if c.len() != r.len() {
        return None;
    }
    let o: Vec<char> = op.chars().collect();
    let (mut spans, mut depth, mut start, mut i) = (Vec::new(), 0i32, 0usize, 0usize);
    while i < c.len() {
        match c[i] {
            '(' => depth += 1,
            ')' => depth -= 1,
            _ => {}
        }
        if depth == 0 && c[i..].starts_with(&o) {
            spans.push((start, i));
            i += o.len();
            start = i;
            continue;
        }
        i += 1;
    }
    spans.push((start, c.len()));
    if spans.len() < 2 {
        return None;
    }
    let mut out = Vec::new();
    for (a, b) in spans {
        let (mut a, mut b) = (a, b);
        while a < b && c[a].is_whitespace() {
            a += 1;
        }
        while b > a && c[b - 1].is_whitespace() {
            b -= 1;
        }
        if b - a < 2 || c[a] != '(' || c[b - 1] != ')' {
            return None;
        }
        // the outer parentheses must enclose the whole term
        let mut d = 0i32;
        for &ch in &c[a + 1..b - 1] {
            d += (ch == '(') as i32 - (ch == ')') as i32;
            if d < 0 {
                return None;
            }
        }
        let inner: String = c[a + 1..b - 1].iter().collect();
        if d != 0 || inner.contains("||") || (op == "||" && inner.contains("&&")) {
            return None;
        }
        out.push(r[a + 1..b - 1].iter().collect::<String>().trim().to_string());
    }
    Some(out)
}

fn negate(t: &str) -> String {
    if let Some(x) = t.strip_suffix("!= 0") {
        format!("{}== 0", x)
    } else if let Some(x) = t.strip_suffix("== 0") {
        format!("{}!= 0", x)
    } else {
        format!("!({})", t)
    }
}

/// `(prefix, cond)` of an `if (cond) {` / `} else if (cond) {` header line.
fn header(t: &str) -> Option<(String, String)> {
    let s = t.trim();
    let (pre, rest) = if let Some(r) = s.strip_prefix("} else if (") {
        ("} else if (", r)
    } else if let Some(r) = s.strip_prefix("if (") {
        ("if (", r)
    } else {
        return None;
    };
    let cond = rest.strip_suffix(") {")?;
    Some((pre.to_string(), cond.to_string()))
}

/// The line closing the block opened at the end of line `h` (a header's leading `}` closes the previous arm).
fn close(ls: &[Line], h: usize) -> Option<usize> {
    let mut depth = 1i32;
    for (i, l) in ls.iter().enumerate().skip(h + 1) {
        for ch in l.clean.chars() {
            if ch == '{' {
                depth += 1;
            } else if ch == '}' {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
        }
    }
    None
}

/// The statements after `L:` up to the block's closing brace (at most MAX_BODY simple statements).
fn label_body(ls: &[Line], label: &str) -> Option<Vec<String>> {
    let at = ls.iter().position(|l| is_label(&l.text).as_deref() == Some(label))?;
    let mut out = Vec::new();
    for l in &ls[at + 1..] {
        if l.clean.trim().starts_with('}') {
            break;
        }
        if !simple_stmt(&l.clean) || out.len() >= MAX_BODY {
            return None;
        }
        out.push(l.text.trim().to_string());
    }
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

/// One expansion: line index -> replacement lines (None deletes the line).
type Edit = Vec<(usize, Option<Vec<String>>)>;

/// Unfold a nested pair of tests when the inner else jumps to the next arm.
fn nested_goto(ls: &[Line], h: usize, outer_end: usize, lead: &str, outer: &str) -> Option<Edit> {
    let inner_start = h + 1;
    let (inner_prefix, inner) = header(&ls.get(inner_start)?.text)?;
    if inner_prefix != "if (" {
        return None;
    }
    let inner_end = close(ls, inner_start)?;
    if outer_end != inner_end + 3
        || ls.get(inner_end)?.clean.trim() != "} else {"
        || ls.get(inner_end + 2)?.clean.trim() != "}"
        || ls.get(outer_end)?.clean.trim() != "} else {"
    {
        return None;
    }
    let name = ls.get(inner_end + 1)?.clean.trim().strip_prefix("goto ")?.strip_suffix(';')?;
    if is_label(&ls.get(outer_end + 1)?.clean).as_deref() != Some(name)
        || ls.iter().flat_map(|line| line.clean.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')))
            .filter(|word| *word == name).count() != 2
    {
        return None;
    }

    let shared_end = close(ls, outer_end)?;
    let shared = &ls[outer_end + 2..shared_end];
    if shared.is_empty() || shared.len() > MAX_BODY || !shared.iter().all(|line| simple_stmt(&line.clean)) {
        return None;
    }

    let ind = indent(&ls[h].text);
    let mut lines = vec![format!("{ind}{lead}{}) {{", negate(outer))];
    lines.extend(shared.iter().map(|line| line.text.clone()));
    lines.push(format!("{ind}}} else if ({}) {{", negate(&inner)));
    lines.extend(shared.iter().map(|line| line.text.clone()));
    lines.push(format!("{ind}}} else {{"));
    lines.extend(ls[inner_start + 1..inner_end].iter().map(|line| format!("{ind}    {}", line.text.trim_start())));
    let mut edits = vec![(h, Some(lines))];
    edits.extend((h + 1..shared_end).map(|i| (i, None)));
    Some(edits)
}

fn expansions(ls: &[Line]) -> Vec<Edit> {
    let mut out = Vec::new();
    for h in 0..ls.len() {
        let Some((pre, cond)) = header(&ls[h].clean) else { continue };
        let Some((_, raw_cond)) = header(&ls[h].text) else { continue };
        let ind = indent(&ls[h].text);
        let Some(c) = close(ls, h) else { continue };
        let lead = if pre.starts_with('}') { "} else if (" } else { "if (" };
        if let Some(nested) = nested_goto(ls, h, c, lead, &raw_cond) {
            out.push(nested);
        }
        if let Some(raw) = terms(&cond, &raw_cond, "||") {
            // body: optional label, then simple statements, then the close line
            let body: Vec<&Line> = ls[h + 1..c].iter().collect();
            if body.is_empty() || !ls[c].clean.trim().starts_with('}') {
                continue;
            }
            let stmts: Vec<&&Line> = body.iter().filter(|l| is_label(&l.text).is_none()).collect();
            if stmts.is_empty() || stmts.len() > MAX_BODY || !stmts.iter().all(|l| simple_stmt(&l.clean)) {
                continue;
            }
            let mut lines = Vec::new();
            for (k, t) in raw.iter().enumerate() {
                let head = if k == 0 { lead } else { "} else if (" };
                lines.push(format!("{ind}{head}{t}) {{"));
                if k + 1 < raw.len() {
                    for l in &stmts {
                        lines.push(l.text.clone());
                    }
                }
            }
            out.push(vec![(h, Some(lines))]);
        } else if let Some(raw) = terms(&cond, &raw_cond, "&&") {
            if c + 2 >= ls.len() || ls[c].clean.trim() != "} else {" || ls[c + 2].clean.trim() != "}" {
                continue;
            }
            let g = ls[c + 1].clean.trim();
            let Some(label) = g.strip_prefix("goto ").and_then(|x| x.strip_suffix(';')) else { continue };
            let Some(body) = label_body(ls, label.trim()) else { continue };
            let mut lines = Vec::new();
            for (k, t) in raw.iter().enumerate() {
                let head = if k == 0 { lead } else { "} else if (" };
                lines.push(format!("{ind}{head}{}) {{", negate(t)));
                for s in &body {
                    lines.push(format!("{ind}    {s}"));
                }
            }
            lines.push(format!("{ind}}} else {{"));
            let cind = indent(&ls[c].text);
            out.push(vec![(h, Some(lines)), (c, Some(vec![format!("{cind}}}")])), (c + 1, None), (c + 2, None)]);
        }
    }
    out
}

fn apply(source: &[char], a: usize, b: usize, ls: &[Line], edits: &[&Edit], drop_labels: bool) -> Vec<char> {
    let mut rep: Vec<Option<Option<Vec<String>>>> = vec![None; ls.len()];
    for e in edits {
        for (i, r) in e.iter() {
            rep[*i] = Some(r.clone());
        }
    }
    let mut new_lines: Vec<String> = Vec::new();
    for (i, l) in ls.iter().enumerate() {
        match &rep[i] {
            None => new_lines.push(l.text.clone()),
            Some(None) => {}
            Some(Some(v)) => new_lines.extend(v.iter().cloned()),
        }
    }
    if drop_labels {
        let all = new_lines.join("\n");
        new_lines.retain(|l| match is_label(l) {
            Some(name) => all.contains(&format!("goto {name};")),
            None => true,
        });
    }
    let mut out: Vec<char> = source[..a].to_vec();
    out.extend(new_lines.join("\n").chars());
    out.extend_from_slice(&source[b..]);
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((a, b)) = find(source, name) else { return vec![] };
    let text: String = source[a..b].iter().collect();
    if !text.contains("||") && !text.contains("goto ") {
        return vec![];
    }
    let clean_all = blank(source);
    if clean_all.len() != source.len() {
        return vec![];
    }
    let mut ls: Vec<Line> = Vec::new();
    let mut s0 = a;
    for i in a..=b {
        if i == b || source[i] == '\n' {
            ls.push(Line { text: source[s0..i].iter().collect(), clean: clean_all[s0..i].iter().collect() });
            s0 = i + 1;
        }
    }
    let ex = expansions(&ls);
    let mut out: Vec<(Vec<char>, Vec<char>)> = Vec::new();
    let mut push = |t: Vec<char>, out: &mut Vec<(Vec<char>, Vec<char>)>| {
        if t != source && !out.iter().any(|(_, o)| *o == t) && out.len() < LIMIT {
            out.push((cs(FAMILY), t));
        }
    };
    if ex.len() > 1 {
        let all: Vec<&Edit> = ex.iter().collect();
        push(apply(source, a, b, &ls, &all, true), &mut out);
    }
    for e in &ex {
        push(apply(source, a, b, &ls, &[e], false), &mut out);
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "shared_arm_duplicate.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    const SRC: &str = "s32 f(u8 *a, s32 *k, s32 *g) {\n    if ((cmp(a, &A) != 0) && (cmp(a, (u8 *)\"x)\") != 0)) {\n        if ((cmp(a, &C) == 0) || (cmp(a, &D) == 0)) {\nblock_9:\n            *k = 0;\n            *g = 1;\n        }\n    } else {\n        goto block_9;\n    }\n    return 0;\n}\n";

    #[test]
    fn expands_every_chain_into_arms_with_their_own_copies() {
        let out = all(SRC);
        assert_eq!(out.len(), 3);
        let both = &out[0];
        assert!(both.contains("    if (cmp(a, &A) == 0) {\n        *k = 0;\n        *g = 1;\n    } else if (cmp(a, (u8 *)\"x)\") == 0) {\n        *k = 0;\n        *g = 1;\n    } else {\n"));
        assert!(both.contains("        if (cmp(a, &C) == 0) {\n            *k = 0;\n            *g = 1;\n        } else if (cmp(a, &D) == 0) {\n            *k = 0;\n            *g = 1;\n        }\n    }\n    return 0;"));
        assert!(!both.contains("block_9") && !both.contains("goto"));
        // the || chain alone keeps its label for the goto
        assert!(out[2].contains("} else if (cmp(a, &D) == 0) {\nblock_9:\n") && out[2].contains("goto block_9;"));
    }

    const NESTED: &str = "void f(void) {
    if (mode == 3) {
        output = last;
    } else if (mode != 1) {
        if (read_mode() != 5) {
            output = 0;
        } else {
            goto shared;
        }
    } else {
shared:
        output = next_value(limit);
    }
}";

    #[test]
    fn expands_a_nested_goto_into_its_own_else_if_arm() {
        let children = all(NESTED);
        assert!(children.iter().any(|child| child.contains(
            "} else if (!(mode != 1)) {
        output = next_value(limit);
    } else if (!(read_mode() != 5)) {
        output = next_value(limit);
    } else {
        output = 0;"
        ) && !child.contains("goto")));
    }

    #[test]
    fn keeps_a_shared_label_with_other_incoming_edges() {
        let source = NESTED.replace("    if (mode == 3)", "    if (skip) goto shared;
    if (mode == 3)");
        assert!(all(&source).is_empty());
    }

    #[test]
    fn leaves_long_or_nested_bodies() {
        let src = "void f(void) {\n    if ((a == 0) || (b == 0)) {\n        if (c) {\n            x = 1;\n        }\n    }\n}\n";
        assert!(all(src).is_empty());
    }
}
