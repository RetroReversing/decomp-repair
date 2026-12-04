//! Rust-only repair: a constant's AND, OR or XOR computed in the constant's own local.
//!
//! `0xF8 & flags` leaves the result in `flags`'s register when the value dies there; `(k = 0xF8, k &= flags)` is the
//! same value, built in the constant's register. agbcc `-mthumb-interwork -O2` writes `ands r0, r1` for one and
//! `ands r1, r0` for the other, and the register then carries into the compare or store that follows. Of 151 near misses
//! of one GBA game it made 10 exact on its own, more with `constant_store_local`.
//!
//! One child per `K op x` or `x op K` that is a whole parenthesised expression or right-hand side (x a name, a cast, a
//! field or a dereference), then one with all of them in a shared local. A result that goes on to a right shift,
//! division or ordered compare is left alone, since the local's signedness would show there.
//!
//! In a packed word, `v = (a << 8) | ((K & x) << 10);`, the target loads `a` and shifts it before it builds `K`. The
//! local alone puts the whole right side in one statement and scores worse than the draft, so each such site also gets
//! one child with the word written in two steps (`v = (a << 8); v |= ((k = K, k &= x) << 10);`). A 32-instruction
//! GBA function (`old_agbcc -mthumb-interwork -O2`): 15 as drafted, 90 with the local alone, exact with both.
use super::integer_repair_support::{edit, view, IDENT};
use super::or_compound_steps::top_or;
use super::pattern_repairs::{re, re_m, slice};
use super::wave3_m_util::{finditer, grp};
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "constant_operand_local",
    families: &["constant_operand_local"],
    needs: &["source", "name"],
    order: 21,
    lanes: &["draft", "beam", "local"],
    archs: &["arm"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "constant_operand_local";
const LIMIT: usize = 16;
type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// A signed integer literal that fits `s32`, with an optional `-` or `~`.
fn literal(t: &str) -> bool {
    let t = t.trim();
    let t = t.strip_prefix(['-', '~']).unwrap_or(t).trim_start();
    let value = match t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        Some(hex) => i64::from_str_radix(hex, 16),
        None => t.parse::<i64>(),
    };
    value.is_ok_and(|v| (0..=0x7FFF_FFFF).contains(&v))
}

/// An operand with no binary operator outside its brackets: a name, a field, a call-like macro, a cast or dereference.
fn operand(t: &str) -> bool {
    let t = t.trim();
    if t.is_empty() || literal(t) || t.starts_with('&') {
        return false;
    }
    let chars: Vec<char> = t.chars().collect();
    let mut depth = 0i64;
    for (i, &c) in chars.iter().enumerate() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            ' ' if depth == 0 => {
                // `a OP b` is written with spaces around OP; a cast's `(u8) x` has none after the space.
                let rest: String = chars[i + 1..].iter().collect();
                let op: String = rest.chars().take_while(|c| "+-*/%&|^<>=!?:".contains(*c)).collect();
                if !op.is_empty() && rest[op.len()..].starts_with(' ') {
                    return false;
                }
            }
            ',' | ';' | '{' | '}' if depth == 0 => return false,
            _ => {}
        }
    }
    depth == 0
}

struct Site {
    at: (usize, usize),
    constant: String,
    op: char,
    other: String,
}

fn sites(source: &[char], t: &[char], top: usize, end: usize) -> Vec<Site> {
    let mut found = vec![];
    for open in top..end {
        // The expression starts after a `(` or a plain `=`.
        let assigned = t[open] == '=' && !"=<>!+-*/%&|^".contains(t[open - 1]) && t.get(open + 1) != Some(&'=');
        if t[open] != '(' && !assigned {
            continue;
        }
        // And runs to the matching `)` or the statement's `;`.
        let mut depth = 0i64;
        let mut stop = None;
        let mut operators = vec![];
        for k in open + 1..end {
            match t[k] {
                '(' | '[' => depth += 1,
                ')' | ']' if depth > 0 => depth -= 1,
                ')' if !assigned => {
                    stop = Some(k);
                    break;
                }
                ';' if depth == 0 && assigned => {
                    stop = Some(k);
                    break;
                }
                ')' | ']' | ';' | '{' | '}' => break,
                '&' | '|' | '^' if depth == 0 && t[k - 1] == ' ' && t.get(k + 1) == Some(&' ') => operators.push(k),
                _ => {}
            }
        }
        let (Some(stop), [k]) = (stop, operators.as_slice()) else { continue };
        let after: String = t[stop + 1..end.min(stop + 4)].iter().collect();
        let after = after.trim_start();
        if !assigned && after.starts_with(['/', '%', '<', '>']) && !after.starts_with("<<") {
            continue;
        }
        let (left, right) = (s(&source[open + 1..*k]), s(&source[*k + 1..stop]));
        let (constant, other) = if literal(&left) && operand(&right) {
            (left, right)
        } else if literal(&right) && operand(&left) {
            (right, left)
        } else {
            continue;
        };
        let lead = s(&t[open + 1..stop]).chars().take_while(|c| c.is_whitespace()).count();
        found.push(Site { at: (open + 1 + lead, stop), constant: constant.trim().to_string(), op: t[*k], other: other.trim().to_string() });
    }
    found
}

/// The site rewritten to build its result in `name`.
fn staged(source: &[char], name: &str, site: &Site) -> Text {
    let body = format!("{name} = {}, {name} {}= {}", site.constant, site.op, site.other);
    // A parenthesised site keeps its own brackets; a bare right-hand side needs them.
    cs(&if source[site.at.1] == ')' { body } else { format!("({body})") })
}

fn declaration(top: usize, name: &str) -> (usize, usize, Text) {
    (top, top, cs(&format!("\n    s32 {name};")))
}

fn rewrite(source: &[char], top: usize, name: &str, sites: &[&Site]) -> Text {
    let mut edits = vec![declaration(top, name)];
    for site in sites {
        edits.push((site.at.0, site.at.1, staged(source, name, site)));
    }
    edit(source, &edits)
}

/// The site staged, and the `v = a | b;` statement around it written as `v = other; v |= side;`, the side holding the
/// site last, so the other operand is computed before the constant is loaded.
fn in_two_steps(source: &[char], t: &[char], top: usize, end: usize, name: &str, site: &Site) -> Option<Text> {
    let statement = re_m(&format!(r"^([ \t]*)({IDENT})\s*=(?!=)\s*([^;{{}}]+);"));
    let found = finditer(&statement, t, top, end)
        .into_iter()
        .find(|m| m[6].unwrap() <= site.at.0 && site.at.1 <= m[7].unwrap())?;
    let (start, stop) = (found[0].unwrap(), found[1].unwrap());
    // Only a statement of its own: the body of an unbraced `if` cannot become two.
    if !matches!(t[..start].iter().rev().find(|c| !c.is_whitespace()), Some(';' | '{' | '}')) {
        return None;
    }
    let (es, ee) = (found[6].unwrap(), found[7].unwrap());
    let (left, right) = top_or(&t[es..ee])?;
    let variable = grp(t, &found, 2).unwrap();
    if re(&format!(r"\b{}\b", escape(variable).iter().collect::<String>())).search(&t[es..ee], 0).is_some() {
        return None;
    }
    let bar = es + (es..ee).map(|k| k - es).find(|&k| {
        t[es + k] == '|' && t[es..es + k].iter().filter(|&&c| c == '(' || c == '[').count()
            == t[es..es + k].iter().filter(|&&c| c == ')' || c == ']').count()
    })?;
    let left_at = es + t[es..bar].iter().position(|c| !c.is_whitespace())?;
    let right_at = bar + 1 + t[bar + 1..ee].iter().position(|c| !c.is_whitespace())?;
    let (left_span, right_span) = ((left_at, left_at + left.len()), (right_at, right_at + right.len()));
    let holds = |span: (usize, usize)| span.0 <= site.at.0 && site.at.1 <= span.1;
    let (side, other) = if holds(right_span) {
        (right_span, left_span)
    } else if holds(left_span) {
        (left_span, right_span)
    } else {
        return None;
    };
    let mut built = slice(source, side.0, site.at.0).to_vec();
    built.extend(staged(source, name, site));
    built.extend_from_slice(slice(source, site.at.1, side.1));
    let indent: String = grp(t, &found, 1).unwrap().iter().collect();
    let variable: String = variable.iter().collect();
    let text = format!(
        "{indent}{variable} = {};\n{indent}{variable} |= {};",
        s(slice(source, other.0, other.1)),
        s(&built)
    );
    Some(edit(source, &[declaration(top, name), (start, stop, cs(&text))]))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let t = &part.clean;
    let (top, end) = (part.opening + 1, part.end.saturating_sub(1));
    let text = s(t);
    let words: std::collections::HashSet<&str> = text.split(|c| !ident_char(c)).collect();
    let Some(local) = (0..64).map(|n| format!("opk{n}_")).find(|w| !words.contains(w.as_str())) else { return vec![] };
    let found = sites(source, t, top, end);
    let mut out: Vec<(Text, Text)> = found.iter().take(LIMIT).map(|site| (cs(FAMILY), rewrite(source, top, &local, &[site]))).collect();
    let nested = found.iter().any(|a| found.iter().any(|b| a.at.0 > b.at.0 && a.at.0 < b.at.1));
    if found.len() > 1 && !nested {
        out.push((cs(FAMILY), rewrite(source, top, &local, &found.iter().collect::<Vec<_>>())));
    }
    out.extend(found.iter().take(LIMIT).filter_map(|site| in_two_steps(source, t, top, end, &local, site)).map(|child| (cs(FAMILY), child)));
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "constant_operand_local.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).iter().map(|(_, t)| s(t)).collect()
    }

    #[test]
    fn builds_the_result_in_the_constants_local() {
        let out = run("void f(u8 *p, u8 t) {\n    if (1 & t) {\n        p[0] = (u8) (t & 0xF8);\n    }\n}\n");
        assert_eq!(out[0], "void f(u8 *p, u8 t) {\n    s32 opk0_;\n    if (opk0_ = 1, opk0_ &= t) {\n        p[0] = (u8) (t & 0xF8);\n    }\n}\n");
        assert_eq!(out[1], "void f(u8 *p, u8 t) {\n    s32 opk0_;\n    if (1 & t) {\n        p[0] = (u8) (opk0_ = 0xF8, opk0_ &= t);\n    }\n}\n");
        assert_eq!(out.len(), 3);
    }

    #[test]
    fn brackets_a_bare_right_hand_side_over_a_field() {
        let out = run("void f(void *p) {\n    s32 x;\n    x = -9 & M2C_FIELD(p, u8 *, 0x28);\n}\n");
        assert_eq!(out, vec!["void f(void *p) {\n    s32 opk0_;\n    s32 x;\n    x = (opk0_ = -9, opk0_ &= M2C_FIELD(p, u8 *, 0x28));\n}\n".to_string()]);
    }

    #[test]
    fn writes_a_packed_word_in_two_steps_with_the_constants_side_last() {
        let want = "void f(u8 *p, s32 *o, u8 t) {\n    s32 opk0_;\n    s32 v;\n    v = (p[7] << 8);\n    v |= ((opk0_ = 0xC0, opk0_ &= t) << 0xA);\n    o[0] = v;\n}\n";
        for packed in ["(p[7] << 8) | ((0xC0 & t) << 0xA)", "((0xC0 & t) << 0xA) | (p[7] << 8)"] {
            let src = format!("void f(u8 *p, s32 *o, u8 t) {{\n    s32 v;\n    v = {packed};\n    o[0] = v;\n}}\n");
            let out = run(&src);
            assert_eq!(out.len(), 2, "{out:?}");
            assert_eq!(out[1], want);
        }
    }

    #[test]
    fn splits_neither_an_unbraced_body_nor_a_word_that_reads_itself() {
        for body in ["if (t)\n        v = (t << 8) | ((3 & t) << 2);", "v = (v << 8) | ((3 & t) << 2);"] {
            let out = run(&format!("void f(u8 t) {{\n    s32 v;\n    {body}\n}}\n"));
            assert_eq!(out.len(), 1, "{out:?}");
            assert!(!out[0].contains("|="));
        }
    }

    #[test]
    fn leaves_longer_expressions_and_signed_sensitive_uses() {
        assert!(run("void f(u32 a, u32 b) {\n    a = a + b & 3;\n    b = (a & 7) >> 1;\n    a = (3 & a) < b;\n    a &= 3;\n    b = a && 1;\n    a = (b & 0x80000000);\n}\n").is_empty());
    }
}
