//! Rust-only repair: a loop that stores literals and array symbols through a pointer each pass
//! (`M2C_FIELD(p, s32 **, 8) = D_table; M2C_FIELD(p, s32 *, 0) = 6;`), written as a real loop with the stored values
//! in locals set among the assignments before it (`source = D_table; kind = 6;`), its one-shot fences opened.
//!
//! An SN64 GCC 2.8.1 text builder (503 instructions, `-O2 -mfp64 -fno-strength-reduce`) fills sixteen row records in
//! its opening loop with the target's `lui; addiu $t0` and `addiu $a3, $zero, 6` in the preheader, then `sw $t0`,
//! `sw $a3` in the body. The saved best was a backward-goto loop (`rows: { ... } if (i < 0x10) goto rows;`) with the
//! values as literals and one store in a `do { } while (0)` fence: 470. As a `do`/`while` it was 120 (the literals
//! are rebuilt in the body: with `-fno-strength-reduce` loop.c does not move them); the values in locals, with the
//! fence kept, 60; with the fence opened too, 0. Where the locals are set is bytes as well: just before the loop 120,
//! after the counter's `i = 0;` 0, so each place in the run of assignments before the loop is its own child.
//! `goto_backward_loop` made the loop alone; no family held a stored symbol or literal in a local before a loop
//! (`loop_store_literal_local` needs a global stored and compared, `store_constant_web` one field's literals).
//!
//! For each loop (a `do`/`while`, or a label whose only `goto` is the `if (c) goto label;` that ends it) whose body
//! stores, at its top level through a pointer, field or index, a literal or a symbol declared `extern T name[]`: the
//! loop as `do { } while (c);`, every `do { .. } while (0);` fence at the body's top level opened, each distinct stored
//! value in a new local (`T *` for a symbol, `s32` for a literal) set at one place of the run of plain statements
//! before the loop (one child per place, nearest the loop last).
use super::csource::blank;
use super::renderer_loop_shapes::{
    apply, close, declarations_end, fresh, function, identifier, indent_of, is_ident, literal, loops, occurrences,
    skip_ws, statement_end, token_end, word_at, Function,
};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "loop_store_operand_locals";
const PLACES: usize = 8; // statements before the loop where the locals may be set

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 1000,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

/// A loop found in the function: its whole span, its body's text (inside the braces) and its condition.
struct Loop {
    start: usize,
    stop: usize,
    body: String,
    cond: String,
}

fn blanked(text: &str) -> String {
    blank(&text.chars().collect::<Vec<_>>()).iter().collect()
}

/// Labels: `name:` at a statement's start whose only `goto` is an `if (c) goto name;` after its body.
fn goto_loops(f: &Function) -> Vec<Loop> {
    let b = f.clean.as_bytes();
    let mut out = vec![];
    let mut i = f.open + 1;
    while i < f.end {
        if !(is_ident(b[i]) && !is_ident(b[i - 1])) {
            i += 1;
            continue;
        }
        let e = token_end(b, i);
        let word = &f.clean[i..e];
        let colon = skip_ws(b, e);
        let prev = f.clean[..i].trim_end().as_bytes().last().copied();
        if !identifier(word) || b.get(colon) != Some(&b':') || b.get(colon + 1) == Some(&b':')
            || !matches!(prev, Some(b';') | Some(b'{') | Some(b'}'))
            || ["default", "case"].contains(&word)
        {
            i = e.max(i + 1);
            continue;
        }
        let uses = occurrences(b, f.open, f.end, word);
        let gotos: Vec<usize> = uses.iter().copied().filter(|&u| u != i).collect();
        if gotos.len() != 1 || gotos[0] < colon {
            i = e;
            continue;
        }
        let g = gotos[0];
        // `if (c) goto name;` ending the loop
        let before = f.clean[..g].trim_end();
        if !before.ends_with("goto") {
            i = e;
            continue;
        }
        let goto_at = before.len() - 4;
        let close_paren = f.clean[..goto_at].trim_end();
        if !close_paren.ends_with(')') {
            i = e;
            continue;
        }
        let rp = close_paren.len() - 1;
        let Some(lp) = (0..rp).rev().find(|&k| b[k] == b'(' && close(b, k) == Some(rp + 1)) else {
            i = e;
            continue;
        };
        let if_at = f.clean[..lp].trim_end().len();
        if if_at < 2 || !word_at(b, if_at - 2, "if") {
            i = e;
            continue;
        }
        let if_at = if_at - 2;
        let semi = skip_ws(b, g + word.len());
        if b.get(semi) != Some(&b';') {
            i = e;
            continue;
        }
        let head = skip_ws(b, colon + 1);
        let body = if b.get(head) == Some(&b'{') {
            match close(b, head) {
                Some(end) if skip_ws(b, end) == if_at => f.text[head + 1..end - 1].to_string(),
                _ => {
                    i = e;
                    continue;
                }
            }
        } else {
            f.text[head..if_at].to_string()
        };
        let inner = blanked(&body);
        if inner.contains("goto") || inner.contains("break") || inner.contains("continue") || inner.contains("case ") {
            i = e;
            continue;
        }
        let cond = f.text[lp + 1..rp].trim().to_string();
        out.push(Loop { start: i, stop: semi + 1, body, cond });
        i = semi + 1;
    }
    out
}

fn do_loops(f: &Function) -> Vec<Loop> {
    let b = f.clean.as_bytes();
    loops(b, f.open + 1, f.end)
        .into_iter()
        .filter(|l| b[l.0] == b'd')
        .filter_map(|(start, open, end, stop)| {
            let w = skip_ws(b, end);
            let p = skip_ws(b, w + 5);
            let q = close(b, p)?;
            let cond = f.text[p + 1..q - 1].trim().to_string();
            (cond != "0").then(|| Loop { start, stop, body: f.text[open + 1..end - 1].to_string(), cond })
        })
        .collect()
}

/// The body with its top-level `do { S } while (0);` fences replaced by `S`.
fn open_fences(body: &str) -> String {
    let clean = blanked(body);
    let b = clean.as_bytes();
    let mut edits = vec![];
    let mut i = 0;
    let mut depth = 0i32;
    while i < b.len() {
        match b[i] {
            b'{' => depth += 1,
            b'}' => depth -= 1,
            _ => {}
        }
        if depth == 0 && word_at(b, i, "do") {
            let open = skip_ws(b, i + 2);
            if b.get(open) == Some(&b'{') {
                if let Some(end) = close(b, open) {
                    let w = skip_ws(b, end);
                    if word_at(b, w, "while") {
                        let p = skip_ws(b, w + 5);
                        if let Some(q) = close(b, p) {
                            let semi = skip_ws(b, q);
                            let inner = &clean[open + 1..end - 1];
                            if clean[p + 1..q - 1].trim() == "0" && b.get(semi) == Some(&b';')
                                && !inner.contains("break") && !inner.contains("continue")
                            {
                                edits.push((i, semi + 1, body[open + 1..end - 1].trim().to_string()));
                                i = semi + 1;
                                continue;
                            }
                        }
                    }
                }
            }
        }
        i += 1;
    }
    apply(body, edits).unwrap_or_else(|| body.to_string())
}

/// `extern T name[...];` declarations: name -> `T *`.
fn array_symbols(text: &str) -> Vec<(String, String)> {
    let mut out = vec![];
    for line in text.lines() {
        let l = line.trim();
        let Some(rest) = l.strip_prefix("extern ") else { continue };
        let Some(br) = rest.find('[') else { continue };
        if !rest.ends_with("];") || rest.contains('(') || rest.contains(',') {
            continue;
        }
        let head = rest[..br].trim_end();
        let start = head.rfind(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).map_or(0, |p| p + 1);
        let name = &head[start..];
        let ty = head[..start].trim();
        if identifier(name) && !ty.is_empty() && !ty.contains('*') {
            out.push((name.to_string(), format!("{ty} *")));
        }
    }
    out
}

/// The top-level stores of `body` through a pointer, field or index whose value is a literal or one of `arrays`:
/// (value span start, end, value text).
fn stored_values(body: &str, arrays: &[(String, String)]) -> Vec<(usize, usize, String)> {
    let clean = blanked(body);
    let b = clean.as_bytes();
    let mut out = vec![];
    let mut at = skip_ws(b, 0);
    while at < b.len() {
        if b[at] == b'{' {
            let Some(end) = close(b, at) else { break };
            at = skip_ws(b, end);
            continue;
        }
        let Some(semi) = statement_end(b, at, b.len()) else { break };
        let stmt = &clean[at..semi];
        let mut depth = 0i32;
        let mut eq = None;
        for (k, c) in stmt.bytes().enumerate() {
            match c {
                b'(' | b'[' => depth += 1,
                b')' | b']' => depth -= 1,
                b'=' if depth == 0 => {
                    let p = if k > 0 { stmt.as_bytes()[k - 1] } else { b' ' };
                    let n = stmt.as_bytes().get(k + 1).copied().unwrap_or(b' ');
                    if n != b'=' && !b"=!<>+-*/&|^%".contains(&p) {
                        eq = Some(k);
                    }
                    break;
                }
                _ => {}
            }
        }
        if let Some(k) = eq {
            let lhs = stmt[..k].trim();
            let through = lhs.starts_with('*') || lhs.contains("->") || lhs.contains('[') || lhs.contains('.')
                || lhs.starts_with("M2C_FIELD");
            let value = stmt[k + 1..].trim();
            if through && !value.is_empty()
                && (literal(value).is_some() || arrays.iter().any(|(n, _)| n == value))
            {
                let vs = at + k + 1 + (stmt[k + 1..].len() - stmt[k + 1..].trim_start().len());
                out.push((vs, vs + value.len(), body[vs..vs + value.len()].to_string()));
            }
        }
        at = skip_ws(b, semi + 1);
    }
    out
}

/// The starts of the plain statements (no braces, no labels) just before `start`, nearest last, at most PLACES.
fn places(f: &Function, start: usize) -> Vec<usize> {
    let b = f.clean.as_bytes();
    let mut out = vec![start];
    let mut at = start;
    while out.len() < PLACES {
        let before = f.clean[..at].trim_end();
        if !before.ends_with(';') || before.len() <= f.open + 1 {
            break;
        }
        let semi = before.len() - 1;
        let prev = f.clean[..semi].rfind([';', '{', '}', ':']).unwrap_or(f.open);
        if prev < f.open || b[prev] != b';' && b[prev] != b'{' {
            break;
        }
        let s = skip_ws(b, prev + 1);
        let stmt = &f.clean[s..semi];
        if prev == f.open || stmt.contains('{') || stmt.contains(':') || !stmt.contains('=')
            || s < declarations_end(f)
        {
            break;
        }
        out.push(s);
        at = s;
    }
    out.reverse();
    out
}

/// `(family, child)`: see the module comment.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(f) = function(source, name) else { return vec![] };
    let arrays = array_symbols(&f.text);
    let mut found = goto_loops(&f);
    found.extend(do_loops(&f));
    let decl_at = declarations_end(&f);
    let decl_indent = indent_of(&f.text, decl_at);
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    for lp in found {
        let body = open_fences(&lp.body);
        let stores = stored_values(&body, &arrays);
        if stores.is_empty() {
            continue;
        }
        // one local per distinct value, in first-store order
        let mut values: Vec<(String, String, String)> = vec![]; // (value, local, type)
        let mut taken = f.text.clone();
        for (_, _, v) in &stores {
            if values.iter().any(|x| &x.0 == v) {
                continue;
            }
            let (base, ty) = match arrays.iter().find(|(n, _)| n == v) {
                Some((_, t)) => ("source", t.clone()),
                None => ("kind", "s32 ".to_string()),
            };
            let local = fresh(&taken, base);
            taken.push_str(&format!(" {local} "));
            values.push((v.clone(), local, ty));
        }
        let edits: Vec<(usize, usize, String)> = stores
            .iter()
            .map(|(s, e, v)| (*s, *e, values.iter().find(|x| &x.0 == v).unwrap().1.clone()))
            .collect();
        let Some(body) = apply(&body, edits) else { continue };
        let indent = indent_of(&f.text, lp.start);
        let head = if body.starts_with('\n') { String::new() } else { format!("\n{indent}    ") };
        let new_loop = format!("do {{{head}{}\n{indent}}} while ({});", body.trim_end(), lp.cond);
        let decls: String = values.iter().map(|(_, l, t)| format!("{t}{l};\n{decl_indent}")).collect();
        let sets = |ind: &str| -> String { values.iter().map(|(v, l, _)| format!("{l} = {v};\n{ind}")).collect() };
        for place in places(&f, lp.start) {
            let mut edits = vec![(decl_at, decl_at, decls.clone())];
            if place == lp.start {
                edits.push((lp.start, lp.stop, sets(&indent) + &new_loop));
            } else if place == decl_at {
                edits[0].2.push_str(&sets(&indent_of(&f.text, place)));
                edits.push((lp.start, lp.stop, new_loop.clone()));
            } else {
                edits.push((place, place, sets(&indent_of(&f.text, place))));
                edits.push((lp.start, lp.stop, new_loop.clone()));
            }
            if decl_at > place {
                continue;
            }
            if let Some(child) = apply(&f.text, edits) {
                out.push((cs(FAMILY), cs(&child)));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_store_operand_locals.variants" => {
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

    const GOTO: &str = "extern char D_tab[];\nextern char D_rows[];\nvoid f(s32 a) {\n    char *p;\n    s32 i;\n\n    a = a + 1;\n    i = 0;\n    p = D_rows;\n    rows: {\n        do { M2C_FIELD(p, s32 *, 0xC) = a; } while (0); M2C_FIELD(p, s32 **, 8) = D_tab;\n        M2C_FIELD(p, s32 *, 0) = 6;\n        p += 0x10;\n        i += 1;\n    }\nif (i < 0x10) goto rows;\n    g(i);\n}\n";

    #[test]
    fn makes_the_goto_loop_a_do_loop_with_its_stored_values_in_locals_set_before_it() {
        let out = run(GOTO);
        assert_eq!(out.len(), 4, "{out:#?}");
        let want = "    char *p;\n    s32 i;\n\n    char *source;\n    s32 kind;\n    a = a + 1;\n    i = 0;\n    source = D_tab;\n    kind = 6;\n    p = D_rows;\n    do {\n";
        assert!(out[2].contains(want), "{}", out[2]);
        assert!(out[2].contains("M2C_FIELD(p, s32 *, 0xC) = a; M2C_FIELD(p, s32 **, 8) = source;\n        M2C_FIELD(p, s32 *, 0) = kind;\n"), "{}", out[2]);
        assert!(out[2].contains("        i += 1;\n    } while (i < 0x10);\n    g(i);\n"), "{}", out[2]);
        assert!(!out[2].contains("rows:") && !out[2].contains("while (0)"), "{}", out[2]);
        // nearest the loop last: set right before the `do`
        assert!(out[3].contains("    p = D_rows;\n    source = D_tab;\n    kind = 6;\n    do {\n"), "{}", out[3]);
        assert!(out[0].contains("    s32 kind;\n    source = D_tab;\n    kind = 6;\n    a = a + 1;\n"), "{}", out[0]);
    }

    #[test]
    fn a_do_loop_gets_the_same_treatment() {
        let src = "extern char D_tab[];\nvoid f(void) {\n    char *p;\n    s32 i;\n\n    i = 0;\n    do {\n        M2C_FIELD(p, s32 **, 8) = D_tab;\n        p += 0x10;\n        i += 1;\n    } while (i < 4);\n}\n";
        let out = run(src);
        assert_eq!(out.len(), 2, "{out:#?}");
        assert!(out[1].contains("    i = 0;\n    source = D_tab;\n    do {\n        M2C_FIELD(p, s32 **, 8) = source;\n"), "{}", out[1]);
    }

    #[test]
    fn leaves_loops_storing_nothing_invariant_and_labels_with_other_gotos() {
        assert!(run("void f(void) {\n    s32 i;\n    i = 0;\n    do {\n        x[i] = i;\n        i += 1;\n    } while (i < 4);\n}\n").is_empty());
        let two = "extern char D_tab[];\nvoid f(char *p) {\n    s32 i;\n    i = 0;\nL:\n    p->a = D_tab;\n    if (h()) goto L;\n    if (i < 4) goto L;\n}\n";
        assert!(run(two).is_empty());
        // a local array is not a symbol
        assert!(run("void f(char *p) {\n    s32 i;\n    i = 0;\n    do {\n        p->a = buf;\n        i++;\n    } while (i < 4);\n}\n").is_empty());
    }
}
