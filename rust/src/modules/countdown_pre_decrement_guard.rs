//! Rewrite `if (n != 0) { n2 = n - 1; ... }` countdown guards into a
//! pre-decremented `{ u32 __countdown_rem = n; n -= 1; if (__countdown_rem != 0) { ... } }`
//! form using `n` directly.
//!
//! When original C uses `while (n--) { ... }`, GCC 2.7.2 emits:
//! `move $v0, $reg; beqz $v0, .Ldone; addiu $reg, $reg, -1`.
//! m2c decompiles this as `if (var != 0) { var_2 = var - 1; ... }` which
//! drops the `move $v0, $reg` and branches directly on `$reg`, shifting the
//! register allocation and branch target (seen in `func_800255C0`).

use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "countdown_pre_decrement_guard",
    families: &["countdown_pre_decrement_guard"],
    needs: &["source", "name"],
    order: 179,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

fn find_matching_brace(chars: &[char], open_idx: usize) -> Option<usize> {
    let mut depth = 0usize;
    let mut i = open_idx;
    while i < chars.len() {
        match chars[i] {
            '{' => depth += 1,
            '}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

fn replace_ident(text: &str, from: &str, to: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let from_chars: Vec<char> = from.chars().collect();
    let flen = from_chars.len();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < chars.len() {
        if i + flen <= chars.len() && chars[i..i + flen] == from_chars[..] {
            let prev_ok = i == 0 || !(chars[i - 1].is_ascii_alphanumeric() || chars[i - 1] == '_');
            let next_ok = i + flen == chars.len()
                || !(chars[i + flen].is_ascii_alphanumeric() || chars[i + flen] == '_');
            if prev_ok && next_ok {
                out.push_str(to);
                i += flen;
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

pub fn variants(source: &[char], _name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let guard_rx = re(
        r"if\s*\(\s*([A-Za-z_][A-Za-z0-9_]*)\s*!=\s*0U?\s*\)\s*\{\s*([A-Za-z_][A-Za-z0-9_]*)\s*=\s*([A-Za-z_][A-Za-z0-9_]*)\s*-\s*1U?\s*;",
    );
    let matches = finditer(&guard_rx, source, 0, source.len());
    if matches.is_empty() {
        return vec![];
    }

    let mut results = Vec::new();
    for m in &matches {
        let var: String = group(source, m, 1).iter().collect();
        let var2: String = group(source, m, 2).iter().collect();
        let rhs: String = group(source, m, 3).iter().collect();
        if var != rhs || var == var2 {
            continue;
        }
        let (Some(m_start), Some(m_end)) = (m.first().copied().flatten(), m.get(1).copied().flatten()) else {
            continue;
        };
        let open_brace = match source[m_start..m_end].iter().position(|&c| c == '{') {
            Some(rel) => m_start + rel,
            None => continue,
        };
        let Some(close_brace) = find_matching_brace(source, open_brace) else {
            continue;
        };
        let body: String = source[m_end..close_brace].iter().collect();
        if !body.contains(&var2) {
            continue;
        }
        let rewritten_body = replace_ident(&body, &var2, &var);
        let replacement = format!(
            "{{\n        u32 __countdown_rem = {var};\n        {var} -= 1;\n        if (__countdown_rem != 0) {{{rewritten_body}}}\n    }}"
        );
        let mut patched: Vec<char> = Vec::with_capacity(source.len() + 64);
        patched.extend_from_slice(&source[..m_start]);
        patched.extend(replacement.chars());
        patched.extend_from_slice(&source[close_brace + 1..]);
        results.push((cs("countdown_pre_decrement_guard"), patched));
        break;
    }

    results
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "countdown_pre_decrement_guard.variants" => {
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
    fn rewrites_countdown_guard() {
        let src: Vec<char> = r#"
void func_800255C0(u32 var_a2) {
    s32 var_a2_2;
    s32 temp_v1_2;
    if (var_a2 != 0) {
        var_a2_2 = var_a2 - 1;
        loop_1: {
            temp_v1_2 = var_a2_2; var_a2_2 -= 1;
        } if (temp_v1_2 != 0) { goto loop_1; }
    }
}
"#
        .chars()
        .collect();
        let out = variants(&src, &cs("func_800255C0"));
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].0, cs("countdown_pre_decrement_guard"));
        let text: String = out[0].1.iter().collect();
        assert!(text.contains("u32 __countdown_rem = var_a2;"));
        assert!(text.contains("var_a2 -= 1;"));
        assert!(text.contains("if (__countdown_rem != 0)"));
        assert!(text.contains("temp_v1_2 = var_a2; var_a2 -= 1;"));
    }
}
