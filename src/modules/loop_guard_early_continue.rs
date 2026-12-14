//! Rust-only repair: flatten a `for`/`while` loop's trailing single-comparison guard
//! `if (cond) { body }` into `if (!cond) { continue; } body`.
//!
//! Under IDO 5.3 (`-O2 -mips2`), wrapping the rest of a loop body in `if (p != NULL) { ... }`
//! causes the loop bound load (`lbu ..., count($s3)`) to be split across two `$t` registers and
//! reloaded in the `beql` delay slot, whereas flattening it to `if (p == NULL) { continue; }`
//! lets IDO keep the loop bound in `$v0` across the skip path and jump directly to the counter
//! increment.
//!
//! On `aero-fighters-assaul` `func_802A79A0` (154 insns, `ido-5.3 -O2 -mips2`), rewriting the
//! third loop's `if (p3 != NULL) { ... }` to `if (p3 == NULL) { continue; } ...` closes the
//! remaining diff from score 295 to 0 in a single child.
use super::csource::{blank, find, rfind_char};
use super::pattern_repairs::{close, finditer, group, re, slice, splice, Edit};
use super::wave3_m_util::strip;
use super::{cs, RustRepairMeta};
use std::collections::HashSet;

type Text = Vec<char>;

const FAMILY: &str = "loop_guard_early_continue";
const LIMIT: usize = 6;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 92,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn opposite(op: &str) -> &'static str {
    match op {
        "==" => "!=",
        "!=" => "==",
        "<" => ">=",
        ">=" => "<",
        ">" => "<=",
        _ => ">",
    }
}

/// Negate a single simple comparison without `&&`, `||`, side effects, or calls.
fn negate_simple_compare(cond: &[char]) -> Option<String> {
    if re(r"&&|\|\||\+\+|--|[^=!<>]=[^=]|\w\s*\(")
        .search(cond, 0)
        .is_some()
    {
        return None;
    }
    let cmp = re(r"^\s*\(?\s*([^=!<>()]+?)\s*(==|!=|<=|>=|<|>)\s*([^=!<>()]+?)\s*\)?\s*$");
    let hit = cmp.match_at(cond, 0)?;
    let lhs = st(strip(group(cond, &hit, 1)));
    let op = st(group(cond, &hit, 2));
    let rhs = st(strip(group(cond, &hit, 3)));
    if lhs.is_empty() || rhs.is_empty() {
        return None;
    }
    Some(format!("{lhs} {} {rhs}", opposite(&op)))
}

fn starts_with_c89_decl(inner_clean: &[char]) -> bool {
    let trimmed = st(strip(inner_clean));
    if trimmed.is_empty() {
        return true;
    }
    let kw = re(
        r"^(?:u8|s8|u16|s16|u32|s32|u64|s64|f32|f64|int|char|short|long|unsigned|signed|void|float|double|const|static|struct|union|enum|typedef|register|volatile)\b",
    );
    if kw.match_at(&cs(&trimmed), 0).is_some() {
        return true;
    }
    // Typedef-style declaration: `MyType *x;` or `MyType x;` at the start of the block.
    // Require whitespace or `*` between the type name and declarator so `vt = ...` is not misread.
    let typed = re(r"^[A-Za-z_]\w*(?:\s+\**\s*|\s*\*+\s*)[A-Za-z_]\w*\s*(?:\[[^\]]*\])?\s*[;=,]");
    typed.match_at(&cs(&trimmed), 0).is_some()
}

fn indent_of(t: &[char]) -> String {
    t.iter()
        .take_while(|&&c| c == ' ' || c == '\t')
        .collect()
}

fn dedent_body(body: &str, outer_indent: &str) -> String {
    let lines: Vec<&str> = body.lines().collect();
    let mut out = Vec::with_capacity(lines.len());
    let mut started = false;
    for line in lines {
        if !started && line.trim().is_empty() {
            continue;
        }
        started = true;
        if line.trim().is_empty() {
            out.push(String::new());
            continue;
        }
        let dedented = if let Some(rest) = line.strip_prefix(&format!("{outer_indent}    ")) {
            format!("{outer_indent}{rest}")
        } else if let Some(rest) = line.strip_prefix(&format!("{outer_indent}\t")) {
            format!("{outer_indent}{rest}")
        } else {
            line.to_string()
        };
        out.push(dedented);
    }
    while out.last().is_some_and(|l| l.trim().is_empty()) {
        out.pop();
    }
    out.join("\n")
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(span) = find(source, name) else {
        return vec![];
    };
    let clean = blank(source);
    let lp = re(r"\b(?:for|while)\s*\(");
    let if_end = re(r"\bif\s*$");
    let else_end = re(r"\belse\s*$");
    let ws = |c: char| c == ' ' || c == '\t' || c == '\n' || c == '\r';

    let mut edits: Vec<Edit> = vec![];
    for lh in finditer(&lp, &clean, span.0, span.1) {
        let Some(head_close) = close(&clean, lh[1].unwrap() - 1, '(', ')') else {
            continue;
        };
        let Some(body_open) = (head_close..clean.len()).find(|&i| clean[i] == '{') else {
            continue;
        };
        if !strip(slice(&clean, head_close, body_open)).is_empty() {
            continue;
        }
        let Some(body_close) = close(&clean, body_open, '{', '}') else {
            continue;
        };
        let mut stop = body_close - 1;
        while stop > body_open && ws(clean[stop - 1]) {
            stop -= 1;
        }
        if stop == 0 || clean[stop - 1] != '}' {
            continue;
        }
        let (mut depth, mut if_body_open) = (0i64, None);
        for at in (body_open + 1..stop).rev() {
            depth += (clean[at] == '}') as i64 - (clean[at] == '{') as i64;
            if depth == 0 {
                if_body_open = Some(at);
                break;
            }
        }
        let Some(if_body_open) = if_body_open else {
            continue;
        };
        let mut cond_close = if_body_open;
        while cond_close > body_open && ws(clean[cond_close - 1]) {
            cond_close -= 1;
        }
        if cond_close == 0 || clean[cond_close - 1] != ')' {
            continue;
        }
        let (mut depth, mut cond_open) = (0i64, None);
        for at in (body_open + 1..cond_close).rev() {
            depth += (clean[at] == ')') as i64 - (clean[at] == '(') as i64;
            if depth == 0 {
                cond_open = Some(at);
                break;
            }
        }
        let Some(cond_open) = cond_open else {
            continue;
        };
        let Some(m) = if_end.search(slice(&clean, body_open + 1, cond_open), 0) else {
            continue;
        };
        let if_start = cond_open - (m[1].unwrap() - m[0].unwrap());
        if else_end
            .search(slice(&clean, body_open + 1, if_start), 0)
            .is_some()
        {
            continue;
        }

        let cond_raw = slice(source, cond_open + 1, cond_close - 1);
        let cond_clean = slice(&clean, cond_open + 1, cond_close - 1);
        if negate_simple_compare(cond_clean).is_none() {
            continue;
        }
        let Some(neg) = negate_simple_compare(cond_raw) else {
            continue;
        };

        let inner_clean = slice(&clean, if_body_open + 1, stop - 1);
        if starts_with_c89_decl(inner_clean) {
            continue;
        }

        let line_start = (rfind_char(source, '\n', if_start) + 1) as usize;
        let before = &source[line_start..if_start];
        if !strip(before).is_empty() {
            continue;
        }
        let ind = indent_of(before);
        let inner_raw = st(slice(source, if_body_open + 1, stop - 1));
        let flattened = dedent_body(&inner_raw, &ind);
        if flattened.is_empty() {
            continue;
        }
        let replacement = format!("if ({neg}) {{\n{ind}    continue;\n{ind}}}\n{flattened}");
        edits.push((if_start, stop, cs(&replacement)));
    }

    if edits.is_empty() {
        return vec![];
    }

    let mut seen: HashSet<Text> = HashSet::new();
    let mut out: Vec<(Text, Text)> = vec![];
    let mut push = |cand: Text| {
        if cand != source && seen.insert(cand.clone()) && out.len() < LIMIT {
            out.push((cs(FAMILY), cand));
        }
    };

    for edit in &edits {
        push(splice(source.to_vec(), &[edit.clone()]));
    }
    if edits.len() > 1 {
        let mut all = edits;
        all.sort_by(|a, b| b.0.cmp(&a.0));
        push(splice(source.to_vec(), &all));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_guard_early_continue.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str, name: &str) -> Vec<String> {
        variants(&cs(src), &cs(name))
            .into_iter()
            .map(|(fam, text)| {
                assert_eq!(st(&fam), FAMILY);
                st(&text)
            })
            .collect()
    }

    #[test]
    fn rewrites_for_loop_null_guard_to_continue() {
        let src = "\
void f(Obj *arg0) {
    u8 i;
    u8 *p;
    for (i = 0; i < arg0->count; i++) {
        p = arg0->arr[i];
        if (p != NULL) {
            vt = *(u8 **)(p + 0x1A0);
            use(vt);
            arg0->arr[i] = NULL;
        }
    }
}
";
        let out = run(src, "f");
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("if (p == NULL) {\n            continue;\n        }\n        vt = *(u8 **)(p + 0x1A0);"));
        assert!(!out[0].contains("if (p != NULL)"));
    }

    #[test]
    fn rewrites_while_loop_relational_guard() {
        let src = "\
void f(int n) {
    int i = 0;
    while (i < n) {
        int v = get(i);
        if (v < 10) {
            work(v);
        }
    }
}
";
        let out = run(src, "f");
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("if (v >= 10) {\n            continue;\n        }\n        work(v);"));
    }

    #[test]
    fn skips_or_and_else_and_c89_decl_and_trailing_stmt() {
        let src = "\
void f(int n, int *a) {
    int i;
    for (i = 0; i < n; i++) {
        if (a[i] != 0 || a[i] > 1) {
            work(a[i]);
        }
    }
    for (i = 0; i < n; i++) {
        if (a[i] != 0 && a[i] < 5) {
            work(a[i]);
        }
    }
    for (i = 0; i < n; i++) {
        if (a[i] == 0) {
            work(0);
        } else if (a[i] != 1) {
            work(a[i]);
        }
    }
    for (i = 0; i < n; i++) {
        if (a[i] != 0) {
            int tmp = a[i];
            work(tmp);
        }
    }
    for (i = 0; i < n; i++) {
        if (a[i] != 0) {
            work(a[i]);
        }
        after(i);
    }
}
";
        assert!(run(src, "f").is_empty());
    }

    #[test]
    fn emits_per_loop_and_combined_children_for_multiple_loops() {
        let src = "\
void f(int n, int *a, int *b) {
    int i;
    for (i = 0; i < n; i++) {
        if (a[i] != 0) {
            work(a[i]);
        }
    }
    for (i = 0; i < n; i++) {
        if (b[i] == 0) {
            work(b[i]);
        }
    }
}
";
        let out = run(src, "f");
        assert_eq!(out.len(), 3);
        assert!(out[2].contains("if (a[i] == 0)"));
        assert!(out[2].contains("if (b[i] != 0)"));
    }
}
