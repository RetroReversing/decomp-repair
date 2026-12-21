//! Rust-only repair: a constant `return K;` (or `return K & 0xFF;`) preceded in the same block by a
//! store of the same constant into a field lvalue (`F = K; ... return K;`) rewritten to read back
//! the stored field (`F = K; ... return F;`).
//!
//! Under IDO 5.3 / 7.1 `-O2`, a constant return like `return 1 & 0xFF;` or `return 0 & 0xFF;`
//! constant-folds to `addiu $v0, $zero, 1` / `move $v0, $zero`. Reading back the just-stored
//! unsigned narrow field (`u8`/`u16`) causes `uopt` to forward the stored register (`$t8` or
//! `$zero`) and emit the zero-extension `andi $v0, $t8, 0xff` / `andi $v0, $zero, 0xff` in the
//! branch delay slot (`aero-fighters-assaul` `func_802E809C`: 400 -> 0 with both returns rewritten).
//! Offered with all matching returns rewritten together first, then one return site at a time.
//! Proposals; the byte judge decides.
use super::integer_repair_support::view;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "stored_field_constant_return",
    families: &["stored_field_constant_return"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;
const FAMILY: &str = "stored_field_constant_return";
const LIMIT: usize = 8;

fn is_ident(s: &str) -> bool {
    let mut c = s.chars();
    matches!(c.next(), Some(ch) if ch.is_ascii_alphabetic() || ch == '_')
        && c.all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
}

fn is_field(lhs: &str) -> bool {
    !lhs.is_empty()
        && !is_ident(lhs)
        && !lhs.contains("volatile")
        && (lhs.contains('(')
            || lhs.contains('[')
            || lhs.contains("->")
            || lhs.contains('.')
            || lhs.starts_with('*'))
}

/// Split `lhs = rhs;` at the top-level `=` (not `==`, `<=`, `+=`, ...).
fn assignment(t: &str) -> Option<(&str, &str)> {
    let t = t.strip_suffix(';')?;
    let b = t.as_bytes();
    let mut depth = 0i32;
    for i in 0..b.len() {
        match b[i] {
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth -= 1,
            b'=' if depth == 0 => {
                let prev = if i > 0 { b[i - 1] } else { b' ' };
                let next = if i + 1 < b.len() { b[i + 1] } else { b' ' };
                if next == b'=' || b"=!<>+-*/%&|^".contains(&prev) {
                    return None;
                }
                return Some((t[..i].trim(), t[i + 1..].trim()));
            }
            _ => {}
        }
    }
    None
}

fn strip_outer_parens(mut s: &str) -> &str {
    loop {
        let t = s.trim();
        if t.starts_with('(') && t.ends_with(')') {
            let b = t.as_bytes();
            let mut depth = 0i32;
            let mut wraps_all = true;
            for (i, &ch) in b.iter().enumerate() {
                match ch {
                    b'(' => depth += 1,
                    b')' => {
                        depth -= 1;
                        if depth == 0 && i + 1 < b.len() {
                            wraps_all = false;
                            break;
                        }
                    }
                    _ => {}
                }
            }
            if wraps_all && depth == 0 {
                s = &t[1..t.len() - 1];
                continue;
            }
        }
        return t;
    }
}

fn parse_int_literal(s: &str) -> Option<i64> {
    let s = strip_outer_parens(s);
    if let Some(rest) = s.strip_prefix('-') {
        return parse_int_literal(rest).map(|v| -v);
    }
    let s = s.trim_end_matches(|c| matches!(c, 'u' | 'U' | 'l' | 'L'));
    if s.is_empty() {
        return None;
    }
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        i64::from_str_radix(hex, 16).ok()
    } else {
        s.parse::<i64>().ok()
    }
}

/// Parse a constant integer expression such as `1`, `0U`, `1 & 0xFF`, `(u8) 0`, or `(1 & 0xFF)`.
fn parse_const_int(expr: &str) -> Option<i64> {
    let mut s = strip_outer_parens(expr);
    // Strip a leading C scalar cast like `(u8)` or `(unsigned char)`.
    if s.starts_with('(') {
        if let Some(close) = s.find(')') {
            let cast = s[1..close].trim();
            if !cast.is_empty()
                && cast
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b' ')
                && !cast.as_bytes()[0].is_ascii_digit()
            {
                let rest = s[close + 1..].trim();
                if !rest.is_empty() {
                    s = strip_outer_parens(rest);
                }
            }
        }
    }
    if let Some(v) = parse_int_literal(s) {
        return Some(v);
    }
    // Support `K & MASK` at top-level parentheses.
    let b = s.as_bytes();
    let mut depth = 0i32;
    for i in 0..b.len() {
        match b[i] {
            b'(' => depth += 1,
            b')' => depth -= 1,
            b'&' if depth == 0 => {
                let prev = if i > 0 { b[i - 1] } else { b' ' };
                let next = if i + 1 < b.len() { b[i + 1] } else { b' ' };
                if prev != b'&' && next != b'&' {
                    let lhs = parse_const_int(&s[..i])?;
                    let rhs = parse_const_int(&s[i + 1..])?;
                    return Some(lhs & rhs);
                }
            }
            _ => {}
        }
    }
    None
}

fn is_control_line(t: &str) -> bool {
    if t.is_empty() {
        return false;
    }
    if t.contains('{') || t.contains('}') {
        return true;
    }
    if t.ends_with(':') {
        return true;
    }
    let prefixes = ["if ", "if(", "else", "for ", "for(", "while ", "while(", "switch ", "switch(", "case ", "default:", "goto ", "return ", "return;", "break;", "continue;"];
    prefixes.iter().any(|p| t.starts_with(p))
}

fn norm(s: &str) -> String {
    s.split_whitespace().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let text: String = source.iter().collect();
    let fn_start_line = source[..part.opening].iter().filter(|&&c| c == '\n').count();
    let fn_end_line = source[..part.end].iter().filter(|&&c| c == '\n').count();
    let lines: Vec<&str> = text.split('\n').collect();
    let mut depth = 0i32;
    let mut dep = Vec::with_capacity(lines.len());
    for l in &lines {
        dep.push(depth);
        depth += l.matches('{').count() as i32 - l.matches('}').count() as i32;
    }

    // For each constant return line inside the target function, collect matching field stores
    // earlier in the same straight-line block (most recent first).
    let mut sites: Vec<(usize, Vec<String>)> = Vec::new();
    for r in fn_start_line..=fn_end_line.min(lines.len().saturating_sub(1)) {
        if dep[r] < 1 {
            continue;
        }
        let trimmed = lines[r].trim();
        let Some(rest) = trimmed.strip_prefix("return ") else {
            continue;
        };
        let Some(expr) = rest.strip_suffix(';') else {
            continue;
        };
        let Some(ret_val) = parse_const_int(expr) else {
            continue;
        };

        let mut overwritten: Vec<String> = Vec::new();
        let mut matches: Vec<String> = Vec::new();
        let mut k = r;
        while k > fn_start_line {
            k -= 1;
            let l = lines[k].trim();
            if l.is_empty() {
                continue;
            }
            if dep[k] != dep[r] || is_control_line(l) {
                break;
            }
            let Some((lhs, rhs)) = assignment(l) else {
                // Stop on calls or other non-assignment statements that may clobber fields.
                break;
            };
            let lhs_norm = norm(lhs);
            if overwritten.iter().any(|x| x == &lhs_norm) {
                continue;
            }
            overwritten.push(lhs_norm);
            if !is_field(lhs) {
                continue;
            }
            if parse_const_int(rhs) == Some(ret_val) {
                matches.push(lhs.to_string());
            }
        }
        if !matches.is_empty() {
            sites.push((r, matches));
        }
    }

    if sites.is_empty() {
        return vec![];
    }

    // Prefer a field lvalue that appears across multiple return sites when choosing the
    // representative store for each site.
    let mut chosen: Vec<(usize, String)> = Vec::with_capacity(sites.len());
    for (idx, (r, cands)) in sites.iter().enumerate() {
        let best = cands
            .iter()
            .max_by_key(|c| {
                let cn = norm(c);
                sites
                    .iter()
                    .enumerate()
                    .filter(|&(j, (_, other))| j != idx && other.iter().any(|o| norm(o) == cn))
                    .count()
            })
            .unwrap()
            .clone();
        chosen.push((*r, best));
    }

    let apply = |edits: &[(usize, String)]| -> Text {
        let mut out_lines: Vec<String> = lines.iter().map(|l| (*l).to_string()).collect();
        for (line_idx, field) in edits {
            let orig = lines[*line_idx];
            let indent_len = orig.len() - orig.trim_start().len();
            let indent = &orig[..indent_len];
            out_lines[*line_idx] = format!("{indent}return {field};");
        }
        cs(&out_lines.join("\n"))
    };

    let mut out: Vec<(Text, Text)> = Vec::new();
    let push = |cand: Text, out: &mut Vec<(Text, Text)>| {
        if cand != source && !out.iter().any(|(_, existing)| existing == &cand) {
            out.push((cs(FAMILY), cand));
        }
    };

    if chosen.len() > 1 {
        push(apply(&chosen), &mut out);
    }
    for edit in &chosen {
        push(apply(std::slice::from_ref(edit)), &mut out);
        if out.len() >= LIMIT {
            break;
        }
    }
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "stored_field_constant_return.variants" || a.len() < 2 {
        return None;
    }
    let v = variants(&text(a[0]), &text(a[1]));
    Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str, name: &str) -> Vec<String> {
        variants(&cs(src), &cs(name))
            .into_iter()
            .map(|(_, t)| t.into_iter().collect())
            .collect()
    }

    const AERO: &str = r#"s32 func_802E809C(void *arg0) {
    s32 __repair_operand;
    s32 temp_a0;

    if ((M2C_FIELD(arg0, u8 *, 0x968) != 0) && (M2C_FIELD(arg0, u8 *, 0x7D0) == 0)) {
        __repair_operand = gSlotBase;
        temp_a0 = __repair_operand + 0x8F4;
        func_80302908(temp_a0, 0x4C, 0x3D4CCCCD, 0x3F800000);
        M2C_FIELD(arg0, u8 *, 0x7D0) = 1U;
        M2C_FIELD(arg0, s8 *, 0x7D1) = 0;
        M2C_FIELD(arg0, s8 *, 0x7D2) = 0;
        M2C_FIELD(arg0, s8 *, 0x7D3) = 0;
        return 1 & 0xFF;
    }
    M2C_FIELD(arg0, u8 *, 0x7D0) = 0U;
    return 0 & 0xFF;
}
"#;

    #[test]
    fn rewrites_both_and_individual_constant_returns_to_stored_field() {
        let out = run(AERO, "func_802E809C");
        assert_eq!(out.len(), 3);
        // Combined child first: both returns read back M2C_FIELD(arg0, u8 *, 0x7D0).
        assert!(out[0].contains("        return M2C_FIELD(arg0, u8 *, 0x7D0);\n    }\n    M2C_FIELD(arg0, u8 *, 0x7D0) = 0U;\n    return M2C_FIELD(arg0, u8 *, 0x7D0);"));
        // Individual children follow.
        assert!(out[1].contains("        return M2C_FIELD(arg0, u8 *, 0x7D0);"));
        assert!(out[1].contains("    return 0 & 0xFF;"));
        assert!(out[2].contains("        return 1 & 0xFF;"));
        assert!(out[2].contains("    return M2C_FIELD(arg0, u8 *, 0x7D0);"));
    }

    #[test]
    fn stops_at_intervening_call_or_overwrite() {
        let with_call = "s32 f(u8 *p) {\n    p[0] = 1;\n    helper(p);\n    return 1;\n}\n";
        assert!(run(with_call, "f").is_empty());

        let overwritten = "s32 f(u8 *p) {\n    p[0] = 1;\n    p[0] = 2;\n    return 1;\n}\n";
        assert!(run(overwritten, "f").is_empty());
    }

    #[test]
    fn skips_volatile_and_plain_local_stores() {
        let local_only = "s32 f(void) {\n    u8 x;\n    x = 1;\n    return 1;\n}\n";
        assert!(run(local_only, "f").is_empty());

        let vol = "s32 f(void *p) {\n    *(volatile u8 *)p = 1;\n    return 1;\n}\n";
        assert!(run(vol, "f").is_empty());
    }
}
