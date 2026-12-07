//! A local that holds a call's result, then is reused for an unrelated value in a block that leaves the loop, split in two.
//!
//! m2c and hand rewrites often give one local two lifetimes: `obj = allocZeroedChunk();` early, and later, in a block
//! that ends with `break;` or `return`, `obj = table[i];` once `obj` is dead. GCC 2.7.2's first scheduler
//! (sched.c `adjust_priority` / `birthing_insn_p`) raises an insn that makes a pseudo live to the block's highest
//! priority only when that pseudo is set exactly once (`reg_n_sets == 1`). With the local set twice, the copy of the
//! call's result (`move $s1, $v0`) stays right after the call; with one set per local it moves down to just before
//! the next call, and reorg puts it in that call's delay slot, as the target had. The second lifetime then gets a
//! register of its own from global alloc, often the same one, since the two never overlap.
//!
//! A KMC GCC 2.7.2 (`-G0 -mips3 -mgp32 -mfp32 -O2 -g`) N64 task function (349 instructions) needed it: the split alone
//! moved the copy into the delay slot but let the other long-lived pointer lose its saved register (25 -> 250); with
//! the join tail after an `if`/`else` copied into both arms as well (`cross_jump_join_tail`, which adds the other
//! pointer's references so it outranks the split local in global alloc) it matched (25 -> 0). Neither step helps alone
//! from the shared-local source, so besides the split (`call_result_local_split`) this offers the split combined with
//! every `cross_jump_tail_copy` child of it (`call_result_local_split_tail`).
//!
//! Only faithful splits are made: the local's address is never taken, the reuse sits in a braced block whose last
//! statement is `break;` or a `return`, and the local is never named after that block, so no later read can see
//! either value through the other name.

use super::{cross_jump_tail_copy, csource, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "call_result_local_split",
    families: &["call_result_local_split", "call_result_local_split_tail"],
    needs: &["source", "name"],
    order: 168,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const LIMIT: usize = 8;

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Positions where `name` occurs as a whole identifier (not a member after `.` or `->`).
fn occurrences(t: &[char], name: &[char], from: usize, to: usize) -> Vec<usize> {
    let mut out = Vec::new();
    let n = name.len();
    let mut i = from;
    while i + n <= to {
        if t[i..i + n] == *name
            && (i == 0 || !is_ident(t[i - 1]))
            && (i + n >= t.len() || !is_ident(t[i + n]))
        {
            let mut k = i;
            while k > 0 && t[k - 1] == ' ' {
                k -= 1;
            }
            let member = (k >= 1 && t[k - 1] == '.') || (k >= 2 && t[k - 2] == '-' && t[k - 1] == '>');
            if !member {
                out.push(i);
            }
            i += n;
        } else {
            i += 1;
        }
    }
    out
}

/// Index of the brace matching the `{` at `open`.
fn match_forward(t: &[char], open: usize) -> Option<usize> {
    let mut depth = 0i32;
    for (i, &c) in t.iter().enumerate().skip(open) {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

/// The innermost `{` that encloses `pos` (after `start`).
fn enclosing_open(t: &[char], start: usize, pos: usize) -> Option<usize> {
    let mut depth = 0i32;
    let mut i = pos;
    while i > start {
        i -= 1;
        match t[i] {
            '}' => depth += 1,
            '{' => {
                if depth == 0 {
                    return Some(i);
                }
                depth -= 1;
            }
            _ => {}
        }
    }
    None
}

/// Whether the statement at `p` is an assignment `name = ...` (not `==`).
fn assignment_at(t: &[char], p: usize, n: usize) -> bool {
    let mut k = p + n;
    while k < t.len() && t[k] == ' ' {
        k += 1;
    }
    if k + 1 >= t.len() || t[k] != '=' || t[k + 1] == '=' {
        return false;
    }
    let mut b = p;
    while b > 0 && (t[b - 1] == ' ' || t[b - 1] == '\t') {
        b -= 1;
    }
    b == 0 || matches!(t[b - 1], '\n' | ';' | '{' | '}')
}

/// Whether the right-hand side after `name =` at `p` is a call (an optional cast, then `ident(`).
fn call_rhs(t: &[char], p: usize, n: usize) -> bool {
    let mut k = p + n;
    while k < t.len() && t[k] != '=' {
        k += 1;
    }
    k += 1;
    let skip = |t: &[char], mut k: usize| {
        while k < t.len() && t[k].is_whitespace() {
            k += 1;
        }
        k
    };
    k = skip(t, k);
    if k < t.len() && t[k] == '(' {
        // a cast: `(T *)`
        let mut j = k + 1;
        while j < t.len() && t[j] != ')' && t[j] != '(' && t[j] != ';' {
            j += 1;
        }
        if j >= t.len() || t[j] != ')' {
            return false;
        }
        k = skip(t, j + 1);
    }
    let s = k;
    while k < t.len() && is_ident(t[k]) {
        k += 1;
    }
    if k == s || t[s].is_ascii_digit() {
        return false;
    }
    k = skip(t, k);
    k < t.len() && t[k] == '('
}

/// Whether the block `{ ... }` ending at `close` ends with `break;` or a `return` statement.
fn leaves(t: &[char], open: usize, close: usize) -> bool {
    let mut e = close;
    while e > open && t[e - 1].is_whitespace() {
        e -= 1;
    }
    if e == open || t[e - 1] != ';' {
        return false;
    }
    let mut s = e - 1;
    while s > open && !matches!(t[s - 1], ';' | '{' | '}') {
        s -= 1;
    }
    let stmt: String = t[s..e].iter().collect::<String>().trim().to_string();
    stmt == "break;" || stmt == "return;" || stmt.starts_with("return ") || stmt.starts_with("return(")
}

/// The local declarations `T name;` (one name, no initialiser, no array) at the head of the body that starts at `open`.
fn locals(t: &[char], open: usize, end: usize) -> Vec<(usize, usize, Vec<char>, Vec<char>)> {
    let mut out = Vec::new();
    let mut i = open + 1;
    while i < end {
        let ls = i;
        while i < end && t[i] != '\n' {
            i += 1;
        }
        let le = i;
        i += 1;
        let line: String = t[ls..le].iter().collect();
        let s = line.trim();
        if s.is_empty() || s.starts_with("//") || s.starts_with("/*") {
            continue;
        }
        if !s.ends_with(';') || s.contains(['=', '(', '{', '}']) || s.starts_with("return") {
            break;
        }
        if s.contains([',', '[']) {
            continue; // an array or a list of names: kept as declared
        }
        let body = &s[..s.len() - 1];
        let name_start = body.rfind(|c: char| !is_ident(c)).map(|x| x + 1).unwrap_or(0);
        let name = &body[name_start..];
        let ty = body[..name_start].trim_end();
        if name.is_empty() || ty.is_empty() || name.chars().next().unwrap().is_ascii_digit() {
            continue;
        }
        if ty.starts_with("extern") || ty.starts_with("static") || ty.starts_with("typedef") {
            continue;
        }
        out.push((ls, le, ty.chars().collect(), name.chars().collect()));
    }
    out
}

fn split_children(source: &[char], name: &[char]) -> Vec<Vec<char>> {
    let mut out = Vec::new();
    let Some((fs, fe)) = csource::find(source, name) else { return out };
    let Some(open) = (fs..fe).find(|&i| source[i] == '{') else { return out };
    for (_, le, ty, var) in locals(source, open, fe) {
        let n = var.len();
        let all = occurrences(source, &var, open, fe);
        if all.iter().any(|&p| p > 0 && source[p - 1] == '&') {
            continue;
        }
        let sets: Vec<usize> = all.iter().copied().filter(|&p| assignment_at(source, p, n)).collect();
        if sets.len() < 2 || !call_rhs(source, sets[0], n) {
            continue;
        }
        for &p in &sets[1..] {
            let Some(bo) = enclosing_open(source, open, p) else { continue };
            if bo == open {
                continue;
            }
            let Some(bc) = match_forward(source, bo) else { continue };
            if bc >= fe || !leaves(source, bo, bc) {
                continue;
            }
            if !occurrences(source, &var, bc, fe).is_empty() {
                continue;
            }
            // the first lifetime must have been set before this block
            if sets[0] >= bo {
                continue;
            }
            let mut fresh: Vec<char> = var.clone();
            fresh.extend("_2".chars());
            let mut k = 2;
            while !occurrences(source, &fresh, 0, source.len()).is_empty() {
                k += 1;
                fresh = var.clone();
                fresh.extend(format!("_{k}").chars());
            }
            let renames = occurrences(source, &var, p, bc);
            let mut t: Vec<char> = Vec::with_capacity(source.len() + 32);
            let mut last = 0;
            // the declaration, right after the original one
            let indent: Vec<char> = {
                let ls = source[..le].iter().rposition(|&c| c == '\n').map(|x| x + 1).unwrap_or(0);
                source[ls..le].iter().take_while(|c| c.is_whitespace()).copied().collect()
            };
            let mut decl: Vec<char> = vec!['\n'];
            decl.extend(indent);
            decl.extend(ty.iter());
            if !ty.ends_with(&['*']) {
                decl.push(' ');
            }
            decl.extend(fresh.iter());
            decl.push(';');
            t.extend_from_slice(&source[..le]);
            t.extend(decl);
            last = last.max(le);
            for &r in &renames {
                t.extend_from_slice(&source[last..r]);
                t.extend(fresh.iter());
                last = r + n;
            }
            t.extend_from_slice(&source[last..]);
            out.push(t);
            if out.len() >= LIMIT {
                return out;
            }
        }
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let mut out: Vec<(Vec<char>, Vec<char>)> = Vec::new();
    let splits = split_children(source, name);
    for t in &splits {
        out.push(("call_result_local_split".chars().collect(), t.clone()));
    }
    let mut combined = 0;
    for t in &splits {
        for (_, c) in cross_jump_tail_copy::variants(t, name) {
            if combined >= LIMIT {
                break;
            }
            out.push(("call_result_local_split_tail".chars().collect(), c));
            combined += 1;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "call_result_local_split.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::cs;

    fn run(src: &str) -> Vec<(String, String)> {
        variants(&cs(src), &cs("f"))
            .into_iter()
            .map(|(f, t)| (f.iter().collect(), t.iter().collect()))
            .collect()
    }

    const SRC: &str = "void f(void) {\n    f32 hit[3];\n    u32 e0, e1;\n    u8 *obj;\n    u8 *other;\n    s32 i;\n\n    obj = (u8 *)alloc();\n    *(void **)(obj + 4) = make();\n    other = gA[0];\n    for (i = 0; i < 3; i++) {\n        step(obj);\n        if (hit(obj, other)) {\n            obj = gTable[*(s32 *)(other + 0x1EC)];\n            if (c) {\n                *(u16 *)(other + 0x1A) |= 8;\n                anim(other, *(u16 *)(obj + 0x42));\n            } else {\n                *(u16 *)(other + 0x1A) |= 8;\n                anim(other, *(u16 *)(obj + 0x46));\n            }\n            *(u16 *)(other + 0x1A) |= 1;\n            break;\n        }\n        wait(1);\n    }\n    end();\n}\n";

    #[test]
    fn reused_call_result_local_is_split_in_the_leaving_block() {
        let res = run(SRC);
        let split: Vec<_> = res.iter().filter(|(f, _)| f == "call_result_local_split").collect();
        assert_eq!(split.len(), 1, "{res:?}");
        let t = &split[0].1;
        assert!(t.contains("    u8 *obj;\n    u8 *obj_2;\n"), "{t}");
        assert!(t.contains("obj_2 = gTable["), "{t}");
        assert!(t.contains("(obj_2 + 0x42)") && t.contains("(obj_2 + 0x46)"), "{t}");
        assert!(t.contains("step(obj);") && t.contains("hit(obj, other)"), "{t}");
    }

    #[test]
    fn split_is_offered_with_the_join_tail_copied_into_both_arms() {
        let res = run(SRC);
        let both: Vec<_> = res.iter().filter(|(f, _)| f == "call_result_local_split_tail").collect();
        assert!(!both.is_empty(), "{res:?}");
        let t = &both[0].1;
        assert!(t.contains("obj_2 = gTable["), "{t}");
        assert_eq!(t.matches("|= 1;").count(), 2, "{t}");
    }

    #[test]
    fn no_split_when_the_local_is_read_after_the_block() {
        let src = SRC.replace("    end();\n", "    end(obj);\n");
        assert!(run(&src).is_empty());
    }

    #[test]
    fn no_split_when_the_block_falls_through() {
        let src = SRC.replace("            break;\n", "");
        assert!(run(&src).is_empty());
    }

    #[test]
    fn no_split_when_the_first_value_is_not_a_call() {
        let src = SRC.replace("obj = (u8 *)alloc();", "obj = gB;");
        assert!(run(&src).is_empty());
    }

    #[test]
    fn no_split_when_the_address_is_taken() {
        let src = SRC.replace("step(obj);", "step(&obj);");
        assert!(run(&src).is_empty());
    }
}
