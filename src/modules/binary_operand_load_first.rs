//! The right operand of a binary assignment, when it is a memory read, staged into a block local of its own first.
//!
//! GCC 2.x's first scheduler places two ready instructions of equal priority in their RTL order, and expansion
//! evaluates `a + b`'s left operand first. In `D = *(s32 *)(table + k * 0x18) + *q;` the table read's address chain
//! and the `*q` load both feed the add; the target loaded `*q` first and the table second (`lw $v1, ($v1)` above the
//! `sll`/`addu` address chain), and no spelling of the sum's operands gave that: `*q + table` loads in the right order
//! but swaps the add's registers and moves the arms' join. Reading `*q` into a local in the statement before keeps
//! the sum as written and puts its load first in the RTL: a script interpreter's switch arm (KMC GCC 2.7.2, `-O2`)
//! went 205 -> 1 (the 1 being its jump table's unreadable data), from a hand rewrite no family proposed.
//!
//! `L = A op B;` with `op` one of `+ - | & ^`, `B` a dereference (`*p`, `p[i]`, `p->f`, `s.f`) with no call, no
//! assignment and no increment, and `A` not a plain name or number, becomes
//! `{ __typeof__(B) __load_first = B; L = A op __load_first; }`: the same program, since `B` reads memory that
//! nothing between the two statements writes (`A` has no call or assignment either). One child per statement.

use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "binary_operand_load_first",
    families: &["binary_operand_load_first"],
    needs: &["source", "name"],
    order: 160,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "binary_operand_load_first";
const TEMP: &str = "__load_first";
const LIMIT: usize = 24;
const KEYWORDS: &[&str] = &[
    "return", "goto", "break", "continue", "case", "default", "if", "else", "while", "for", "do", "switch", "sizeof",
    "static", "extern", "typedef",
];

fn ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn is_ident(s: &str) -> bool {
    !s.is_empty() && !s.starts_with(|c: char| c.is_ascii_digit()) && s.chars().all(ident_char)
}

fn is_number(s: &str) -> bool {
    let s = s.trim_end_matches(|c: char| matches!(c, 'u' | 'U' | 'l' | 'L' | 'f' | 'F'));
    !s.is_empty() && s.starts_with(|c: char| c.is_ascii_digit()) && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '.')
}

/// The byte range of `name`'s body, braces included: the first `name(...)` followed by `{`.
fn body_span(src: &str, name: &str) -> Option<(usize, usize)> {
    let bytes = src.as_bytes();
    let mut from = 0;
    while let Some(off) = src[from..].find(name) {
        let at = from + off;
        from = at + name.len();
        if at > 0 && ident_char(bytes[at - 1] as char) {
            continue;
        }
        let rest = &src[at + name.len()..];
        if rest.starts_with(ident_char) {
            continue;
        }
        let trimmed = rest.trim_start();
        if !trimmed.starts_with('(') {
            continue;
        }
        let open_paren = src.len() - trimmed.len();
        let close = matching(src, open_paren, '(', ')')?;
        let after = src[close + 1..].trim_start();
        if !after.starts_with('{') {
            continue;
        }
        let open = src.len() - after.len();
        let end = matching(src, open, '{', '}')?;
        return Some((open, end + 1));
    }
    None
}

fn matching(src: &str, open: usize, a: char, b: char) -> Option<usize> {
    let mut depth = 0i32;
    for (i, c) in src[open..].char_indices() {
        if c == a {
            depth += 1;
        } else if c == b {
            depth -= 1;
            if depth == 0 {
                return Some(open + i);
            }
        }
    }
    None
}

/// Top-level (outside brackets) byte positions of `c` in `s`.
fn top_level(s: &str, want: char) -> Vec<usize> {
    let mut depth = 0i32;
    let mut out = vec![];
    for (i, c) in s.char_indices() {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            _ if c == want && depth == 0 => out.push(i),
            _ => {}
        }
    }
    out
}

/// `lhs = rhs` of a plain assignment statement (no `;`), not a compound one or a comparison.
fn plain_assign(stmt: &str) -> Option<(&str, &str)> {
    let bytes = stmt.as_bytes();
    for at in top_level(stmt, '=') {
        let before = if at > 0 { bytes[at - 1] as char } else { ' ' };
        let after = bytes.get(at + 1).map(|b| *b as char).unwrap_or(' ');
        if after == '=' || "=!<>+-*/%&|^".contains(before) {
            return None;
        }
        let (lhs, rhs) = (stmt[..at].trim(), stmt[at + 1..].trim());
        if lhs.is_empty() || rhs.is_empty() || top_level(rhs, '=').len() > 0 {
            return None;
        }
        return Some((lhs, rhs));
    }
    None
}

/// The last top-level binary operator of `rhs` among `+ - | & ^` (not unary, not part of `&&`, `||`, `++`, `--`,
/// `->`): (position, operator).
fn last_binary(rhs: &str) -> Option<(usize, char)> {
    let bytes = rhs.as_bytes();
    let mut depth = 0i32;
    let mut found = None;
    for (i, c) in rhs.char_indices() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '+' | '-' | '|' | '&' | '^' if depth == 0 => {
                let next = bytes.get(i + 1).map(|b| *b as char).unwrap_or(' ');
                let prev_raw = if i > 0 { bytes[i - 1] as char } else { ' ' };
                if next == c || prev_raw == c || (c == '-' && next == '>') || next == '=' {
                    continue;
                }
                let prev = rhs[..i].trim_end().chars().last();
                if matches!(prev, Some(p) if ident_char(p) || p == ')' || p == ']') {
                    found = Some((i, c));
                }
            }
            _ => {}
        }
    }
    found
}

/// A read of memory with no side effects and no call: `*p`, `*(T *)(p + 4)`, `p[i]`, `p->f`, `s.f`.
fn memory_read(e: &str) -> bool {
    if e.contains("++") || e.contains("--") || e.contains('?') || e.contains(',') || top_level(e, '=').len() > 0 {
        return false;
    }
    // no call: a name directly followed by `(` (casts and `sizeof` aside, which the target never needs here)
    let chars: Vec<char> = e.chars().collect();
    for (i, c) in chars.iter().enumerate() {
        if *c == '(' {
            let before: String = chars[..i].iter().rev().skip_while(|c| c.is_whitespace()).take_while(|c| ident_char(**c)).collect();
            if !before.is_empty() && !before.chars().all(|c| c.is_ascii_digit()) {
                let word: String = before.chars().rev().collect();
                if !matches!(word.as_str(), "s8" | "u8" | "s16" | "u16" | "s32" | "u32" | "f32" | "f64" | "int" | "char" | "short" | "long" | "unsigned" | "signed" | "float" | "double" | "void") {
                    return false;
                }
            }
        }
    }
    let e = e.trim();
    if let Some(rest) = e.strip_prefix('*') {
        return !rest.trim().is_empty();
    }
    let head: String = e.chars().take_while(|c| ident_char(*c)).collect();
    is_ident(&head) && !KEYWORDS.contains(&head.as_str()) && {
        let tail = e[head.len()..].trim_start();
        tail.starts_with('[') || tail.starts_with("->") || tail.starts_with('.')
    }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let src: String = source.iter().collect();
    let name: String = name.iter().collect();
    let Some((open, close)) = body_span(&src, &name) else { return vec![] };
    if src.contains(TEMP) {
        return vec![];
    }
    let mut out = vec![];
    // statements: text between a top-level `;`, `{`, `}` or `:` and the next `;` outside parentheses
    let body = &src[open..close];
    let mut paren = 0i32;
    let mut start = 1usize;
    for (i, c) in body.char_indices() {
        match c {
            '(' | '[' => paren += 1,
            ')' | ']' => paren -= 1,
            '{' | '}' if paren == 0 => start = i + 1,
            ':' if paren == 0 => start = i + 1,
            ';' if paren == 0 => {
                let raw = &body[start..i];
                let stmt = raw.trim();
                start = i + 1;
                let first: String = stmt.chars().take_while(|c| ident_char(*c)).collect();
                if stmt.is_empty() || KEYWORDS.contains(&first.as_str()) || stmt.contains('\n') {
                    continue;
                }
                let Some((lhs, rhs)) = plain_assign(stmt) else { continue };
                let Some((at, op)) = last_binary(rhs) else { continue };
                let (a, b) = (rhs[..at].trim(), rhs[at + 1..].trim());
                if a.is_empty() || is_ident(a) || is_number(a) || !memory_read(b) || a.contains("++") || a.contains("--") {
                    continue;
                }
                if a.chars().any(|c| c == '(') && !memory_read_or_arith(a) {
                    continue;
                }
                let lead = raw.len() - raw.trim_start().len();
                let (s0, s1) = (open + (i - raw.len()) + lead, open + i + 1);
                let rep = format!("{{ __typeof__({b}) {TEMP} = {b}; {lhs} = {a} {op} {TEMP}; }}");
                out.push((cs(FAMILY), cs(&format!("{}{}{}", &src[..s0], rep, &src[s1..]))));
                if out.len() >= LIMIT {
                    break;
                }
            }
            _ => {}
        }
    }
    out
}

/// The left operand may hold reads and arithmetic, never a call.
fn memory_read_or_arith(a: &str) -> bool {
    let chars: Vec<char> = a.chars().collect();
    for (i, c) in chars.iter().enumerate() {
        if *c == '(' {
            let word: String = chars[..i].iter().rev().skip_while(|c| c.is_whitespace()).take_while(|c| ident_char(**c)).collect::<Vec<_>>().into_iter().rev().collect();
            if !word.is_empty() && !matches!(word.as_str(), "s8" | "u8" | "s16" | "u16" | "s32" | "u32" | "f32" | "f64" | "int" | "char" | "short" | "long" | "unsigned" | "signed" | "float" | "double" | "void") {
                return false;
            }
        }
    }
    true
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "binary_operand_load_first.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ARM: &str = "void f(void) {
    s32 *q;
    s32 kind;

    switch (*gPc++) {
    case 2:
        kind = gPc[1] & 0xF;
        q = gPc++; D_8011B8C0 = *(s32 *)(D_8005B8F0 + kind * 0x18) + *q;
        break;
    }
}
";

    fn texts(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn stages_the_right_operand_read_first() {
        let all = texts(ARM);
        let want = ARM.replace(
            "D_8011B8C0 = *(s32 *)(D_8005B8F0 + kind * 0x18) + *q;",
            "{ __typeof__(*q) __load_first = *q; D_8011B8C0 = *(s32 *)(D_8005B8F0 + kind * 0x18) + __load_first; }",
        );
        assert!(all.iter().any(|t| *t == want), "{all:#?}");
    }

    #[test]
    fn indexed_and_member_reads_count() {
        let src = "void f(void) {\n    x = a[i] * 2 - p->n;\n    y = b[j] | s.f;\n}\n";
        let all = texts(src);
        assert!(all.iter().any(|t| t.contains("{ __typeof__(p->n) __load_first = p->n; x = a[i] * 2 - __load_first; }")), "{all:#?}");
        assert!(all.iter().any(|t| t.contains("{ __typeof__(s.f) __load_first = s.f; y = b[j] | __load_first; }")), "{all:#?}");
    }

    #[test]
    fn leaves_calls_increments_plain_operands_and_compounds() {
        for src in [
            "void f(void) {\n    x = g(a) + *q;\n}\n",
            "void f(void) {\n    x = a[0] + *q++;\n}\n",
            "void f(void) {\n    x = a + *q;\n}\n",
            "void f(void) {\n    x += a[0] + *q;\n}\n",
            "void f(void) {\n    x = a[0] + h(q);\n}\n",
            "void f(void) {\n    if (a[0] + *q) x = 1;\n}\n",
            "void f(void) {\n    x = a[0] && *q;\n}\n",
        ] {
            assert!(texts(src).is_empty(), "{src}: {:#?}", texts(src));
        }
    }

    #[test]
    fn unary_minus_is_not_the_operator() {
        let all = texts("void f(void) {\n    x = a[0] * -*q;\n}\n");
        assert!(all.is_empty(), "{all:#?}");
    }
}
