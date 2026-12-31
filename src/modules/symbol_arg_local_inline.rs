//! Rust-only repair: a local set once to a symbol or function address and passed to calls, written inline.
//!
//! Under IDO 7.1 (`-O2`), m2c recovers a compiler CSE spill of a repeated symbol/function pointer (such as
//! `sw $a3, 0x24($sp)` followed by `lw $a3, 0x24($sp)` across three calls) as an explicit local `void *sp24;
//! sp24 = func_...;`. Declaring that user local reserves a stack slot and shifts the spill to `0x20($sp)` (or,
//! when paired with a dead `s32 pad;` workaround, grows the frame from `0x28` to `0x30`). Inlining the symbol
//! directly at each use and dropping any unused padding local lets IDO CSE-spill the address to `0x24($sp)`
//! inside the original `0x28` frame.
//! Case: an N64 C++ constructor (`ido-7.1 -O2 -mips2 -G 0`): 2 -> 0 in one combined step.
use super::aero_text::{skip_ws, text, trim_span};
use super::csource::find;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re, re_m};
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "symbol_arg_local_inline",
    families: &["symbol_arg_local_inline"],
    needs: &["source", "name"],
    order: 99,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "symbol_arg_local_inline";

const KEYWORDS: &[&str] = &[
    "return", "goto", "else", "typedef", "extern", "static", "volatile", "struct", "union",
    "enum", "case", "break", "continue", "default", "do", "while", "for", "if", "switch",
    "sizeof", "const", "register",
];

struct LocalDecl {
    start: usize,
    end: usize,
    name: String,
    is_array: bool,
}

fn collect_locals(clean: &[char], opening: usize, end: usize) -> Vec<LocalDecl> {
    let decl_re = re_m(
        r"^[ \t]*([A-Za-z_]\w*)(?:[ \t]+\*?[ \t]*|[ \t]*\*[ \t]*)([A-Za-z_]\w*)(\[[^\]]*\])?[ \t]*;[ \t]*\n?",
    );
    let mut locals = vec![];
    for m in finditer(&decl_re, clean, opening, end) {
        let ty = text(clean, m[2].unwrap(), m[3].unwrap());
        if KEYWORDS.contains(&ty.as_str()) {
            continue;
        }
        let name = text(clean, m[4].unwrap(), m[5].unwrap());
        if KEYWORDS.contains(&name.as_str()) {
            continue;
        }
        locals.push(LocalDecl {
            start: m[0].unwrap(),
            end: m[1].unwrap(),
            name,
            is_array: m[6].is_some(),
        });
    }
    locals
}

fn word_mentions(clean: &[char], var: &str, start: usize, end: usize) -> Vec<(usize, usize)> {
    let esc: String = escape(&cs(var)).into_iter().collect();
    let pat = re(&format!(r"(?<![\w.])(?<!->)\b{esc}\b"));
    finditer(&pat, clean, start, end)
        .into_iter()
        .map(|m| (m[0].unwrap(), m[1].unwrap()))
        .collect()
}

fn is_modified_or_addr_taken(clean: &[char], a: usize, b: usize) -> bool {
    // Check prefix: `&var`, `++var`, `--var`
    let mut p = a;
    while p > 0 && (clean[p - 1] == ' ' || clean[p - 1] == '\t') {
        p -= 1;
    }
    if p > 0 {
        let prev = clean[p - 1];
        if prev == '&' && (p < 2 || clean[p - 2] != '&') {
            return true;
        }
        if (prev == '+' || prev == '-') && p >= 2 && clean[p - 2] == prev {
            return true;
        }
    }
    // Check suffix: `var++`, `var--`, `var =`, `var +=`, etc.
    let q = skip_ws(clean, b);
    if let Some(&ch) = clean.get(q) {
        if ch == '=' && clean.get(q + 1) != Some(&'=') {
            return true;
        }
        if (ch == '+' || ch == '-') && clean.get(q + 1) == Some(&ch) {
            return true;
        }
        if matches!(ch, '+' | '-' | '*' | '/' | '%' | '&' | '|' | '^') && clean.get(q + 1) == Some(&'=') {
            return true;
        }
        if (ch == '<' || ch == '>') && clean.get(q + 1) == Some(&ch) && clean.get(q + 2) == Some(&'=') {
            return true;
        }
    }
    false
}

/// The index just past the newline that ends the line `at` is on (or `at` when there is none).
fn skip_ws_line(t: &[char], at: usize) -> usize {
    let mut i = at;
    while i < t.len() && t[i] != '\n' && t[i].is_whitespace() {
        i += 1;
    }
    if t.get(i) == Some(&'\n') { i + 1 } else { at }
}

/// Whether no call and no assignment of `sym` can come between `from` and the last use: a loop or a jump there may bring
/// any later one back.
fn unchanged_until(clean: &[char], sym: &str, from: usize, last: usize, end: usize) -> bool {
    let turns = re(r"\b(?:do|while|for|goto)\b").search(&clean[from..last], 0).is_some();
    let region = &clean[from..if turns { end } else { last }];
    // a name called, or anything called through an expression (`(*p)(`), a pointer cast's `*)(` aside
    let call = re(r"(?<!\w)(?!(?:M2C_FIELD|M2C_BITWISE|sizeof|if|switch|return|while|for)\b)[A-Za-z_]\w*\s*\(|(?<!\*)\)\s*\(");
    let set = re(&format!(r"(?<![\w.>]){sym}\s*(?:\+\+|--|(?:[-+*/%&|^]|<<|>>)?=(?!=))|(?&)\s*{sym}\b"));
    call.search(region, 0).is_none() && set.search(region, 0).is_none()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let Some((fn_start, _)) = find(source, name) else { return vec![] };
    let clean = &part.clean;
    let locals = collect_locals(clean, part.opening, part.end);
    if locals.is_empty() {
        return vec![];
    }

    let local_names: Vec<&str> = locals.iter().map(|l| l.name.as_str()).collect();
    let unused_decls: Vec<&LocalDecl> = locals
        .iter()
        .filter(|l| word_mentions(clean, &l.name, part.opening, part.end).len() == 1)
        .collect();

    let rhs_re = re(r"^(?:\([A-Za-z_][\w\s\*]*\)\s*)?(?&)?\s*([A-Za-z_]\w*)$");
    let mut out = vec![];

    for d in &locals {
        if d.is_array {
            continue;
        }
        let mentions = word_mentions(clean, &d.name, part.opening, part.end);
        if mentions.len() < 3 {
            continue;
        }
        // First mention must be inside the declaration.
        if !(d.start <= mentions[0].0 && mentions[0].1 <= d.end) {
            continue;
        }
        // Second mention must be a standalone `var = <symbol>;` statement.
        let (a1, b1) = mentions[1];
        let line_start = clean[..a1].iter().rposition(|&c| c == '\n').map_or(a1, |p| p + 1);
        if !clean[line_start..a1].iter().all(|c| c.is_whitespace()) {
            continue;
        }
        let eq = skip_ws(clean, b1);
        if clean.get(eq) != Some(&'=') || clean.get(eq + 1) == Some(&'=') {
            continue;
        }
        let Some(semi) = (eq..part.end).find(|&i| clean[i] == ';') else { continue };
        let (ra, rb) = trim_span(clean, eq + 1, semi);
        let rhs = text(clean, ra, rb);
        let rhs_chars = cs(&rhs);
        let Some(rcap) = rhs_re.search(&rhs_chars, 0) else { continue };
        let sym = text(&rhs_chars, rcap[2].unwrap(), rcap[3].unwrap());
        if sym == d.name || sym == "NULL" || KEYWORDS.contains(&sym.as_str()) {
            continue;
        }
        // `sym` must not be a local or a parameter of this function.
        if local_names.contains(&sym.as_str()) {
            continue;
        }
        if !word_mentions(clean, &sym, fn_start, part.opening).is_empty() {
            continue;
        }
        // All remaining mentions must be read-only uses after the assignment.
        let uses = &mentions[2..];
        if uses.iter().any(|&(ua, ub)| ua <= semi || is_modified_or_addr_taken(clean, ua, ub)) {
            continue;
        }

        // an address or a function stays what it is; a global's value may change before a use
        let decayed = re(&format!(r"\b{sym}\s*[\[(]")).search(&clean[..part.opening], 0).is_some() || sym.starts_with("func_") || sym.starts_with("sub_");
        if !rhs.contains('&') && !decayed && !unchanged_until(clean, &sym, semi + 1, uses.last().map_or(semi + 1, |u| u.1), part.end) {
            continue;
        }
        // `&D` or a cast written before `[`, `.` or `->` would bind to what follows
        if rhs != sym && uses.iter().any(|&(_, ub)| matches!(clean.get(skip_ws(clean, ub)), Some('[' | '.')) || clean[skip_ws(clean, ub)..].starts_with(&['-', '>'])) {
            continue;
        }

        let stmt_end = skip_ws_line(clean, semi + 1);
        let mut base_edits: Vec<(usize, usize, Vec<char>)> = vec![
            (d.start, d.end, vec![]),
            (line_start, stmt_end, vec![]),
        ];
        for &(ua, ub) in uses {
            base_edits.push((ua, ub, rhs_chars.clone()));
        }

        // Combined child first when unused padding locals exist (e.g., `s32 pad;` + `void *sp24;`),
        // since dropping either alone often regresses or keeps the oversized frame.
        let other_unused: Vec<&LocalDecl> = unused_decls
            .iter()
            .copied()
            .filter(|u| u.name != d.name)
            .collect();
        if !other_unused.is_empty() {
            let mut combined = base_edits.clone();
            for u in &other_unused {
                combined.push((u.start, u.end, vec![]));
            }
            out.push((cs(FAMILY), edit(source, &combined)));
        }
        out.push((cs(FAMILY), edit(source, &base_edits)));
        if out.len() >= 8 {
            break;
        }
    }
    out.truncate(8);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "symbol_arg_local_inline.variants" => {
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
    fn inlines_symbol_local_and_drops_unused_pad() {
        let src = cs(
            "void *func_80289710(void *arg0) {\n\
                s32 pad;\n\
                void *sp24;\n\
                if (arg0 != NULL) {\n\
                    sp24 = func_8028A440;\n\
                    Run(arg0, 5, 0xC, sp24);\n\
                    Run(arg0, 5, 0xC, sp24);\n\
                    Run(arg0, 5, 0xC, sp24);\n\
                }\n\
                return arg0;\n\
            }\n",
        );
        let r = variants(&src, &cs("func_80289710"));
        assert_eq!(r.len(), 2);
        let combined: String = r[0].1.iter().collect();
        assert!(!combined.contains("pad"), "{combined}");
        assert!(!combined.contains("sp24"), "{combined}");
        assert_eq!(combined.matches("Run(arg0, 5, 0xC, func_8028A440);").count(), 3, "{combined}");
        let inline_only: String = r[1].1.iter().collect();
        assert!(inline_only.contains("s32 pad;"), "{inline_only}");
        assert!(!inline_only.contains("sp24"), "{inline_only}");
    }

    #[test]
    fn inlines_address_of_symbol_without_pad() {
        let src = cs(
            "void f(void *arg0) {\n\
                void *sp24;\n\
                sp24 = &func_8028A440;\n\
                Run(arg0, sp24);\n\
                Run(arg0, sp24);\n\
            }\n",
        );
        let r = variants(&src, &cs("f"));
        assert_eq!(r.len(), 1);
        let t: String = r[0].1.iter().collect();
        assert!(!t.contains("sp24"), "{t}");
        assert_eq!(t.matches("Run(arg0, &func_8028A440);").count(), 2, "{t}");
    }

    #[test]
    fn ignores_parameter_alias_and_reassigned_local() {
        let param_src = cs(
            "void f(void *arg0) {\n\
                void *sp24;\n\
                sp24 = arg0;\n\
                Run(sp24);\n\
                Run(sp24);\n\
            }\n",
        );
        assert!(variants(&param_src, &cs("f")).is_empty());

        let mut_src = cs(
            "void f(void *arg0) {\n\
                void *sp24;\n\
                sp24 = func_8028A440;\n\
                Run(sp24);\n\
                sp24 = func_8031FD00;\n\
                Run(sp24);\n\
            }\n",
        );
        assert!(variants(&mut_src, &cs("f")).is_empty());
    }
    #[test]
    fn a_global_value_and_a_member_of_an_address_are_left_alone() {
        let made = |line: &str, used: &str| variants(&cs(&format!("void f(s32 *p) {{\n    s32 v;\n    v = {line};\n    p[0] = {used};\n    p[1] = v;\n}}\n")), &cs("f")).len();
        assert_eq!((made("D_1", "v"), made("&D_1", "v"), made("&D_1", "v[1]"), made("func_80001000", "v")), (1, 1, 0, 1));
        let called = variants(&cs("void f(void) {\n    s32 v;\n    v = D_1;\n    g(v);\n    h(v);\n}\n"), &cs("f"));
        assert!(called.is_empty());
        let through = variants(&cs("void f(void (*p)(void)) {\n    s32 v;\n    v = D_1;\n    (*p)();\n    q[0] = v;\n    q[1] = v;\n}\n"), &cs("f"));
        assert!(through.is_empty());
    }

}
