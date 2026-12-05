//! Rust-only repair: `V = callee(ARGS) * REST;` written as the call into the local first and the operation on it
//! second (`V = callee(ARGS);` then `V = V * REST;`), one site at a time and every site at once.
//!
//! GCC 2.x expands the two statements to the same instructions (the copy from the result register is merged away),
//! but flow.c counts the local's references before combine merges them: two more references raise the variable's
//! allocation priority (`floor_log2 (refs) * refs / live_length`, global.c) and reorder the saved float registers.
//! A 1733-instruction N64 camera update (KMC GCC 2.7.2, `-O1 -mfp32`) kept its eye coordinates in `$f28`/`$f26` and a
//! distance in `$f30` only with both `eye = __sinf(..) * dist;` and `eye = __cosf(..) * dist;` split this way: 200 -> 130
//! as one child (each alone moved one register of the three), then 0 with `goto_shared_tail`. Children: every site
//! alone, and every site of the function together (the edits only pay off together when several variables trade
//! registers).
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re, re_m};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "call_result_local_product",
    families: &["call_result_local_product"],
    needs: &["source", "name"],
    order: 90,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "call_result_local_product";
const IDENT: &str = r"[A-Za-z_]\w*";
const TYPES: &str = r"(?:f32|f64|float|double|s8|u8|s16|u16|s32|u32|int|long|short|char)";
/// More sites than this: only the all-at-once child and the first sites alone.
const MAX_SINGLE: usize = 12;

type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

/// The end of the call's argument list (the index of its `)`), when `text[open]` is `(`.
fn close_of(text: &[char], open: usize) -> Option<usize> {
    let mut depth = 0i32;
    for (i, c) in text.iter().enumerate().skip(open) {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            ';' | '{' | '}' => return None,
            _ => {}
        }
    }
    None
}

/// One site: (start, end of the statement, indent, V, the call text, the operator, the rest).
type Site = (usize, usize, String, String, String, char, String);

fn sites(source: &[char], clean: &[char], from: usize, to: usize) -> Vec<Site> {
    let head = re_m(&format!(r"^([ \t]*)({IDENT})\s*=\s*({IDENT})\s*\("));
    let mut out = vec![];
    for m in finditer(&head, clean, from, to) {
        let (start, open) = (m[0].unwrap(), m[1].unwrap() - 1);
        let var = s(&source[m[4].unwrap()..m[5].unwrap()]);
        let callee = s(&source[m[6].unwrap()..m[7].unwrap()]);
        if ["if", "while", "for", "switch", "return", "sizeof"].contains(&callee.as_str()) {
            continue;
        }
        let Some(close) = close_of(clean, open) else { continue };
        let Some(semi) = (close..to).find(|&i| clean[i] == ';') else { continue };
        let after: String = s(&clean[close + 1..semi]);
        let trimmed = after.trim_start();
        let Some(op) = trimmed.chars().next() else { continue };
        if !matches!(op, '*' | '/' | '+' | '-') {
            continue;
        }
        let rest = trimmed[1..].trim().to_string();
        // `*=`-like or `->`/`--`/`++` right after the call: not an operator on the result
        if rest.is_empty() || rest.starts_with('=') || (op == '-' && (rest.starts_with('>') || rest.starts_with('-'))) || (op == '+' && rest.starts_with('+')) {
            continue;
        }
        // the rest reads the old value of V: the split would change it
        let reads = re(&format!(r"(?<![\w.>]){var}\b"));
        if !finditer(&reads, &cs(&rest), 0, rest.chars().count()).is_empty() {
            continue;
        }
        // the line ends at the statement
        let line_end = (semi + 1..clean.len()).find(|&i| clean[i] == '\n').unwrap_or(clean.len());
        if !clean[semi + 1..line_end].iter().all(|c| c.is_whitespace()) {
            continue;
        }
        let indent = s(&source[m[2].unwrap()..m[3].unwrap()]);
        let call = s(&source[m[6].unwrap()..close + 1]);
        out.push((start, semi + 1, indent, var, call, op, rest));
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let found: Vec<Site> = sites(source, clean, part.opening, part.end)
        .into_iter()
        .filter(|site| {
            // only a local declared in this function
            let decl = re_m(&format!(r"^[ \t]*{TYPES}\s+{}\s*;", site.3));
            !finditer(&decl, clean, part.opening, part.end).is_empty()
        })
        .collect();
    let split = |site: &Site| -> (usize, usize, Text) {
        let (start, end, ind, var, call, op, rest) = site;
        (*start, *end, cs(&format!("{ind}{var} = {call};\n{ind}{var} = {var} {op} {rest};")))
    };
    let mut out: Vec<(Text, Text)> = vec![];
    let mut seen = std::collections::HashSet::new();
    if found.len() > 1 {
        let all: Vec<(usize, usize, Text)> = found.iter().map(split).collect();
        let cand = edit(source, &all);
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    }
    for site in found.iter().take(MAX_SINGLE) {
        let cand = edit(source, &[split(site)]);
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "call_result_local_product.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "void f(void) {\n    f32 a;\n    f32 b;\n    a = __sinf(t * 3.14f / 180.0f) * d[i];\n    b = __cosf(t) * d[i] + 1.0f;\n    use(a, b);\n}\n";

    #[test]
    fn splits_every_site_together_and_each_alone() {
        let res = variants(&cs(SRC), &cs("f"));
        assert_eq!(res.len(), 3);
        let all = s(&res[0].1);
        assert!(all.contains("    a = __sinf(t * 3.14f / 180.0f);\n    a = a * d[i];\n"), "{all}");
        assert!(all.contains("    b = __cosf(t);\n    b = b * d[i] + 1.0f;\n"), "{all}");
        let first = s(&res[1].1);
        assert!(first.contains("    a = a * d[i];\n    b = __cosf(t) * d[i] + 1.0f;\n"), "{first}");
    }

    #[test]
    fn leaves_reads_of_the_old_value_and_plain_calls() {
        let src = "void f(void) {\n    f32 a;\n    a = g(x) * a;\n    a = g(x);\n    a = g(x)->y;\n    use(a);\n}\n";
        assert!(variants(&cs(src), &cs("f")).is_empty());
    }

    #[test]
    fn only_locals() {
        let src = "void f(void) {\n    gA = g(x) * 2.0f;\n}\n";
        assert!(variants(&cs(src), &cs("f")).is_empty());
    }
}
