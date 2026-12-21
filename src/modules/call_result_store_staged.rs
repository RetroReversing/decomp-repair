//! Rust-only repair: a value computed from a call and stored straight into an element, staged in a local the function no
//! longer needs: `T[k] = f() % 8;` -> `r = f() % 8; T[k] = r;`.
//!
//! GCC then keeps the result in that local's register and schedules the store later (a 479-instruction N64 phase
//! dispatcher, 240 -> 5; a fresh block-scoped local gave 235). A rule cannot say it: the local must be dead there, which
//! is read from every later mention of it.
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, slice, Edit};
use super::wave3_m_util::strip;
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

const FAMILY: &str = "call_result_store_staged";
const LIMIT: usize = 12;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 164,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn text(t: &[char]) -> String {
    t.iter().collect()
}

/// Whether a `for`, `while` or `do` block encloses `at`.
fn in_loop(part: &View, at: usize) -> bool {
    let clean = &part.clean;
    let mut depth = 0i64;
    let head = re(r"\b(?:for|while)\s*$");
    for i in (part.opening + 1..at).rev() {
        match clean[i] {
            '}' => depth += 1,
            '{' if depth > 0 => depth -= 1,
            '{' => {
                let before = strip(slice(clean, part.opening, i));
                if before.ends_with(&cs("do")) {
                    return true;
                }
                if before.ends_with(&[')']) {
                    let (mut parens, mut open) = (0i64, None);
                    for j in (0..before.len()).rev() {
                        parens += (before[j] == ')') as i64 - (before[j] == '(') as i64;
                        if parens == 0 {
                            open = Some(j);
                            break;
                        }
                    }
                    if open.is_some_and(|j| head.search(&before[..j], 0).is_some()) {
                        return true;
                    }
                }
            }
            _ => {}
        }
    }
    false
}

/// Whether what `local` holds after `at` is never read: its next mention, if any, assigns it from something else.
fn dead_after(part: &View, local: &str, at: usize) -> bool {
    let rest = slice(&part.clean, at, part.end);
    let Some(next) = re(&format!(r"(?<![\w.>]){local}\b")).search(rest, 0) else { return true };
    let start = next[0].unwrap();
    let before = strip(&rest[..start]);
    if !before.is_empty() && !matches!(before.last(), Some(';' | '{' | '}' | ':' | ')' | '(')) {
        return false;
    }
    let assigns = re(&format!(r"{local}\s*=(?!=)([^;]*);"));
    let Some(set) = assigns.match_at(rest, start) else { return false };
    re(&format!(r"(?<![\w.>]){local}\b")).search(&rest[set[2].unwrap()..set[3].unwrap()], 0).is_none()
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    if re(r"\b(?:goto|asm|__asm__|setjmp|longjmp)\b").search(slice(clean, part.opening, part.end), 0).is_some() {
        return vec![];
    }
    let locals: Vec<String> = finditer(&re_m(&format!(r"^[ \t]*(?:s32|u32|int)[ \t]+({IDENT})\s*;")), clean, part.opening, part.end)
        .iter()
        .map(|m| text(group(clean, m, 1)))
        .collect();
    let store = re_m(&format!(r"^([ \t]*)({IDENT}\s*\[[^\[\];{{}}]+\])\s*=(?!=)\s*([^;{{}}=]+);"));
    let call = re(&format!(r"\b(?!(?:sizeof|M2C_FIELD|M2C_BITWISE)\b){IDENT}\s*\((?!\s*\*)"));
    let cast = re(r"\(\s*(?:s8|u8|s16|u16|s32|u32|int|f32)\s*\)");
    let mut out: Vec<(Text, Text)> = vec![];
    for hit in finditer(&store, clean, part.opening, part.end) {
        let (start, end) = (hit[0].unwrap(), hit[1].unwrap());
        let value = group(source, &hit, 3).to_vec();
        if call.search(&super::csource::sub(&cast, &value, &[]), 0).is_none() || in_loop(&part, start) {
            continue;
        }
        for local in &locals {
            let mention = re(&format!(r"(?<![\w.>]){local}\b"));
            if mention.search(slice(clean, start, end), 0).is_some() || !dead_after(&part, local, end) {
                continue;
            }
            let indent = text(group(source, &hit, 1));
            let replacement = format!("{indent}{local} = {};\n{indent}{} = {local};", text(&value), text(group(source, &hit, 2)));
            let edits: Vec<Edit> = vec![(start, end, cs(&replacement))];
            out.push((cs(FAMILY), edit(source, &edits)));
            if out.len() >= LIMIT {
                return out;
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "call_result_store_staged.variants" => Some(list(&variants(&super::fmt::text(a[0]), &super::fmt::text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn stages_in_a_dead_local_only() {
        let out = run("void f(void) {\n    s32 live;\n    s32 r;\n    live = 1;\n    T[0] = (s32)g() % 8;\n    r = 2;\n    h(live, r);\n}\n");
        assert_eq!(out.len(), 1, "{out:?}");
        assert!(out[0].contains("    r = (s32)g() % 8;\n    T[0] = r;\n"));
    }

    #[test]
    fn leaves_loops_and_values_without_a_call() {
        assert!(run("void f(void) {\n    s32 r;\n    while (g()) {\n        T[0] = g() % 8;\n    }\n}\n").is_empty());
        assert!(run("void f(s32 a) {\n    s32 r;\n    T[0] = (s32)a % 8;\n}\n").is_empty());
    }
}
