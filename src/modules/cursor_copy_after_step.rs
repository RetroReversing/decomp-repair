//! Rust-only repair: a copy of a cursor (`q = p;`) taken before the cursor's step (`p += 8;`) and first read after it,
//! moved past the step and joined onto the line of its first use.
//!
//! ```text
//! sp28 = p;                                   sp28 = p;
//! sp24 = p;                                   *(s32 *)sp28 = 0xFA000000;
//! *(s32 *)sp28 = 0xFA000000;           ->     p += 8;
//! p += 8;                                     sp24 = p; *(s32 *)sp24 = x;
//! *(s32 *)sp24 = x;
//! ```
//!
//! Measured (IDO 5.3 `-O1 -mips1 -G 0`, a 202-instruction display-list builder in an N64 puzzle game, 60 -> 0): a
//! search had left the copy of the display-list cursor for the next command one line above its sibling's fill, before
//! `p += 8`. That source is not even the same program (both slot pointers hold the same command address), yet it
//! compiles to the target's instructions with only the `sw $s1, 0x24($sp)` in another place, so it scored 60 and no
//! family moved it. The target stores the cursor after the `addiu $s1, $s1, 8` and in the middle of the next word's
//! computation: the copy was written on the line of its first use, as the game's other commands are
//! (`spNN = p; M2C_FIELD(spNN, s32 *, 0) = ...;`), and as1 schedules the statements of one line together (IDO's as1
//! orders by source line: `same_line_run_offset_layout` has the evidence). Moved past the step on a line of its own it
//! still scored 60; only moved and joined was it exact, so the joined form is offered first and the own-line form as a
//! second child.
//!
//! Children: for each whole-line copy `q = p;` (two identifiers) followed, in straight-line code at the same indent, by
//! at least one step of `p` (`p += k;`, `p -= k;`, `p++;`, `++p;`, `p = p + k;`) before the first line that names `q`:
//! the copy removed and written before that first use, on its line and on a line of its own. Nothing between may name
//! `q`, assign `p` another way, or be control flow, a label or a brace; a first use that assigns `q` (a dead copy) is
//! left alone.
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "cursor_copy_after_step",
    families: &["cursor_copy_after_step"],
    needs: &["source", "name"],
    order: 183,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "cursor_copy_after_step";
const MAX_CHILDREN: usize = 48;
const KEYWORDS: [&str; 11] = ["if", "else", "while", "for", "do", "switch", "case", "default", "goto", "return", "break"];

fn word_byte(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

fn identifier(s: &str) -> bool {
    let b = s.as_bytes();
    !b.is_empty() && !b[0].is_ascii_digit() && b.iter().all(|&c| word_byte(c))
}

/// Every byte position where `word` occurs as a whole word in `text`.
fn word_positions(text: &str, word: &str) -> Vec<usize> {
    let b = text.as_bytes();
    text.match_indices(word)
        .filter(|(at, _)| {
            let end = at + word.len();
            (*at == 0 || !word_byte(b[at - 1])) && (end == b.len() || !word_byte(b[end]))
        })
        .map(|(at, _)| at)
        .collect()
}

fn names(text: &str, word: &str) -> bool {
    !word_positions(text, word).is_empty()
}

/// `q = p;` on a line of its own: (indent, q, p).
fn copy_line(line: &str) -> Option<(&str, &str, &str)> {
    let stmt = line.trim();
    let indent = &line[..line.len() - line.trim_start().len()];
    let body = stmt.strip_suffix(';')?;
    let (q, p) = body.split_once('=')?;
    let (q, p) = (q.trim(), p.trim());
    if indent.is_empty() || !identifier(q) || !identifier(p) || q == p || KEYWORDS.contains(&q) {
        return None;
    }
    Some((indent, q, p))
}

fn squash(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).collect()
}

/// The whole line is one step of `p`.
fn is_step(line: &str, p: &str) -> bool {
    let s = squash(line);
    let Some(body) = s.strip_suffix(';') else { return false };
    if body.contains(';') {
        return false;
    }
    if body == format!("{p}++") || body == format!("++{p}") {
        return true;
    }
    for op in ["+=", "-="] {
        if let Some(k) = body.strip_prefix(&format!("{p}{op}")) {
            return !k.is_empty() && !names(k, p) && !k.contains('=');
        }
    }
    if let Some(k) = body.strip_prefix(&format!("{p}={p}+")) {
        return !k.is_empty() && !names(k, p) && !k.contains('=');
    }
    false
}

/// The line writes `p` (any assignment, compound or increment).
fn writes(line: &str, p: &str) -> bool {
    let s = squash(line);
    word_positions(&s, p).into_iter().any(|at| {
        let after = &s[at + p.len()..];
        let before = &s[..at];
        after.starts_with("++")
            || after.starts_with("--")
            || before.ends_with("++")
            || before.ends_with("--")
            || ["+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", "<<=", ">>="].iter().any(|op| after.starts_with(op))
            || (after.starts_with('=') && !after.starts_with("=="))
    })
}

/// A line that ends straight-line code: a brace, a label, a keyword that branches.
fn control(line: &str) -> bool {
    let t = line.trim();
    if t.contains('{') || t.contains('}') || t.starts_with('#') {
        return true;
    }
    let lead: String = t.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
    if KEYWORDS.contains(&lead.as_str()) || lead == "continue" {
        return true;
    }
    // `label:` (not `?:`)
    let rest = t[lead.len()..].trim_start();
    !lead.is_empty() && rest.starts_with(':') && !rest.starts_with("::")
}

/// The line assigns `q` as its first statement (`q = ...;`), so a copy before it is dead.
fn assigns_first(line: &str, q: &str) -> bool {
    let t = line.trim_start();
    t.strip_prefix(q).is_some_and(|rest| {
        let rest = rest.trim_start();
        rest.starts_with('=') && !rest.starts_with("==")
    })
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((from, to)) = super::csource::find(source, name) else { return Vec::new() };
    let to = to.min(source.len());
    let head: String = source[..from].iter().collect();
    let body: String = source[from..to].iter().collect();
    let tail: String = source[to..].iter().collect();
    let lines: Vec<&str> = body.split('\n').collect();
    let mut out: Vec<(Vec<char>, Vec<char>)> = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        let Some((indent, q, p)) = copy_line(line) else { continue };
        let mut stepped = false;
        let mut first_use = None;
        for (j, other) in lines.iter().enumerate().skip(i + 1) {
            if other.trim().is_empty() {
                continue;
            }
            let other_indent = &other[..other.len() - other.trim_start().len()];
            if names(other, q) {
                if other_indent == indent && !control(other) && !assigns_first(other, q) {
                    first_use = Some(j);
                }
                break;
            }
            if other_indent != indent || control(other) {
                break;
            }
            if is_step(other, p) {
                stepped = true;
            } else if writes(other, p) {
                break;
            }
        }
        let (true, Some(u)) = (stepped, first_use) else { continue };
        let copy = format!("{q} = {p};");
        let joined = format!("{indent}{copy} {}", lines[u].trim_start());
        let own = [format!("{indent}{copy}"), lines[u].to_string()];
        for replacement in [vec![joined], own.to_vec()] {
            if out.len() >= MAX_CHILDREN {
                return out;
            }
            let mut new_lines: Vec<String> = Vec::with_capacity(lines.len() + 1);
            for (k, l) in lines.iter().enumerate() {
                if k == i {
                    continue;
                }
                if k == u {
                    new_lines.extend(replacement.iter().cloned());
                } else {
                    new_lines.push(l.to_string());
                }
            }
            let candidate: Vec<char> = format!("{head}{}{tail}", new_lines.join("\n")).chars().collect();
            if candidate != source && !out.iter().any(|(_, c)| c == &candidate) {
                out.push((cs(FAMILY), candidate));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "cursor_copy_after_step.variants" => {
            if a.len() < 2 {
                return None;
            }
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(src: &str, name: &str) -> Vec<String> {
        variants(&cs(src), &cs(name)).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    // the shape of the display-list builder's saved best (IDO 5.3 -O1, 60 before the move)
    const BUILDER: &str = "void f(void *arg0) {\n    register u8 *p;\n    u8 *sp28;\n    u8 *sp24;\n\n    p = D_800E20C0;\n    p += 8;\n    sp28 = p;\n    sp24 = p;\n    M2C_FIELD(sp28, s32 *, 0) = 0xFA000000;\n    M2C_FIELD(sp28, s32 *, 4) = (s32) (((Rec *)arg0)->field_A & 0xFF);\n    p += 8;\n    M2C_FIELD(sp24, s32 *, 0) = (s32) (0xF6000000 | 4);\n    M2C_FIELD(sp24, s32 *, 4) = 0;\n    p += 8;\n    D_800E20C0 = p;\n}\n";

    #[test]
    fn copy_moves_past_the_step_onto_its_first_use() {
        let out = kids(BUILDER, "f");
        let first = out.first().expect("a child");
        assert!(first.contains(
            "    p += 8;\n    sp24 = p; M2C_FIELD(sp24, s32 *, 0) = (s32) (0xF6000000 | 4);\n"
        ), "{first}");
        assert!(first.contains("    sp28 = p;\n    M2C_FIELD(sp28, s32 *, 0) = 0xFA000000;\n"), "{first}");
        assert_eq!(first.matches("sp24 = p;").count(), 1);
    }

    #[test]
    fn own_line_form_is_the_second_child() {
        let out = kids(BUILDER, "f");
        assert!(out.iter().any(|c| c.contains("    p += 8;\n    sp24 = p;\n    M2C_FIELD(sp24, s32 *, 0) =")), "{out:#?}");
    }

    #[test]
    fn copy_used_before_any_step_is_left_alone() {
        let src = "void f(void) {\n    u8 *q;\n    q = p;\n    *(s32 *)q = 0;\n    p += 8;\n}\n";
        assert!(kids(src, "f").is_empty());
    }

    #[test]
    fn control_flow_between_stops_the_move() {
        let src = "void f(void) {\n    u8 *q;\n    q = p;\n    p += 8;\n    if (x) {\n        *(s32 *)q = 0;\n    }\n}\n";
        assert!(kids(src, "f").is_empty());
        let src = "void f(void) {\n    u8 *q;\n    q = p;\n    p += 8;\nlabel:\n    *(s32 *)q = 0;\n}\n";
        assert!(kids(src, "f").is_empty());
    }

    #[test]
    fn another_write_of_the_cursor_stops_the_move() {
        let src = "void f(void) {\n    u8 *q;\n    q = p;\n    p += 8;\n    p = g(p);\n    *(s32 *)q = 0;\n}\n";
        assert!(kids(src, "f").is_empty());
    }

    #[test]
    fn dead_copy_and_other_function_are_left_alone() {
        let src = "void f(void) {\n    u8 *q;\n    q = p;\n    p++;\n    q = r;\n}\n";
        assert!(kids(src, "f").is_empty());
        assert!(kids(BUILDER, "g").is_empty());
    }

    #[test]
    fn similar_names_are_not_uses() {
        // `sp24x` and `pp` are other variables
        let src = "void f(void) {\n    u8 *sp24;\n    sp24 = p;\n    sp24x = pp;\n    pp += 8;\n    p++;\n    *(s32 *)sp24 = 0;\n}\n";
        let out = kids(src, "f");
        assert!(out.iter().any(|c| c.contains("    p++;\n    sp24 = p; *(s32 *)sp24 = 0;\n")), "{out:#?}");
    }

    #[test]
    fn dispatch_decodes_its_arguments() {
        let src = "u:void f\\Pvoid\\Q \\B\\N    q = p;\\N    p += 8;\\N    *x = q;\\N\\D\\N";
        let answer = dispatch("cursor_copy_after_step.variants", &[src, "u:f"]).unwrap();
        // two children (joined and own-line), strings hex-encoded by fmt.rs
        assert!(answer.starts_with("[(") && answer.matches("),(").count() == 1, "{answer}");
        assert!(dispatch("cursor_copy_after_step.variants", &["u:x"]).is_none());
    }
}
