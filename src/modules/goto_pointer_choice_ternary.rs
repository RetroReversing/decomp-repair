//! goto_pointer_choice_ternary: m2c's two-way choice of a value through a skipped assignment, read once at the join,
//! written as a conditional expression where it is read.
//!
//! ```text
//!     v = base + 1;
//!     if (flag != 0) {                      x = *(flag != 0 ? base + 1 : base + 2);
//!         goto join;               ->
//!     }
//!     v = base + 2;
//! join:
//!     x = *v;
//! ```
//!
//! GCC expands `*(c ? a : b)` as a branch around two computations of the address into one pseudo, then a load; m2c
//! sees the first computation hoisted into the branch's delay slot and writes it as an assignment skipped by a goto.
//! Written back as the temporary and the goto, the user variable gets its own pseudo and the join keeps a copy the
//! target never had. An 1100-instruction N64 game-object state handler (KMC GCC 2.7.2, `-O2 -mips3`) chose its record
//! row (`+1` or `+2` words) this way (with the next edits of that session: 5270 -> 4970 in the chain). Offered with
//! the expression where the value is read, then with the value kept in its variable as `v = c ? a : b;`. Only when
//! the variable appears nowhere else in the function and the label has no other jump. Proposals; the byte judge
//! decides.

use super::integer_repair_support::view;
use super::{cs, RustRepairMeta};

const FAMILY: &str = "goto_pointer_choice_ternary";
const LIMIT: usize = 16;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 179,
    lanes: &["beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

fn is_ident(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') && !s.starts_with(|c: char| c.is_ascii_digit())
}

fn words(s: &str, w: &str) -> Vec<usize> {
    let b = s.as_bytes();
    let wordc = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    s.match_indices(w)
        .map(|(k, _)| k)
        .filter(|&k| (k == 0 || !wordc(b[k - 1])) && (k + w.len() >= b.len() || !wordc(b[k + w.len()])))
        .collect()
}

/// `v = E;`: (v, E), E free of side effects that matter here (no call, no assignment).
fn assignment(line: &str) -> Option<(&str, &str)> {
    let t = line.trim().strip_suffix(';')?;
    let (v, e) = t.split_once(" = ")?;
    let (v, e) = (v.trim(), e.trim());
    (is_ident(v) && !e.is_empty() && !e.contains('=') && !e.contains("++") && !e.contains("--") && !has_call(e)).then_some((v, e))
}

/// A call in `e`: an identifier directly followed by `(` that is not a cast keyword.
fn has_call(e: &str) -> bool {
    let b = e.as_bytes();
    for (k, _) in e.match_indices('(') {
        let mut j = k;
        while j > 0 && b[j - 1] == b' ' {
            j -= 1;
        }
        let mut s = j;
        while s > 0 && (b[s - 1].is_ascii_alphanumeric() || b[s - 1] == b'_') {
            s -= 1;
        }
        if s < j && !matches!(&e[s..j], "sizeof") && !e[s..j].starts_with("M2C_FIELD") {
            return true;
        }
    }
    false
}

/// `if (C) goto L;` on one line, or `if (C) {` / `goto L;` / `}`: (C, L, lines used).
fn guard_goto(clean: &[&str], at: usize) -> Option<(String, String, usize)> {
    let t = clean.get(at)?.trim();
    let rest = t.strip_prefix("if (")?;
    // the condition's closing parenthesis
    let mut depth = 1;
    let mut close = None;
    for (i, c) in rest.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    close = Some(i);
                    break;
                }
            }
            _ => {}
        }
    }
    let close = close?;
    let cond = rest[..close].to_string();
    let after = rest[close + 1..].trim();
    let goto_label = |s: &str| s.strip_prefix("goto ").and_then(|g| g.strip_suffix(';')).map(|g| g.trim().to_string()).filter(|g| is_ident(g));
    if let Some(l) = goto_label(after) {
        return Some((cond, l, 1));
    }
    if after == "{" && clean.get(at + 2).map(|l| l.trim()) == Some("}") {
        let l = goto_label(clean.get(at + 1)?.trim())?;
        return Some((cond, l, 3));
    }
    None
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let body: String = part.body().iter().collect();
    let original: String = source[part.opening + 1..part.end - 1].iter().collect();
    let lines: Vec<&str> = original.split('\n').collect();
    let clean: Vec<&str> = body.split('\n').collect();
    if lines.len() != clean.len() {
        return vec![];
    }
    let mut bodies: Vec<String> = Vec::new();
    for i in 0..clean.len() {
        let Some((v, a)) = assignment(clean[i]) else { continue };
        let Some((cond, label, used)) = guard_goto(&clean, i + 1) else { continue };
        let j = i + 1 + used;
        let Some((v2, b)) = clean.get(j).and_then(|l| assignment(l)) else { continue };
        if v2 != v || clean.get(j + 1).map(|l| l.trim().to_string()) != Some(format!("{label}:")) {
            continue;
        }
        let r = j + 2;
        let Some(read) = clean.get(r) else { continue };
        if words(read, v).len() != 1 || read.trim().starts_with(&format!("{v} ")) || read.contains('{') || read.contains('}') {
            continue;
        }
        // the variable and the label appear nowhere else (a declaration line aside)
        let elsewhere = clean.iter().enumerate().any(|(k, l)| {
            ![i, j, r].contains(&k) && !words(l, v).is_empty() && !(l.trim_end().ends_with(';') && l.trim_start().split_whitespace().count() >= 2 && is_declaration(l, v))
        });
        if elsewhere || body.matches(&format!("goto {label};")).count() != 1 {
            continue;
        }
        if words(&cond, v).len() > 0 || words(a, v).len() > 0 || words(b, v).len() > 0 {
            continue;
        }
        let choice = format!("({cond} ? {a} : {b})");
        let indent: String = lines[i].chars().take_while(|c| c.is_whitespace()).collect();
        let at = words(lines[r], v)[0];
        let mut read_line = lines[r].to_string();
        read_line.replace_range(at..at + v.len(), &choice);
        let render = |middle: Vec<String>| -> String {
            let mut out: Vec<String> = lines[..i].iter().map(|s| s.to_string()).collect();
            out.extend(middle);
            out.extend(lines[r + 1..].iter().map(|s| s.to_string()));
            out.join("\n")
        };
        bodies.push(render(vec![read_line]));
        bodies.push(render(vec![format!("{indent}{v} = {cond} ? {a} : {b};"), lines[r].to_string()]));
    }
    bodies
        .into_iter()
        .take(LIMIT)
        .map(|b| {
            let mut child: Vec<char> = source[..part.opening + 1].to_vec();
            child.extend(b.chars());
            child.extend(source[part.end - 1..].iter());
            (cs(FAMILY), child)
        })
        .collect()
}

/// `T v;` / `T *v;` declaring `v` alone.
fn is_declaration(line: &str, v: &str) -> bool {
    let t = line.trim().trim_end_matches(';');
    let last = t.rsplit(|c: char| c.is_whitespace() || c == '*').next().unwrap_or("");
    last == v && !t.contains('=') && !t.contains('(')
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "goto_pointer_choice_ternary.variants" if args.len() == 2 => {
            let children = variants(&text(args[0]), &text(args[1]));
            Some(list(&children, |(family, child)| tuple(&[s(family), s(child)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "void f(s32 *base, u8 *q, s32 *out) {\n    s32 *var_v0;\n    s32 x;\n    var_v0 = base + 1;\n    if (q[0x14] != 0) {\n        goto block_38;\n    }\n    var_v0 = base + 2;\nblock_38:\n    x = *var_v0;\n    *out = x;\n}\n";

    fn texts(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).iter().map(|(_, c)| c.iter().collect()).collect()
    }

    #[test]
    fn writes_the_choice_where_it_is_read() {
        let t = texts(SOURCE);
        assert_eq!(t.len(), 2, "{}", t.join("\n--\n"));
        assert!(t[0].contains("    s32 x;\n    x = *(q[0x14] != 0 ? base + 1 : base + 2);\n    *out = x;\n"), "{}", t[0]);
        assert!(t[1].contains("    var_v0 = q[0x14] != 0 ? base + 1 : base + 2;\n    x = *var_v0;\n"), "{}", t[1]);
    }

    #[test]
    fn one_line_guard() {
        let src = SOURCE.replace("    if (q[0x14] != 0) {\n        goto block_38;\n    }\n", "    if (q[0x14] != 0) goto block_38;\n");
        assert_eq!(texts(&src).len(), 2);
    }

    #[test]
    fn declines_a_variable_read_again() {
        let src = SOURCE.replace("    *out = x;\n", "    *out = x + *var_v0;\n");
        assert!(texts(&src).is_empty());
    }

    #[test]
    fn declines_a_label_jumped_to_twice() {
        let src = SOURCE.replace("    *out = x;\n", "    *out = x;\n    if (x) goto block_38;\n");
        assert!(texts(&src).is_empty());
    }
}
