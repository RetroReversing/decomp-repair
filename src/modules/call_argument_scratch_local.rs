//! Rust-only repair: the argument of a repeated one-argument call (`len = sqrtf(x*x + y*y);`) computed into one
//! scratch local first, the same local for every such call.
//!
//! GCC's global allocator gives a pseudo that is copied into the argument register a preference for that register,
//! and a user variable set in several blocks is allocated globally. A 378-instruction N64 colour-interpolation
//! function (SN64 GCC 2.8.1, `-O2 -mfp32`) took the square roots of five sums through one scratch float and later used
//! the same local for a channel value: the channel then sat in `$f12`, the argument register, instead of the register
//! of the partial sum before it (10 -> 0 with the channel written through the local by `source_variable_reuse` and
//! one channel's `*=` split by `compound_operand_split`). No other family introduces a local shared by several calls'
//! arguments. Children: every call to the callee through the local; only the first one; every call plus the local
//! carrying the next `V = (SUM) * M;` sum and taking over `V`; and that with the following product's multiply split
//! into `W = (SUM); W *= (M);` (the combination that matched, 25 -> 0 as one child).
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re, re_m};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "call_argument_scratch_local",
    families: &["call_argument_scratch_local"],
    needs: &["source", "name"],
    order: 90,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "call_argument_scratch_local";
const IDENT: &str = r"[A-Za-z_]\w*";
const TYPES: &str = r"(?:f32|f64|float|double|s8|u8|s16|u16|s32|u32|int|long|short|char)";

type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn word_in(text: &[char], word: &str) -> bool {
    !finditer(&re(&format!(r"(?<![\w.>]){word}\b")), text, 0, text.len()).is_empty()
}

/// An argument with no top-level comma that is more than a name or a number.
fn worth_staging(arg: &str) -> bool {
    let mut depth = 0i32;
    for c in arg.chars() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            ',' if depth == 0 => return false,
            _ => {}
        }
    }
    depth == 0 && !arg.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '.' || c.is_whitespace())
}


/// `V = (SUM) * M;` statements (the parenthesised sum spans to its own `)`), after `from`: (start, end, indent, V, SUM, M).
fn products(source: &[char], clean: &[char], from: usize, to: usize) -> Vec<(usize, usize, String, String, String, String)> {
    let pat = re_m(&format!(r"^([ \t]*)({IDENT})\s*=\s*(\(.*\))\s*\*\s*([^;\n]+);[ \t]*$"));
    let mut out = vec![];
    for m in finditer(&pat, clean, from, to) {
        let g = |k: usize| -> String { s(&source[m[2 * k].unwrap()..m[2 * k + 1].unwrap()]) };
        let sum = g(3);
        let mut depth = 0i32;
        let mut closes_at_end = true;
        for (i, c) in sum.chars().enumerate() {
            if c == '(' { depth += 1; }
            if c == ')' { depth -= 1; if depth == 0 && i + 1 != sum.chars().count() { closes_at_end = false; break; } }
        }
        if closes_at_end && depth == 0 {
            out.push((m[0].unwrap(), m[1].unwrap(), g(1), g(2), sum, g(4).trim().to_string()));
        }
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let body = &clean[part.opening..part.end];
    // `dst = callee(arg);` alone on its line
    let call = re_m(&format!(r"^([ \t]*)({IDENT})\s*=\s*({IDENT})\s*\(([^;\n]*)\)\s*;[ \t]*$"));
    let mut sites: Vec<(String, (usize, usize, String, String, String))> = vec![];
    for m in finditer(&call, clean, part.opening, part.end) {
        let g = |k: usize| -> String { s(&source[m[2 * k].unwrap()..m[2 * k + 1].unwrap()]) };
        let arg = g(4).trim().to_string();
        if !worth_staging(&arg) || arg.contains("++") || arg.contains("--") || arg.contains('=') {
            continue;
        }
        sites.push((g(3), (m[0].unwrap(), m[1].unwrap(), g(1), g(2), arg)));
    }
    let mut out: Vec<(Text, Text)> = vec![];
    let mut seen = std::collections::HashSet::new();
    let mut callees: Vec<String> = sites.iter().map(|(c, _)| c.clone()).collect();
    callees.dedup();
    for callee in callees {
        let mine: Vec<&(usize, usize, String, String, String)> =
            sites.iter().filter(|(c, _)| *c == callee).map(|(_, x)| x).collect();
        if mine.len() < 2 {
            continue;
        }
        // the local takes the type the first destination is declared with
        let dst = &mine[0].3;
        let decl = re_m(&format!(r"^([ \t]*)({TYPES})\s+{dst}\s*;[ \t]*$"));
        let Some(d) = finditer(&decl, clean, part.opening, part.end).into_iter().next() else { continue };
        let (indent, ty) = (s(&source[d[2].unwrap()..d[3].unwrap()]), s(&source[d[4].unwrap()..d[5].unwrap()]));
        let mut local = format!("{callee}Arg");
        while word_in(body, &local) {
            local.push('_');
        }
        let staged = |count: usize| -> Vec<(usize, usize, Text)> {
            let mut edits = vec![(d[1].unwrap(), d[1].unwrap(), cs(&format!("\n{indent}{ty} {local};")))];
            for (start, end, ind, dst, arg) in mine.iter().take(count) {
                let text = format!("{ind}{local} = {arg};\n{ind}{dst} = {callee}({local});");
                edits.push((*start, *end, cs(&text)));
            }
            edits
        };
        for count in [mine.len(), 1] {
            let cand = edit(source, &staged(count));
            if cand != source && seen.insert(cand.clone()) {
                out.push((cs(FAMILY), cand));
            }
        }
        // The scratch local carries a later product's sum and takes over that variable from there on, alone and
        // with the next such product's multiply split off (`W = (SUM); W *= (M);`): edits that only pay off together.
        let last = mine.last().unwrap().1;
        let later = products(source, clean, last, part.end);
        for (k, (start, _end, ind, var, sum, mul)) in later.iter().enumerate() {
            if var == &local || finditer(&re_m(&format!(r"^[ \t]*{ty}\s+{var}\s*;")), clean, part.opening, part.end).is_empty() {
                continue;
            }
            // `var` read or set before this statement keeps its own value there: only carry a fresh variable
            let before = &clean[part.opening..*start];
            if finditer(&re(&format!(r"(?<![\w.>]){var}\b")), before, 0, before.len()).len() != 1 {
                continue;
            }
            let fn_end = part.end;
            let tail: String = s(&source[*start..fn_end]);
            let renamed = re(&format!(r"(?<![\w.>]){var}\b"));
            let tail_chars: Text = cs(&tail);
            let mut pieces: Text = vec![];
            let mut pos = 0;
            for m in finditer(&renamed, &tail_chars, 0, tail_chars.len()) {
                pieces.extend_from_slice(&tail_chars[pos..m[0].unwrap()]);
                pieces.extend(cs(&local));
                pos = m[1].unwrap();
            }
            pieces.extend_from_slice(&tail_chars[pos..]);
            let first_line_end = pieces.iter().position(|c| *c == '\n').unwrap_or(pieces.len());
            let head = cs(&format!("{ind}{local} = {sum};\n{ind}{local} = {local} * {mul};"));
            let mut carried: Text = head.clone();
            carried.extend_from_slice(&pieces[first_line_end..]);
            let mut edits = staged(mine.len());
            edits.push((*start, fn_end, carried.clone()));
            let cand = edit(source, &edits);
            if cand != source && seen.insert(cand.clone()) {
                out.push((cs(FAMILY), cand.clone()));
            }
            if let Some((s2, e2, ind2, var2, sum2, mul2)) = later.get(k + 1) {
                // the split is applied to the carried text: find it again there
                let text = s(&cand);
                let old = s(&source[*s2..*e2]);
                if let Some(at) = text.find(&old) {
                    let split = format!("{ind2}{var2} = {sum2};\n{ind2}{var2} *= ({mul2});");
                    let both = format!("{}{}{}", &text[..at], split, &text[at + old.len()..]);
                    let both = cs(&both);
                    if seen.insert(both.clone()) {
                        out.push((cs(FAMILY), both));
                    }
                }
            }
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "call_argument_scratch_local.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "void f(void) {\n    f32 a;\n    f32 b;\n    a = sqrtf(x * x + y * y);\n    b = sqrtf(1.0 - a * a);\n    use(a, b);\n}\n";

    #[test]
    fn stages_every_argument_through_one_local() {
        let res = variants(&cs(SRC), &cs("f"));
        assert_eq!(res.len(), 2);
        let all = s(&res[0].1);
        assert!(all.contains("    f32 a;\n    f32 sqrtfArg;\n"), "{all}");
        assert!(all.contains("    sqrtfArg = x * x + y * y;\n    a = sqrtf(sqrtfArg);\n"), "{all}");
        assert!(all.contains("    sqrtfArg = 1.0 - a * a;\n    b = sqrtf(sqrtfArg);\n"), "{all}");
        let first = s(&res[1].1);
        assert!(first.contains("    a = sqrtf(sqrtfArg);\n    b = sqrtf(1.0 - a * a);\n"), "{first}");
    }

    #[test]
    fn carries_a_later_sum_through_the_local() {
        let src = "void f(void) {\n    f32 a;\n    f32 b;\n    f32 g;\n    f32 k;\n    a = sqrtf(x * x);\n    b = sqrtf(y * y);\n    g = (a + b) * t[1];\n    g /= 2.0;\n    k = (a - b) * t[2];\n    use(g, k);\n}\n";
        let res = variants(&cs(src), &cs("f"));
        assert_eq!(res.len(), 4);
        let carried = s(&res[2].1);
        assert!(carried.contains("    sqrtfArg = (a + b);\n    sqrtfArg = sqrtfArg * t[1];\n    sqrtfArg /= 2.0;\n"), "{carried}");
        assert!(carried.contains("use(sqrtfArg, k);"), "{carried}");
        let both = s(&res[3].1);
        assert!(both.contains("    k = (a - b);\n    k *= (t[2]);\n"), "{both}");
    }

    #[test]
    fn needs_two_calls_and_a_real_expression() {
        let one = "void f(void) {\n    f32 a;\n    a = sqrtf(x * x);\n}\n";
        assert!(variants(&cs(one), &cs("f")).is_empty());
        let plain = "void f(void) {\n    f32 a;\n    f32 b;\n    a = sqrtf(x);\n    b = sqrtf(y);\n}\n";
        assert!(variants(&cs(plain), &cs("f")).is_empty());
    }
}
