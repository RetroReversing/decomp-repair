//! Rust-only repair: stage a function-call operand of a binary assignment expression into a local before the operation.
//!
//! Under IDO 5.3 `-O2`, an assignment whose binary RHS contains an inline function call such as
//! `sum = sp3C + func_8021E83C(arg2);` evaluates the call into `$v0` and emits `addu $t3, $v0, $t2`
//! (with `$v0` first) regardless of C operand order (`sp3C + call` and `call + sp3C` compile identically).
//! Staging the call result into a local before the binary operation (`sp38 = func_8021E83C(arg2); sum = sp3C + sp38;`)
//! lets IDO emit `addu $t3, $t2, $v0` while keeping the same frame when reusing a dead/padding scalar local
//! (aero-fighters-assaul `func_8028C9D0`, ido-5.3 `-O2 -mips2 -G 0 -non_shared -Xcpluscomm -Wab,-r4300_mul`: 5 -> 0).
//!
//! - Reuses each dead scalar integer local declared in the function first (preserving stack frame size).
//! - Falls back to declaring a fresh `s32` temporary at the top of the function when no dead scalar local is available.
use super::csource::{blank, find, strip};
use super::dead_local_stage_repairs::{dead, loops_of};
use super::global_pointer_run_repairs::{blocks as blocks_of, statements};
use super::pattern_repairs::{close, close_paren, group, lstrip, re, re_m, rstrip, slice, slice_from, span};
use super::product_operand_reuse_repairs::binary_operators;
use super::{cs, rx, RustRepairMeta};
use std::collections::HashSet;

type Text = Vec<char>;
const FAMILY: &str = "binary_call_operand_local";
const IDENT: &str = r"[A-Za-z_]\w*";
const LIMIT: usize = 12;
const NOT_CALLS: [&str; 7] = ["if", "while", "for", "switch", "return", "sizeof", "do"];

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 145,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn txt(t: &[char]) -> String {
    t.iter().collect()
}

fn isupper(t: &[char]) -> bool {
    t.iter().any(|c| c.is_uppercase()) && !t.iter().any(|c| c.is_lowercase())
}

/// True when `operand` is a single function call expression `callee(...)` (not a keyword or all-caps macro).
fn is_plain_call(operand: &[char]) -> bool {
    let s = strip(operand);
    if s.is_empty() || s.last() != Some(&')') {
        return false;
    }
    let Some(m) = re(&format!(r"^({IDENT})\s*\(")).match_at(s, 0) else {
        return false;
    };
    let callee = group(s, &m, 1);
    let callee_s = txt(callee);
    if NOT_CALLS.contains(&callee_s.as_str()) || isupper(callee) {
        return false;
    }
    let open = m[1].unwrap() - 1;
    matches!(close_paren(s, open), Some(end) if end == s.len())
}

/// True when `operand` is a side-effect-free pure value (identifier, numeric literal, or simple cast of one),
/// so hoisting a sibling call before it preserves evaluation semantics.
fn is_pure_sibling(operand: &[char]) -> bool {
    let s = strip(operand);
    if s.is_empty() {
        return false;
    }
    let pure_re = re(&format!(
        r"^(?:\(\s*(?:(?:unsigned|signed)\s+)?(?:{IDENT})\s*\)\s*)*(?:{IDENT}|0[xX][0-9a-fA-F]+[uUlL]*|[0-9]+[uUlL]*)\Z"
    ));
    pure_re.match_at(s, 0).is_some()
}

fn line_indent(source: &[char], pos: usize) -> Vec<char> {
    let mut line_start = pos;
    while line_start > 0 && source[line_start - 1] != '\n' {
        line_start -= 1;
    }
    let mut end = line_start;
    while end < pos && (source[end] == ' ' || source[end] == '\t') {
        end += 1;
    }
    source[line_start..end].to_vec()
}

fn fresh_temp_name(body: &[char]) -> String {
    let mut idx = 0usize;
    loop {
        let name = if idx == 0 {
            "__call_tmp".to_string()
        } else {
            format!("__call_tmp{idx}")
        };
        if re(&format!(r"(?<![\w.>]){name}\b")).search(body, 0).is_none() {
            return name;
        }
        idx += 1;
    }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(span_) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = (span_.0..span_.1.min(clean.len())).find(|&i| clean[i] == '{') else {
        return vec![];
    };
    let Some(end) = close(&clean, opening, '{', '}').filter(|&e| e != 0) else {
        return vec![];
    };
    let body = slice(&clean, opening, end);
    let integer_re = re_m(&format!(
        r"^[ \t]*(?:register\s+)?(?:(?:unsigned|signed)\s+)?(?:long|int|u32|s32)\s+({IDENT})\s*;"
    ));
    let integers: Vec<Text> = integer_re
        .find_all(body)
        .iter()
        .map(|m| group(body, m, 1).to_vec())
        .collect();
    let blocks = blocks_of(&clean, opening, end);
    let loops = loops_of(&clean, opening, end);

    let assign = rx(&[&cs(r"([^=;{}]+?)\s*=(?!=)\s*([^;{}]+);\Z")], 0);
    let leading = re(r"\s*(?:return|goto|case|if|while|for|switch)\b");
    let decl_lhs = re(&format!(r"\b{IDENT}\s+{IDENT}\b"));

    let mut out: Vec<(Text, Text)> = vec![];
    let mut seen: HashSet<Text> = HashSet::new();

    for &(first, last) in &blocks {
        for (start, stop) in statements(&clean, first, last) {
            let cut = &clean[..stop.min(clean.len())];
            let Some(hit) = assign.match_at(cut, start) else { continue };
            if leading.match_at(slice(&clean, start, stop), 0).is_some() {
                continue;
            }
            let (l0, l1) = span(&hit, 1);
            if decl_lhs.search(slice(&clean, l0, l1), 0).is_some() {
                continue;
            }
            let (v0, v1) = span(&hit, 2);
            let rhs_raw = slice(&clean, v0, v1);
            let lead = rhs_raw.len() - lstrip(rhs_raw).len();
            let trail = rhs_raw.len() - rstrip(rhs_raw).len();
            let trimmed_start = v0 + lead;
            let trimmed_end = v1 - trail;
            let rhs = slice(&clean, trimmed_start, trimmed_end);

            let ops = binary_operators(rhs);
            if ops.len() != 1 {
                continue;
            }
            let (op_pos, ref op_str) = ops[0];
            if !matches!(op_str.as_str(), "+" | "-" | "*" | "|" | "&" | "^") {
                continue;
            }
            let op_len = op_str.chars().count();
            let left_raw = slice(rhs, 0, op_pos);
            let right_raw = slice_from(rhs, op_pos + op_len);
            let left_span = (trimmed_start, trimmed_start + rstrip(left_raw).len());
            let right_lead = right_raw.len() - lstrip(right_raw).len();
            let right_span = (trimmed_start + op_pos + op_len + right_lead, trimmed_end);

            let left_slice = slice(&clean, left_span.0, left_span.1);
            let right_slice = slice(&clean, right_span.0, right_span.1);

            let sides = [
                (left_span, left_slice, right_slice),
                (right_span, right_slice, left_slice),
            ];
            let indent = line_indent(source, start);

            for (call_span, call_slice, sibling_slice) in sides {
                if !is_plain_call(call_slice) {
                    continue;
                }
                // If hoisting the right operand before the left, require the left operand to be pure.
                if call_span == right_span && !is_pure_sibling(sibling_slice) {
                    continue;
                }
                let call_src = slice(source, call_span.0, call_span.1);
                let mut used_dead = false;

                for local in &integers {
                    let l = txt(local);
                    if re(&format!(r"(?<![\w.>]){l}\b")).search(slice(&clean, start, stop), 0).is_some()
                        || !dead(&clean, end, &blocks, &loops, &l, stop, start)
                    {
                        continue;
                    }
                    let mut text = slice(source, 0, start).to_vec();
                    text.extend_from_slice(local);
                    text.extend(cs(" = "));
                    text.extend_from_slice(call_src);
                    text.push(';');
                    text.push('\n');
                    text.extend_from_slice(&indent);
                    text.extend_from_slice(slice(source, start, call_span.0));
                    text.extend_from_slice(local);
                    text.extend_from_slice(slice(source, call_span.1, stop));
                    text.extend_from_slice(slice_from(source, stop));
                    if seen.insert(text.clone()) {
                        out.push((cs(FAMILY), text));
                        used_dead = true;
                        if out.len() >= LIMIT {
                            return out;
                        }
                    }
                }

                if !used_dead {
                    let tmp = fresh_temp_name(body);
                    let decl_indent = if indent.is_empty() { cs("    ") } else { indent.clone() };
                    let mut text = slice(source, 0, opening + 1).to_vec();
                    text.push('\n');
                    text.extend_from_slice(&decl_indent);
                    text.extend(cs(&format!("s32 {tmp};")));
                    text.extend_from_slice(slice(source, opening + 1, start));
                    text.extend(cs(&tmp));
                    text.extend(cs(" = "));
                    text.extend_from_slice(call_src);
                    text.push(';');
                    text.push('\n');
                    text.extend_from_slice(&indent);
                    text.extend_from_slice(slice(source, start, call_span.0));
                    text.extend(cs(&tmp));
                    text.extend_from_slice(slice(source, call_span.1, stop));
                    text.extend_from_slice(slice_from(source, stop));
                    if seen.insert(text.clone()) {
                        out.push((cs(FAMILY), text));
                        if out.len() >= LIMIT {
                            return out;
                        }
                    }
                }
            }
        }
    }
    out
}

pub fn dispatch(method: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if method != "binary_call_operand_local.variants" {
        return None;
    }
    let [source, name] = args else { return None };
    Some(list(&variants(&text(source), &text(name)), |(family, child)| tuple(&[s(family), s(child)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(source: &str, name: &str) -> Vec<(String, String)> {
        variants(&cs(source), &cs(name))
            .into_iter()
            .map(|(f, c)| (f.iter().collect(), c.iter().collect()))
            .collect()
    }

    #[test]
    fn stages_call_operand_into_dead_local() {
        let source = "void func_8028C9D0(s32 arg0, s32 arg1, s32 arg2)\n{\n  s32 sp3C;\n  s32 sp38;\n  s32 sp30;\n  s32 sum;\n  sp3C = func_8021E83C(arg1);\n  sum = sp3C + func_8021E83C(arg2);\n  sp30 = (0x140 - sum) / 2;\n}\n";
        let out = run(source, "func_8028C9D0");
        assert!(!out.is_empty());
        assert_eq!(out[0].0, FAMILY);
        assert!(
            out[0].1.contains("sp38 = func_8021E83C(arg2);\n  sum = sp3C + sp38;"),
            "{}",
            out[0].1
        );
    }

    #[test]
    fn declares_fresh_temp_when_no_dead_local() {
        let source = "s32 f(s32 a, s32 b) {\n    s32 x;\n    s32 sum;\n    x = g(a);\n    sum = x + g(b);\n    return sum;\n}\n";
        let out = run(source, "f");
        assert_eq!(out.len(), 1);
        assert!(out[0].1.contains("s32 __call_tmp;"), "{}", out[0].1);
        assert!(out[0].1.contains("__call_tmp = g(b);\n    sum = x + __call_tmp;"), "{}", out[0].1);
    }

    #[test]
    fn skips_non_pure_left_operand_and_decl_init() {
        let source = "s32 f(s32 *p, s32 b) {\n    s32 sum = b + g(b);\n    sum = (*p) + g(b);\n    return sum;\n}\n";
        let out = run(source, "f");
        assert!(out.is_empty(), "{:?}", out);
    }
}
