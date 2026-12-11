//! guard_counter_init_hoist.py: a loop counter zeroed as the guarded block's first statement, moved above the guard,
//! and narrowed to `u16` (children `guard_counter_init_hoist` and `guard_counter_init_hoist_u16`).
use super::csource::sub;
use super::integer_repair_support::{address_taken, view, IDENT};
use super::pattern_repairs::{close, finditer, group, re, slice, span};
use super::{cs, escape};
use crate::scan::py_isspace;

const FAMILY: &str = "guard_counter_init_hoist";
const FAMILY_U16: &str = "guard_counter_init_hoist_u16";
const LIMIT: usize = 12;
const WIDE: &str = r"(?:s32|u32|int|unsigned\s+int|unsigned|signed\s+int|s16|unsigned\s+short|short)";

type Text = Vec<char>;

/// `_narrowable(body, counter)`: every read of the counter is `counter & 0xFFFF`.
fn narrowable(body: &[char], counter: &[char]) -> bool {
    let name: String = escape(counter).iter().collect();
    let rest = sub(&re(&format!(r"(?m)^\s*(?:register\s+)?{WIDE}\s+{name}\s*;")), body, &[';']);
    let rest = sub(&re(&format!(r"(?<![\w.>]){name}\s*=\s*0\s*;")), &rest, &[';']);
    let rest = sub(&re(&format!(r"(?<![\w.>]){name}\s*(?:\+=\s*1\s*;|\+\+)")), &rest, &[' ']);
    let rest = sub(
        &re(&format!(
            r"(?:\(\s*\(\s*int\s*\)\s*{name}\s*\)|\(\s*int\s*\)\s*{name}|(?<![\w.>]){name})\s*&\s*0x[fF]{{4}}\b"
        )),
        &rest,
        &cs(" 0 "),
    );
    re(&format!(r"(?<![\w.>]){name}\b")).search(&rest, 0).is_none()
}

/// `variants(source, name)`: `(family, text)` pairs.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let mut out: Vec<(String, Text)> = vec![];
    let Some(part) = view(source, name) else { return out };
    if re(r"\b(?:asm|__asm__)\b").search(part.body(), 0).is_some() {
        return out;
    }
    let clean = &part.clean;
    let body = slice(clean, part.opening, part.end);
    for guard in finditer(&re(r"\bif\s*\("), clean, part.opening, part.end) {
        let (gs, ge) = (guard[0].unwrap(), guard[1].unwrap());
        let Some(stop) = close(clean, ge - 1, '(', ')') else { continue };
        let mut brace = stop;
        while brace < part.end && py_isspace(clean[brace]) {
            brace += 1;
        }
        if brace >= part.end || clean[brace] != '{' {
            continue;
        }
        let tail = slice(clean, brace + 1, part.end);
        // The block may open with plain declarations (`u8 *base; u8 *m;`) before the counter's reset: a 319-instruction
        // N64 loader (SN GCC 2.7.2) had its table loop's `i = 0;` there, and only the reset above the guard let the
        // guard's `bltz` take `move $a2,$zero` into its delay slot as the target does (170 -> 160).
        let Some(first) = re(&format!(
            r"(?:\s*(?!(?:return|goto|break|continue|case|else|do)\b)(?:{IDENT}\s+)+\**\s*{IDENT}\s*;)*\s*({IDENT})\s*=\s*0\s*;"
        ))
        .match_at(tail, 0) else { continue };
        let counter = group(tail, &first, 1).to_vec();
        let cn: String = escape(&counter).iter().collect();
        let Some(declared) = re(&format!(r"(?m)^(\s*)(?:register\s+)?({WIDE})\s+{cn}\s*;")).search(body, 0) else { continue };
        if re(&format!(r"(?<![\w.>]){cn}\b")).search(slice(clean, ge, stop), 0).is_some() || address_taken(body, &counter) {
            continue;
        }
        let line = clean[..gs].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let indent_end = source[line..].iter().position(|&c| c != ' ' && c != '\t').unwrap_or(source.len() - line);
        let indent = &source[line..line + indent_end];
        let (zs, ze) = (brace + 1 + first[2].unwrap(), brace + 1 + first[1].unwrap());
        let mut hoisted: Text = source[..gs].to_vec();
        hoisted.extend_from_slice(&counter);
        hoisted.extend(cs(" = 0;\n"));
        hoisted.extend_from_slice(indent);
        hoisted.extend_from_slice(&source[gs..zs]);
        hoisted.extend_from_slice(&source[ze..]);
        if hoisted != source && !out.iter().any(|o| o.0 == FAMILY && o.1 == hoisted) {
            out.push((FAMILY.into(), hoisted.clone()));
        }
        let (ts, te) = span(&declared, 2);
        let at = part.opening + ts;
        if body[ts..te] != cs("u16")[..] && at < gs && narrowable(body, &counter) {
            let mut narrowed: Text = hoisted[..at].to_vec();
            narrowed.extend(cs("u16"));
            narrowed.extend_from_slice(&hoisted[at + (te - ts)..]);
            out.push((FAMILY_U16.into(), narrowed));
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "guard_counter_init_hoist.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn st(t: &[char]) -> String {
        t.iter().collect()
    }

    #[test]
    fn hoists_a_reset_after_the_blocks_declarations() {
        let src = "void f(void) {\n    s32 i;\n    if (t->count >= 0) {\n        u8 *base;\n        u8 *m;\n        i = 0;\n        m = p;\n        for (; i <= t->count; i++) {\n            g(m, i);\n        }\n    }\n}\n";
        let res = variants(&cs(src), &cs("f"));
        assert!(!res.is_empty(), "{res:?}");
        let child = st(&res[0].1);
        assert!(child.contains("    i = 0;\n    if (t->count >= 0) {\n        u8 *base;\n        u8 *m;\n        \n        m = p;"), "{child}");
    }

    #[test]
    fn leaves_a_reset_after_another_statement() {
        let src = "void f(void) {\n    s32 i;\n    if (t->count >= 0) {\n        u8 *m;\n        m = p;\n        i = 0;\n        for (; i <= t->count; i++) {\n            g(m, i);\n        }\n    }\n}\n";
        assert!(variants(&cs(src), &cs("f")).is_empty());
    }
}
