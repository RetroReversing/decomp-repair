//! Keep a dead float conversion the target has: `if (c) { f = x->frame; }` with `f` (a `f64` local) never read, where
//! the target still has `lwc1 $f2; cvt.d.s $f2, $f2` in the block. Flow deletes a dead conversion and a volatile read
//! keeps only the `lwc1`. A read of `f` that survives flow and that jump2 deletes keeps both: the conversion is used,
//! jump2 cross-jumps identical arms and deletes the branch and its compare. jump.c's `delete_computation` then walks
//! back from the compare and deletes the conversion as well unless something that is not a plain insn sits between
//! them, so the compare comes in two levels: the outer one (`f > 0.0`) is not the last use of `f` and leaves the
//! conversion alone; the inner one (`f < 1.0`, the last use) is reached through the outer branch and its walk stops
//! at that jump or its label (SN64 GCC 2.8.1 jump.c, read in the source; measured on one function).
//! The arms are the statements that follow the `if` (the straight-line run up to the next control statement), written
//! out in each arm and in an `else`, so cross-jumping merges them back into the one copy the target has. When nothing
//! follows but another `if (G->...)` on a global pointer, the pointer's load is the statement: `q = G;` in each arm
//! and the next `if` reads `q`. A 148-instruction N64 combo handler went 310 -> 0 with this on both of its reads
//! (together with the per-function `-mfp32` profile, which puts the double in `$f2`).
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{re, span};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "dead_float_extend_keep";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 170,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn is_word(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

fn skip_ws(t: &[char], mut i: usize) -> usize {
    while i < t.len() && t[i].is_whitespace() {
        i += 1;
    }
    i
}

/// Index of the last non-space char before `i`, if any.
fn prev_nonws(t: &[char], i: usize) -> Option<usize> {
    (0..i).rev().find(|&k| !t[k].is_whitespace())
}

/// The bracket matching the one at `open` (`(`/`{`), scanning forward.
fn close_of(t: &[char], open: usize) -> Option<usize> {
    let (o, c) = match t[open] {
        '(' => ('(', ')'),
        '{' => ('{', '}'),
        _ => return None,
    };
    let mut depth = 0i32;
    for (k, &ch) in t.iter().enumerate().skip(open) {
        if ch == o {
            depth += 1;
        } else if ch == c {
            depth -= 1;
            if depth == 0 {
                return Some(k);
            }
        }
    }
    None
}

/// The bracket matching the one at `close` (`)`/`}`), scanning backward.
fn open_of(t: &[char], close: usize) -> Option<usize> {
    let (o, c) = match t[close] {
        ')' => ('(', ')'),
        '}' => ('{', '}'),
        _ => return None,
    };
    let mut depth = 0i32;
    for k in (0..=close).rev() {
        if t[k] == c {
            depth += 1;
        } else if t[k] == o {
            depth -= 1;
            if depth == 0 {
                return Some(k);
            }
        }
    }
    None
}

fn word_at(t: &[char], i: usize, word: &str) -> bool {
    let w: Vec<char> = word.chars().collect();
    i + w.len() <= t.len()
        && t[i..i + w.len()] == w[..]
        && (i == 0 || !is_word(t[i - 1]))
        && (i + w.len() == t.len() || !is_word(t[i + w.len()]))
}

fn has_word(t: &[char], word: &str) -> bool {
    (0..t.len()).any(|i| word_at(t, i, word))
}

fn replace_word(t: &[char], from: &str, to: &str) -> Vec<char> {
    let mut out = Vec::new();
    let mut i = 0;
    let n = from.chars().count();
    while i < t.len() {
        if word_at(t, i, from) {
            out.extend(to.chars());
            i += n;
        } else {
            out.push(t[i]);
            i += 1;
        }
    }
    out
}

const CONTROL: &[&str] = &["if", "else", "for", "while", "do", "switch", "return", "goto", "break", "continue", "case", "default"];

/// The straight-line run of simple statements starting at `i`: (end, text). Stops at a brace, a control statement,
/// a label or a declaration-looking statement.
fn run_after(t: &[char], i: usize) -> (usize, String) {
    let mut end = i;
    let mut k = skip_ws(t, i);
    loop {
        if k >= t.len() || matches!(t[k], '{' | '}' | ';') || CONTROL.iter().any(|w| word_at(t, k, w)) {
            break;
        }
        // one statement up to its `;`, with balanced parentheses and no braces or labels
        let mut depth = 0i32;
        let mut j = k;
        let mut ok = false;
        while j < t.len() {
            match t[j] {
                '(' => depth += 1,
                ')' => depth -= 1,
                '{' | '}' => break,
                ':' if depth == 0 => break,
                ';' if depth == 0 => {
                    ok = true;
                    break;
                }
                _ => {}
            }
            j += 1;
        }
        if !ok {
            break;
        }
        end = j + 1;
        k = skip_ws(t, end);
    }
    let text: String = t[i..end].iter().collect::<String>().trim().to_string();
    (end, text)
}

/// One step: the last eligible dead `f64` assignment in the function, rewritten. `None` when there is none.
fn step(source: &[char], name: &[char]) -> Option<Vec<char>> {
    let part = view(source, name)?;
    let body = part.body();
    let base = part.opening + 1;
    if re(r"\b(?:asm|__asm|__asm__)\b").search(body, 0).is_some() {
        return None;
    }
    let decls = re(r"(?:^|[;{}])[ \t\n]*(?:f64|double)[ \t]+([A-Za-z_]\w*)[ \t]*;").find_all(body);
    let mut best: Option<(usize, Vec<(usize, usize, Vec<char>)>)> = None;
    for decl in decls {
        let (ns, ne) = span(&decl, 1);
        let var: String = body[ns..ne].iter().collect();
        let decl_end = span(&decl, 0).1;
        // every other mention is an assignment at a statement's start, or a read of the compare this writes
        let mut assigns = Vec::new();
        let mut dead = true;
        for i in 0..body.len() {
            if i == ns || !word_at(body, i, &var) {
                continue;
            }
            let after = skip_ws(body, i + var.len());
            let is_assign = after < body.len()
                && body[after] == '='
                && body.get(after + 1) != Some(&'=')
                && prev_nonws(body, i).map(|p| matches!(body[p], '{' | ';' | '}')).unwrap_or(false);
            let rest: String = body[i..(i + var.len() + 8).min(body.len())].iter().collect();
            let ours = rest.starts_with(&format!("{var} > 0.0)")) || rest.starts_with(&format!("{var} < 1.0)"));
            if is_assign {
                assigns.push(i);
            } else if !ours {
                dead = false;
                break;
            }
        }
        if !dead {
            continue;
        }
        for &at in assigns.iter().rev() {
            let Some(semi) = (at..body.len()).find(|&k| body[k] == ';') else { continue };
            let Some(ob) = prev_nonws(body, at) else { continue };
            let cb = skip_ws(body, semi + 1);
            if body[ob] != '{' || cb >= body.len() || body[cb] != '}' || close_of(body, ob) != Some(cb) {
                continue;
            }
            let Some(cp) = prev_nonws(body, ob) else { continue };
            if body[cp] != ')' {
                continue;
            }
            let Some(op) = open_of(body, cp) else { continue };
            let Some(kw) = prev_nonws(body, op) else { continue };
            if kw < 1 || !word_at(body, kw - 1, "if") {
                continue;
            }
            let if_start = kw - 1;
            if word_at(body, skip_ws(body, cb + 1), "else") {
                continue;
            }
            let eq = (at..semi).find(|&k| body[k] == '=').unwrap();
            let rhs: Vec<char> = body[eq + 1..semi].to_vec();
            let rhs_text: String = rhs.iter().collect::<String>().trim().to_string();
            let unpinned = re(r"^\*[ \t]*\([ \t]*volatile[ \t]+(?:f32|float)[ \t]*\*[ \t]*\)[ \t]*&[ \t]*")
                .search(&cs(&rhs_text), 0)
                .map(|m| rhs_text.chars().skip(span(&m, 0).1).collect::<String>())
                .unwrap_or(rhs_text.clone());
            let cond: String = body[op..=cp].iter().collect();
            let (run_end, run) = run_after(body, cb + 1);
            let mut edits: Vec<(usize, usize, Vec<char>)> = Vec::new();
            let (arm, end, tail) = if !run.is_empty() {
                (run.clone(), run_end, String::new())
            } else {
                // nothing follows but `if (G->...) { ... }` on a global pointer: its load is the statement
                let next = skip_ws(body, cb + 1);
                if !word_at(body, next, "if") {
                    continue;
                }
                let op2 = skip_ws(body, next + 2);
                if op2 >= body.len() || body[op2] != '(' {
                    continue;
                }
                let Some(cp2) = close_of(body, op2) else { continue };
                let ob2 = skip_ws(body, cp2 + 1);
                if ob2 >= body.len() || body[ob2] != '{' {
                    continue;
                }
                let Some(cb2) = close_of(body, ob2) else { continue };
                let g0 = skip_ws(body, op2 + 1);
                let mut g1 = g0;
                while g1 < body.len() && is_word(body[g1]) {
                    g1 += 1;
                }
                if g1 == g0 || body.get(g1) != Some(&'-') || body.get(g1 + 1) != Some(&'>') {
                    continue;
                }
                let global: String = body[g0..g1].iter().collect();
                let ext = re(&format!(r"\bextern[ \t]+([A-Za-z_]\w*)[ \t]*\*[ \t]*{global}[ \t]*;"));
                let Some(found) = ext.search(&part.clean, 0) else { continue };
                if span(&found, 0).0 > part.opening
                    || re(&format!(r"[\w*][ \t]*\*?[ \t]*\b{global}[ \t]*[;,=\[]")).search(body, 0).is_some()
                {
                    continue;
                }
                let (ts, te) = span(&found, 1);
                let ty: String = part.clean[ts..te].iter().collect();
                let pointer = ["q", "q1", "q2", "q3", "nextPtr"].iter().find(|w| !has_word(&part.clean, w))?.to_string();
                let renamed: String = replace_word(&body[next..=cb2], &global, &pointer).iter().collect();
                edits.push((base + decl_end, base + decl_end, cs(&format!("\n    {ty} *{pointer};"))));
                (format!("{pointer} = {global};"), cb2 + 1, format!("\n    {renamed}"))
            };
            let text = format!(
                "if {cond} {{\n        {var} = {unpinned};\n        if ({var} > 0.0) {{ if ({var} < 1.0) {{ {arm} }} else {{ {arm} }} }} else {{ {arm} }}\n    }} else {{\n        {arm}\n    }}{tail}"
            );
            edits.push((base + if_start, base + end, cs(&text)));
            if best.as_ref().map(|(p, _)| if_start > *p).unwrap_or(true) {
                best = Some((if_start, edits));
            }
            break;
        }
    }
    let (_, edits) = best?;
    let refs: Vec<(usize, usize, Vec<char>)> = edits;
    Some(edit(source, &refs.iter().map(|(a, b, c)| (*a, *b, c.clone())).collect::<Vec<_>>()))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let mut output = Vec::new();
    let mut current = source.to_vec();
    // the last read first (an earlier one may need the pointer load of the `if` after it), then all of them together
    for _ in 0..8 {
        let Some(next) = step(&current, name) else { break };
        current = next;
        output.push((cs(FAMILY), current.clone()));
    }
    if output.len() > 1 {
        // the combined child is the one worth judging first
        let last = output.pop().unwrap();
        output.insert(0, last);
    }
    output
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "dead_float_extend_keep.variants" if args.len() == 2 => {
            let children = variants(&text(args[0]), &text(args[1]));
            Some(list(&children, |(family, child)| tuple(&[s(family), s(child)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "extern Obj *gA;\nextern Obj *gB;\nextern s32 gBeat;\nextern s32 gStep;\n\
void f(Obj *o)\n{\n    s32 m;\n    f64 f;\n\n    start();\n    if (gA->anim == 0x17B) {\n        f = *(volatile f32 *)&gA->frame;\n    }\n    if (gB->anim == 0x18B) {\n        f = gB->frame;\n    }\n    gBeat += gStep;\n    m = gBeat % 144;\n    input(0);\n    if (m) {\n        go();\n    }\n}\n";

    #[test]
    fn keeps_both_conversions_with_nested_compares() {
        let children = variants(&cs(SOURCE), &cs("f"));
        assert_eq!(children.len(), 2);
        let child: String = children[0].1.iter().collect();
        let run = "gBeat += gStep;\n    m = gBeat % 144;\n    input(0);";
        assert!(child.contains("    Obj *q;"), "{child}");
        assert!(child.contains("f = gA->frame;\n        if (f > 0.0) { if (f < 1.0) { q = gB; } else { q = gB; } } else { q = gB; }\n    } else {\n        q = gB;\n    }"), "{child}");
        assert!(child.contains("if (q->anim == 0x18B) {\n        f = q->frame;"), "{child}");
        assert!(child.contains(&format!("if (f > 0.0) {{ if (f < 1.0) {{ {run} }} else {{ {run} }} }} else {{ {run} }}")), "{child}");
        assert!(child.contains(&format!("}} else {{\n        {run}\n    }}\n    if (m) {{")), "{child}");
        assert!(!child.contains("volatile"));
        // the second if alone is the other child
        let single: String = children[1].1.iter().collect();
        assert!(single.contains("f = *(volatile f32 *)&gA->frame;\n    }"), "{single}");
        assert!(variants(&children[0].1, &cs("f")).is_empty());
    }

    #[test]
    fn declines_a_read_variable_or_an_else() {
        for source in [
            SOURCE.replace("input(0);", "input(f);"),
            SOURCE.replace("        f = gB->frame;\n    }", "        f = gB->frame;\n    } else {\n        go();\n    }").replace("        f = *(volatile f32 *)&gA->frame;\n    }\n", "        go();\n    }\n"),
            SOURCE.replace("f64 f;", "f32 f;"),
        ] {
            let children = variants(&cs(&source), &cs("f"));
            assert!(children.is_empty(), "{source}\n{:?}", children.first().map(|c| c.1.iter().collect::<String>()));
        }
    }
}
