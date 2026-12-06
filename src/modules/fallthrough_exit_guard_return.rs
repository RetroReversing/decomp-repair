//! Rust-only repair: m2c's guard block that falls through to a shared exit, `if (C) { BODY } goto L;` with `L:`
//! followed by `return V;`, written as the early return the source had: `if (!C) { return V; } BODY goto L;`.
//!
//! SN GCC 2.8.1 (`-G0 -mips3 -O2`) keeps a literal the guard block stores (`D = 1;` in both arms of the body) in a
//! saved register across the guard's call when the body is the `if`'s arm, and loads it afresh after the call when
//! the body follows an early return: a 100-instruction N64 Controller Pak save routine went 521 -> 420 with only this
//! edit, then `statement_slide` and `allocation_lever` reached 0. `shared_exit_guard_return` covers the shape whose
//! body ends in its own `goto L;`; m2c also writes the body without it, falling through to the `goto` after the
//! block, and no family turned that one around. Families:
//! * `fallthrough_exit_guard_return`: the negated guard returning `V`, the body after it. A guard of `||`-joined
//!   comparisons is also offered negated term by term (`(a == 3) && (f(1) == 0)`), the other as `!(...)`.
//!
//! Same program: `L:` only returns `V` (a literal or a name), the body declares nothing (its names would move into
//! the enclosing block) and does not end in a jump of its own, and the `if` has no `else`.
use super::c_scan::close;
use super::early_return_guard_block::negate;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, re, slice, Edit};
use super::wave3_m_util::{grp, rfind_ch, rstrip, strip};
use super::{cs, escape, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "fallthrough_exit_guard_return",
    families: &["fallthrough_exit_guard_return"],
    needs: &["source", "name"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "fallthrough_exit_guard_return";
const LIMIT: usize = 6;

/// The value `L:` returns, when the label is followed (past empty statements and other labels) by `return V;`.
fn exit_value(clean: &[char], lo: usize, hi: usize, label: &[char]) -> Option<Text> {
    let l: String = escape(label).iter().collect();
    let pat = format!(r"(?<![\w.>]){l}\s*:(?!:)(?:\s*;|\s*(?!default\b){IDENT}\s*:(?!:))*\s*return\s+(-?\w+)\s*;");
    let region = slice(clean, lo, hi);
    let m = re(&pat).search(region, 0)?;
    Some(grp(region, &m, 1).unwrap().to_vec())
}

/// The top-level `||` terms of `condition`, or `None` when it has none or also has a top-level `&&` or `?`.
fn or_terms(condition: &[char]) -> Option<Vec<Text>> {
    let text = strip(condition);
    let (mut depth, mut start, mut terms) = (0i64, 0usize, vec![]);
    let mut i = 0;
    while i < text.len() {
        match text[i] {
            '(' => depth += 1,
            ')' => depth -= 1,
            '?' if depth == 0 => return None,
            '&' if depth == 0 && text.get(i + 1) == Some(&'&') => return None,
            '|' if depth == 0 && text.get(i + 1) == Some(&'|') => {
                terms.push(strip(&text[start..i]).to_vec());
                start = i + 2;
                i += 1;
            }
            _ => {}
        }
        i += 1;
    }
    if terms.is_empty() {
        return None;
    }
    terms.push(strip(&text[start..]).to_vec());
    Some(terms)
}

/// `t` without the parentheses around the whole of it.
fn unwrap(t: &[char]) -> Text {
    let mut t = strip(t).to_vec();
    while t.first() == Some(&'(') && close(&t, 0, &['('], &[')']) == Some(t.len() as isize - 1) {
        t = strip(&t[1..t.len() - 1]).to_vec();
    }
    t
}

/// The guard negated term by term (De Morgan), when every term negates to a plain comparison.
fn negate_terms(condition: &[char]) -> Option<Text> {
    let mut out = vec![];
    for (k, term) in or_terms(condition)?.iter().enumerate() {
        let n = negate(&unwrap(term));
        if n.first() == Some(&'!') {
            return None;
        }
        if k > 0 {
            out.extend(cs(" && "));
        }
        out.push('(');
        out.extend(n);
        out.push(')');
    }
    Some(out)
}

/// `body` with one level (four spaces, or a tab) taken off every line that has it.
fn dedent(body: &[char]) -> Text {
    let text: String = body.iter().collect();
    let lines: Vec<String> = text
        .split('\n')
        .map(|l| l.strip_prefix("    ").or_else(|| l.strip_prefix('\t')).unwrap_or(l).to_string())
        .collect();
    cs(&lines.join("\n"))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let lo = part.opening + 1;
    let Some(hi) = close(clean, part.opening as isize, &['{'], &['}']).filter(|h| *h >= 0) else { return vec![] };
    let hi = hi as usize;
    let if_re = re(r"(?<![\w.>])if\s*\(");
    let open = re(r"\s*\{");
    let goto = re(&format!(r"\s*goto\s+({IDENT})\s*;"));
    let ends_in_jump = re(r"(?<![\w.>])(?:goto\s+\w+|return\b[^;]*|break|continue)\s*;\s*$");
    let decl = re(&format!(
        r"(?:^|[;{{}}])\s*(?!(?:return|goto|else|case)\b)(?:{IDENT}\s+)+(?:\*\s*)*{IDENT}\s*(?:[=;\[])"
    ));
    let mut out: Vec<(String, Text)> = vec![];
    for found in finditer(&if_re, clean, lo, hi) {
        let paren = found[1].unwrap() - 1;
        let Some(paren_end) = close(clean, paren as isize, &['('], &[')']).filter(|p| *p >= 0) else { continue };
        let paren_end = paren_end as usize;
        let Some(block) = open.match_at(clean, paren_end + 1) else { continue };
        let opening = block[1].unwrap() - 1;
        let Some(closing) = close(clean, opening as isize, &['{'], &['}']).filter(|c| *c >= 0) else { continue };
        let closing = closing as usize;
        let Some(after) = goto.match_at(clean, closing + 1) else { continue };
        let label = grp(clean, &after, 1).unwrap();
        let body = slice(clean, opening + 1, closing);
        if strip(body).is_empty() || ends_in_jump.search(body, 0).is_some() || decl.search(body, 0).is_some() {
            continue;
        }
        let Some(value) = exit_value(clean, lo, hi, label) else { continue };
        let fs = found[0].unwrap();
        let ls = rfind_ch(source, '\n', 0, fs).map_or(0, |p| p + 1);
        let indent: Text = if strip(&source[ls..fs]).is_empty() { source[ls..fs].to_vec() } else { vec![] };
        let guard = &source[paren + 1..paren_end];
        let mut conditions = vec![];
        if let Some(n) = negate_terms(guard) {
            conditions.push(n);
        }
        conditions.push(negate(guard));
        let moved = dedent(rstrip(&source[opening + 1..closing]));
        let jump = &source[after[0].unwrap()..after[1].unwrap()];
        for condition in conditions {
            let mut text = cs("if (");
            text.extend(condition);
            text.extend(cs(") {\n"));
            text.extend(&indent);
            text.extend(cs("    return "));
            text.extend(&value);
            text.extend(cs(";\n"));
            text.extend(&indent);
            text.push('}');
            text.extend(&moved);
            text.extend_from_slice(jump);
            let e: Edit = (fs, after[1].unwrap(), text);
            let child = (FAMILY.to_string(), edit(source, &[e]));
            if !out.contains(&child) {
                out.push(child);
            }
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "fallthrough_exit_guard_return.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    const SAVE: &str = "s32 f(void *a, s32 b) {\n    s32 t;\n\n    if (G == 0) {\n        t = init(1);\n        if (t == 0) {\n            return 0;\n        }\n        if ((t != 3) || (check(1) != 0)) {\n            if (*(s32 *)a != 0) {\n                X = 1;\n            } else {\n                Y = 1;\n                Z = b;\n            }\n        }\n        goto block_13;\n    }\nblock_13:\n    return 0;\n}\n";

    #[test]
    fn the_guard_block_becomes_an_early_return() {
        let out = run(SAVE);
        assert_eq!(out.len(), 2);
        assert_eq!(
            out[0],
            "s32 f(void *a, s32 b) {\n    s32 t;\n\n    if (G == 0) {\n        t = init(1);\n        if (t == 0) {\n            return 0;\n        }\n        if ((t == 3) && (check(1) == 0)) {\n            return 0;\n        }\n        if (*(s32 *)a != 0) {\n            X = 1;\n        } else {\n            Y = 1;\n            Z = b;\n        }\n        goto block_13;\n    }\nblock_13:\n    return 0;\n}\n"
        );
        assert!(out[1].contains("if (!((t != 3) || (check(1) != 0))) {\n            return 0;\n        }\n        if (*(s32 *)a != 0) {"));
    }

    #[test]
    fn a_body_with_its_own_jump_is_left() {
        let src = SAVE.replace("                Z = b;\n", "                Z = b;\n                goto block_13;\n");
        let src = src.replace("            }\n        }\n        goto block_13;", "            }\n            goto block_13;\n        }\n        goto block_13;");
        assert!(run(&src).is_empty());
    }

    #[test]
    fn a_label_that_does_more_than_return_is_left() {
        let src = SAVE.replace("block_13:\n    return 0;", "block_13:\n    h();\n    return 0;");
        assert!(run(&src).is_empty());
    }

    #[test]
    fn a_body_with_declarations_is_left() {
        let src = SAVE.replace("            if (*(s32 *)a != 0) {", "            s32 k = 1;\n            if (*(s32 *)a != k) {");
        assert!(run(&src).is_empty());
    }

    #[test]
    fn an_if_with_an_else_is_left() {
        let src = SAVE.replace("            }\n        }\n        goto block_13;", "            }\n        } else {\n            W = 1;\n        }\n        goto block_13;");
        assert!(run(&src).is_empty());
    }
}
