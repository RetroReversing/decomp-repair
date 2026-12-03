//! Rust-only repair: an early return at the head of an `else` arm moved out of line, into a dead `if (0)` block at the
//! end of the `then` arm, reached by `goto`.
//!
//! ```text
//! if (a) {                              if (a) {
//!     A;                                    A;
//! } else {                                  if (0) {
//!     t = g(x);                             ret_arm_0:
//!     D = 0;                      ->            D = 0;
//!     if (t == 0) {                             return;
//!         return;                           }
//!     }                                 } else {
//!     B;                                    if (g(x) == 0) goto ret_arm_0;
//! }                                         D = 0;
//!                                           B;
//!                                       }
//! ```
//!
//! GCC 2.8 keeps an early-return block where the source puts it: written inline at the head of the `else` arm it stays
//! there as `bnez over; nop; j epilogue; store`, and the arm's last block needs a jump over it. Placed after the
//! `then` arm's last barrier it costs nothing in the layout, and delay-slot filling turns the test into
//! `beql $v0, $zero, epilogue` with the store stolen into the likely slot, the shape m2c reads back as the store
//! hoisted above the test (`t = g(x); D = 0; if (t == 0) return;`). In a 5,800-instruction N64 menu handler
//! (SN GCC 2.8.1 `-O2`) a controller-pak retry arm went 1270 -> 810 this way; the same block inline scored 1605,
//! after the function's end 9135, merged into another `D = 0; return;` block 1845.
//!
//! Two shapes are read at the head of an `else` arm: m2c's hoisted one above (a call's result kept in a local, one
//! simple statement not reading it, then `if (t == 0) { return; }`), which is offered both un-hoisted in place
//! (`if (g(x) == 0) { D = 0; return; } D = 0;`) and moved out of line; and a plain `if (C) { ...; return; }` with no
//! `else`, offered moved out of line.
use super::integer_repair_support::{edit, view};
use super::label_if_goto_copy::{close_of, skip_ws};
use super::pattern_repairs::re;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "return_arm_into_prior_arm",
    families: &["return_arm_into_prior_arm"],
    needs: &["source", "name"],
    order: 61,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "return_arm_into_prior_arm";
const MAX_SITES: usize = 24;

type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn is_ident_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn word_at(clean: &[char], i: usize, w: &str) -> bool {
    let n = w.chars().count();
    i + n <= clean.len()
        && s(&clean[i..i + n]) == w
        && (i == 0 || !is_ident_char(clean[i - 1]))
        && clean.get(i + n).map_or(true, |c| !is_ident_char(*c))
}

fn ends_in_return(text: &str) -> bool {
    re(r"\breturn\b[^;{}]*;\s*\Z").search(&cs(text), 0).is_some()
}

fn mentions(text: &str, ident: &str) -> bool {
    re(&format!(r"\b{ident}\b")).search(&cs(text), 0).is_some()
}

/// `if (C) { ARM }` at `i`: (cond, arm, end just past the `}`), `None` for another shape or when an `else` follows.
fn if_block(clean: &[char], i: usize) -> Option<(String, String, usize)> {
    if !word_at(clean, i, "if") {
        return None;
    }
    let open = skip_ws(clean, i + 2);
    if clean.get(open) != Some(&'(') {
        return None;
    }
    let close = close_of(clean, open)?;
    let brace = skip_ws(clean, close + 1);
    if clean.get(brace) != Some(&'{') {
        return None;
    }
    let end = close_of(clean, brace)?;
    if word_at(clean, skip_ws(clean, end + 1), "else") {
        return None;
    }
    Some((s(&clean[open + 1..close]).trim().to_string(), s(&clean[brace + 1..end]).trim().to_string(), end + 1))
}

/// One statement up to its `;` at `i` (no braces): (text, end past the `;`).
fn statement(clean: &[char], i: usize) -> Option<(String, usize)> {
    let mut depth = 0i64;
    for (k, &c) in clean.iter().enumerate().skip(i) {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            '{' | '}' => return None,
            ';' if depth == 0 => return Some((s(&clean[i..=k]).trim().to_string(), k + 1)),
            _ => {}
        }
    }
    None
}

/// m2c's hoisted head `t = CALL; S; if (t == 0) { return; }` at `i`: (call, S, end).
fn hoisted(clean: &[char], i: usize) -> Option<(String, String, usize)> {
    let (assign, e1) = statement(clean, i)?;
    let m = re(r"\A([A-Za-z_]\w*)\s*=\s*([A-Za-z_]\w*\s*\(.*\))\s*;\Z").search(&cs(&assign), 0)?;
    let a = cs(&assign);
    let var = s(&a[m[2].unwrap()..m[3].unwrap()]);
    let call = s(&a[m[4].unwrap()..m[5].unwrap()]);
    let j = skip_ws(clean, e1);
    let (stmt, e2) = statement(clean, j)?;
    if mentions(&stmt, &var) || stmt.starts_with("if") || stmt.starts_with("return") || mentions(&stmt, "goto") {
        return None;
    }
    let k = skip_ws(clean, e2);
    let (cond, arm, end) = if_block(clean, k)?;
    let c = cond.replace(' ', "");
    if c != format!("{var}==0") && c != format!("!{var}") && c != format!("0=={var}") {
        return None;
    }
    if arm.replace(' ', "") != "return;" {
        return None;
    }
    // the local must not be read after the block, the arm being replaced by a call in the test
    let rest = s(&clean[end..]);
    if let Some(close) = rest.find('}') {
        if mentions(&rest[..close], &var) {
            return None;
        }
    }
    Some((call, stmt, end))
}

fn fresh_label(source: &[char], n: &mut usize) -> String {
    let text = s(source);
    loop {
        let l = format!("ret_arm_{n}");
        *n += 1;
        if !mentions(&text, &l) {
            return l;
        }
    }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let else_re = re(r"\}\s*else\s*\{");
    let mut out: Vec<(Text, Text)> = vec![];
    let mut n = 0usize;
    let mut at = part.opening + 1;
    let mut sites = 0usize;
    while let Some(m) = else_re.search(&clean[..part.end], at) {
        let (close_then, brace) = (m[0].unwrap(), m[1].unwrap() - 1);
        at = m[1].unwrap();
        let head = skip_ws(clean, brace + 1);
        let indent: String = {
            let line_start = clean[..close_then].iter().rposition(|c| *c == '\n').map_or(0, |p| p + 1);
            clean[line_start..close_then].iter().take_while(|c| **c == ' ' || **c == '\t').collect()
        };
        let inner = format!("{indent}    ");
        if let Some((call, stmt, end)) = hoisted(clean, head) {
            let label = fresh_label(source, &mut n);
            let inline = format!("if ({call} == 0) {{\n{inner}    {stmt}\n{inner}    return;\n{inner}}}\n{inner}{stmt}");
            out.push((cs(FAMILY), edit(source, &[(head, end, cs(&inline))])));
            let moved = format!("if ({call} == 0) goto {label};\n{inner}{stmt}");
            let block = format!("    if (0) {{\n{inner}{label}:\n{inner}    {stmt}\n{inner}    return;\n{inner}}}\n{indent}");
            out.push((cs(FAMILY), edit(source, &[(close_then, close_then, cs(&block)), (head, end, cs(&moved))])));
            sites += 1;
        } else if let Some((cond, arm, end)) = if_block(clean, head) {
            if ends_in_return(&arm) && !mentions(&arm, "goto") && !arm.contains(':') {
                let label = fresh_label(source, &mut n);
                let moved = format!("if ({cond}) goto {label};");
                let block = format!("    if (0) {{\n{inner}{label}:\n{inner}    {arm}\n{inner}}}\n{indent}");
                out.push((cs(FAMILY), edit(source, &[(close_then, close_then, cs(&block)), (head, end, cs(&moved))])));
                sites += 1;
            }
        }
        if sites >= MAX_SITES {
            break;
        }
    }
    out.retain(|(_, t)| t != source);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "return_arm_into_prior_arm.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "void f(void) {\n    if (D_2 == 0) {\n        h(1);\n    } else {\n        t = g(D_3);\n        D_1 = 0;\n        if (t == 0) {\n            return;\n        }\n        h(2);\n    }\n    h(3);\n}\n";

    #[test]
    fn moves_a_hoisted_return_out_of_line() {
        let res = variants(&cs(SRC), &cs("f"));
        assert_eq!(res.len(), 2, "{res:?}");
        let inline = s(&res[0].1);
        assert!(inline.contains("if (g(D_3) == 0) {\n            D_1 = 0;\n            return;\n        }\n        D_1 = 0;\n        h(2);"), "{inline}");
        let t = s(&res[1].1);
        assert!(t.contains("h(1);\n        if (0) {\n        ret_arm_0:\n            D_1 = 0;\n            return;\n        }\n    } else {\n        if (g(D_3) == 0) goto ret_arm_0;\n        D_1 = 0;\n        h(2);"), "{t}");
        assert!(!t.contains("t = g"), "{t}");
    }

    #[test]
    fn moves_a_plain_returning_head() {
        let src = SRC.replace("t = g(D_3);\n        D_1 = 0;\n        if (t == 0) {\n            return;\n        }", "if (g(D_3) == 0) {\n            D_1 = 0;\n            return;\n        }\n        D_1 = 0;");
        let res = variants(&cs(&src), &cs("f"));
        assert_eq!(res.len(), 1, "{res:?}");
        let t = s(&res[0].1);
        assert!(t.contains("if (0) {\n        ret_arm_0:\n            D_1 = 0;\n            return;\n        }\n    } else {\n        if (g(D_3) == 0) goto ret_arm_0;"), "{t}");
    }

    #[test]
    fn leaves_other_shapes() {
        // the local is read later
        let src = SRC.replace("h(2);", "h(t);");
        assert!(variants(&cs(&src), &cs("f")).is_empty());
        // the head does not return
        let src = SRC.replace("            return;\n", "            h(4);\n");
        assert!(variants(&cs(&src), &cs("f")).is_empty());
        // the statement between reads the local
        let src = SRC.replace("D_1 = 0;", "D_1 = t;");
        assert!(variants(&cs(&src), &cs("f")).is_empty());
    }
}
