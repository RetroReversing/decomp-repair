//! Rust-only repair: stage a power-of-two scaled call argument (`f(expr * K)` or `x = f(expr * K)`)
//! into a function-top `s32` local, either as a single load (`n = expr; f(n * K);`) or as a
//! two-step factored multiply (`n = expr * a; n *= b; f(n);` and `n = expr * a; f(n * b);`).
//!
//! Why (N64 IDO 5.3 `-O2 -mips2 -G 0 -non_shared -Xcpluscomm -Wab,-r4300_mul`, `func_80233224` /
//! `initAudioPools` in Aero Fighters Assault, score 360 -> 0):
//! When a scaled halfword load `gPoolConfig.unk16 * 8` is passed directly to `allocPoolBlock(...)`,
//! IDO 5.3 `-O2` loads into `$a0`, shifts into `$t4`, and copies back (`lhu $a0; sll $t4, $a0, 3;
//! jal; move $a0, $t4`; score 360). Staging the load (`n = gPoolConfig.unk16; allocPoolBlock(n * 8)`)
//! puts `sll $a0, $v0, 3` in the delay slot (score 65). Splitting the factor into two steps
//! (`n = gPoolConfig.unk16 * 2; n *= 4; allocPoolBlock(n)`) loads into `$t4` and consumes `$t5`
//! before coalescing `sll $a0, $t4, 3` into the `jal` delay slot, advancing IDO's sequential `$t`
//! allocator by one register so the remaining 11 register rows match byte-for-byte (score 0).

use super::arm_block_support::{brace_pairs, statements, KEYWORDS};
use super::csource::{find_char, rfind_char, strip};
use super::integer_repair_support::{edit, split_args, view, View, IDENT};
use super::pattern_repairs::{close_paren, group, lstrip, re, rstrip, slice};
use super::wave3_m_util::fullmatch;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "ido_call_arg_scale_stage",
    families: &["ido_call_arg_scale_stage"],
    needs: &["source", "name"],
    order: 168,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "ido_call_arg_scale_stage";
const LIMIT: usize = 16;

type Text = Vec<char>;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn decl_re() -> String {
    format!(
        r"(?:(?:unsigned|signed|struct|const|static|volatile)\s+)*{IDENT}(?:\s*\*+\s*|\s+){IDENT}\s*(?:\[[^\]]*\])?\s*(?:=[^;]*)?;"
    )
}

fn parse_u64_lit(s: &str) -> Option<u64> {
    let t = s.trim().trim_end_matches(|c| c == 'u' || c == 'U' || c == 'l' || c == 'L');
    if let Some(hex) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        u64::from_str_radix(hex, 16).ok()
    } else {
        t.parse::<u64>().ok()
    }
}

/// Match `expr * K` (or `expr << S`) where `K` is a power of two `>= 4` and `<= 256` and `expr`
/// has no calls, assignments, or side-effect increments.
fn parse_scaled_arg(arg: &[char]) -> Option<(String, u64)> {
    let arg = strip(arg);
    let raw = st(arg);
    if raw.contains('=') || raw.contains("++") || raw.contains("--") || raw.contains('?') {
        return None;
    }
    let mul_re = cs(r"(.+?)\s*\*\s*((?:0[xX][0-9a-fA-F]+|\d+)[uUlL]*)");
    let shl_re = cs(r"(.+?)\s*<<\s*((?:0[xX][0-9a-fA-F]+|\d+)[uUlL]*)");

    let (lhs_chars, k) = if let Some(m) = fullmatch(&[&mul_re], 0, arg) {
        let lhs = strip(group(arg, &m, 1));
        let k = parse_u64_lit(&st(group(arg, &m, 2)))?;
        (lhs, k)
    } else if let Some(m) = fullmatch(&[&shl_re], 0, arg) {
        let lhs = strip(group(arg, &m, 1));
        let sh = parse_u64_lit(&st(group(arg, &m, 2)))?;
        if !(2..=8).contains(&sh) {
            return None;
        }
        (lhs, 1u64 << sh)
    } else {
        return None;
    };

    if !(4..=256).contains(&k) || !k.is_power_of_two() {
        return None;
    }
    if lhs_chars.is_empty() {
        return None;
    }
    // Reject calls or unparenthesised low-precedence binary ops in lhs.
    if re(&format!(r"{IDENT}\s*\(")).search(lhs_chars, 0).is_some() {
        return None;
    }
    let lhs_str = st(lhs_chars);
    if lhs_str.contains('+') || lhs_str.contains('-') || lhs_str.contains('/') || lhs_str.contains(',') {
        return None;
    }
    // Check balanced parens in lhs.
    let mut depth = 0i32;
    for ch in lhs_chars {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth < 0 {
                    return None;
                }
            }
            _ => {}
        }
    }
    if depth != 0 {
        return None;
    }
    Some((lhs_str, k))
}

fn fresh(clean: &[char]) -> String {
    let mut n = 0;
    loop {
        let name = if n == 0 {
            "scale_n".to_string()
        } else {
            format!("scale_n{}", n + 1)
        };
        if re(&format!(r"\b{name}\b")).search(clean, 0).is_none() {
            return name;
        }
        n += 1;
    }
}

fn declarations_end(source: &[char], part: &View) -> Option<usize> {
    let clean = &part.clean;
    let decl = cs(&decl_re());
    let mut last: Option<usize> = None;
    for (start, end) in statements(clean, part.opening as isize + 1, part.end as isize - 1)? {
        let s = strip(slice(clean, start, end));
        let first: &[char] = s
            .split(|&c| crate::scan::py_isspace(c))
            .find(|w| !w.is_empty())
            .unwrap_or(&[]);
        if fullmatch(&[&decl], 0, s).is_none() || KEYWORDS.iter().any(|k| cs(k) == first) {
            break;
        }
        last = Some(end);
    }
    let at = match last {
        Some(l) => find_char(source, '\n', l) + 1,
        None => find_char(source, '\n', part.opening) + 1,
    } as usize;
    Some(at)
}

struct ScaledCallArg {
    stmt_start: usize,
    arg_start: usize,
    arg_end: usize,
    lhs: String,
    factor: u64,
}

fn find_scaled_call_args(source: &[char], part: &View) -> Option<Vec<ScaledCallArg>> {
    let clean = &part.clean;
    let mut pairs = match brace_pairs(clean, part.opening as isize, part.end as isize)? {
        Some(p) if !p.is_empty() => p,
        _ => return Some(vec![]),
    };
    pairs.sort();
    let kwre = re(&format!(r"(?:{})\b", KEYWORDS.join("|")));
    // Match either `callee(` or `lhs = callee(` (optional cast before callee).
    let call_re = re(&format!(
        r"\s*(?:[^;=()]+\s*=\s*(?:\([^()]*\)\s*)?)?{IDENT}\s*\("
    ));
    let mut found = vec![];
    for (bo, bc) in pairs {
        for (start, end) in statements(clean, bo as isize + 1, bc as isize)? {
            let text = rstrip(slice(clean, start, end));
            if text.last() != Some(&';') || kwre.match_at(lstrip(text), 0).is_some() {
                continue;
            }
            let body = &text[..text.len() - 1];
            let Some(m) = call_re.match_at(body, 0) else {
                continue;
            };
            let open = m[1].unwrap() - 1;
            if close_paren(body, open) != Some(rstrip(body).len()) {
                continue;
            }
            let args_at = start + open + 1;
            let args = slice(clean, args_at, start + rstrip(body).len() - 1);
            let lead_stmt = text.len() - lstrip(text).len();
            let stmt_start = start + lead_stmt;
            for (a, b) in split_args(args) {
                let raw = slice(source, args_at + a, args_at + b);
                if let Some((lhs, factor)) = parse_scaled_arg(raw) {
                    let lead = raw.len() - lstrip(raw).len();
                    let trail = raw.len() - rstrip(raw).len();
                    found.push(ScaledCallArg {
                        stmt_start,
                        arg_start: args_at + a + lead,
                        arg_end: args_at + b - trail,
                        lhs,
                        factor,
                    });
                }
            }
        }
    }
    Some(found)
}

fn indent_at(source: &[char], pos: usize) -> String {
    let line = (rfind_char(source, '\n', pos) + 1) as usize;
    let seg = slice(source, line, pos);
    if strip(seg).is_empty() {
        st(seg)
    } else {
        "    ".to_string()
    }
}

fn factor_pairs(k: u64) -> Vec<(u64, u64)> {
    let mut pairs = vec![];
    if k >= 4 && k % 2 == 0 {
        pairs.push((2, k / 2));
    }
    if k >= 16 && k % 4 == 0 && k / 4 != 2 {
        pairs.push((4, k / 4));
    }
    pairs
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let Some(decl_at) = declarations_end(source, &part) else {
        return vec![];
    };
    let Some(found) = find_scaled_call_args(source, &part) else {
        return vec![];
    };
    let tmp = fresh(&part.clean);
    let mut out: Vec<Text> = vec![];

    for item in &found {
        let indent = indent_at(source, item.stmt_start);
        let decl_line = format!("    s32 {tmp};\n");

        // 1. Two-step factored multiply: `tmp = lhs * a; tmp *= b; call(..., tmp, ...);`
        for (a, b) in factor_pairs(item.factor) {
            let head = format!("{tmp} = {} * {a};\n{indent}{tmp} *= {b};\n{indent}", item.lhs);
            let cand = edit(
                source,
                &[
                    (decl_at, decl_at, cs(&decl_line)),
                    (item.stmt_start, item.stmt_start, cs(&head)),
                    (item.arg_start, item.arg_end, cs(&tmp)),
                ],
            );
            if cand != source && !out.contains(&cand) {
                out.push(cand);
            }
        }

        // 2. Single-stage load before call: `tmp = lhs; call(..., tmp * K, ...);`
        {
            let head = format!("{tmp} = {};\n{indent}", item.lhs);
            let arg_repl = format!("{tmp} * {}", item.factor);
            let cand = edit(
                source,
                &[
                    (decl_at, decl_at, cs(&decl_line)),
                    (item.stmt_start, item.stmt_start, cs(&head)),
                    (item.arg_start, item.arg_end, cs(&arg_repl)),
                ],
            );
            if cand != source && !out.contains(&cand) {
                out.push(cand);
            }
        }

        // 3. Two-step factored product in call: `tmp = lhs * a; call(..., tmp * b, ...);`
        for (a, b) in factor_pairs(item.factor) {
            let head = format!("{tmp} = {} * {a};\n{indent}", item.lhs);
            let arg_repl = format!("{tmp} * {b}");
            let cand = edit(
                source,
                &[
                    (decl_at, decl_at, cs(&decl_line)),
                    (item.stmt_start, item.stmt_start, cs(&head)),
                    (item.arg_start, item.arg_end, cs(&arg_repl)),
                ],
            );
            if cand != source && !out.contains(&cand) {
                out.push(cand);
            }
        }

        if out.len() >= LIMIT {
            break;
        }
    }

    out.into_iter().take(LIMIT).map(|t| (cs(FAMILY), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ido_call_arg_scale_stage.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "\
void *allocPoolBlock(s32);
extern struct { u16 unk16; } gPoolConfig;
extern void **gPtrListArray;

void func_80233224(void) {
    s32 i;

    if (gPtrListArray == NULL) {
        gPtrListArray = allocPoolBlock(gPoolConfig.unk16 * 8);
    }
}
";

    fn texts(src: &str, name: &str) -> Vec<String> {
        variants(&cs(src), &cs(name))
            .into_iter()
            .map(|(_, t)| st(&t))
            .collect()
    }

    #[test]
    fn stages_power_of_two_scaled_call_arg() {
        let out = texts(SRC, "func_80233224");
        assert!(
            out.iter().any(|t| {
                t.contains("    s32 scale_n;\n")
                    && t.contains(
                        "        scale_n = gPoolConfig.unk16 * 2;\n        scale_n *= 4;\n        gPtrListArray = allocPoolBlock(scale_n);",
                    )
            }),
            "missing two-step compound-multiply variant: {out:?}"
        );
        assert!(
            out.iter().any(|t| {
                t.contains(
                    "        scale_n = gPoolConfig.unk16;\n        gPtrListArray = allocPoolBlock(scale_n * 8);",
                )
            }),
            "missing single-stage load variant: {out:?}"
        );
        assert!(
            out.iter().any(|t| {
                t.contains(
                    "        scale_n = gPoolConfig.unk16 * 2;\n        gPtrListArray = allocPoolBlock(scale_n * 4);",
                )
            }),
            "missing two-step call-multiply variant: {out:?}"
        );
    }

    #[test]
    fn ignores_non_power_of_two_and_small_factors() {
        let src = "\
void *allocPoolBlock(s32);
extern struct { u16 unk16; u16 unk34; } gPoolConfig;
void f(void) {
    allocPoolBlock(gPoolConfig.unk16 * 2);
    allocPoolBlock(gPoolConfig.unk34 * 28);
}
";
        assert!(texts(src, "f").is_empty());
    }
}
