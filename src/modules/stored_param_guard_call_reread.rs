//! stored_param_guard_call_reread: a parameter or local stored to a field (`F = v;`), then tested in an `if` guard
//! and passed to a call inside that guard (`if (... && (v != 0)) { ... call(... v ...); }`), rewritten to read `F`
//! back in both the guard and the call (`if (... && (F != 0)) { ... call(... F ...); }`).
//!
//! Why (IDO 7.1 `-O2 -mips2 -G 0`, a 38-instruction N64 setter `func_802D0C40`, 460 -> 0): m2c sees IDO reuse `$a1`
//! (the parameter just stored to `0x19C($a0)`) and emits `arg1` in both the `&& (arg1 != 0)` guard and the
//! `func_80318350(arg1)` argument. With `arg1` spelled directly, IDO places `move $a0, $a1` in `jal`'s delay slot and
//! turns `beqz $a1` into `beql $a1` with `lw $ra` from the epilogue; reading the just-stored field `F` in both the
//! guard and the call still CSEs to `$a1` (no reload) but emits `beqz $a1, L; move $a0, $a1; jal; nop`. Reading `F`
//! in only the call leaves the score at 460, so both sites must be rewritten together.
//!
//! Hypothesis: IDO's uopt/ugen preserves the store-forwarded field value in a way that schedules `move $a0, $a1`
//! ahead of `jal` (filling `beqz`'s delay slot) rather than folding `beqz` into `beql`. Proposals; the byte judge
//! decides.
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "stored_param_guard_call_reread",
    families: &["stored_param_guard_call_reread"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;
const FAMILY: &str = "stored_param_guard_call_reread";
const LIMIT: usize = 8;

fn is_word_byte(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

fn is_ident(s: &str) -> bool {
    let mut chars = s.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn word_positions(s: &str, w: &str) -> Vec<usize> {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i + w.len() <= b.len() {
        if s.is_char_boundary(i) && s[i..].starts_with(w) {
            let left_ok = i == 0 || !is_word_byte(b[i - 1]);
            let right_ok = i + w.len() == b.len() || !is_word_byte(b[i + w.len()]);
            let after_member = (i >= 1 && b[i - 1] == b'.')
                || (i >= 2 && b[i - 2] == b'-' && b[i - 1] == b'>');
            if left_ok && right_ok && !after_member {
                out.push(i);
                i += w.len();
                continue;
            }
        }
        i += 1;
    }
    out
}

fn replace_word(s: &str, w: &str, repl: &str) -> String {
    let pos = word_positions(s, w);
    if pos.is_empty() {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len() + pos.len() * repl.len());
    let mut last = 0;
    for p in pos {
        out.push_str(&s[last..p]);
        out.push_str(repl);
        last = p + w.len();
    }
    out.push_str(&s[last..]);
    out
}

/// Parse a top-level plain assignment `lhs = rhs;` (not `==`, `!=`, `<=`, `+=`, etc.).
fn plain_assignment(line: &str) -> Option<(&str, &str)> {
    let body = line.trim().strip_suffix(';')?;
    let b = body.as_bytes();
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
                return Some((body[..i].trim(), body[i + 1..].trim()));
            }
            _ => {}
        }
    }
    None
}

fn is_field_lvalue(lhs: &str) -> bool {
    !is_ident(lhs)
        && (lhs.starts_with("M2C_FIELD(")
            || lhs.contains("->")
            || lhs.contains('.')
            || lhs.contains('[')
            || lhs.starts_with('*'))
}

/// Does `line` contain a function call `ident(` other than field/cast macros or keywords?
fn has_function_call(line: &str) -> bool {
    let b = line.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i].is_ascii_alphabetic() || b[i] == b'_' {
            let start = i;
            while i < b.len() && is_word_byte(b[i]) {
                i += 1;
            }
            let ident = &line[start..i];
            let mut j = i;
            while j < b.len() && b[j].is_ascii_whitespace() {
                j += 1;
            }
            if j < b.len()
                && b[j] == b'('
                && !matches!(
                    ident,
                    "if" | "while"
                        | "for"
                        | "switch"
                        | "return"
                        | "sizeof"
                        | "M2C_FIELD"
                        | "M2C_BITWISE"
                        | "M2C_BITS_F32"
                        | "M2C_PTR_FROM_F32"
                )
            {
                return true;
            }
        } else {
            i += 1;
        }
    }
    false
}

fn writes_var(line: &str, var: &str) -> bool {
    if let Some((dst, _)) = plain_assignment(line) {
        if dst == var {
            return true;
        }
    }
    let t = line.trim();
    t.contains(&format!("{var}++"))
        || t.contains(&format!("{var}--"))
        || t.contains(&format!("++{var}"))
        || t.contains(&format!("--{var}"))
        || t.contains(&format!("{var} +="))
        || t.contains(&format!("{var} -="))
        || t.contains(&format!("{var} *="))
        || t.contains(&format!("{var} /="))
        || t.contains(&format!("{var} &="))
        || t.contains(&format!("{var} |="))
        || t.contains(&format!("{var} ^="))
}

fn is_if_open(trimmed: &str) -> bool {
    (trimmed.starts_with("if (") || trimmed.starts_with("if(")) && trimmed.ends_with('{')
}

/// Locate the line range `[start_line, end_line]` of function `name` (or the whole file if not found).
fn function_line_range(lines: &[String], name: &str) -> (usize, usize) {
    if lines.is_empty() {
        return (0, 0);
    }
    let needle = format!("{name}(");
    for (idx, line) in lines.iter().enumerate() {
        if line.contains(&needle) && !line.trim_end().ends_with(';') {
            let mut depth = 0i32;
            let mut started = false;
            for (j, l) in lines.iter().enumerate().skip(idx) {
                let opens = l.matches('{').count() as i32;
                let closes = l.matches('}').count() as i32;
                if opens > 0 {
                    started = true;
                }
                depth += opens - closes;
                if started && depth <= 0 {
                    return (idx, j);
                }
            }
            return (idx, lines.len() - 1);
        }
    }
    (0, lines.len() - 1)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let text: String = source.iter().collect();
    let fn_name: String = name.iter().collect();
    let lines: Vec<String> = text.split('\n').map(str::to_string).collect();
    if lines.is_empty() {
        return Vec::new();
    }

    let (fn_start, fn_end) = function_line_range(&lines, &fn_name);
    let mut depth = 0i32;
    let mut dep = vec![0i32; lines.len()];
    for (i, l) in lines.iter().enumerate() {
        dep[i] = depth;
        depth += l.matches('{').count() as i32 - l.matches('}').count() as i32;
    }

    let mut out = Vec::new();
    let mut emitted: Vec<String> = Vec::new();

    for s in fn_start..=fn_end {
        if dep[s] < 1 {
            continue;
        }
        let Some((lhs, var)) = plain_assignment(lines[s].trim()) else { continue };
        if !is_field_lvalue(lhs) || !is_ident(var) || !word_positions(lhs, var).is_empty() {
            continue;
        }

        // Scan forward at the same depth for an `if (...) {` testing `var`.
        let mut guard_line = None;
        for u in (s + 1)..=fn_end {
            let t = lines[u].trim();
            if t.is_empty() {
                continue;
            }
            if dep[u] != dep[s] {
                break;
            }
            if is_if_open(t) {
                if !word_positions(t, var).is_empty() && !writes_var(t, var) {
                    guard_line = Some(u);
                }
                break;
            }
            if t.contains('{') || t.contains('}') || has_function_call(t) || writes_var(t, var) {
                break;
            }
            if let Some((dst, _)) = plain_assignment(t) {
                if dst == lhs {
                    break;
                }
            }
        }
        let Some(g) = guard_line else { continue };

        // Inside the guarded block (depth dep[g] + 1), find the first call statement that reads `var`.
        let inner_dep = dep[g] + 1;
        let mut call_line = None;
        for u in (g + 1)..=fn_end {
            let t = lines[u].trim();
            if t.is_empty() {
                continue;
            }
            if dep[u] < inner_dep {
                break;
            }
            if dep[u] > inner_dep || t.contains('{') || t.contains('}') {
                break;
            }
            if t.starts_with("return") || t.starts_with("goto ") || t.starts_with("break;") {
                break;
            }
            if writes_var(t, var) {
                break;
            }
            if let Some((dst, _)) = plain_assignment(t) {
                if dst == lhs {
                    break;
                }
            }
            if has_function_call(t) {
                if !word_positions(t, var).is_empty() {
                    call_line = Some(u);
                }
                break;
            }
        }
        let Some(c) = call_line else { continue };

        let mut new_lines = lines.clone();
        new_lines[g] = replace_word(&lines[g], var, lhs);
        new_lines[c] = replace_word(&lines[c], var, lhs);
        let child = new_lines.join("\n");
        if child != text && !emitted.iter().any(|x| x == &child) {
            emitted.push(child.clone());
            out.push((cs(FAMILY), cs(&child)));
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
        "stored_param_guard_call_reread.variants" => {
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
    fn rewrites_m2c_field_guard_and_call_together() {
        let src = "\
void func_802D0C40(u8 *arg0, s32 arg1) {
    u8 *temp;

    M2C_FIELD(arg0, s32 *, 0x19C) = arg1;
    M2C_FIELD(arg0, s32 *, 0x1A0) = 1;
    M2C_FIELD(arg0, s32 *, 0x1A4) = 0;
    if ((M2C_FIELD(arg0, s16 *, 0x1A8) == 2) && (arg1 != 0)) {
        s32 sp20;
        temp = arg0 + 0x80;
        func_802D4034(temp, func_80318350(arg1));
        sp20 = func_80318784(func_802AEDD4(D_8033E63C, 1));
    }
}
";
        let got = variants(&cs(src), &cs("func_802D0C40"));
        assert_eq!(got.len(), 1);
        let child: String = got[0].1.iter().collect();
        assert!(child.contains("&& (M2C_FIELD(arg0, s32 *, 0x19C) != 0)) {"));
        assert!(child.contains("func_802D4034(temp, func_80318350(M2C_FIELD(arg0, s32 *, 0x19C)));"));
        assert!(child.contains("M2C_FIELD(arg0, s32 *, 0x19C) = arg1;"));
    }

    #[test]
    fn rewrites_arrow_field_guard_and_call() {
        let src = "\
void setter(Obj *obj, void *item) {
    obj->item = item;
    obj->state = 1;
    if (item != NULL) {
        init_item(obj, item);
    }
}
";
        let got = variants(&cs(src), &cs("setter"));
        assert_eq!(got.len(), 1);
        let child: String = got[0].1.iter().collect();
        assert!(child.contains("if (obj->item != NULL) {"));
        assert!(child.contains("init_item(obj, obj->item);"));
    }

    #[test]
    fn skips_when_call_or_overwrite_intervenes() {
        let src = "\
void setter(Obj *obj, s32 arg1) {
    obj->item = arg1;
    side_effect(obj);
    if (arg1 != 0) {
        init_item(arg1);
    }
}
";
        assert!(variants(&cs(src), &cs("setter")).is_empty());

        let src2 = "\
void setter(Obj *obj, s32 arg1) {
    obj->item = arg1;
    obj->item = 0;
    if (arg1 != 0) {
        init_item(arg1);
    }
}
";
        assert!(variants(&cs(src2), &cs("setter")).is_empty());
    }
}
