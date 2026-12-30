//! A constant written just above a guard, moved to the guard's first statement (`n = 32; if (p != NULL) {` ->
//! `if (p != NULL) { n = 32;`).
//!
//! An N64 entity renderer (SN64 GCC 2.7.2, 891 instructions) loads its batch counter's `li $s2, 0x20` after the
//! `beqz` of its table guard, not before it: the original set the counter only once it knew the table was there, and
//! left it unset on the skipped path (the flush after the guard then reads whatever the caller left in `$s2`). With the
//! assignment above the guard the `li` is scheduled into the entry block and every branch offset of the first loop's
//! preheader moves by one; sunk into the guard it was 265 -> 205 (together with the loop cursor written above the
//! counter, `statement_slide`). No other family moves it: the sink families either require the variable to be dead
//! after the guard (`guard_temp_sink`), a `continue` in the guard (`assignment_guard_sink`) or an overriding `if`
//! (`const_init_sink_to_branch`).
//!
//! The sunk value is lost on the skipped path, so the variable must be a local of the function that the skipped path
//! never reads: not mentioned after the guard (in a loop or with a `goto`: nowhere outside it), or assigned again
//! first. Where it is read, the listing has to show the original did this: it loads the constant only in the block
//! that a conditional branch falls into. A guard that sets the variable again before reading it is left alone.
use super::integer_repair_support::{address_taken, edit, integer, view, View, IDENT};
use super::pattern_repairs::{close, close_paren, finditer, group, re, rstrip, slice, span};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "guard_entry_init_sink",
    families: &["guard_entry_init_sink"],
    needs: &["source", "name", "asm"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "guard_entry_init_sink";
const LIMIT: usize = 6;

type Text = Vec<char>;

/// The indentation of the first statement after the body's opening brace at `brace` (or the guard's plus four).
fn inner_indent(clean: &[char], brace: usize, fallback: &[char]) -> Text {
    let mut at = brace + 1;
    while at < clean.len() && (clean[at] == ' ' || clean[at] == '\t') {
        at += 1;
    }
    if clean.get(at) != Some(&'\n') {
        let mut own = fallback.to_vec();
        own.extend(cs("    "));
        return own;
    }
    let start = at + 1;
    let blanks: Text = clean[start..].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect();
    if blanks.is_empty() || clean.get(start + blanks.len()) == Some(&'}') {
        let mut own = fallback.to_vec();
        own.extend(cs("    "));
        return own;
    }
    blanks
}

/// Whether the body declares `var` once, as a plain local whose address is never taken.
fn plain_local(part: &View, var: &str) -> bool {
    let declaration = re(&format!(r"(?m)^([ \t]*(?:(?:unsigned|signed|struct|union|register|const|static|volatile)\s+)*)([A-Za-z_]\w*)[\s*]+{var}\s*[;=]"));
    let found: Vec<_> = finditer(&declaration, &part.clean, part.opening + 1, part.end)
        .into_iter()
        .filter(|hit| !["return", "goto", "else", "case"].contains(&group(&part.clean, hit, 2).iter().collect::<String>().as_str()))
        .collect();
    let [only] = found.as_slice() else { return false };
    let qualifiers: String = group(&part.clean, only, 1).iter().collect();
    !qualifiers.contains("static") && !qualifiers.contains("volatile") && !address_taken(part.body(), &cs(var))
}

/// Whether the text at `at` starts a statement (or a `for` head) that assigns `var` without reading it.
fn replaces(clean: &[char], var: &str, at: usize) -> bool {
    let assignment = re(&format!(r"{var}\s*=(?!=)([^;]*);"));
    let Some(hit) = assignment.match_at(clean, at) else { return false };
    let before = rstrip(slice(clean, 0, at));
    let statement = matches!(before.last(), Some(';') | Some('{') | Some('}'))
        || re(r"\bfor\s*\($").search(before, 0).is_some();
    statement && re(&format!(r"\b{var}\b")).search(group(clean, &hit, 1), 0).is_none()
}

/// Whether the code may run round again from after the guard: the assignment sits in a loop, or a `goto` behind it
/// returns to a label in front of it.
fn repeats(part: &View, init: usize) -> bool {
    let clean = &part.clean;
    let mut open: Vec<usize> = vec![];
    for at in part.opening + 1..init {
        match clean[at] {
            '{' => open.push(at),
            '}' => {
                open.pop();
            }
            _ => {}
        }
    }
    let head = re(r"(?:\bdo|\b(?:for|while)\s*\(.*\))$");
    let in_loop = open.iter().any(|&brace| {
        let before = rstrip(slice(clean, 0, brace));
        let line = before.iter().rposition(|&c| c == '\n').map_or(0, |at| at + 1);
        head.search(&before[line..], 0).is_some()
    });
    let jump = re(r"\bgoto\s+([A-Za-z_]\w*)");
    in_loop
        || finditer(&jump, clean, init, part.end).into_iter().any(|hit| {
            let label: String = group(clean, &hit, 1).iter().collect();
            re(&format!(r"\b{label}\s*:")).search(slice(clean, part.opening, init), 0).is_some()
        })
}

/// Whether a `goto` outside the body `brace..stop` enters it, past the assignment the child moves there.
fn entered(part: &View, brace: usize, stop: usize) -> bool {
    let clean = &part.clean;
    let label = re(r"([A-Za-z_]\w*)\s*:");
    finditer(&label, clean, brace, stop).into_iter().any(|hit| {
        let name: String = group(clean, &hit, 1).iter().collect();
        finditer(&re(&format!(r"\bgoto\s+{name}\s*;")), clean, part.opening, part.end)
            .into_iter()
            .any(|jump| !(brace..stop).contains(&span(&jump, 0).0))
    })
}

/// Whether skipping the guard cannot show that the assignment at `init` moved into the body `brace..stop`.
fn skipped_path_ignores(part: &View, var: &str, init: (usize, usize), brace: usize, stop: usize) -> bool {
    let clean = &part.clean;
    let word = re(&format!(r"\b{var}\b"));
    let mentions = finditer(&word, clean, part.opening + 1, part.end);
    let outside = |at: usize| !(init.0..init.1).contains(&at) && !(brace..stop).contains(&at);
    if repeats(part, init.0) {
        // anywhere else may run after the guard: only the declaration may mention it
        let declaration = re(&format!(r"[\w*][ \t*]+{var}\s*;"));
        let declared = finditer(&declaration, clean, part.opening + 1, init.0).into_iter().map(|h| span(&h, 0).1).next();
        return mentions.iter().all(|h| {
            let (at, end) = span(h, 0);
            !outside(at) || declared.is_some_and(|d| end < d && end + 3 >= d)
        });
    }
    match mentions.iter().map(|h| span(h, 0).0).find(|&at| at >= stop) {
        None => true,
        Some(at) => {
            let between = slice(clean, stop, at);
            replaces(clean, var, at) && re(r"[{}:]|\b(?:if|else|switch|return)\b").search(between, 0).is_none()
        }
    }
}

/// Whether the listing loads `value` in the block a conditional branch falls into, and nowhere before into that register.
fn loads_after_branch(asm: &[char], value: i128) -> bool {
    let comment = re(r"/\*.*?\*/");
    let mut loaded: Vec<String> = vec![];
    // 0: elsewhere; 1: the delay slot of a conditional branch; 2: the block it falls into
    let mut state = 0;
    for line in asm.split(|&c| c == '\n') {
        let text: String = super::csource::sub(&comment, line, &[' ']).iter().collect();
        let text = text.trim();
        if text.is_empty() {
            continue;
        }
        if text.ends_with(':') || text.starts_with("glabel") || text.starts_with("jlabel") {
            if state == 2 {
                state = 0;
            }
            continue;
        }
        let mut words = text.split(|c: char| c.is_whitespace() || c == ',').filter(|w| !w.is_empty());
        let Some(op) = words.next() else { continue };
        let args: Vec<&str> = words.collect();
        let zero = |a: &&str| *a == "$zero";
        let constant = match (op, args.as_slice()) {
            ("li", [_, k]) => integer(&cs(k.trim_start_matches('-'))).map(|n| if k.starts_with('-') { -n } else { n }),
            ("addiu" | "ori", [_, z, k]) if zero(z) => {
                integer(&cs(k.trim_start_matches('-'))).map(|n| if k.starts_with('-') { -n } else { n })
            }
            ("addu" | "or" | "daddu", [_, a, b]) if zero(a) && zero(b) => Some(0),
            ("move", [_, z]) if zero(z) => Some(0),
            _ => None,
        };
        if constant == Some(value) {
            if state == 2 && !loaded.iter().any(|r| r == args[0]) {
                return true;
            }
            loaded.push(args[0].to_string());
        }
        let branch = op.starts_with('b') && op != "break";
        let conditional = branch && !["b", "bal"].contains(&op) && !(op.ends_with('l') && op != "bgezal" && op != "bltzal");
        state = if state == 1 {
            2
        } else if branch || op.starts_with('j') {
            if conditional { 1 } else { 0 }
        } else {
            state
        };
    }
    false
}

/// `variants(source, name, asm)`: `[(family, new_source)]`, at most `LIMIT`.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let init = re(&format!(r"([ \t]*)({IDENT})\s*=(?!=)\s*(-?(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*)\s*;[ \t]*\n"));
    let guard = re(r"[ \t]*if\s*\(");
    let body_re = re(r"\s*\{");
    let else_re = re(r"\s*else\b");
    let mut out: Vec<(Text, Text)> = vec![];
    for hit in finditer(&init, clean, part.opening + 1, part.end) {
        let (hs, he) = span(&hit, 0);
        // a statement of its own: what precedes the indentation ends a statement or opens/closes a block
        match rstrip(slice(clean, 0, hs)).last() {
            Some(';') | Some('{') | Some('}') => {}
            _ => continue,
        }
        let indent = group(clean, &hit, 1).to_vec();
        let var = group(clean, &hit, 2).to_vec();
        let value = group(clean, &hit, 3).to_vec();
        let var_s: String = var.iter().collect();
        if ["return", "else", "case", "goto"].contains(&var_s.as_str()) {
            continue;
        }
        let Some(g) = guard.match_at(clean, he) else { continue };
        let open_paren = g[1].unwrap() - 1;
        let Some(after_cond) = close_paren(clean, open_paren) else { continue };
        let Some(body) = body_re.match_at(clean, after_cond) else { continue };
        let brace = body[1].unwrap() - 1;
        let Some(stop) = close(clean, brace, '{', '}') else { continue };
        if stop > part.end || else_re.match_at(clean, stop).is_some() {
            continue;
        }
        let word = re(&format!(r"\b{var_s}\b"));
        // the guard's test must not read the variable (it would read the value before it is set)
        if word.search(slice(clean, open_paren, after_cond), 0).is_some() {
            continue;
        }
        // the body must use it: sinking a constant nobody in the guard reads is `guard_temp_sink`'s business
        if word.search(slice(clean, brace + 1, stop - 1), 0).is_none() {
            continue;
        }
        if !plain_local(&part, &var_s) {
            continue;
        }
        // a body that sets it again first has no use for the constant
        let first = word.search(slice(clean, brace + 1, stop - 1), 0).and_then(|m| m[0]);
        let straight = |at: usize| {
            re(r"[{}:]|\b(?:if|else|switch|for|while|do|goto)\b").search(slice(clean, brace + 1, at), 0).is_none()
        };
        if first.is_some_and(|at| straight(brace + 1 + at) && replaces(clean, &var_s, brace + 1 + at)) {
            continue;
        }
        if entered(&part, brace, stop) {
            continue;
        }
        let constant: Text = value.iter().copied().filter(|c| *c != '-').collect();
        let constant = integer(&constant).map(|n| if value.first() == Some(&'-') { -n } else { n });
        if !skipped_path_ignores(&part, &var_s, (hs, he), brace, stop)
            && !constant.is_some_and(|k| loads_after_branch(asm, k))
        {
            continue;
        }
        let inner = inner_indent(clean, brace, &indent);
        let mut insertion = vec!['\n'];
        insertion.extend_from_slice(&inner);
        insertion.extend_from_slice(&var);
        insertion.extend(cs(" = "));
        insertion.extend_from_slice(&value);
        insertion.push(';');
        let candidate = edit(source, &[(hs, he, vec![]), (brace + 1, brace + 1, insertion)]);
        if candidate.as_slice() != source && !out.iter().any(|(_, t)| *t == candidate) {
            out.push((cs(FAMILY), candidate));
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "guard_entry_init_sink.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, t)| {
            tuple(&[s(f), s(t)])
        })),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(src: &str, asm: &str) -> Vec<String> {
        variants(&cs(src), &cs("f"), &cs(asm)).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    fn run(src: &str) -> Vec<String> {
        with(src, "")
    }

    const COUNTER: &str = "void f(void) {\n    u8 *table;\n    s32 n;\n    table = D_80001000;\n    n = 32;\n    if (table != NULL) {\n        e = table + 4;\n        if (n == 32) {\n            n = 0;\n        }\n    }\n    if (n <= 31) {\n        g(n);\n    }\n}\n";

    #[test]
    fn sinks_a_counter_read_later_only_where_the_listing_loads_it_after_the_branch() {
        let after = "beqz $v0, .L1\n  nop\n  addiu $s2, $zero, 0x20\n";
        let got = with(COUNTER, after);
        assert_eq!(got.len(), 1);
        assert!(got[0].contains("    table = D_80001000;\n    if (table != NULL) {\n        n = 32;\n        e = table + 4;\n"), "{}", got[0]);
        assert!(!got[0].contains("    n = 32;\n    if"));
        assert!(run(COUNTER).is_empty());
        for before in [
            "addiu $s2, $zero, 0x20\n  beqz $v0, .L1\n  nop\n",
            "beqz $v0, .L1\n  addiu $s2, $zero, 0x20\n  nop\n",
            "beqz $v0, .L1\n  nop\n.L2:\n  addiu $s2, $zero, 0x20\n",
        ] {
            assert!(with(COUNTER, before).is_empty(), "{before}");
        }
    }

    #[test]
    fn sinks_a_local_nothing_else_reads() {
        let src = "void f(void) {\n    s32 n;\n    n = 0;\n    if (p) {\n        g(n);\n    }\n}\n";
        assert_eq!(run(src).len(), 1);
        let again = "void f(void) {\n    s32 n;\n    n = 0;\n    if (p) {\n        g(n);\n    }\n    n = 2;\n    g(n);\n}\n";
        assert_eq!(run(again).len(), 1);
        let loop_before = "void f(void) {\n    s32 n;\n    n = 0;\nl:\n    n += 1;\n    if (n < 9) {\n        goto l;\n    }\n    n = 0;\n    if (p) {\n        g(n);\n    }\n}\n";
        assert_eq!(run(loop_before).len(), 1);
    }

    #[test]
    fn leaves_a_value_the_skipped_path_reads() {
        let body = "    n = 1;\n    if (p) {\n        g(n);\n    }\n";
        for src in [
            format!("void f(void) {{\n    s32 n;\n{body}    g(n);\n}}\n"),
            format!("void f(void) {{\n    s32 n;\n{body}    if (q) {{\n        n = 2;\n    }}\n    g(n);\n}}\n"),
            format!("void f(void) {{\n    s32 n;\n    while (q) {{\n        h(n);\n{body}    }}\n}}\n"),
            // a global, a parameter
            format!("void f(void) {{\n{body}}}\n"),
            format!("void f(s32 n) {{\n{body}}}\n"),
            // a `goto` into the body skips the moved assignment
            "void f(void) {\n    s32 n;\n    n = 1;\n    if (p) {\nl:\n        g(n);\n        return;\n    }\n    goto l;\n}\n".to_string(),
            "void f(void) {\n    s32 n;\nl:\n    h(n);\n    n = 1;\n    if (p) {\n        g(n);\n    }\n    goto l;\n}\n".to_string(),
            // the body sets it again first
            "void f(void) {\n    s32 n;\n    n = 1;\n    if (p) {\n        n = 0;\n        g(n);\n    }\n}\n".to_string(),
        ] {
            assert!(run(&src).is_empty(), "{src}");
        }
    }

    #[test]
    fn leaves_a_guard_that_tests_the_variable_or_has_an_else() {
        assert!(run("void f(void) {\n    s32 n;\n    n = 32;\n    if (n != x) {\n        g(n);\n    }\n}\n").is_empty());
        assert!(run("void f(void) {\n    s32 n;\n    n = 32;\n    if (p) {\n        g(n);\n    } else {\n        g(0);\n    }\n}\n").is_empty());
        // the guard's body never reads it
        assert!(run("void f(void) {\n    s32 n;\n    n = 32;\n    if (p) {\n        g(1);\n    }\n}\n").is_empty());
        // not directly above the guard
        assert!(run("void f(void) {\n    s32 n;\n    n = 32;\n    h();\n    if (p) {\n        g(n);\n    }\n}\n").is_empty());
    }
}
