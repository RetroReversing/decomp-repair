//! result_flag_constant_returns: a result local set to a constant and then, under a guard, to a truth value
//! (`ret = 1; if (g) { ret = x != 0; } ... return ret;`), written as the constant returns it stands for
//! (`if (g && x == 0) { return 0; } return 1;`), with the local's other constant assignments on the way to the
//! single `return ret;` returned where they are made.
//!
//! An N64 game's 608-instruction results screen (KMC GCC 2.7.2, `-G0 -mips3 -mgp32 -mfp32 -O2`) stalled at 195
//! with the result local in `$a0` and the guard's two compare values in `$v1`/`$v0` where the target had `$a0`/`$v1`
//! and the result in `$v0`. The result local is global to the blocks, so local-alloc gives the compare's block-local
//! values `$v0` first and global-alloc can no longer give the result its copy preference. Written as constant
//! returns, jump.c's store-flag pass rebuilds the same `sltu` from `return 0;`/`return 1;`, but the 1 is now the
//! hard return register set before the compare (`addiu $v0,$zero,1` in the branch's delay slot), so local-alloc
//! keeps the compare off `$v0`: 195 -> 60 there. Ternaries, `||`, `if`/`else`, `goto`, `switch`, other result types
//! and direct value returns (`return x != 0;`) all left the compare in `$v0`. The same register rule as
//! `guarded_compare_return_branch` (SN GCC 2.7.2 `-O1`), in the shape a result local leaves.

use super::pattern_repairs::{finditer, group, re_m};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "result_flag_constant_returns";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "result_flag_constant_returns",
    families: &["result_flag_constant_returns"],
    needs: &["source", "name"],
    order: 184,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Whether `e` has a top-level `&&`, `||`, `?:` or comma (so it needs parentheses beside `&&`).
fn needs_parens(e: &str) -> bool {
    let mut depth = 0i32;
    let c: Vec<char> = e.chars().collect();
    for i in 0..c.len() {
        match c[i] {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '?' | ',' if depth == 0 => return true,
            '|' if depth == 0 && c.get(i + 1) == Some(&'|') => return true,
            _ => {}
        }
    }
    false
}

/// The single top-level `==` or `!=` of `e`, if `e` is one equality test and nothing else at the top level.
fn top_equality(e: &[char]) -> Option<usize> {
    let mut depth = 0i32;
    let mut found = None;
    let mut i = 0;
    while i < e.len() {
        let c = e[i];
        let next = e.get(i + 1).copied();
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            _ if depth != 0 => {}
            '?' | ',' => return None,
            '&' if next == Some('&') => return None,
            '|' if next == Some('|') => return None,
            '<' | '>' if next != Some('>') && next != Some('<') && !(c == '>' && i > 0 && e[i - 1] == '-') => {
                if next == Some('=') || (i > 0 && e[i - 1] != c) {
                    return None;
                }
            }
            '=' | '!' if next == Some('=') => {
                if found.is_some() {
                    return None;
                }
                found = Some(i);
                i += 1;
            }
            _ => {}
        }
        i += 1;
    }
    found
}

/// The negation of a truth value: `a != b` becomes `a == b` and the reverse, anything else `!(e)`.
fn negate(e: &str) -> String {
    let c: Vec<char> = e.chars().collect();
    if let Some(i) = top_equality(&c) {
        let lhs: String = c[..i].iter().collect();
        let rhs: String = c[i + 2..].iter().collect();
        let op = if c[i] == '!' { "==" } else { "!=" };
        return format!("{} {} {}", lhs.trim(), op, rhs.trim());
    }
    if let Some(rest) = e.strip_prefix('!') {
        if rest.chars().all(|ch| is_ident(ch) || ch == '.' || ch == '>' || ch == '-') {
            return rest.to_string();
        }
    }
    format!("!({e})")
}

/// Index just after the balanced `{ ... }` block that starts at `open` (`t[open] == '{'`).
fn block_end(t: &[char], open: usize) -> Option<usize> {
    let mut depth = 0i32;
    for (k, &c) in t.iter().enumerate().skip(open) {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(k + 1);
                }
            }
            _ => {}
        }
    }
    None
}

fn skip_ws(t: &[char], mut i: usize) -> usize {
    while i < t.len() && t[i].is_whitespace() {
        i += 1;
    }
    i
}

fn starts_with(t: &[char], i: usize, s: &str) -> bool {
    let s: Vec<char> = s.chars().collect();
    i + s.len() <= t.len() && t[i..i + s.len()] == s[..]
}

/// A `V = <integer literal>;` that is the last statement of the block ending at `close` (`t[close] == '}'`): its
/// span (start of the line's text, end after `;`) and the literal.
fn trailing_constant(t: &[char], close: usize, var: &str) -> Option<(usize, usize, String)> {
    let mut e = close;
    while e > 0 && t[e - 1].is_whitespace() {
        e -= 1;
    }
    if e == 0 || t[e - 1] != ';' {
        return None;
    }
    let mut s = e - 1;
    while s > 0 && !matches!(t[s - 1], ';' | '{' | '}') {
        s -= 1;
    }
    let stmt: String = t[s..e - 1].iter().collect();
    let (lhs, rhs) = stmt.split_once('=')?;
    let lit = rhs.trim();
    if lhs.trim() != var || lit.is_empty() || !lit.chars().all(|c| c.is_ascii_digit() || c == '-') {
        return None;
    }
    let s = skip_ws(t, s);
    Some((s, e, lit.to_string()))
}

pub fn variants(source: &[char], _name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let pat = re_m(
        r"^([ \t]*)([A-Za-z_]\w*)\s*=\s*(-?\d+)\s*;[ \t]*\n[ \t]*if\s*\(([^{};\n]+)\)\s*\{\s*([A-Za-z_]\w*)\s*=\s*([^;{}\n]+);\s*\}",
    );
    let mut out: Vec<(Vec<char>, Vec<char>)> = Vec::new();
    for m in finditer(&pat, source, 0, source.len()) {
        let (Some(start), Some(end)) = (m[0], m[1]) else { continue };
        let indent: String = group(source, &m, 1).iter().collect();
        let var: String = group(source, &m, 2).iter().collect();
        let first: String = group(source, &m, 3).iter().collect();
        let guard: String = group(source, &m, 4).iter().collect::<String>().trim().to_string();
        let var2: String = group(source, &m, 5).iter().collect();
        let value: String = group(source, &m, 6).iter().collect::<String>().trim().to_string();
        if var != var2 || (first != "0" && first != "1") {
            continue;
        }
        // The value must be a truth value: a single equality test, or a `!x`.
        let vc: Vec<char> = value.chars().collect();
        if top_equality(&vc).is_none() && !value.starts_with('!') {
            continue;
        }
        if value.split(|c: char| !is_ident(c)).any(|w| w == var) {
            continue;
        }
        // From the pair to `return V;`: only closing braces and `else { ... }` blocks that end in `V = <lit>;`.
        let mut edits: Vec<(usize, usize, String)> = Vec::new();
        let mut i = end;
        let ret_span;
        loop {
            i = skip_ws(source, i);
            if i >= source.len() {
                ret_span = None;
                break;
            }
            if source[i] == '}' {
                i += 1;
                continue;
            }
            if starts_with(source, i, "else") && !source.get(i + 4).is_some_and(|&c| is_ident(c)) {
                let open = skip_ws(source, i + 4);
                if source.get(open) != Some(&'{') {
                    ret_span = None;
                    break;
                }
                let Some(close_end) = block_end(source, open) else {
                    ret_span = None;
                    break;
                };
                let Some((s, e, lit)) = trailing_constant(source, close_end - 1, &var) else {
                    ret_span = None;
                    break;
                };
                edits.push((s, e, format!("return {lit};")));
                i = close_end;
                continue;
            }
            if starts_with(source, i, "return") {
                let after = skip_ws(source, i + 6);
                let ve = after + var.len();
                if starts_with(source, after, &var) && source.get(ve).is_some_and(|&c| !is_ident(c)) {
                    let semi = skip_ws(source, ve);
                    if source.get(semi) == Some(&';') {
                        // the `return V;` must close the function
                        let close = skip_ws(source, semi + 1);
                        if source.get(close) == Some(&'}') {
                            let mut ls = i;
                            while ls > 0 && matches!(source[ls - 1], ' ' | '\t') {
                                ls -= 1;
                            }
                            let mut le = semi + 1;
                            if source.get(le) == Some(&'\n') {
                                le += 1;
                            }
                            ret_span = Some((ls, le));
                            break;
                        }
                    }
                }
            }
            ret_span = None;
            break;
        }
        let Some((rs, re_end)) = ret_span else { continue };
        let other = if first == "1" { "0" } else { "1" };
        // `V = first; if (g) V = value;` returns `other` exactly when g holds and the value differs from `first`.
        let cond = if first == "1" { negate(&value) } else { value.clone() };
        let g = if needs_parens(&guard) { format!("({guard})") } else { guard.clone() };
        let c2 = if needs_parens(&cond) { format!("({cond})") } else { cond };
        let replacement = format!(
            "{indent}if ({g} && {c2}) {{\n{indent}    return {other};\n{indent}}}\n{indent}return {first};"
        );
        edits.push((start, end, replacement));
        edits.push((rs, re_end, String::new()));
        edits.sort_by_key(|e| e.0);
        let mut candidate: Vec<char> = Vec::with_capacity(source.len() + 32);
        let mut pos = 0;
        for (s, e, r) in &edits {
            candidate.extend_from_slice(&source[pos..*s]);
            candidate.extend(r.chars());
            pos = *e;
        }
        candidate.extend_from_slice(&source[pos..]);
        // Drop the local's declaration when nothing else names it.
        let text: String = candidate.iter().collect();
        let uses = text.split(|c: char| !is_ident(c)).filter(|w| *w == var).count();
        let candidate: Vec<char> = if uses == 1 {
            let decl = re_m(&format!(r"^[ \t]*(?:[A-Za-z_]\w*\s+)+{}\s*;[ \t]*\n", var));
            let cc: Vec<char> = text.chars().collect();
            match finditer(&decl, &cc, 0, cc.len()).into_iter().next() {
                Some(d) => match (d[0], d[1]) {
                    (Some(s), Some(e)) => cc[..s].iter().chain(cc[e..].iter()).copied().collect(),
                    _ => cc,
                },
                None => cc,
            }
        } else {
            text.chars().collect()
        };
        if candidate != source && !out.iter().any(|(_, t)| *t == candidate) {
            out.push((cs(FAMILY), candidate));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "result_flag_constant_returns.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(f, t)| {
            assert_eq!(f, cs(FAMILY));
            t.iter().collect()
        }).collect()
    }

    // The results screen's tail (KMC GCC 2.7.2 -O2): 195 -> 60 with this rewrite alone.
    const TAIL: &str = "s32 f(void *arg0) {
    s32 ret;

    if (total >= limit) {
        work(arg0);
        ret = 1;
        if (D_8008582C.level == 2) {
            ret = D_80123BCC != 0;
        }
    } else {
        playSfx(0x43);
        ret = 0;
    }
    return ret;
}
";

    #[test]
    fn writes_the_result_flag_as_constant_returns() {
        let out = texts(TAIL);
        assert_eq!(out.len(), 1);
        assert_eq!(
            out[0],
            "s32 f(void *arg0) {

    if (total >= limit) {
        work(arg0);
        if (D_8008582C.level == 2 && D_80123BCC == 0) {
            return 0;
        }
        return 1;
    } else {
        playSfx(0x43);
        return 0;
    }
}
"
        );
    }

    #[test]
    fn a_zero_default_and_a_negated_value() {
        let out = texts("s32 f(s32 a, s32 *p) {\n    s32 r;\n    s32 k;\n\n    k = a;\n    r = 0;\n    if (a || k) {\n        r = !*p;\n    }\n    return r;\n}\n");
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("    if ((a || k) && !*p) {\n        return 1;\n    }\n    return 0;\n}"));
        assert!(!out[0].contains("s32 r;"));
    }

    #[test]
    fn leaves_other_shapes_alone() {
        // the value is not a truth value
        assert!(texts("s32 f(s32 a) {\n    s32 r;\n    r = 1;\n    if (a) {\n        r = a + 2;\n    }\n    return r;\n}\n").is_empty());
        // a statement between the pair and the return
        assert!(texts("s32 f(s32 a) {\n    s32 r;\n    r = 1;\n    if (a) {\n        r = a != 3;\n    }\n    g();\n    return r;\n}\n").is_empty());
        // an else arm that does not end in a constant for the result
        assert!(texts("s32 f(s32 a) {\n    s32 r;\n    if (a) {\n        r = 1;\n        if (b) {\n            r = a != 3;\n        }\n    } else {\n        r = g();\n    }\n    return r;\n}\n").is_empty());
        // the result is returned through something else
        assert!(texts("s32 f(s32 a) {\n    s32 r;\n    r = 1;\n    if (a) {\n        r = a != 3;\n    }\n    return r + 1;\n}\n").is_empty());
    }
}
