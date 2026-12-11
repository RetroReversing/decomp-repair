//! Rust-only repair: a loop pointer's copy made inside an `if` arm, set before the `if` and set again after the step.
//!
//! GCC 2.7.2 (SN64 `-G0 -mips3 -O2`) treats a copy `q = p;` of a loop's pointer as a general induction variable when
//! `q` is set once per iteration, and loop.c then reduces every `q->field` read to an offset off the strength-reduced
//! pointer: no register of its own, no `move`. A copy made in the arm of an `if` is "maybe never" run and stays a
//! register, but the target's `move $s3,$s1` sat in the delay slot of the arm's guard branch, which is where a copy
//! made *before* the `if` ends up (the second scheduler's first insn of the arm is the arm's own work, and the copy,
//! with no user in the block, is the last thing sched1 emits). A copy made before the `if` alone is reduced away
//! (a record walker at 335); a copy set twice in the loop is not an induction variable (`n_times_set > 1`), and the
//! second set, after the pointer's step, is dead and flow deletes it once loop.c has counted it. A 524-instruction
//! primitive-list function (SN GCC 2.7.2, `-G0 -mips3 -O2`) went from 60 to 0 with the copy moved before the guard and
//! `q = p;` written after `p++;`.
//!
//! One child per `if (...) { T *q = p; ... p++; ... }` inside a loop: `q` is declared at the top, set before the `if`,
//! and set again after the arm's `p++;` (or `++p;`). Offered only when every use of `q` comes before that step and
//! the guard does not change `p`.
use super::integer_repair_support::{edit, view};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "loop_copy_second_set",
    families: &["loop_copy_second_set"],
    needs: &["source", "name"],
    order: 23,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "loop_copy_second_set";
type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Index just past the bracket that closes the one at `open`.
fn matching(t: &[char], open: usize, a: char, b: char) -> Option<usize> {
    let mut depth = 0i64;
    for (i, &c) in t.iter().enumerate().skip(open) {
        if c == a {
            depth += 1;
        } else if c == b {
            depth -= 1;
            if depth == 0 {
                return Some(i + 1);
            }
        }
    }
    None
}

fn words(t: &[char]) -> Vec<(usize, String)> {
    let mut out = vec![];
    let mut i = 0;
    while i < t.len() {
        if ident_char(t[i]) && !t[i].is_ascii_digit() {
            let j = (i..t.len()).find(|&j| !ident_char(t[j])).unwrap_or(t.len());
            out.push((i, s(&t[i..j])));
            i = j;
        } else if t[i].is_ascii_digit() {
            i = (i..t.len()).find(|&j| !ident_char(t[j])).unwrap_or(t.len());
        } else {
            i += 1;
        }
    }
    out
}

/// `&p` taking the pointer variable itself (not `&p->field`, `&p[i]` or `&p.field`, which only read it).
fn whole_address_taken(body: &[char], p: &str) -> bool {
    let t = s(body);
    t.match_indices('&').any(|(i, _)| {
        let rest = t[i + 1..].trim_start();
        match rest.strip_prefix(p) {
            Some(tail) => !tail.starts_with(ident_char) && !tail.starts_with("->") && !tail.starts_with('.') && !tail.starts_with('['),
            None => false,
        }
    })
}

/// True when the position sits inside a `while`, `for` or `do` body.
fn in_loop(t: &[char], top: usize, at: usize) -> bool {
    let mut stack: Vec<bool> = vec![];
    let mut head = top;
    for i in top..at {
        match t[i] {
            '{' => {
                let header = s(&t[head..i]);
                let h = header.trim_start();
                let looped = ["while", "for", "do"].iter().any(|k| h.starts_with(k) && !h[k.len()..].starts_with(ident_char));
                stack.push(looped);
                head = i + 1;
            }
            '}' => {
                stack.pop();
                head = i + 1;
            }
            ';' => head = i + 1,
            _ => {}
        }
    }
    stack.iter().any(|&b| b)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let t = &part.clean;
    let (top, end) = (part.opening + 1, part.end.saturating_sub(1));
    let mut out: Vec<(Text, Text)> = vec![];
    for (at, w) in words(&t[top..end]) {
        let at = at + top;
        if w != "if" || at == 0 || !matches!(t[..at].iter().rev().find(|c| !c.is_whitespace()), Some(';' | '{' | '}')) {
            continue;
        }
        let Some(open) = (at + 2..end).find(|&i| !t[i].is_whitespace()).filter(|&i| t[i] == '(') else { continue };
        let Some(close) = matching(t, open, '(', ')') else { continue };
        let Some(brace) = (close..end).find(|&i| !t[i].is_whitespace()).filter(|&i| t[i] == '{') else { continue };
        let Some(after) = matching(t, brace, '{', '}') else { continue };
        let body = &t[brace + 1..after - 1];
        let condition = s(&t[open + 1..close - 1]);
        // The first statement: `Type *q = p;`.
        let Some(first) = body.iter().position(|&c| c == ';') else { continue };
        let lead = body.iter().take_while(|c| c.is_whitespace()).count();
        let statement = s(&body[lead..first]);
        let Some((left, right)) = statement.split_once('=') else { continue };
        let (left, right) = (left.trim_end(), right.trim());
        if right.is_empty() || !right.chars().all(ident_char) || right.chars().next().is_some_and(|c| c.is_ascii_digit()) {
            continue;
        }
        let q: String = left.chars().rev().take_while(|c| ident_char(*c)).collect::<String>().chars().rev().collect();
        let declared = left[..left.len() - q.len()].trim_end();
        if q.is_empty() || q == right || !declared.ends_with('*') || declared.trim_end_matches('*').trim().is_empty() {
            continue;
        }
        let p = right;
        // The guard must not change `p`.
        let plain = condition.replace("==", "").replace("!=", "").replace("<=", "").replace(">=", "");
        if plain.contains("++") || plain.contains("--") || plain.contains('=') || whole_address_taken(part.body(), p) {
            continue;
        }
        // `q` lives only in this arm; the step of `p` comes after its last use.
        let all = words(&t[top..end]);
        let total = all.iter().filter(|(_, n)| *n == q).count();
        let inner = words(body).iter().filter(|(_, n)| *n == q).count();
        if total != inner {
            continue;
        }
        let step = [format!("{p}++;"), format!("++{p};")]
            .iter()
            .filter_map(|pat| {
                let text = s(body);
                text.rfind(pat.as_str()).map(|b| (text[..b].chars().count(), pat.chars().count()))
            })
            .max();
        let Some((step_at, step_len)) = step else { continue };
        let step_end = step_at + step_len;
        if words(&body[step_end..]).iter().any(|(_, n)| *n == q) {
            continue;
        }
        // The step is a direct statement of the arm (brace depth 0 of the body).
        let depth = body[..step_at].iter().fold(0i64, |d, &c| d + (c == '{') as i64 - (c == '}') as i64);
        if depth != 0 || !in_loop(t, top, at) {
            continue;
        }
        let indent: String = t[..at].iter().rev().take_while(|c| **c == ' ' || **c == '\t').collect::<String>().chars().rev().collect();
        let first_end = brace + 1 + first + 1;
        let edits = vec![
            (top, top, cs(&format!("\n    {declared}{q};"))),
            (at, at, cs(&format!("{q} = {p};\n{indent}"))),
            (brace + 1 + lead, first_end, vec![]),
            (brace + 1 + step_end, brace + 1 + step_end, cs(&format!("\n{indent}    {q} = {p};"))),
        ];
        out.push((cs(FAMILY), edit(source, &edits)));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_copy_second_set.variants" => {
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
        variants(&cs(src), &cs("f")).iter().map(|(_, t)| s(t)).collect()
    }

    const WALK: &str = "void f(Obj *obj) {\n    Prim *p;\n    s32 n;\n    p = obj->prims;\n    while (p->code != 0) {\n        if ((p->code & 0x7C) == 0x3C) {\n            Prim *q = p;\n\n            n = g(&p->vert[0]);\n            if (n > 0 || (q->page & 0x80)) {\n                h(p);\n            }\n            p++;\n        }\n    }\n}\n";

    #[test]
    fn sets_the_copy_before_the_guard_and_again_after_the_step() {
        let out = run(WALK);
        assert_eq!(out.len(), 1, "{out:?}");
        let t = &out[0];
        assert!(t.contains("    Prim *q;"), "{t}");
        assert!(t.contains("q = p;\n        if ((p->code & 0x7C) == 0x3C) {"), "{t}");
        assert!(t.contains("p++;\n            q = p;"), "{t}");
        assert!(!t.contains("Prim *q = p;"), "{t}");
    }

    #[test]
    fn leaves_a_copy_used_after_the_step_and_a_non_loop() {
        let late = WALK.replace("            p++;\n", "            p++;\n            k(q);\n");
        assert!(run(&late).is_empty());
        let flat = "void f(Obj *p) {\n    if (p->code == 1) {\n        Prim *q = p;\n        g(q->page);\n        p++;\n    }\n}\n";
        assert!(run(flat).is_empty());
    }

    #[test]
    fn leaves_a_guard_that_changes_the_pointer() {
        assert!(run(&WALK.replace("(p->code & 0x7C) == 0x3C", "p++ != 0")).is_empty());
    }
}
