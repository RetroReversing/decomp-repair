//! call_result_reuse: a later local holding a call's result written as the earlier local that held the same callee's
//! result, once that one is dead (`speed = sqrtf(..); ... speedB = sqrtf(..);` -> `... speed = sqrtf(..);`).
//!
//! KMC GCC 2.7.2 -O1 (a 1311-instruction N64 car-collision pass): the second `sqrtf` result kept its own block-local
//! pseudo, which local-alloc tied to the builtin's output (`sqrt.s $f4` straight into it); in the target the result is
//! computed in `$f0` and copied (`mov.s $f4,$f0` in the delay slot), the shape of a multi-block (global) variable.
//! The game reused the loop above's `speed` for it (320 -> 10). Offered with the dropped name's declaration kept and
//! removed: an unused declaration still takes a pseudo number.
use super::csource::find;
use super::declaration_front::declaration_block;
use super::{cs, RustRepairMeta};

const FAMILY: &str = "call_result_reuse";
const LIMIT: usize = 8;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 163,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

fn wc(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Start offsets of `w` as a whole word (not a member name).
fn words(b: &[char], w: &str) -> Vec<usize> {
    let w: Vec<char> = w.chars().collect();
    (0..b.len())
        .filter(|&i| {
            b[i..].starts_with(&w)
                && (i == 0 || !(wc(b[i - 1]) || b[i - 1] == '.' || b[i - 1] == '>'))
                && b.get(i + w.len()).map_or(true, |c| !wc(*c))
        })
        .collect()
}

/// Declared locals: name -> type, and the declaration line index.
fn declared(lines: &[String], a: usize, b: usize) -> Vec<(String, String, usize)> {
    let mut out = Vec::new();
    for (k, l) in lines.iter().enumerate().take(b).skip(a) {
        let t = l.trim().trim_end_matches(';');
        let Some(sp) = t.find(char::is_whitespace) else { continue };
        let ty = &t[..sp];
        for v in t[sp..].split(',') {
            let v = v.trim();
            if !v.is_empty() && v.chars().all(wc) {
                out.push((v.to_string(), ty.to_string(), k));
            }
        }
    }
    out
}

/// Callee of the first reference to `v` when it is `v = callee(`.
fn assigned_call(b: &[char], at: usize, v: &str) -> Option<String> {
    let rest: String = b[at + v.chars().count()..].iter().take(80).collect();
    let rest = rest.trim_start().strip_prefix('=')?;
    if rest.starts_with('=') {
        return None;
    }
    let rest = rest.trim_start();
    let callee: String = rest.chars().take_while(|c| wc(*c)).collect();
    if callee.is_empty() || !rest[callee.len()..].trim_start().starts_with('(') {
        return None;
    }
    Some(callee)
}

fn drop_declaration(line: &str, v: &str) -> String {
    let ind = &line[..line.len() - line.trim_start().len()];
    let t = line.trim().trim_end_matches(';');
    let Some(sp) = t.find(char::is_whitespace) else { return line.to_string() };
    let rest: Vec<&str> = t[sp..].split(',').map(|x| x.trim()).filter(|x| *x != v).collect();
    if rest.is_empty() {
        return String::new();
    }
    format!("{ind}{} {};\n", &t[..sp], rest.join(", "))
}

/// Does a loop around `at` also hold one of the positions `refs`? Then a value `y` read there is read again on the next pass,
/// after whatever the loop sets in between, and writing a later local's call result into `y` would clobber it.
fn loop_around_reads(b: &[char], at: usize, refs: &[usize]) -> bool {
    let mut open: Vec<(usize, bool)> = vec![];
    for i in 0..at {
        match b[i] {
            '{' => {
                let head: String = b[..i].iter().collect();
                let head = head.trim_end();
                let is_loop = head.ends_with("do")
                    || (head.ends_with(')') && {
                        let mut depth = 0i32;
                        let mut start = None;
                        for (k, c) in head.char_indices().rev() {
                            match c {
                                ')' => depth += 1,
                                '(' => {
                                    depth -= 1;
                                    if depth == 0 {
                                        start = Some(k);
                                        break;
                                    }
                                }
                                _ => {}
                            }
                        }
                        start.is_some_and(|k| {
                            let w = head[..k].trim_end();
                            w.ends_with("for") || w.ends_with("while")
                        })
                    });
                open.push((i, is_loop));
            }
            '}' => {
                open.pop();
            }
            _ => {}
        }
    }
    open.iter().filter(|(_, l)| *l).any(|&(o, _)| {
        let mut depth = 0i32;
        let close = (o..b.len()).find(|&i| {
            match b[i] {
                '{' => depth += 1,
                '}' => depth -= 1,
                _ => {}
            }
            depth == 0
        });
        close.is_some_and(|c| refs.iter().any(|&r| r > o && r < c))
    })
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((s, e)) = find(source, name) else { return vec![] };
    let body: String = source[s..e].iter().collect();
    let Some((lines, a, b)) = declaration_block(&body) else { return vec![] };
    let decl_end: usize = lines[..b].iter().map(|l| l.chars().count()).sum();
    let chars: Vec<char> = body.chars().collect();
    let locals = declared(&lines, a, b);
    let mut out: Vec<(Vec<char>, Vec<char>)> = Vec::new();
    let refs: Vec<Vec<usize>> = locals.iter().map(|(v, _, _)| words(&chars, v).into_iter().filter(|&i| i >= decl_end).collect()).collect();
    for (xi, (x, xt, xline)) in locals.iter().enumerate() {
        let Some(&x0) = refs[xi].first() else { continue };
        let Some(callee) = assigned_call(&chars, x0, x) else { continue };
        for (yi, (y, yt, _)) in locals.iter().enumerate() {
            if yi == xi || yt != xt || out.len() >= LIMIT {
                continue;
            }
            let Some(&y0) = refs[yi].first() else { continue };
            if y0 >= x0 || refs[yi].iter().any(|&p| p > x0) || assigned_call(&chars, y0, y).as_deref() != Some(callee.as_str()) {
                continue;
            }
            if loop_around_reads(&chars, x0, &refs[yi]) {
                continue;
            }
            let mut t2: Vec<char> = chars.clone();
            for &p in refs[xi].iter().rev() {
                t2.splice(p..p + x.chars().count(), y.chars());
            }
            let renamed: String = t2.iter().collect();
            // Every renamed word is after the declarations, so they are still `lines[..b]`: an entry can span a blank
            // line (`declaration_block`), so its index is not a line number of the renamed text.
            let mut kept = lines[..b].to_vec();
            kept[*xline] = drop_declaration(&lines[*xline], x);
            let dropped = kept.concat() + &t2[decl_end..].iter().collect::<String>();
            for text in [renamed, dropped] {
                let mut t: Vec<char> = source[..s].to_vec();
                t.extend(text.chars());
                t.extend_from_slice(&source[e..]);
                if t != source && !out.iter().any(|(_, o)| *o == t) {
                    out.push((cs(FAMILY), t));
                }
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "call_result_reuse.variants" => {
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

    const SRC: &str = "void f(void)\n{\n    f32 a, b;\n    f32 speed;\n\n    speed = sqrtf(x);\n    g(speed);\n    b = sqrtf(y);\n    if (b != 0.0f) {\n        h(b);\n    }\n}\n";

    #[test]
    fn reuses_the_dead_result_local() {
        let out = all(SRC);
        assert_eq!(out.len(), 2);
        assert!(out[0].contains("    speed = sqrtf(y);\n    if (speed != 0.0f) {\n        h(speed);"));
        assert!(out[0].contains("f32 a, b;"));
        assert!(out[1].contains("    f32 a;\n    f32 speed;\n"));
    }

    #[test]
    fn a_blank_line_among_the_declarations_does_not_shift_the_dropped_one() {
        // a search that deleted a local left a blank line; the entry index then named a statement, and the drop panicked
        let src = SRC.replace("    f32 a, b;\n", "    s32 n;\n    \n    f32 a, b;\n").replace("\n\n    speed", "\n    speed");
        let out = all(&src);
        assert_eq!(out.len(), 2);
        assert!(out[1].contains("    s32 n;\n    \n    f32 a;\n    f32 speed;\n    speed = sqrtf(x);\n"), "{}", out[1]);
        // where a statement stood at the entry's index, the `;`-less line made the drop unwrap nothing
        let brace = "void f(void)\n{\n    s32 n;\n\n    f32 a;\n\n    f32 b;\n    if (n) {\n        a = sqrtf(x);\n        g(a);\n    }\n    b = sqrtf(y);\n    h(b);\n}\n";
        assert!(all(brace)[1].contains("    f32 a;\n\n    if (n) {\n"), "{}", all(brace)[1]);
    }

    #[test]
    fn keeps_a_local_still_read_later() {
        let src = SRC.replace("        h(b);\n", "        h(b, speed);\n");
        assert!(all(&src).is_empty());
    }

    #[test]
    fn needs_the_same_callee() {
        let src = SRC.replace("b = sqrtf(y)", "b = cosf(y)");
        assert!(all(&src).is_empty());
    }

    #[test]
    fn a_value_read_in_the_loop_that_sets_the_later_result_is_not_overwritten() {
        // `h(y)` reads the value set before the loop on every pass: `x = g(2)` written into `y` would clobber it
        let src = "void f(void) {\n    f32 y;\n    f32 x;\n    s32 i;\n    y = g(1);\n    i = 0;\n    do {\n        h(y);\n        x = g(2);\n        k(x);\n        i += 1;\n    } while (i < 4);\n}\n";
        assert!(all(src).is_empty(), "{:#?}", all(src));
        // the earlier local used only before a later loop is still reused
        let ok = "void f(void) {\n    f32 y;\n    f32 x;\n    s32 i;\n    y = g(1);\n    h(y);\n    i = 0;\n    do {\n        x = g(2);\n        k(x);\n        i += 1;\n    } while (i < 4);\n}\n";
        assert!(!all(ok).is_empty());
    }
}
