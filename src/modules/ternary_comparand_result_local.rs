//! Rust-only repair: a `?:` whose test compares a computed value, written as one local that first holds that value
//! and then the result.
//!
//! ```text
//! T.vy += (h((L * L - 0x10000 < X + Z)              {
//!            ? 0x10000                                  s32 r = L * L - 0x10000;
//!            : L * L - X - Z) << 6) >> 3;      ->       if (r < X + Z) {
//!                                                           r = 0x10000;
//!                                                       } else {
//!                                                           r = L * L - X - Z;
//!                                                       }
//!                                                       T.vy += (h(r) << 6) >> 3;
//!                                                   }
//! ```
//!
//! Hypothesis (from the allocation dumps, not read in global.c): with the `?:` the comparand is a pseudo of its own
//! that dies at the compare, and the result is another one copied into the call's argument register. Held in one
//! user variable, the comparand *is* the result: one pseudo live from the subtraction to the call, which carries the
//! argument register's copy preference over the whole test, so global.c's `find_reg` steers the test's other
//! temporaries (the divisions' rounding copies, the squares) off that register and the target's colouring follows.
//! On a 565-instruction N64 rope update (SN GCC 2.7.2 `-G0 -mips3 -O2`) this alone took the saved best from 88 to 8
//! (seven global pseudos in the clamp block moved to the target's registers; only the frame's spill slots were left);
//! the same local assigned by `r = (r < X + Z) ? 0x10000 : ...;` gave 78, and a local for the squares' sum 1573.
//!
//! Offered for each simple statement holding one `?:` with no call, assignment or `++`/`--` in its parts, whose test
//! is one relational comparison with a non-trivial side (an operator in it). The comparison's left side is held first
//! (then the right side, when that is computed too); for each, the `if`/`else` form comes before the `?:` form.

use super::goto_structure_repairs::{indent_of, Arena};
use super::integer_repair_support::{edit, view_with_defines, IDENT};
use super::pattern_repairs::{re, Edit};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "ternary_comparand_result_local",
    families: &["ternary_comparand_result_local"],
    needs: &["source", "name"],
    order: 64,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: true,
    sdk: false,
};

const FAMILY: &str = "ternary_comparand_result_local";
const LIMIT: usize = 16;

type Text = Vec<char>;

fn trim(t: &[char]) -> (usize, usize) {
    let mut a = 0;
    let mut b = t.len();
    while a < b && t[a].is_whitespace() {
        a += 1;
    }
    while b > a && t[b - 1].is_whitespace() {
        b -= 1;
    }
    (a, b)
}

/// The matching `)` of the `(` at `open`, or None.
fn close_of(t: &[char], open: usize) -> Option<usize> {
    let mut depth = 0i64;
    for (i, &c) in t.iter().enumerate().skip(open) {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

/// `t` without the parentheses that enclose all of it, as a range of `t`.
fn unwrap(t: &[char], mut a: usize, mut b: usize) -> (usize, usize) {
    loop {
        let (x, y) = trim(&t[a..b]);
        a += x;
        b = a + (y - x);
        if b > a && t[a] == '(' && close_of(t, a) == Some(b - 1) {
            a += 1;
            b -= 1;
        } else {
            return (a, b);
        }
    }
}

/// The names of the source's function-like macros (`#define SQ(v) ((v) * (v))`): reading one is not a call.
fn macros(source: &[char]) -> Vec<String> {
    let m = re(&format!(r"(?m)^[ \t]*#[ \t]*define[ \t]+({IDENT})\("));
    m.find_all(source).into_iter().map(|g| source[g[2].unwrap()..g[3].unwrap()].iter().collect()).collect()
}

/// Whether the text calls something (a function-like macro in `macros` aside), assigns or steps a value.
fn has_effects(t: &[char], macros: &[String]) -> bool {
    let text: String = t.iter().collect();
    let calls = re(&format!(r"\b{IDENT}\s*\(")).find_all(t).into_iter().any(|m| {
        let word: String = t[m[0].unwrap()..m[1].unwrap()].iter().collect::<String>();
        let word = word.trim_end_matches('(').trim_end();
        word != "sizeof" && !macros.iter().any(|n| n == word)
    });
    calls || text.contains("++") || text.contains("--") || re(r"(?<![=!<>])=(?!=)").search(t, 0).is_some()
}

/// Whether the side of a comparison is computed: holds an operator at its own top level, not just a name, a
/// constant, a member read or a cast of one.
fn computed(t: &[char]) -> bool {
    let mut depth = 0i64;
    for (i, &c) in t.iter().enumerate() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '+' | '*' | '/' | '%' | '^' | '|' | '&' if depth == 0 => return true,
            '-' if depth == 0 => {
                if t.get(i + 1) == Some(&'>') {
                    continue;
                }
                let before = t[..i].iter().rev().find(|c| !c.is_whitespace());
                if matches!(before, Some(c) if c.is_alphanumeric() || *c == '_' || *c == ')' || *c == ']') {
                    return true;
                }
            }
            '<' | '>' if depth == 0 && t.get(i + 1) == Some(&c) => return true,
            _ => {}
        }
    }
    false
}

/// The one relational operator at the top level of a test: (left, operator, right) ranges of `t`.
fn comparison(t: &[char], a: usize, b: usize) -> Option<((usize, usize), Text, (usize, usize))> {
    let mut depth = 0i64;
    let mut found: Option<(usize, usize)> = None;
    let mut i = a;
    while i < b {
        let c = t[i];
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '<' | '>' | '=' | '!' if depth == 0 => {
                let next = t.get(i + 1).copied();
                let prev = if i > a { Some(t[i - 1]) } else { None };
                if (c == '<' || c == '>') && (next == Some(c) || prev == Some(c)) {
                    i += 1 + usize::from(next == Some(c));
                    continue;
                }
                if c == '>' && prev == Some('-') {
                    i += 1;
                    continue;
                }
                let width = if next == Some('=') { 2 } else if c == '<' || c == '>' { 1 } else { 0 };
                if width == 0 {
                    i += 1;
                    continue;
                }
                if found.is_some() {
                    return None;
                }
                found = Some((i, i + width));
                i += width;
                continue;
            }
            '&' | '|' if depth == 0 && t.get(i + 1) == Some(&c) => return None,
            '?' | ',' if depth == 0 => return None,
            _ => {}
        }
        i += 1;
    }
    let (o, e) = found?;
    Some(((a, o), t[o..e].to_vec(), (e, b)))
}

/// The `?:` of a statement: (start, question, colon, end) in `t`, the expression running from `start` to `end`.
fn ternary(t: &[char]) -> Option<(usize, usize, usize, usize)> {
    let questions: Vec<usize> = t.iter().enumerate().filter(|&(_, &c)| c == '?').map(|(i, _)| i).collect();
    if questions.len() != 1 {
        return None;
    }
    let q = questions[0];
    let mut depth = 0i64;
    let mut start = None;
    for i in (0..q).rev() {
        match t[i] {
            ')' | ']' => depth += 1,
            '(' | '[' => {
                if depth == 0 {
                    start = Some(i + 1);
                    break;
                }
                depth -= 1;
            }
            ',' | ';' | '{' | '}' if depth == 0 => {
                start = Some(i + 1);
                break;
            }
            '=' if depth == 0 => {
                let prev = if i > 0 { t[i - 1] } else { ' ' };
                let next = t.get(i + 1).copied().unwrap_or(' ');
                if next != '=' && !matches!(prev, '=' | '!' | '<' | '>') {
                    start = Some(i + 1);
                    break;
                }
            }
            '&' | '|' if depth == 0 && i > 0 && t[i - 1] == t[i] => return None,
            _ => {}
        }
    }
    let start = start.unwrap_or(0);
    let mut depth = 0i64;
    let mut colon = None;
    let mut end = None;
    for (i, &c) in t.iter().enumerate().skip(q + 1) {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => {
                if depth == 0 {
                    end = Some(i);
                    break;
                }
                depth -= 1;
            }
            ':' if depth == 0 && colon.is_none() => colon = Some(i),
            ',' | ';' if depth == 0 => {
                end = Some(i);
                break;
            }
            _ => {}
        }
    }
    Some((start, q, colon?, end?))
}

fn fresh(clean: &[char]) -> Text {
    for base in ["r", "t", "q", "v", "w"] {
        for n in 0..10 {
            let name = if n == 0 { base.to_string() } else { format!("{base}{n}") };
            if re(&format!(r"\b{name}\b")).search(clean, 0).is_none() {
                return cs(&name);
            }
        }
    }
    cs("comparand_result")
}

fn s(t: &[char]) -> String {
    t.iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some((part, _defines)) = view_with_defines(source, name) else { return vec![] };
    let clean = &part.clean;
    let Some(closing) = clean[..part.end.min(clean.len())].iter().rposition(|&c| c == '}') else { return vec![] };
    let (lo, hi) = (part.opening + 1, closing);
    let mut arena = Arena::empty();
    if arena.parse(clean, lo, hi).is_err() {
        return vec![];
    }
    let decl = re(&format!(
        r"^\s*(?:(?:const|volatile|unsigned|signed|struct|register|static|extern|typedef)\s+)*{IDENT}(?:\s+|\s*\*+\s*){IDENT}\s*(?:=|;|\[|,)"
    ));
    let local = fresh(clean);
    let known = macros(source);
    let ty = if re(r"\bs32\b").search(source, 0).is_some() { "s32" } else { "int" };
    let mut out: Vec<Text> = vec![];
    for st in &arena.sts {
        if st.kind != "simple" {
            continue;
        }
        let text = &clean[st.start..st.end];
        if decl.match_at(text, 0).is_some() || re(r"^\s*return\b").match_at(text, 0).is_some() {
            continue;
        }
        let Some((start, q, colon, end)) = ternary(text) else { continue };
        let (ca, cb) = unwrap(text, start, q);
        let (ya, yb) = unwrap(text, q + 1, colon);
        let (na, nb) = unwrap(text, colon + 1, end);
        if ca >= cb || ya >= yb || na >= nb {
            continue;
        }
        if has_effects(&text[ca..cb], &known) || has_effects(&text[ya..yb], &known) || has_effects(&text[na..nb], &known) {
            continue;
        }
        let Some((left, op, right)) = comparison(text, ca, cb) else { continue };
        let piece = |r: (usize, usize)| {
            let (a, b) = trim(&text[r.0..r.1]);
            source[st.start + r.0 + a..st.start + r.0 + b].to_vec()
        };
        let yes = piece((ya, yb));
        let no = piece((na, nb));
        let indent = indent_of(source, st.start);
        let inner = format!("{}    ", s(&indent));
        let rest: Text = {
            let mut t = source[st.start..st.start + start].to_vec();
            let lead = text[start..q].iter().take_while(|c| c.is_whitespace()).count();
            t.extend_from_slice(&source[st.start + start..st.start + start + lead]);
            t.extend_from_slice(&local);
            let mut tail_from = end;
            while tail_from > colon + 1 && text[tail_from - 1].is_whitespace() {
                tail_from -= 1;
            }
            t.extend_from_slice(&source[st.start + tail_from..st.end]);
            t
        };
        let sides: Vec<(bool, (usize, usize))> = [(true, left), (false, right)]
            .into_iter()
            .filter(|&(_, r)| computed(&text[r.0..r.1]))
            .collect();
        for (held_left, side) in sides {
            let value = piece(side);
            let other = piece(if held_left { right } else { left });
            let (l, r) = if held_left { (local.clone(), other) } else { (other, local.clone()) };
            let test = format!("{} {} {}", s(&l), s(&op), s(&r));
            let head = format!("{{\n{inner}{ty} {} = {};\n", s(&local), s(&value));
            let close = format!("{inner}{}\n{}}}", s(&rest), s(&indent));
            let branchy = format!(
                "{head}{inner}if ({test}) {{\n{inner}    {} = {};\n{inner}}} else {{\n{inner}    {} = {};\n{inner}}}\n{close}",
                s(&local),
                s(&yes),
                s(&local),
                s(&no)
            );
            let chosen = format!("{head}{inner}{} = ({test}) ? {} : {};\n{close}", s(&local), s(&yes), s(&no));
            for body in [branchy, chosen] {
                let edits: Vec<Edit> = vec![(st.start, st.end, cs(&body))];
                out.push(edit(source, &edits));
            }
        }
    }
    let mut seen: Vec<Text> = vec![];
    out.into_iter()
        .filter(|t| t.as_slice() != source && !seen.contains(t) && {
            seen.push(t.clone());
            true
        })
        .take(LIMIT)
        .map(|t| (cs(FAMILY), t))
        .collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ternary_comparand_result_local.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| s(&t)).collect()
    }

    const SRC: &str = "void f(s32 i) {\n    if (D_80001000[i].active > 0) {\n        D_80001000[i].vy += ((h((D_80001000[i].len * D_80001000[i].len - 0x10000 < D_80001000[i].x + D_80001000[i].z) ? 0x10000 : D_80001000[i].len * D_80001000[i].len - D_80001000[i].x) << 6) - D_80001000[i].vy) >> 3;\n        D_801E19C4 = D_80001000[i].vy;\n    }\n}\n";

    #[test]
    fn holds_the_comparand_in_the_local_that_becomes_the_result() {
        let k = kids(SRC);
        let want = "    if (D_80001000[i].active > 0) {\n        {\n            s32 r = D_80001000[i].len * D_80001000[i].len - 0x10000;\n            if (r < D_80001000[i].x + D_80001000[i].z) {\n                r = 0x10000;\n            } else {\n                r = D_80001000[i].len * D_80001000[i].len - D_80001000[i].x;\n            }\n            D_80001000[i].vy += ((h(r) << 6) - D_80001000[i].vy) >> 3;\n        }\n        D_801E19C4 = D_80001000[i].vy;\n";
        assert!(k[0].contains(want), "{k:#?}");
        assert!(k[1].contains("            r = (r < D_80001000[i].x + D_80001000[i].z) ? 0x10000 : D_80001000[i].len * D_80001000[i].len - D_80001000[i].x;\n"), "{k:#?}");
        // the computed right side is offered too, compared on the other side
        assert!(k.iter().any(|t| t.contains("s32 r = D_80001000[i].x + D_80001000[i].z;\n") && t.contains("if (D_80001000[i].len * D_80001000[i].len - 0x10000 < r) {")), "{k:#?}");
    }

    #[test]
    fn picks_a_fresh_name_and_keeps_plain_comparisons() {
        let named = SRC.replace("void f(s32 i) {\n", "void f(s32 i) {\n    s32 r;\n\n    r = i;\n");
        let k = kids(&named);
        assert!(k[0].contains("s32 r1 = D_80001000[i].len"), "{k:#?}");
        // a plain test (a name against a constant) is not a comparand worth holding
        let plain = "void f(s32 a, s32 b) {\n    g(a < 4 ? 4 : b);\n}\n";
        assert!(kids(plain).is_empty());
    }

    #[test]
    fn reads_function_like_macros_as_expressions() {
        let src = "#define SQ(v) ((v) * (v))\nvoid f(s32 a, s32 b) {\n    g((SQ(a) - 0x10000 < SQ(b)) ? 0x10000 : SQ(a) - SQ(b));\n}\n";
        let k = kids(src);
        assert!(k[0].contains("    {\n        s32 r = SQ(a) - 0x10000;\n        if (r < SQ(b)) {\n            r = 0x10000;\n        } else {\n            r = SQ(a) - SQ(b);\n        }\n        g(r);\n    }\n"), "{k:#?}");
    }

    #[test]
    fn declines_effects_and_short_circuits() {
        let call = "void f(s32 a, s32 b) {\n    g((h(a) - 4 < b) ? 4 : b);\n}\n";
        assert!(kids(call).is_empty());
        let step = "void f(s32 a, s32 b) {\n    g((a++ - 4 < b) ? 4 : b);\n}\n";
        assert!(kids(step).is_empty());
        let guarded = "void f(s32 a, s32 b) {\n    g(b && (a - 4 < b) ? 4 : b);\n}\n";
        assert!(kids(guarded).is_empty());
        let assigned = "void f(s32 a, s32 b) {\n    s32 c = (a - 4 < b) ? 4 : b;\n    g(c);\n}\n";
        assert!(kids(assigned).is_empty());
    }
}
