//! Rust-only repair: hoist a dead-after-call scalar division `var / K` (with optional mask or narrow
//! cast) out of a call argument into an in-place `var /= K;` statement immediately before the
//! enclosing statement (`if (callee(...))`, `lhs = callee(...)`, `return callee(...)`, or
//! `callee(...)`).
//!
//! Under IDO 5.3 `-O2`, updating a parameter in place before the call (`arg1 /= 8;`) both raises
//! its register-allocation priority (keeping it in `$s0` rather than spilling to its home stack
//! slot) and separates the signed-division `bgez; sra $t0` sequence from `$a0`/`$a1` argument
//! setup. Verified on `aero-fighters-assaul` `func_80230C78` (2346 -> 0 under `ido-5.3 -O2`).
use super::csource::find;
use super::integer_repair_support::{edit, locals_for, view, IDENT};
use super::pattern_repairs::{close, group, lstrip, re, re_m, slice, slice_from};
use super::wave3_m_util::strip;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "call_arg_div_inplace",
    families: &["call_arg_div_inplace"],
    needs: &["source", "name"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "call_arg_div_inplace";
const LIMIT: usize = 8;
const KEYWORDS: [&str; 7] = ["if", "for", "while", "switch", "return", "sizeof", "else"];

fn to_string(s: &[char]) -> String {
    s.iter().collect()
}

fn scalar_params(header: &[char]) -> Vec<String> {
    let Some(lp) = header.iter().position(|&c| c == '(') else {
        return vec![];
    };
    let Some(rp) = close(header, lp, '(', ')').filter(|&e| e > lp + 1) else {
        return vec![];
    };
    let inner = &header[lp + 1..rp - 1];
    let mut out = vec![];
    let param_re = re(&format!(r"^(?:register\s+)?(?:(?:unsigned|signed)\s+)?(?:char|short|int|long|s8|u8|s16|u16|s32|u32|s64|u64)\s+({IDENT})$"));
    for part in to_string(inner).split(',') {
        let trimmed = part.trim();
        if trimmed.contains('*') || trimmed.contains('[') {
            continue;
        }
        let chars = cs(trimmed);
        if let Some(m) = param_re.match_at(&chars, 0) {
            let name = to_string(group(&chars, &m, 1));
            if !out.contains(&name) {
                out.push(name);
            }
        }
    }
    out
}

fn loop_spans(body: &[char]) -> Vec<(usize, usize)> {
    let mut spans = vec![];
    for m in re(r"\b(for|while|do)\b").find_all(body) {
        let mut at = m[1].unwrap();
        if group(body, &m, 1) != cs("do").as_slice() {
            let opening = body.iter().skip(at).position(|&c| c == '(').map(|p| p + at);
            at = match opening {
                Some(o) => close(body, o, '(', ')').unwrap_or(0),
                None => 0,
            };
        }
        if at == 0 {
            continue;
        }
        at += slice_from(body, at).len() - lstrip(slice_from(body, at)).len();
        if body.get(at) == Some(&'{') {
            let end = close(body, at, '{', '}').filter(|&e| e != 0).unwrap_or(body.len());
            spans.push((m[0].unwrap(), end));
        }
    }
    spans
}

fn split_args(text: &[char]) -> Vec<(usize, usize)> {
    let (mut out, mut depth, mut start) = (vec![], 0i64, 0usize);
    for (idx, &ch) in text.iter().enumerate() {
        if ch == '(' || ch == '[' {
            depth += 1;
        } else if ch == ')' || ch == ']' {
            depth -= 1;
        } else if ch == ',' && depth == 0 {
            out.push((start, idx));
            start = idx + 1;
        }
    }
    if !strip(text).is_empty() {
        out.push((start, text.len()));
    }
    out
}

fn is_trivial_divisor(k: &str) -> bool {
    let stripped = k.trim_end_matches(|c| c == 'u' || c == 'U' || c == 'l' || c == 'L');
    let val = if let Some(hex) = stripped.strip_prefix("0x").or_else(|| stripped.strip_prefix("0X")) {
        u128::from_str_radix(hex, 16).ok()
    } else {
        stripped.parse::<u128>().ok()
    };
    matches!(val, None | Some(0) | Some(1))
}

enum DivArg {
    Plain { var: String, k: String },
    Masked { var: String, k: String, mask: String },
    Cast { var: String, k: String, cast: String },
}

fn parse_div_arg(arg: &str) -> Option<DivArg> {
    let mut s = arg.trim();
    // Strip redundant outer parens if they wrap the whole expression
    loop {
        if s.starts_with('(') && s.ends_with(')') {
            let chars = cs(s);
            if close(&chars, 0, '(', ')') == Some(chars.len()) {
                s = s[1..s.len() - 1].trim();
                continue;
            }
        }
        break;
    }
    let chars = cs(s);

    // 1. Plain `var / K`
    let plain_re = re(&format!(r"^({IDENT})\s*/\s*(0[xX][0-9A-Fa-f]+|\d+)[uUlL]*$"));
    if let Some(m) = plain_re.match_at(&chars, 0) {
        let var = to_string(group(&chars, &m, 1));
        let k = to_string(group(&chars, &m, 2));
        if !is_trivial_divisor(&k) {
            return Some(DivArg::Plain { var, k });
        }
    }

    // 2. Masked `(var / K) & M`
    let mask_re = re(&format!(
        r"^\(\s*({IDENT})\s*/\s*(0[xX][0-9A-Fa-f]+|\d+)[uUlL]*\s*\)\s*&\s*(0[xX][0-9A-Fa-f]+|\d+)[uUlL]*$"
    ));
    if let Some(m) = mask_re.match_at(&chars, 0) {
        let var = to_string(group(&chars, &m, 1));
        let k = to_string(group(&chars, &m, 2));
        let mask = to_string(group(&chars, &m, 3));
        if !is_trivial_divisor(&k) {
            return Some(DivArg::Masked { var, k, mask });
        }
    }

    // 3. Narrow cast `(u8)(var / K)` etc.
    let cast_re = re(&format!(
        r"^\(\s*(u8|s8|u16|s16|unsigned\s+char|signed\s+char|unsigned\s+short|signed\s+short)\s*\)\s*\(\s*({IDENT})\s*/\s*(0[xX][0-9A-Fa-f]+|\d+)[uUlL]*\s*\)$"
    ));
    if let Some(m) = cast_re.match_at(&chars, 0) {
        let cast = to_string(group(&chars, &m, 1));
        let var = to_string(group(&chars, &m, 2));
        let k = to_string(group(&chars, &m, 3));
        if !is_trivial_divisor(&k) {
            return Some(DivArg::Cast { var, k, cast });
        }
    }

    None
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((fn_start, _)) = find(source, name) else {
        return vec![];
    };
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let body = &clean[part.opening..part.end];
    let loops = loop_spans(body);

    let mut scalars = scalar_params(&clean[fn_start..part.opening]);
    for d in locals_for(&part) {
        let decl = to_string(&clean[d.start..d.end]);
        if !decl.contains('*') && !decl.contains('[') {
            let n = to_string(d.name(&part));
            if !scalars.contains(&n) {
                scalars.push(n);
            }
        }
    }
    if scalars.is_empty() {
        return vec![];
    }

    // Match statement-opening lines containing a call:
    //   `if (callee(...` | `lhs = callee(...` | `return callee(...` | `callee(...`
    let stmt_re = re_m(&format!(
        r"^([ \t]*)(?:if[ \t]*\([ \t]*|return[ \t]+|{IDENT}[ \t]*=[ \t]*)?({IDENT})[ \t]*\("
    ));

    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    let mut push = |cand: Vec<char>| {
        if out.len() < LIMIT && cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    };

    for m in stmt_re.find_all(body) {
        let stmt_rel = m[0].unwrap();
        let callee = to_string(group(body, &m, 2));
        if KEYWORDS.contains(&callee.as_str()) {
            continue;
        }
        if loops.iter().any(|&(a, b)| a <= stmt_rel && stmt_rel < b) {
            continue;
        }
        let lp = m[1].unwrap() - 1;
        let Some(rp) = close(body, lp, '(', ')').filter(|&e| e > lp + 1) else {
            continue;
        };
        let indent = to_string(group(body, &m, 1));
        let arg_spans: Vec<(usize, usize)> = split_args(slice(body, lp + 1, rp - 1))
            .into_iter()
            .map(|(a, b)| (lp + 1 + a, lp + 1 + b))
            .collect();

        for &(a, b) in &arg_spans {
            let raw_arg = to_string(strip(&body[a..b]));
            let Some(parsed) = parse_div_arg(&raw_arg) else {
                continue;
            };
            let var = match &parsed {
                DivArg::Plain { var, .. }
                | DivArg::Masked { var, .. }
                | DivArg::Cast { var, .. } => var.as_str(),
            };
            if !scalars.iter().any(|s| s == var) {
                continue;
            }
            // Must not be address-taken anywhere in the body
            if re(&format!(r"(?&)\s*{var}\b")).search(body, 0).is_some() {
                continue;
            }
            // Must not be used in any other argument of this call or anywhere after the call
            let word_re = re(&format!(r"\b{var}\b"));
            let used_elsewhere_in_call = arg_spans
                .iter()
                .any(|&(x, y)| (x, y) != (a, b) && word_re.search(&body[x..y], 0).is_some());
            if used_elsewhere_in_call || word_re.search(body, rp).is_some() {
                continue;
            }

            let stmt_abs = part.opening + stmt_rel;
            let lead = (b - a) - lstrip(&body[a..b]).len();
            let arg_abs_start = part.opening + a + lead;
            let arg_abs_end = arg_abs_start + strip(&body[a..b]).len();

            match parsed {
                DivArg::Plain { var, k } => {
                    let hoist = cs(&format!("{indent}{var} /= {k};\n"));
                    push(edit(
                        source,
                        &[(stmt_abs, stmt_abs, hoist), (arg_abs_start, arg_abs_end, cs(&var))],
                    ));
                }
                DivArg::Masked { var, k, mask } => {
                    let hoist = cs(&format!("{indent}{var} /= {k};\n"));
                    // 1. Prototype-narrowed argument (e.g. `u8` parameter)
                    push(edit(
                        source,
                        &[
                            (stmt_abs, stmt_abs, hoist.clone()),
                            (arg_abs_start, arg_abs_end, cs(&var)),
                        ],
                    ));
                    // 2. Keep explicit mask when callee lacks narrow prototype
                    push(edit(
                        source,
                        &[
                            (stmt_abs, stmt_abs, hoist),
                            (arg_abs_start, arg_abs_end, cs(&format!("{var} & {mask}"))),
                        ],
                    ));
                }
                DivArg::Cast { var, k, cast } => {
                    let hoist = cs(&format!("{indent}{var} /= {k};\n"));
                    push(edit(
                        source,
                        &[
                            (stmt_abs, stmt_abs, hoist.clone()),
                            (arg_abs_start, arg_abs_end, cs(&var)),
                        ],
                    ));
                    push(edit(
                        source,
                        &[
                            (stmt_abs, stmt_abs, hoist),
                            (arg_abs_start, arg_abs_end, cs(&format!("({cast}){var}"))),
                        ],
                    ));
                }
            }
        }
    }

    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "call_arg_div_inplace.variants" => {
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
    fn hoists_masked_param_division_before_if_call() {
        let src = cs(
            "s32 func_80230C78(u8 *arg0, s32 arg1, s32 arg2) {\n\
             \x20   if ((arg1 + arg2) >= 0x209) {\n\
             \x20       return 0;\n\
             \x20   }\n\
             \x20   if (func_8023E1F0(&gSiMesgQueue, (arg1 / 8) & 0xFF, arg0, arg2) != 0) {\n\
             \x20       return 0;\n\
             \x20   }\n\
             \x20   return arg2;\n\
             }\n",
        );
        let res = variants(&src, &cs("func_80230C78"));
        assert!(res.len() >= 2, "expected plain and masked variants, got {}", res.len());
        let plain = to_string(&res[0].1);
        assert!(
            plain.contains("    arg1 /= 8;\n    if (func_8023E1F0(&gSiMesgQueue, arg1, arg0, arg2) != 0)"),
            "unexpected plain variant:\n{plain}"
        );
        let masked = to_string(&res[1].1);
        assert!(
            masked.contains("    arg1 /= 8;\n    if (func_8023E1F0(&gSiMesgQueue, arg1 & 0xFF, arg0, arg2) != 0)"),
            "unexpected masked variant:\n{masked}"
        );
    }

    #[test]
    fn skips_when_param_used_after_call() {
        let src = cs(
            "s32 f(s32 a, s32 b) {\n\
             \x20   if (callee(a / 8, b) != 0) {\n\
             \x20       return a;\n\
             \x20   }\n\
             \x20   return 0;\n\
             }\n",
        );
        let res = variants(&src, &cs("f"));
        assert!(res.is_empty(), "must not mutate `a` when `a` is read after the call");
    }

    #[test]
    fn skips_inside_loop() {
        let src = cs(
            "void f(s32 a) {\n\
             \x20   while (a > 0) {\n\
             \x20       callee(a / 8);\n\
             \x20   }\n\
             }\n",
        );
        let res = variants(&src, &cs("f"));
        assert!(res.is_empty(), "must not mutate `a` inside a loop");
    }
}
