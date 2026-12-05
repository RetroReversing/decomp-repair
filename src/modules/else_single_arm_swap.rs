//! Rust-only repair: an `if`/`else` of two single statements written with the opposite test and the arms exchanged.
//!
//! `if (x != 0) { a = 2; } else { a = 1; }` and `if (x == 0) { a = 1; } else { a = 2; }` are one program, but GCC 2.8
//! lays the arms out in source order, so jump2's cross-jumping and the branch inversions it then makes happen in another
//! order. In a 5,800-instruction N64 menu handler (SN GCC 2.8.1 `-O2`) the `else` arm's `sel = 1` cross-jumped with an
//! earlier `sel = 1` arm and turned it into a lone jump, which jump2 inverted before reorg; written the other way round
//! the earlier arm kept its jump, so reorg redirected both jumps past a now-redundant `lui` and deleted it: 530 -> 420.
//! (The arms' order, not the stores, is the difference; a hypothesis from the dumps, not checked in the compiler source.)
//!
//! One child per `if (C) { S1 } else { S2 }` whose arms are one statement each (no braces, `return` or `goto`).
use super::integer_repair_support::{edit, view};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "else_single_arm_swap",
    families: &["else_single_arm_swap"],
    needs: &["source", "name"],
    order: 94,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "else_single_arm_swap";
const LIMIT: usize = 32;
type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn word_at(t: &[char], i: usize, w: &str) -> bool {
    let w: Vec<char> = w.chars().collect();
    i + w.len() <= t.len()
        && t[i..i + w.len()] == *w
        && (i == 0 || !ident_char(t[i - 1]))
        && t.get(i + w.len()).is_none_or(|c| !ident_char(*c))
}

fn skip_ws(t: &[char], mut i: usize, end: usize) -> usize {
    while i < end && t[i].is_whitespace() {
        i += 1;
    }
    i
}

/// One past the bracket matching the opener at `i`.
fn close(t: &[char], i: usize, end: usize) -> Option<usize> {
    let (open, shut) = (t[i], if t[i] == '(' { ')' } else { '}' });
    let mut depth = 0i64;
    for k in i..end {
        if t[k] == open {
            depth += 1;
        } else if t[k] == shut {
            depth -= 1;
            if depth == 0 {
                return Some(k + 1);
            }
        }
    }
    None
}

fn single(t: &[char]) -> bool {
    let body = s(t);
    !body.contains('{') && body.matches(';').count() == 1 && !body.contains("return") && !body.contains("goto")
}

/// The opposite of the condition `c` (the text inside the parentheses).
fn negate(c: &str) -> String {
    let c = c.trim();
    let top_level_only = |op: &str| {
        let mut depth = 0i64;
        let b: Vec<char> = c.chars().collect();
        let mut hits = vec![];
        for i in 0..b.len() {
            match b[i] {
                '(' | '[' => depth += 1,
                ')' | ']' => depth -= 1,
                _ => {}
            }
            if depth == 0 && s(&b[i..(i + op.len()).min(b.len())]) == op {
                hits.push(i);
            }
        }
        hits
    };
    if !top_level_only("&&").is_empty() || !top_level_only("||").is_empty() || c.contains('?') {
        return format!("!({c})");
    }
    let ne = top_level_only("!=");
    let eq = top_level_only("==");
    match (ne.len(), eq.len()) {
        (1, 0) => format!("{}=={}", &c[..ne[0]], &c[ne[0] + 2..]),
        (0, 1) => format!("{}!={}", &c[..eq[0]], &c[eq[0] + 2..]),
        _ => format!("!({c})"),
    }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let t = &part.clean;
    let (top, end) = (part.opening + 1, part.end.saturating_sub(1));
    let mut out = vec![];
    for i in top..end {
        if out.len() >= LIMIT || !word_at(t, i, "if") {
            continue;
        }
        let p = skip_ws(t, i + 2, end);
        if t.get(p) != Some(&'(') {
            continue;
        }
        let Some(pc) = close(t, p, end) else { continue };
        let a = skip_ws(t, pc, end);
        if t.get(a) != Some(&'{') {
            continue;
        }
        let Some(ac) = close(t, a, end) else { continue };
        let e = skip_ws(t, ac, end);
        if !word_at(t, e, "else") {
            continue;
        }
        let b = skip_ws(t, e + 4, end);
        if t.get(b) != Some(&'{') {
            continue;
        }
        let Some(bc) = close(t, b, end) else { continue };
        if !single(&t[a + 1..ac - 1]) || !single(&t[b + 1..bc - 1]) {
            continue;
        }
        let cond = negate(&s(&source[p + 1..pc - 1]));
        let edits = vec![
            (p + 1, pc - 1, cs(&cond)),
            (a + 1, ac - 1, source[b + 1..bc - 1].to_vec()),
            (b + 1, bc - 1, source[a + 1..ac - 1].to_vec()),
        ];
        out.push((cs(FAMILY), edit(source, &edits)));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "else_single_arm_swap.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn swaps_the_arms_with_the_opposite_test() {
        let src = "void f(void) {\n    if (x != 0) {\n        a = 2;\n    } else {\n        a = 1;\n    }\n}\n";
        let res = variants(&cs(src), &cs("f"));
        assert_eq!(res.len(), 1);
        assert_eq!(s(&res[0].1), "void f(void) {\n    if (x == 0) {\n        a = 1;\n    } else {\n        a = 2;\n    }\n}\n");
        let and = "void f(void) {\n    if (x && y) { a = 2; } else { a = 1; }\n}\n";
        assert!(s(&variants(&cs(and), &cs("f"))[0].1).contains("if (!(x && y)) { a = 1; } else { a = 2; }"));
    }

    #[test]
    fn leaves_longer_arms_and_returns() {
        let src = "void f(void) {\n    if (x) { a = 2; b = 3; } else { a = 1; }\n    if (y) { return; } else { a = 1; }\n}\n";
        assert!(variants(&cs(src), &cs("f")).is_empty());
    }
}
