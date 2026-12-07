//! Rust-only repair: inline a compound assignment (`x += expr;`, `x -= expr;`, `x *= expr;`) on a local variable
//! into an immediately following call argument `callee(..., x, ...);` when `x` is dead after the call.
//!
//! Under KMC GCC 2.7.2 (`-O2 -g`), updating a local `angle` via `angle += 3.1415925f; func_80004FB0(..., angle,
//! 0xB, 4); break;` makes `reg_n_sets[angle] > 1`, which suppresses `sched1` `birthing_insn_p` on `angle`'s initial
//! load. Writing `func_80004FB0(..., angle + 3.1415925f, 0xB, 4); break;` (across all exit arms that update `angle`)
//! keeps `reg_n_sets[angle] == 1` and took `func_80129B30` from 120 to 40.
//!
//! Families:
//! * `compound_assign_before_call_inline`:
//!   - All-sites simultaneous rewrite when the same local `x` is updated across multiple dead-after-call arms (and all
//!     variables combined when multiple locals qualify).
//!   - Single-site rewrites for each qualifying `x OP= expr; callee(..., x, ...);` pair.
use super::aero_text::{is_ident, match_close, skip_ws, split_top, text, trim_span};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, Edit};
use super::{cs, RustRepairMeta};
use std::collections::BTreeSet;

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "compound_assign_before_call_inline",
    families: &["compound_assign_before_call_inline"],
    needs: &["source", "name"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "compound_assign_before_call_inline";
const LIMIT: usize = 12;

const KEYWORDS: &[&str] = &[
    "if", "while", "for", "switch", "return", "sizeof", "do", "else", "goto", "break", "continue", "case", "default",
    "void", "const", "volatile", "static", "extern", "register", "struct", "union", "enum", "typedef",
];

fn is_word_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Whole-word occurrences of `word` in `clean[lo..hi]`, skipping struct member names (`.word` / `->word`).
fn word_positions(clean: &[char], lo: usize, hi: usize, word: &str) -> Vec<usize> {
    let w: Vec<char> = word.chars().collect();
    let mut out = vec![];
    let mut i = lo;
    while i + w.len() <= hi {
        if clean[i..i + w.len()] == w[..]
            && (i == 0 || !is_word_char(clean[i - 1]))
            && (i + w.len() >= clean.len() || !is_word_char(clean[i + w.len()]))
        {
            let mut b = i;
            while b > 0 && clean[b - 1].is_whitespace() {
                b -= 1;
            }
            let member = b > 0 && (clean[b - 1] == '.' || (b > 1 && clean[b - 1] == '>' && clean[b - 2] == '-'));
            if !member {
                out.push(i);
            }
            i += w.len();
        } else {
            i += 1;
        }
    }
    out
}

/// Collect parameter and local variable names declared in the function (excluding `volatile` ones).
fn collect_locals(clean: &[char], opening: usize, end: usize) -> (BTreeSet<String>, BTreeSet<String>) {
    let mut locals = BTreeSet::new();
    let mut volatiles = BTreeSet::new();

    // Parameters: find the `(...)` immediately before `opening`.
    let mut p_close = opening;
    while p_close > 0 && clean[p_close - 1].is_whitespace() {
        p_close -= 1;
    }
    if p_close > 0 && clean[p_close - 1] == ')' {
        p_close -= 1;
        let mut depth = 0i32;
        let mut p_open = None;
        let mut i = p_close + 1;
        while i > 0 {
            i -= 1;
            match clean[i] {
                ')' => depth += 1,
                '(' => {
                    depth -= 1;
                    if depth == 0 {
                        p_open = Some(i);
                        break;
                    }
                }
                _ => {}
            }
        }
        if let Some(po) = p_open {
            for (a, b) in split_top(clean, po + 1, p_close, ",") {
                let param = text(clean, a, b);
                let trimmed = param.trim();
                if trimmed.is_empty() || trimmed == "void" || trimmed == "..." {
                    continue;
                }
                let is_vol = trimmed.split_whitespace().any(|tok| tok == "volatile");
                // Last identifier in the parameter declaration (before any `[` array suffix).
                let head = trimmed.split('[').next().unwrap_or(trimmed);
                if let Some(m) = finditer(&re(IDENT), &cs(head), 0, head.len()).last() {
                    let name: String = head[m[0].unwrap()..m[1].unwrap()].to_string();
                    if !KEYWORDS.contains(&name.as_str()) {
                        if is_vol {
                            volatiles.insert(name);
                        } else {
                            locals.insert(name);
                        }
                    }
                }
            }
        }
    }

    // Local declarations inside the body.
    let decl_re = re_m(&format!(
        r"(?:(?<=[;{{}}])|^)[ \t]*(?:(volatile|const|register|static)[ \t]+)*(?:(?:unsigned|signed|struct|union|enum)[ \t]+)?(?:{IDENT})[ \t]+\**({IDENT})[ \t]*(?:=[^{{}};]+)?;"
    ));
    for m in finditer(&decl_re, clean, opening + 1, end.saturating_sub(1)) {
        let full = text(clean, m[0].unwrap(), m[1].unwrap());
        let name: String = group(clean, &m, 2).iter().collect();
        if KEYWORDS.contains(&name.as_str()) {
            continue;
        }
        // Reject statements that start with a control keyword like `return foo;` or `goto lbl;`.
        let first_tok = full.trim_start().split(|c: char| !is_word_char(c)).next().unwrap_or("");
        if matches!(first_tok, "return" | "goto" | "case" | "else" | "break" | "continue") {
            continue;
        }
        if full.contains("volatile") {
            volatiles.insert(name);
        } else {
            locals.insert(name);
        }
    }

    for v in &volatiles {
        locals.remove(v);
    }
    (locals, volatiles)
}

/// True when `x` is address-taken (`&x`) anywhere in `clean[lo..hi]`.
fn is_address_taken(clean: &[char], lo: usize, hi: usize, x: &str) -> bool {
    for pos in word_positions(clean, lo, hi, x) {
        let mut b = pos;
        while b > lo && clean[b - 1].is_whitespace() {
            b -= 1;
        }
        if b > lo && clean[b - 1] == '&' && (b < 2 || clean[b - 2] != '&') {
            return true;
        }
    }
    false
}

/// True when `expr` needs no outer parentheses on the right side of `op` (`+`, `-`, `*`).
fn rhs_needs_no_parens(expr: &str, op: char) -> bool {
    let chars: Vec<char> = expr.trim().chars().collect();
    if chars.is_empty() {
        return false;
    }
    // Walk top-level characters (outside `(...)` and `[...]`).
    let mut depth = 0i32;
    let mut i = 0;
    // Skip leading unary `+`, `-`, `~`, `!` or leading `(type)` cast.
    while i < chars.len() {
        if matches!(chars[i], '+' | '-' | '~' | '!') {
            i += 1;
            while i < chars.len() && chars[i].is_whitespace() {
                i += 1;
            }
        } else if chars[i] == '(' {
            if let Some(close) = match_close(&chars, i) {
                if close + 1 == chars.len() {
                    // Entire expression is parenthesised.
                    return true;
                }
                // Leading cast `(T)x`: advance past it and check the rest.
                i = close + 1;
                while i < chars.len() && chars[i].is_whitespace() {
                    i += 1;
                }
            } else {
                return false;
            }
        } else {
            break;
        }
    }
    while i < chars.len() {
        let c = chars[i];
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            _ if depth == 0 => {
                // Any binary operator at top level:
                if matches!(c, '?' | ':' | ',' | '|' | '^' | '&' | '=' | '<' | '>') {
                    return false;
                }
                if matches!(c, '+' | '-') {
                    // Allow exponent sign in float literal like `1.0e-3f`.
                    let is_exp = i > 0
                        && matches!(chars[i - 1], 'e' | 'E')
                        && i > 1
                        && (chars[i - 2].is_ascii_digit() || chars[i - 2] == '.');
                    // Allow `->` member access.
                    let is_arrow = c == '-' && chars.get(i + 1) == Some(&'>');
                    if !is_exp && !is_arrow {
                        return false;
                    }
                }
                if matches!(c, '*' | '/' | '%') && op == '*' {
                    return false;
                }
            }
            _ => {}
        }
        i += 1;
    }
    true
}

/// Find the closing `}` of the innermost enclosing `switch`, `while`, `for`, or `do` block around `pos`.
fn enclosing_breakable_close(clean: &[char], opening: usize, pos: usize) -> Option<usize> {
    let mut stack: Vec<usize> = vec![];
    for i in (opening + 1)..pos {
        match clean[i] {
            '{' => stack.push(i),
            '}' => {
                stack.pop();
            }
            _ => {}
        }
    }
    let breakable = re(r"\b(?:switch|while|for|do)\b");
    for &brace in stack.iter().rev() {
        // Look at header text between previous `{`, `}`, `;` and `brace`.
        let mut h = brace;
        while h > opening {
            h -= 1;
            if matches!(clean[h], '{' | '}' | ';') {
                h += 1;
                break;
            }
        }
        if breakable.search(&clean[h..brace], 0).is_some() {
            return match_close(clean, brace);
        }
    }
    None
}

/// True if `pos` is inside any `while`/`for`/`do` loop within `opening..end`.
fn inside_loop(clean: &[char], opening: usize, pos: usize) -> bool {
    let mut stack: Vec<usize> = vec![];
    for i in (opening + 1)..pos {
        match clean[i] {
            '{' => stack.push(i),
            '}' => {
                stack.pop();
            }
            _ => {}
        }
    }
    let loop_kw = re(r"\b(?:while|for|do)\b");
    for &brace in &stack {
        let mut h = brace;
        while h > opening {
            h -= 1;
            if matches!(clean[h], '{' | '}' | ';') {
                h += 1;
                break;
            }
        }
        if loop_kw.search(&clean[h..brace], 0).is_some() {
            return true;
        }
    }
    false
}

/// Skip chained `else if (...) { ... }` / `else { ... }` after a closing `}` to reach the join point.
fn skip_else_chain(clean: &[char], mut pos: usize, end: usize) -> usize {
    loop {
        let next = skip_ws(clean, pos);
        if next + 4 <= end
            && clean[next..next + 4] == ['e', 'l', 's', 'e']
            && (next + 4 == end || !is_word_char(clean[next + 4]))
        {
            let after_else = skip_ws(clean, next + 4);
            // `else if (...) { ... }`
            if after_else + 2 <= end
                && clean[after_else..after_else + 2] == ['i', 'f']
                && (after_else + 2 == end || !is_word_char(clean[after_else + 2]))
            {
                let paren = skip_ws(clean, after_else + 2);
                if paren < end && clean[paren] == '(' {
                    if let Some(pclose) = match_close(clean, paren) {
                        let body_start = skip_ws(clean, pclose + 1);
                        if body_start < end && clean[body_start] == '{' {
                            if let Some(bclose) = match_close(clean, body_start) {
                                pos = bclose + 1;
                                continue;
                            }
                        } else if let Some(semi) = (body_start..end).find(|&i| clean[i] == ';') {
                            pos = semi + 1;
                            continue;
                        }
                    }
                }
                return next;
            } else if after_else < end && clean[after_else] == '{' {
                if let Some(bclose) = match_close(clean, after_else) {
                    return bclose + 1;
                }
                return next;
            } else if let Some(semi) = (after_else..end).find(|&i| clean[i] == ';') {
                return semi + 1;
            }
            return next;
        }
        return next;
    }
}

/// Conservative check: is `x` dead starting at `from` through `end`?
fn is_dead_from(clean: &[char], opening: usize, from: usize, end: usize, x: &str) -> bool {
    let mentions = word_positions(clean, from, end, x);
    if mentions.is_empty() {
        // If we are not inside a loop, no later mention means `x` is definitely dead.
        return !inside_loop(clean, opening, from);
    }
    // Check if the very first mention is an unconditional plain overwrite `x = rhs;` (with `x` not in `rhs`)
    // before any control-flow branch/label.
    let first = mentions[0];
    let between = text(clean, from, first);
    if between.contains('{') || between.contains('}') {
        return false;
    }
    if re(r"\b(?:if|else|switch|while|for|do|goto|return|break|continue|case|default)\b")
        .search(&clean[from..first], 0)
        .is_some()
    {
        return false;
    }
    let eq = skip_ws(clean, first + x.len());
    if clean.get(eq) == Some(&'=') && clean.get(eq + 1) != Some(&'=') {
        if let Some(semi) = (eq + 1..end).find(|&i| clean[i] == ';') {
            if word_positions(clean, eq + 1, semi, x).is_empty() {
                return true;
            }
        }
    }
    false
}

/// Check if `x` is dead immediately after `call_semi` (`break;`, `return`, `goto`, or `}` of an arm).
fn is_dead_after_call(clean: &[char], opening: usize, call_semi: usize, end: usize, x: &str) -> bool {
    let next = skip_ws(clean, call_semi + 1);
    if next >= end {
        return true;
    }
    // 1. `}` of an arm or function
    if clean[next] == '}' {
        if next + 1 >= end {
            return true;
        }
        let join = skip_else_chain(clean, next + 1, end);
        return is_dead_from(clean, opening, join, end, x);
    }
    // 2. `return`
    if next + 6 <= end && clean[next..next + 6] == ['r', 'e', 't', 'u', 'r', 'n'] && !is_word_char(clean[next + 6]) {
        if let Some(semi) = (next + 6..end).find(|&i| clean[i] == ';') {
            return word_positions(clean, next + 6, semi, x).is_empty();
        }
        return false;
    }
    // 3. `break;`
    if next + 5 <= end && clean[next..next + 5] == ['b', 'r', 'e', 'a', 'k'] && !is_word_char(clean[next + 5]) {
        let semi = skip_ws(clean, next + 5);
        if semi < end && clean[semi] == ';' {
            if let Some(bclose) = enclosing_breakable_close(clean, opening, call_semi) {
                return is_dead_from(clean, opening, bclose + 1, end, x);
            }
        }
        return false;
    }
    // 4. `goto LABEL;`
    if next + 4 <= end && clean[next..next + 4] == ['g', 'o', 't', 'o'] && !is_word_char(clean[next + 4]) {
        let lbl_start = skip_ws(clean, next + 4);
        let mut lbl_end = lbl_start;
        while lbl_end < end && is_word_char(clean[lbl_end]) {
            lbl_end += 1;
        }
        let lbl = text(clean, lbl_start, lbl_end);
        let semi = skip_ws(clean, lbl_end);
        if is_ident(&lbl) && semi < end && clean[semi] == ';' {
            let lbl_re = re(&format!(r"(?<![\w.]){lbl}\s*:(?!:)"));
            if let Some(m) = lbl_re.search(&clean[opening..end], 0) {
                let target = opening + m[1].unwrap();
                return is_dead_from(clean, opening, target, end, x);
            }
        }
        return false;
    }
    false
}

struct Site {
    var: String,
    drop_edit: Edit,
    arg_edit: Edit,
}

fn find_sites(source: &[char], name: &[char]) -> Vec<Site> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end.saturating_sub(1));
    let (locals, _) = collect_locals(clean, part.opening, part.end);
    if locals.is_empty() {
        return vec![];
    }

    let assign_re = re_m(&format!(
        r"(?:(?<=[;{{}}:])|^)[ \t]*({IDENT})[ \t]*([+\-*])=[ \t]*([^;{{}}=]+);"
    ));
    let mut sites = vec![];

    for m in finditer(&assign_re, clean, lo, hi) {
        let var: String = group(clean, &m, 1).iter().collect();
        if !locals.contains(&var) || KEYWORDS.contains(&var.as_str()) {
            continue;
        }
        if is_address_taken(clean, lo, hi, &var) {
            continue;
        }
        let var_start = m[2].unwrap();
        // Ensure `var` is not a member access (`.var` / `->var`) and sits at a statement boundary.
        let mut prev = var_start;
        while prev > lo && clean[prev - 1].is_whitespace() {
            prev -= 1;
        }
        if prev > lo && !matches!(clean[prev - 1], '{' | ';' | '}' | ':') {
            continue;
        }

        let op = group(clean, &m, 2)[0];
        let (ra, rb) = trim_span(source, m[6].unwrap(), m[7].unwrap());
        let rhs = text(source, ra, rb);
        if rhs.is_empty() {
            continue;
        }
        // Reject top-level comma expressions in `rhs`.
        if split_top(clean, m[6].unwrap(), m[7].unwrap(), ",").len() > 1 {
            continue;
        }
        let assign_semi = m[1].unwrap() - 1;

        // Next statement must be `callee(args...);` or `lhs = callee(args...);`.
        let next_start = skip_ws(clean, assign_semi + 1);
        if next_start >= hi {
            continue;
        }
        let mut scan = next_start;
        let mut lhs_span: Option<(usize, usize)> = None;
        let mut id_end = scan;
        while id_end < hi && is_word_char(clean[id_end]) {
            id_end += 1;
        }
        let first_id = text(clean, scan, id_end);
        if !is_ident(&first_id) || KEYWORDS.contains(&first_id.as_str()) {
            continue;
        }
        let after_first = skip_ws(clean, id_end);
        let call_open = if after_first < hi && clean[after_first] == '(' {
            after_first
        } else if after_first < hi && clean[after_first] == '=' && clean.get(after_first + 1) != Some(&'=') {
            if first_id == var {
                continue;
            }
            lhs_span = Some((scan, id_end));
            scan = skip_ws(clean, after_first + 1);
            let mut c_end = scan;
            while c_end < hi && is_word_char(clean[c_end]) {
                c_end += 1;
            }
            let callee = text(clean, scan, c_end);
            if !is_ident(&callee) || KEYWORDS.contains(&callee.as_str()) {
                continue;
            }
            let open = skip_ws(clean, c_end);
            if open >= hi || clean[open] != '(' {
                continue;
            }
            open
        } else {
            continue;
        };

        let Some(call_close) = match_close(clean, call_open) else { continue };
        if call_close >= hi {
            continue;
        }
        let call_semi = skip_ws(clean, call_close + 1);
        if call_semi >= hi || clean[call_semi] != ';' {
            continue;
        }

        // Check `x` appears as exactly one top-level argument and nowhere else in the call.
        let args = split_top(clean, call_open + 1, call_close, ",");
        let mut matching_arg: Option<(usize, usize)> = None;
        let mut other_mention = false;
        for (aa, ab) in args {
            let (ta, tb) = trim_span(clean, aa, ab);
            if text(clean, ta, tb) == var {
                if matching_arg.is_some() {
                    other_mention = true;
                    break;
                }
                matching_arg = Some((ta, tb));
            } else if !word_positions(clean, aa, ab, &var).is_empty() {
                other_mention = true;
                break;
            }
        }
        let Some((ua, ub)) = matching_arg else { continue };
        if other_mention {
            continue;
        }
        if let Some((la, lb)) = lhs_span {
            if !word_positions(clean, la, lb, &var).is_empty() {
                continue;
            }
        }

        // Check `x` is dead after the call.
        if !is_dead_after_call(clean, part.opening, call_semi, part.end, &var) {
            continue;
        }

        // Compute the drop edit (remove the `x OP= expr;` line cleanly).
        let mut drop_start = var_start;
        while drop_start > 0 && (source[drop_start - 1] == ' ' || source[drop_start - 1] == '\t') {
            drop_start -= 1;
        }
        let mut drop_end = assign_semi + 1;
        while drop_end < source.len() && (source[drop_end] == ' ' || source[drop_end] == '\t') {
            drop_end += 1;
        }
        if drop_end < source.len() && source[drop_end] == '\n' {
            drop_end += 1;
        } else if drop_start > 0 && source[drop_start - 1] != '\n' {
            // Same-line statement like `{ x += 1; f(x); }` -> keep leading space before `f(x)` trimmed cleanly.
            drop_start = var_start;
        }

        let inlined = if rhs_needs_no_parens(&rhs, op) {
            format!("{var} {op} {rhs}")
        } else {
            format!("{var} {op} ({rhs})")
        };

        sites.push(Site {
            var,
            drop_edit: (drop_start, drop_end, vec![]),
            arg_edit: (ua, ub, cs(&inlined)),
        });
    }

    sites
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let sites = find_sites(source, name);
    if sites.is_empty() {
        return vec![];
    }

    let mut out: Vec<(Text, Text)> = vec![];
    let mut seen: Vec<Text> = vec![];
    let mut push = |edits: Vec<Edit>| {
        if out.len() >= LIMIT {
            return;
        }
        let child = edit(source, &edits);
        if child != source && !seen.contains(&child) {
            seen.push(child.clone());
            out.push((cs(FAMILY), child));
        }
    };

    // Unique variables in order of first appearance.
    let mut vars: Vec<String> = vec![];
    for s in &sites {
        if !vars.contains(&s.var) {
            vars.push(s.var.clone());
        }
    }

    // 1. If multiple variables qualify, offer all-sites-across-all-variables first.
    if vars.len() > 1 {
        let mut all_edits = vec![];
        for s in &sites {
            all_edits.push(s.drop_edit.clone());
            all_edits.push(s.arg_edit.clone());
        }
        push(all_edits);
    }

    // 2. For each variable with >= 2 sites, offer all-sites simultaneous rewrite.
    for v in &vars {
        let v_sites: Vec<&Site> = sites.iter().filter(|s| &s.var == v).collect();
        if v_sites.len() >= 2 {
            let mut edits = vec![];
            for s in v_sites {
                edits.push(s.drop_edit.clone());
                edits.push(s.arg_edit.clone());
            }
            push(edits);
        }
    }

    // 3. Single-site rewrites.
    for s in &sites {
        push(vec![s.drop_edit.clone(), s.arg_edit.clone()]);
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "compound_assign_before_call_inline.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str, fname: &str) -> Vec<String> {
        variants(&cs(src), &cs(fname)).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    // func_80129B30 shape (gcc-2.7.2-kmc -O2 -g, 120 -> 40)
    const FUNC_80129B30: &str = "\
void func_80129B30(Actor *a, s32 mode) {
    f32 angle;
    angle = a->angle;
    switch (mode) {
    case 0:
        angle += 3.1415925f;
        func_80004FB0(a, angle, 0xB, 4);
        break;
    case 1:
        angle -= 1.5707963f;
        func_80004FB0(a, angle, 0xB, 4);
        break;
    }
}
";

    #[test]
    fn inlines_all_arms_simultaneously_and_each_arm_individually() {
        let out = run(FUNC_80129B30, "func_80129B30");
        assert_eq!(out.len(), 3, "{out:?}");
        // First child: both arms rewritten simultaneously.
        assert_eq!(
            out[0],
            "\
void func_80129B30(Actor *a, s32 mode) {
    f32 angle;
    angle = a->angle;
    switch (mode) {
    case 0:
        func_80004FB0(a, angle + 3.1415925f, 0xB, 4);
        break;
    case 1:
        func_80004FB0(a, angle - 1.5707963f, 0xB, 4);
        break;
    }
}
"
        );
        // Second and third children: single-site rewrites.
        assert!(out[1].contains("func_80004FB0(a, angle + 3.1415925f, 0xB, 4);"), "{}", out[1]);
        assert!(out[1].contains("angle -= 1.5707963f;"), "{}", out[1]);
        assert!(out[2].contains("angle += 3.1415925f;"), "{}", out[2]);
        assert!(out[2].contains("func_80004FB0(a, angle - 1.5707963f, 0xB, 4);"), "{}", out[2]);
    }

    #[test]
    fn handles_return_goto_and_arm_close_brace_and_mul_parens() {
        let src = "\
s32 f(s32 x, s32 a, s32 b, s32 c) {
    if (c == 0) {
        x *= a + b;
        g(x);
        return 1;
    } else if (c == 1) {
        x -= a + b;
        g(x);
        goto done;
    } else {
        x += 4;
        g(x);
    }
done:
    return 0;
}
";
        let out = run(src, "f");
        assert_eq!(out.len(), 4, "{out:?}");
        assert!(out[0].contains("g(x * (a + b));"), "{}", out[0]);
        assert!(out[0].contains("g(x - (a + b));"), "{}", out[0]);
        assert!(out[0].contains("g(x + 4);"), "{}", out[0]);
    }

    #[test]
    fn skips_when_local_is_live_after_call_or_global_or_address_taken() {
        let live_after_if = "\
void f(s32 c) {
    s32 x = 1;
    if (c) {
        x += 2;
        g(x);
    }
    h(x);
}
";
        assert!(run(live_after_if, "f").is_empty());

        let live_in_return = "\
s32 f(void) {
    s32 x = 1;
    x += 2;
    g(x);
    return x;
}
";
        assert!(run(live_in_return, "f").is_empty());

        let global_var = "\
void f(void) {
    g_angle += 1.0f;
    h(g_angle);
    return;
}
";
        assert!(run(global_var, "f").is_empty());

        let addr_taken = "\
void f(void) {
    s32 x = 1;
    take(&x);
    x += 2;
    g(x);
    return;
}
";
        assert!(run(addr_taken, "f").is_empty());
    }
}
