//! Rust-only repair: flatten a `for`/`while` loop's trailing comparison (or `&&`-conjunction)
//! guard `if (cond) { body }` into `if (!cond) { continue; } body`.
//!
//! Under IDO 5.3 / 7.1 (`-O2 -mips2`), wrapping the rest of a loop body in `if (p != NULL) { ... }`
//! or `if (p != NULL && check(p) == key) { ...; break; }` can alter uopt's live-range priority and
//! loop-bound register allocation, whereas flattening it via De Morgan to
//! `if (p == NULL || check(p) != key) { continue; } ...` preserves exact short-circuit evaluation
//! order while changing the CFG shape seen by uopt.
//!
//! - On `aero-fighters-assaul` `func_802A79A0` (154 insns, `ido-5.3 -O2 -mips2`), rewriting the
//!   third loop's `if (p3 != NULL) { ... }` to `if (p3 == NULL) { continue; } ...` closes the
//!   remaining diff from score 295 to 0 in a single child.
//! - On `aero-fighters-assaul` `func_802A9238` (93 insns, `ido-7.1 -O2 -mips2`), rewriting the
//!   third loop's `if (arg0->arr3[i] != NULL && func_803183A0(arg0->arr3[i]) == arg1) { found = ...; break; }`
//!   to `if (arg0->arr3[i] == NULL || func_803183A0(arg0->arr3[i]) != arg1) { continue; } found = ...; break;`
//!   resolves the remaining `$s1`/`$s2` swap from score 60 to 0 in a single child.
use super::csource::{blank, find, rfind_char};
use super::pattern_repairs::{close, finditer, re, slice, splice, Edit};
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

fn strip_outer_parens(mut t: &[char]) -> &[char] {
    loop {
        t = strip(t);
        if t.len() < 2 || t[0] != '(' || t[t.len() - 1] != ')' {
            return t;
        }
        let mut depth = 0i64;
        let mut wraps_all = true;
        for (i, &c) in t.iter().enumerate() {
            match c {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 && i + 1 < t.len() {
                        wraps_all = false;
                        break;
                    }
                }
                _ => {}
            }
        }
        if wraps_all && depth == 0 {
            t = &t[1..t.len() - 1];
        } else {
            return t;
        }
    }
}

/// Negate a single comparison term (allowing calls, casts, and member accesses, but no
/// assignments, increments, `&&`, or `||`).
fn negate_compare_term(term: &[char]) -> Option<String> {
    let t = strip_outer_parens(term);
    if t.is_empty() {
        return None;
    }
    if re(r"\+\+|--").search(t, 0).is_some() {
        return None;
    }
    let mut depth = 0i64;
    let mut found: Option<(usize, usize, &'static str)> = None;
    let mut i = 0;
    while i < t.len() {
        match t[i] {
            '(' | '[' => depth += 1,
            ')' | ']' => {
                depth -= 1;
                if depth < 0 {
                    return None;
                }
            }
            _ if depth == 0 => {
                let next = t.get(i + 1).copied();
                let prev = if i > 0 { Some(t[i - 1]) } else { None };
                if (t[i] == '&' && next == Some('&')) || (t[i] == '|' && next == Some('|')) {
                    return None;
                }
                if t[i] == '=' && next != Some('=') && prev != Some('!') && prev != Some('<') && prev != Some('>') && prev != Some('=') {
                    return None;
                }
                let op = match (t[i], next) {
                    ('=', Some('=')) => Some((2, "==")),
                    ('!', Some('=')) => Some((2, "!=")),
                    ('<', Some('=')) => Some((2, "<=")),
                    ('>', Some('=')) => Some((2, ">=")),
                    ('<', Some('<')) | ('>', Some('>')) => {
                        i += 2;
                        continue;
                    }
                    ('<', _) if prev != Some('<') => Some((1, "<")),
                    ('>', _) if prev != Some('>') && prev != Some('-') => Some((1, ">")),
                    _ => None,
                };
                if let Some((len, sym)) = op {
                    if found.is_some() {
                        return None;
                    }
                    found = Some((i, i + len, sym));
                    i += len;
                    continue;
                }
            }
            _ => {}
        }
        i += 1;
    }
    let Some((op_start, op_end, op)) = found else {
        // a bit test or a bare value (`a & p->flags`): `if (!(a & p->flags)) continue;`
        return Some(format!("!({})", st(t)));
    };
    let lhs = st(strip(&t[..op_start]));
    let rhs = st(strip(&t[op_end..]));
    if lhs.is_empty() || rhs.is_empty() {
        return None;
    }
    Some(format!("{lhs} {} {rhs}", opposite(op)))
}

/// Negate a single comparison or a top-level `&&`-conjunction of comparisons via De Morgan
/// (`A && B` -> `!A || !B`), preserving left-to-right short-circuit evaluation order.
fn negate_guard_cond(cond: &[char]) -> Option<String> {
    let t = strip_outer_parens(cond);
    if t.is_empty() || re(r"\+\+|--").search(t, 0).is_some() {
        return None;
    }
    let mut parts: Vec<&[char]> = vec![];
    let mut depth = 0i64;
    let mut start = 0;
    let mut i = 0;
    while i < t.len() {
        match t[i] {
            '(' | '[' => depth += 1,
            ')' | ']' => {
                depth -= 1;
                if depth < 0 {
                    return None;
                }
            }
            '|' if depth == 0 && t.get(i + 1) == Some(&'|') => return None,
            '&' if depth == 0 && t.get(i + 1) == Some(&'&') => {
                parts.push(&t[start..i]);
                i += 2;
                start = i;
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    if depth != 0 {
        return None;
    }
    parts.push(&t[start..]);
    if parts.is_empty() || parts.len() > 4 {
        return None;
    }
    let mut negated = Vec::with_capacity(parts.len());
    for part in parts {
        negated.push(negate_compare_term(part)?);
    }
    Some(negated.join(" || "))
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
        if negate_guard_cond(cond_clean).is_none() {
            continue;
        }
        let Some(neg) = negate_guard_cond(cond_raw) else {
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
    fn negates_a_condition_without_a_comparison() {
        let src = "void f(Obj *a, s32 bits) {\n    s32 i;\n    for (i = 0; i < 4; i++) {\n        if (bits & a->flags) {\n            use(i);\n        }\n    }\n}\n";
        let out = run(src, "f");
        assert!(out[0].contains("if (!(bits & a->flags)) {\n            continue;"), "{}", out[0]);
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
    fn skips_or_side_effects_else_c89_decl_and_trailing_stmt() {
        let src = "\
void f(int n, int *a) {
    int i;
    for (i = 0; i < n; i++) {
        if (a[i] != 0 || a[i] > 1) {
            work(a[i]);
        }
    }
    for (i = 0; i < n; i++) {
        if (a[i++] != 0) {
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
    fn rewrites_and_conjunction_with_calls_to_or_continue() {
        let src = "\
void *f(Arg0Struct *arg0, s32 arg1) {
    void *found = NULL;
    s32 i;
    for (i = 0; i < 40; i++) {
        if (arg0->arr3[i] != NULL && check_id(arg0->arr3[i]) == arg1) {
            found = arg0->arr3[i];
            break;
        }
    }
    return found;
}
";
        let out = run(src, "f");
        assert_eq!(out.len(), 1);
        assert!(out[0].contains(
            "if (arg0->arr3[i] == NULL || check_id(arg0->arr3[i]) != arg1) {\n            continue;\n        }\n        found = arg0->arr3[i];\n        break;"
        ));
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
