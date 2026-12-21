//! lost_store_argument_reread: a symbol address (or literal) just stored to a field and passed to a later call,
//! written as a read of that field in the call's arguments; and the same step joined with the two it only pays off
//! with on a search-made best:
//!
//! ```text
//! s32 *h;                                        p->x = &T;
//! h = p->x;                                      p->a = 4;
//! if (...) {                                     ...
//!     h = &T;                       ->           f(&U, p->x, &V, 0);
//!     p->a = 4;                                  g(&W, p->x, &V, 0);
//!     ...
//!     f(&U, &T, &V, 0);
//!     do { g(&W, p->x, &V, 0); } while (0);
//! ```
//!
//! The target stores `&T`, then hands the stored register to the call (`sw $v0, 0x34($s2)` ... `move $a1, $v0`),
//! with the argument registers' copies ordered after it. Written as the symbol, the call's argument is a constant of
//! its own (`lui $a1`), scheduled apart from the store; written as the field, SN GCC 2.8.1's cse replaces the read
//! with the stored register, so the copy follows the store. A 72-instruction N64 mode switcher (SN GCC 2.8.1,
//! `-G0 -mips3 -O2`) went 205 -> 0 with the reread from a plain draft. Its search-made best had lost the store
//! itself (`lost_store_restore`: an old field-load hoist left `__repair_hoisted = &T;`) and fenced the second call;
//! each of the three steps alone was no better (1225 -> 1325, 950 and 275), together they gave 0, so the joined child
//! is offered too (restore, reread, unfence). Offered for each call within sixteen lines of the store, in the same
//! block, when the field is not written in between. Proposals; the byte judge decides.
use super::integer_repair_support::view;
use super::{cs, lost_store_restore, scaffold_strip, RustRepairMeta};

const FAMILY: &str = "lost_store_argument_reread";
const WINDOW: usize = 16;
const LIMIT: usize = 12;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 1001,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

fn is_ident(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') && !s.starts_with(|c: char| c.is_ascii_digit())
}

/// `&SYM` or an integer literal: a value with no storage of its own, so the field read is the same value.
fn constant_value(v: &str) -> bool {
    let v = v.trim();
    v.strip_prefix('&').is_some_and(|s| is_ident(s.trim()))
        || (!v.is_empty() && v.chars().all(|c| c.is_ascii_hexdigit() || c == 'x' || c == 'X') && v.starts_with(|c: char| c.is_ascii_digit()))
}

/// `FIELD = V;` with FIELD a field access and V a constant: (FIELD, V).
fn field_store(line: &str) -> Option<(&str, &str)> {
    let (lhs, rhs) = line.trim().strip_suffix(';')?.split_once(" = ")?;
    let lhs = lhs.trim();
    let field = lhs.starts_with("M2C_FIELD(") || lhs.contains("->") || (lhs.contains('.') && !lhs.contains('('));
    (field && constant_value(rhs) && !rhs.contains(" = ") && !lhs.contains(" = ")).then_some((lhs, rhs.trim()))
}

/// The top-level argument spans (start, end) of each call on the line.
fn argument_spans(line: &str) -> Vec<(usize, usize)> {
    let b = line.as_bytes();
    let mut spans = Vec::new();
    for (k, &c) in b.iter().enumerate() {
        if c != b'(' || k == 0 || !(b[k - 1].is_ascii_alphanumeric() || b[k - 1] == b'_') {
            continue;
        }
        let start = line[..k].rfind(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '_')).map(|s| s + 1).unwrap_or(0);
        let callee = &line[start..k];
        if !is_ident(callee) || matches!(callee, "if" | "while" | "for" | "switch" | "return" | "sizeof" | "M2C_FIELD") {
            continue;
        }
        let mut depth = 0;
        let mut arg = k + 1;
        for (m, &d) in b.iter().enumerate().skip(k) {
            match d {
                b'(' => depth += 1,
                b',' if depth == 1 => {
                    spans.push((arg, m));
                    arg = m + 1;
                }
                b')' => {
                    depth -= 1;
                    if depth == 0 {
                        spans.push((arg, m));
                        break;
                    }
                }
                _ => {}
            }
        }
    }
    spans
}

/// Every child that rereads one stored constant in later call arguments, plus one with every such reread.
fn rereads(source: &[char], name: &[char]) -> Vec<Text> {
    let Some(part) = view(source, name) else { return vec![] };
    let body: String = part.body().iter().collect();
    let original: String = source[part.opening + 1..part.end - 1].iter().collect();
    let lines: Vec<&str> = original.split('\n').collect();
    let clean: Vec<&str> = body.split('\n').collect();
    if lines.len() != clean.len() {
        return vec![];
    }
    let rebuild = |out: &[String]| -> Text {
        let mut child: Text = source[..part.opening + 1].to_vec();
        child.extend(out.join("\n").chars());
        child.extend(source[part.end - 1..].iter());
        child
    };
    let mut every: Vec<String> = lines.iter().map(|x| x.to_string()).collect();
    let mut changed = 0;
    let mut output = Vec::new();
    for (s, line) in clean.iter().enumerate() {
        let Some((field, value)) = field_store(line) else { continue };
        if lines[s].trim() != line.trim() {
            continue;
        }
        for k in s + 1..(s + 1 + WINDOW).min(clean.len()) {
            let l = clean[k];
            if lines[k] != l || l.trim().ends_with(':') {
                break;
            }
            // a one-line block (`do { f(..); } while (0);`) is still this block; any other brace ends the window
            let opens = l.matches('{').count() as i32;
            let closes = l.matches('}').count() as i32;
            if opens != closes {
                break;
            }
            let spans: Vec<(usize, usize)> =
                argument_spans(l).into_iter().filter(|&(a, b)| l[a..b].trim() == value).collect();
            if !spans.is_empty() {
                let mut rewritten = l.to_string();
                for &(a, b) in spans.iter().rev() {
                    let lead = l[a..b].len() - l[a..b].trim_start().len();
                    let tail = l[a..b].len() - l[a..b].trim_end().len();
                    rewritten.replace_range(a + lead..b - tail, field);
                }
                let mut out: Vec<String> = lines.iter().map(|x| x.to_string()).collect();
                out[k] = rewritten.clone();
                output.push(rebuild(&out));
                if every[k] == l {
                    every[k] = rewritten;
                    changed += 1;
                }
            }
            let lhs = l.trim().split_once(" = ").map(|(a, _)| a.trim()).unwrap_or("");
            if lhs == field || lhs.trim_start_matches('*') == field {
                break;
            }
        }
        if output.len() >= LIMIT {
            break;
        }
    }
    if changed > 1 {
        output.push(rebuild(&every));
    }
    output
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let mut seen: Vec<Text> = vec![];
    let mut output = vec![];
    let mut push = |child: Text, output: &mut Vec<(Text, Text)>| {
        if child != source && !seen.contains(&child) {
            seen.push(child.clone());
            output.push((cs(FAMILY), child));
        }
    };
    for child in rereads(source, name) {
        push(child, &mut output);
    }
    // joined with the restored store and the unfenced call: each alone was no better
    for (_, restored) in lost_store_restore::variants(source, name) {
        for child in rereads(&restored, name) {
            if let Some(open) = scaffold_strip::unfence(&child, name) {
                push(open, &mut output);
            }
            push(child, &mut output);
        }
    }
    output
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "lost_store_argument_reread.variants" if args.len() == 2 => {
            let children = variants(&text(args[0]), &text(args[1]));
            Some(list(&children, |(family, child)| tuple(&[s(family), s(child)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).iter().map(|(_, c)| c.iter().collect()).collect()
    }

    #[test]
    fn rereads_a_stored_symbol_address_in_a_later_call() {
        let src = "void f(void *p) {\n    M2C_FIELD(p, s32 **, 0x34) = &T;\n    M2C_FIELD(p, s32 **, 0x38) = &U;\n    g(&A, &T, &B, 0);\n}\n";
        assert_eq!(texts(src), vec![src.replace("g(&A, &T,", "g(&A, M2C_FIELD(p, s32 **, 0x34),")]);
    }

    #[test]
    fn stops_where_the_field_is_written() {
        let src = "void f(void *p) {\n    M2C_FIELD(p, s32 **, 0x34) = &T;\n    M2C_FIELD(p, s32 **, 0x34) = &U;\n    g(&A, &T, &B, 0);\n}\n";
        assert!(texts(src).is_empty());
        let local = "void f(void *p) {\n    s32 t;\n    t = 3;\n    M2C_FIELD(p, s32 *, 0x34) = t;\n    g(t);\n}\n";
        assert!(texts(local).is_empty());
    }

    #[test]
    fn joins_the_lost_store_the_reread_and_the_unfenced_call() {
        let src = "void f(void *p) {\n    s32 * __repair_hoisted;\n    __repair_hoisted = M2C_FIELD(p, s32 **, 0x34);\n    if (M2C_FIELD(p, s32 *, 0) != 2) {\n        h(p);\n        M2C_FIELD(p, s32 *, 0) = 2;\n        __repair_hoisted = &T;\n        M2C_FIELD(p, s32 **, 0x38) = &U;\n        g(&A, &T, &B, 0);\n        do { g(&C, M2C_FIELD(p, s32 **, 0x34), &B, 0); } while (0);\n    }\n}\n";
        let want = "void f(void *p) {\n    if (M2C_FIELD(p, s32 *, 0) != 2) {\n        h(p);\n        M2C_FIELD(p, s32 *, 0) = 2;\n        M2C_FIELD(p, s32 **, 0x34) = &T;\n        M2C_FIELD(p, s32 **, 0x38) = &U;\n        g(&A, M2C_FIELD(p, s32 **, 0x34), &B, 0);\n        { g(&C, M2C_FIELD(p, s32 **, 0x34), &B, 0); }\n    }\n}\n";
        let t = texts(src);
        assert!(t.iter().any(|c| c == want), "{t:#?}");
    }
}
