//! Rust-only repair: an inner loop's bound read from a named global held in a local set just above the loop
//! (`for (j = 0; j < gCount; j++)` -> `n = gCount; for (j = 0; j < n; j++)`), and a flag reset written above an
//! `if (...) break;` moved below it (`flag = 0; if (v == -1) break;` -> `if (v == -1) break; flag = 0;`).
//!
//! KMC GCC 2.7.2 (`-O2 -g`): with the global in the inner loop's test, loop.c hoists its load into the inner loop's
//! preheader and then, on the outer loop's pass, out of the outer loop altogether ("savings halved since already
//! moved"), together with the entry test `0 < gCount`. The target reloads the bound once per outer iteration and
//! compares it with a register holding the counter's 0: a plain local the outer loop sets each time is a user
//! variable set inside the outer loop, so neither load nor test leaves it (1200 -> 50 on a 327-instruction cursor
//! picker with a `do`/`switch` outer loop). The remaining register swap (the bound and the counter exchanged
//! `$a2`/`$v1`) came from the reset above the exit: written below the break, the flag's 0 is no longer live on the
//! exit edge and the counter outranks the bound in global.c (50 -> 0). `loop_bound_global_local` does the first edit
//! only for `D_` globals declared in the header; `exit_guard_assignment_sink` only for `return` guards.
//! A reset is only moved when the variable is not read after the enclosing loop and the guard does not read it.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, span, Edit};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

const BOUND: &str = "loop_bound_named_global";
const SINK: &str = "break_guard_assignment_sink";
const BOTH: &str = "loop_bound_break_sink";
const LIMIT: usize = 6;
const SCALAR: &str = r"(?:(?:unsigned|signed)\s+)?(?:[su](?:8|16|32)|int|short|char|long)";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "loop_bound_break_sink",
    families: &[BOUND, SINK, BOTH],
    needs: &["source", "name", "header"],
    order: 1502,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn text(t: &[char]) -> String {
    t.iter().collect()
}

fn mentions(t: &[char], name: &str) -> bool {
    re(&format!(r"(?<![\w.>])\b{name}\b")).search(t, 0).is_some()
}

/// The matching close of the bracket at `open` (`(`/`{`), in blanked text.
fn close(clean: &[char], open: usize, end: usize) -> Option<usize> {
    let (o, c) = if clean[open] == '(' { ('(', ')') } else { ('{', '}') };
    let mut depth = 0i64;
    for (i, ch) in clean.iter().enumerate().take(end).skip(open) {
        if *ch == o {
            depth += 1;
        } else if *ch == c {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

/// Scalar globals declared `extern T name;` in the header or the source, with their type.
fn globals(all: &[char]) -> Vec<(String, String)> {
    let pat = re(&format!(r"(?m)^\s*extern\s+((?:volatile\s+)?{SCALAR})\s+({IDENT})\s*;"));
    let mut out: Vec<(String, String)> = vec![];
    for m in finditer(&pat, all, 0, all.len()) {
        let kind = text(group(all, &m, 1));
        let name = text(group(all, &m, 2));
        if kind.contains("volatile") {
            continue;
        }
        if !out.iter().any(|(n, _)| *n == name) {
            out.push((name, kind));
        }
    }
    out
}

/// The `n = G;` edit set for every inner-loop test that compares a counter with a named scalar global.
fn bound_edits(source: &[char], name: &[char], header: &[char]) -> Vec<Vec<Edit>> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let body = &clean[part.opening..part.end];
    if re(r"\b(?:volatile|asm|__asm__)\b").search(body, 0).is_some() {
        return vec![];
    }
    let mut all = header.to_vec();
    all.push('\n');
    all.extend_from_slice(source);
    let known = globals(&all);
    let mut out: Vec<Vec<Edit>> = vec![];
    let mut taken: Vec<String> = vec![];
    for lp in finditer(&re(r"\bfor\s*\("), clean, part.opening + 1, part.end) {
        let (ls, le) = span(&lp, 0);
        let Some(hi) = close(clean, le - 1, part.end) else { continue };
        let head = &clean[le..hi];
        let semis: Vec<usize> = head.iter().enumerate().filter(|(_, c)| **c == ';').map(|(i, _)| i).collect();
        if semis.len() != 2 {
            continue;
        }
        let test = &head[semis[0] + 1..semis[1]];
        let cmp = re(&format!(r"\A\s*({IDENT})\s*(?:<=?|!=)\s*({IDENT})\s*\Z"));
        let Some(m) = cmp.search(test, 0) else { continue };
        let g = text(group(test, &m, 2));
        let Some((_, kind)) = known.iter().find(|(n, _)| *n == g) else { continue };
        // The loop body: no call and no write of the global, or the bound would change.
        let after = &clean[hi + 1..part.end];
        let Some(rel) = after.iter().position(|c| !c.is_whitespace()) else { continue };
        let open = hi + 1 + rel;
        if clean[open] != '{' {
            continue;
        }
        let Some(shut) = close(clean, open, part.end) else { continue };
        let inside = &clean[open..=shut];
        if re(&format!(r"(?<![\w.>])(?!(?:if|while|for|switch|return|sizeof)\b)({IDENT})\s*\(")).search(inside, 0).is_some()
            || re(&format!(r"\b{g}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)")).search(inside, 0).is_some()
        {
            continue;
        }
        let line = source[..ls].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        if source[line..ls].iter().any(|c| !c.is_whitespace()) {
            continue;
        }
        let mut local = String::from("n");
        let mut k = 0;
        while mentions(&clean[part.opening..part.end], &local) || taken.contains(&local) {
            k += 1;
            local = format!("n{k}");
        }
        taken.push(local.clone());
        let indent: Text = source[line..ls].to_vec();
        let gs = le + semis[0] + 1 + m[4].unwrap();
        let mut set = indent.clone();
        set.extend(cs(&format!("{local} = {g};\n")));
        // Declare it after the function's last top-level declaration line (C89: before the first statement).
        let decl_at = declarations_end(source, part.opening);
        let ind = leading(source, decl_at);
        out.push(vec![
            (decl_at, decl_at, cs(&format!("{ind}{kind} {local};\n"))),
            (line, line, set),
            (gs, gs + g.len(), cs(&local)),
        ]);
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

/// The start of the first line after the function's opening `{` that is not a declaration.
fn declarations_end(source: &[char], opening: usize) -> usize {
    let decl = re(&format!(
        r"\A[ \t]*(?:(?:const|volatile|static|register|unsigned|signed|struct|union|enum)\s+)*{IDENT}[\s*]+{IDENT}[^;(]*;[ \t]*\n"
    ));
    let mut at = source[opening..].iter().position(|&c| c == '\n').map_or(source.len(), |p| opening + p + 1);
    loop {
        let rest = &source[at..];
        if rest.iter().take_while(|&&c| c != '\n').all(|c| c.is_whitespace()) {
            return at;
        }
        match decl.search(rest, 0) {
            Some(m) if !is_statement(rest) => at += m[1].unwrap(),
            _ => return at,
        }
    }
}

fn is_statement(line: &[char]) -> bool {
    re(r"\A\s*(?:return|if|for|while|do|switch|goto|case|default)\b").search(line, 0).is_some()
}

fn leading(source: &[char], at: usize) -> String {
    let ind: String = source[at..].iter().take_while(|&&c| c == ' ' || c == '\t').collect();
    if ind.is_empty() {
        "    ".into()
    } else {
        ind
    }
}

/// `x = K;` directly above `if (C) break;` in a loop, swapped when C and the code after the loop do not read x.
fn sink_edits(source: &[char], name: &[char]) -> Vec<Vec<Edit>> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let pat = re(&format!(
        r"(?m)^([ \t]*)({IDENT})\s*=\s*(-?(?:0[xX][0-9a-fA-F]+|\d+)|{IDENT})\s*;[ \t]*\n([ \t]*)if\s*\("
    ));
    let mut out: Vec<Vec<Edit>> = vec![];
    for m in finditer(&pat, clean, part.opening + 1, part.end) {
        let x = text(group(clean, &m, 2));
        let value = text(group(clean, &m, 3));
        if x == value {
            continue;
        }
        let (start, if_end) = span(&m, 0);
        let paren = if_end - 1;
        let Some(cond_end) = close(clean, paren, part.end) else { continue };
        let cond = &clean[paren..=cond_end];
        if mentions(cond, &x) || re(&format!(r"(?<![\w.>])({IDENT})\s*\(")).search(cond, 0).is_some() {
            continue;
        }
        let Some(bm) = re(r"\A\s*break\s*;[ \t]*\n").search(&clean[cond_end + 1..part.end], 0) else { continue };
        let stmt_end = cond_end + 1 + bm[1].unwrap();
        // The enclosing loop: the innermost unclosed `{` before the assignment that opens a loop body.
        let Some(open) = enclosing_loop(clean, part.opening, start) else { continue };
        let Some(shut) = close(clean, open, part.end) else { continue };
        if mentions(&clean[shut..part.end], &x) {
            continue;
        }
        let assign_line = source[start..].iter().position(|&c| c == '\n').map(|p| start + p + 1).unwrap();
        let assign: Text = source[start..assign_line].to_vec();
        out.push(vec![(start, assign_line, vec![]), (stmt_end, stmt_end, assign)]);
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

fn enclosing_loop(clean: &[char], from: usize, at: usize) -> Option<usize> {
    let mut depth = 0i64;
    let mut i = at;
    while i > from {
        i -= 1;
        match clean[i] {
            '}' => depth += 1,
            '{' if depth > 0 => depth -= 1,
            '{' => {
                let before: String = clean[from..i].iter().collect();
                let before = before.trim_end();
                if before.ends_with("do") {
                    return Some(i);
                }
                if before.ends_with(')') {
                    let lead: Vec<char> = before.chars().collect();
                    let mut d = 0i64;
                    let mut k = lead.len();
                    while k > 0 {
                        k -= 1;
                        match lead[k] {
                            ')' => d += 1,
                            '(' => {
                                d -= 1;
                                if d == 0 {
                                    break;
                                }
                            }
                            _ => {}
                        }
                    }
                    let head: String = lead[..k].iter().collect();
                    let head = head.trim_end();
                    if head.ends_with("for") || head.ends_with("while") {
                        return Some(i);
                    }
                }
                // An `if`/`switch`/plain block: keep looking outward.
            }
            _ => {}
        }
    }
    None
}

/// `variants(source, name, header)`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let bounds = bound_edits(source, name, header);
    let sinks = sink_edits(source, name);
    let mut out: Vec<(Text, Text)> = vec![];
    let mut push = |family: &str, child: Text, out: &mut Vec<(Text, Text)>| {
        if child != source && !out.iter().any(|(_, t)| *t == child) {
            out.push((cs(family), child));
        }
    };
    for b in &bounds {
        push(BOUND, edit(source, b), &mut out);
    }
    for s in &sinks {
        push(SINK, edit(source, s), &mut out);
    }
    for b in &bounds {
        for s in &sinks {
            let overlap = b.iter().any(|(bs, be, _)| s.iter().any(|(ss, se, _)| bs < se && ss < be));
            if overlap {
                continue;
            }
            let mut all = b.clone();
            all.extend(s.iter().cloned());
            push(BOTH, edit(source, &all), &mut out);
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_bound_break_sink.variants" => {
            let header = a.get(2).map_or(vec![], |h| text(h));
            let v = variants(&text(a[0]), &text(a[1]), &header);
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PICKER: &str = "extern s16 gIds[];\nextern u8 gCount;\n\ns16 f(s16 a, s16 b) {\n    s16 i, j, v;\n    u8 hit;\n\n    i = 0;\n    do {\n        v = gIds[i + b];\n        hit = 0;\n        if (v == -1) break;\n        for (j = 0; j < gCount; j++) {\n            if (j != a && gIds[j] == v) hit = 1;\n        }\n        if (!hit) break;\n        i++;\n    } while (i < 2);\n    if (v == -1) return a;\n    return v;\n}\n";

    fn run(src: &str, header: &str) -> Vec<(String, String)> {
        variants(&cs(src), &cs("f"), &cs(header)).into_iter().map(|(f, t)| (text(&f), text(&t))).collect()
    }

    #[test]
    fn the_picker_gets_both_edits_in_one_child() {
        let out = run(PICKER, "");
        let both = out.iter().find(|(f, _)| f == BOTH).expect("combined child");
        assert!(both.1.contains("    u8 hit;\n    u8 n;\n"), "{}", both.1);
        assert!(both.1.contains("        if (v == -1) break;\n        hit = 0;\n        n = gCount;\n        for (j = 0; j < n; j++) {"), "{}", both.1);
        assert!(out.iter().any(|(f, _)| f == BOUND));
        assert!(out.iter().any(|(f, _)| f == SINK));
    }

    #[test]
    fn a_header_global_is_found() {
        let src = PICKER.replace("extern u8 gCount;\n", "");
        let out = run(&src, "extern u8 gCount;\n");
        assert!(out.iter().any(|(f, t)| f == BOUND && t.contains("n = gCount;")));
    }

    #[test]
    fn a_reset_read_after_the_loop_stays() {
        let src = PICKER.replace("    if (v == -1) return a;", "    if (hit) return a;");
        assert!(!run(&src, "").iter().any(|(f, _)| f == SINK));
    }

    #[test]
    fn a_reset_the_guard_reads_stays() {
        let src = PICKER.replace("if (v == -1) break;", "if (hit == v) break;");
        assert!(!run(&src, "").iter().any(|(f, _)| f == SINK));
    }

    #[test]
    fn a_loop_that_calls_keeps_the_global() {
        let src = PICKER.replace("if (j != a && gIds[j] == v) hit = 1;", "if (j != a && g(j) == v) hit = 1;");
        assert!(!run(&src, "").iter().any(|(f, _)| f == BOUND));
    }
}
