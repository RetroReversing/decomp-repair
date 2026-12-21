//! Rust-only repair: fold a leading constant-argument call followed by stepped counter initialisations
//! (`f(arg0, 0, 0); a = 1; b = 1; f(arg0, a, b);`) into counter-initialised form
//! (`a = 0; b = 0; f(arg0, a, b); a++; b++; f(arg0, a, b);`).
//!
//! Under IDO 7.1 `-O2`, uopt constant-propagates only the first call after `a = 0; b = 0;` and folds the first
//! `a++; b++;` into `addiu $s1, $zero, 1; addiu $s2, $zero, 1;`, leaving the subsequent calls with register arguments
//! and `addiu $s1, $s1, 1`. m2c (and drafts written from assembly) emit `f(arg0, 0, 0); a = 1; b = 1;`, which causes
//! uopt to constant-propagate the *second* call (`1, 1` -> `2, 2`) instead, dropping two `move` instructions and
//! shifting any following jump-table entries by 8 bytes.
//!
//! Case: `func_802FBC84` (106 instructions, N64 `ido-7.1 -O2 -mips2 -G 0`), where folding `initObjSlotFromTables(arg0,
//! 0, 0); var_s1 = 1; var_s2 = 1;` into `var_s1 = 0; var_s2 = 0; initObjSlotFromTables(arg0, var_s1, var_s2); var_s1++;
//! var_s2++;` (together with `s32 pad[2]`) closed 634 -> 0 (byte-identical).
use super::csource::strip;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{close_paren, finditer, group, re, re_m, slice, Edit};
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "zero_init_counter_call_fold",
    families: &["zero_init_counter_call_fold"],
    needs: &["source", "name"],
    order: 63,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;
const FAMILY: &str = "zero_init_counter_call_fold";
const LIMIT: usize = 8;
const ID: &str = r"[A-Za-z_]\w*";

fn parse_small_int(s: &str) -> Option<i64> {
    let t = s.trim().trim_end_matches(['u', 'U', 'l', 'L']);
    if let Some(hex) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        i64::from_str_radix(hex, 16).ok()
    } else {
        t.parse::<i64>().ok()
    }
}

fn split_top_args(args: &[char]) -> Option<Vec<String>> {
    let mut out = Vec::new();
    let mut start = 0usize;
    let mut depth = 0usize;
    for (i, &c) in args.iter().enumerate() {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth = depth.checked_sub(1)?,
            ',' if depth == 0 => {
                out.push(strip(&args[start..i]).iter().collect());
                start = i + 1;
            }
            _ => {}
        }
    }
    if depth != 0 {
        return None;
    }
    let tail: String = strip(&args[start..]).iter().collect();
    if !tail.is_empty() || !out.is_empty() {
        out.push(tail);
    }
    Some(out)
}

fn skip_ws(text: &[char], mut pos: usize) -> usize {
    while pos < text.len() && text[pos].is_whitespace() {
        pos += 1;
    }
    pos
}

fn is_ident(s: &str) -> bool {
    let mut chars = s.chars();
    let Some(first) = chars.next() else { return false };
    (first.is_ascii_alphabetic() || first == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn parse_call_stmt(clean: &[char], start: usize, end_limit: usize) -> Option<(String, Vec<String>, usize)> {
    let p = skip_ws(clean, start);
    if p >= end_limit {
        return None;
    }
    let call_re = re(&format!(r"({ID})\s*\("));
    let m = call_re.match_at(clean, p)?;
    let callee: String = group(clean, &m, 1).iter().collect();
    if matches!(callee.as_str(), "if" | "for" | "while" | "switch" | "return" | "sizeof") {
        return None;
    }
    let open = m[1]? - 1;
    let close = close_paren(clean, open)?;
    if close > end_limit || close <= open + 1 {
        return None;
    }
    let after = skip_ws(clean, close);
    if after >= end_limit || clean[after] != ';' {
        return None;
    }
    let args = split_top_args(slice(clean, open + 1, close - 1))?;
    Some((callee, args, after + 1))
}

fn var_used_in(text: &str, var: &str) -> bool {
    let pat: String = escape(&cs(var)).iter().collect();
    re(&format!(r"\b{pat}\b")).search(&cs(text), 0).is_some()
}

fn var_address_taken(body: &[char], var: &str) -> bool {
    let pat: String = escape(&cs(var)).iter().collect();
    re(&format!(r"(?&)\s*{pat}\b")).search(body, 0).is_some()
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let body = slice(clean, part.opening, part.end);
    let line_call = re_m(&format!(r"^([ \t]*)({ID})\s*\("));
    let assign_re = re(&format!(r"({ID})\s*=\s*(0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*\s*;"));
    let mut out: Vec<(String, Text)> = Vec::new();

    for hit in finditer(&line_call, clean, part.opening + 1, part.end - 1) {
        let stmt_start = hit[0].unwrap();
        let indent: String = group(clean, &hit, 1).iter().collect();
        let callee_start = hit[4].unwrap();
        let Some((callee1, args1, call1_end)) = parse_call_stmt(clean, callee_start, part.end) else {
            continue;
        };
        if args1.is_empty() {
            continue;
        }

        // Collect 1+ consecutive `var = K;` assignments immediately after call1.
        let mut inits: Vec<(String, i64)> = Vec::new();
        let mut cursor = call1_end;
        loop {
            let p = skip_ws(clean, cursor);
            if p >= part.end {
                break;
            }
            let Some(am) = assign_re.match_at(clean, p) else { break };
            let var: String = group(clean, &am, 1).iter().collect();
            let val_s: String = group(clean, &am, 2).iter().collect();
            let Some(val) = parse_small_int(&val_s) else { break };
            if val <= 0 || val > 16 || inits.iter().any(|(v, _)| v == &var) {
                break;
            }
            inits.push((var, val));
            cursor = am[1].unwrap();
        }
        if inits.is_empty() {
            continue;
        }
        let last_init_end = cursor;

        // Next statement must be a call to the same callee with the same arity.
        let Some((callee2, args2, _)) = parse_call_stmt(clean, last_init_end, part.end) else {
            continue;
        };
        if callee2 != callee1 || args2.len() != args1.len() {
            continue;
        }

        // Verify each init `(var, val)` matches an argument position where args1 had `val - 1`
        // and args2 has `var`, and all other positions agree.
        let mut new_args = args1.clone();
        let mut matched_vars: Vec<(String, i64)> = Vec::new();
        let mut ok = true;
        for (i, (a1, a2)) in args1.iter().zip(args2.iter()).enumerate() {
            if a1 == a2 {
                continue;
            }
            if is_ident(a2) {
                if let Some((_, val)) = inits.iter().find(|(v, _)| v == a2) {
                    if parse_small_int(a1) == Some(val - 1) {
                        new_args[i] = a2.clone();
                        if !matched_vars.iter().any(|(v, _)| v == a2) {
                            matched_vars.push((a2.clone(), val - 1));
                        }
                        continue;
                    }
                }
            }
            ok = false;
            break;
        }
        if !ok || matched_vars.len() != inits.len() {
            continue;
        }

        // Safety: none of the folded variables may be read by call1's other arguments or have
        // their address taken in the function body.
        let safe = inits.iter().all(|(v, _)| {
            !args1.iter().any(|a| var_used_in(a, v)) && !var_address_taken(body, v)
        });
        if !safe {
            continue;
        }

        let mut replacement = String::new();
        for (v, val) in &inits {
            replacement.push_str(&format!("{indent}{v} = {};\n", val - 1));
        }
        replacement.push_str(&format!("{indent}{callee1}({});\n", new_args.join(", ")));
        for (idx, (v, _)) in inits.iter().enumerate() {
            replacement.push_str(&format!("{indent}{v}++;"));
            if idx + 1 < inits.len() {
                replacement.push('\n');
            }
        }

        let edits: Vec<Edit> = vec![(stmt_start, last_init_end, cs(&replacement))];
        let text = edit(source, &edits);
        if text != source && !out.iter().any(|(_, o)| *o == text) {
            out.push((FAMILY.to_string(), text));
            if out.len() >= LIMIT {
                return out;
            }
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    use super::wave13a_args::{is_ffi, str_arg};
    match name {
        "zero_init_counter_call_fold.variants" => {
            let ffi = is_ffi(a);
            if a.len() < 2 || a.len() > 3 {
                return Some("ni".into());
            }
            let (Some(source), Some(fname)) = (str_arg(a[0], ffi), str_arg(a[1], ffi)) else {
                return Some("ni".into());
            };
            if let Some(h) = a.get(2) {
                if str_arg(h, ffi).is_none() {
                    return Some("ni".into());
                }
            }
            Some(list(&variants(&source, &fname), |(f, t)| {
                tuple(&[s(&cs(f)), s(t)])
            }))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(source: &str, name: &str) -> Vec<String> {
        variants(&cs(source), &cs(name))
            .into_iter()
            .map(|(_, t)| t.into_iter().collect())
            .collect()
    }

    #[test]
    fn folds_zero_arg_call_into_two_stepped_counters() {
        let src = "\
void func_802FBC84(void *arg0) {
    s32 var_s1;
    s32 var_s2;

    initObjSlotFromTables(arg0, 0, 0);
    var_s1 = 1;
    var_s2 = 1;
    initObjSlotFromTables(arg0, var_s1, var_s2);
    var_s1++;
    var_s2++;
}
";
        let got = run(src, "func_802FBC84");
        assert_eq!(got.len(), 1, "{got:#?}");
        let expected = "\
    var_s1 = 0;
    var_s2 = 0;
    initObjSlotFromTables(arg0, var_s1, var_s2);
    var_s1++;
    var_s2++;
    initObjSlotFromTables(arg0, var_s1, var_s2);";
        assert!(got[0].contains(expected), "got:\n{}", got[0]);
    }

    #[test]
    fn folds_single_counter_call() {
        let src = "\
void setup(void *p) {
    s32 i;
    initSlot(p, 0);
    i = 1;
    initSlot(p, i);
    i++;
}
";
        let got = run(src, "setup");
        assert_eq!(got.len(), 1, "{got:#?}");
        assert!(got[0].contains("    i = 0;\n    initSlot(p, i);\n    i++;\n    initSlot(p, i);"));
    }

    #[test]
    fn skips_mismatched_callee_or_non_matching_args() {
        let diff_callee = "\
void f(void *p) {
    s32 i;
    initA(p, 0);
    i = 1;
    initB(p, i);
}
";
        assert!(run(diff_callee, "f").is_empty());

        let wrong_init = "\
void g(void *p) {
    s32 i;
    initA(p, 0);
    i = 2;
    initA(p, i);
}
";
        assert!(run(wrong_init, "g").is_empty());
    }
}
