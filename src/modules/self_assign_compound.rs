//! Rust-only repair: a plain local or parameter updated by spelling itself out, `x = x + e;`, written as the compound
//! assignment `x += e;` (every binary operator that has one); and `x = e + x;` (a commutative operator with the
//! variable last) as `x += e;` too.
//!
//! ```text
//! arg2 = arg2 + *(s16 *)(p + 4);        ->     arg2 += *(s16 *)(p + 4);
//! ```
//!
//! Why (IDO 5.3 `-O1 -mips1 -G 0`, a 64-instruction N64 text helper that draws one glyph through a callee with
//! twelve arguments and returns the parameter advanced by the glyph's width; 40 -> 0, one edit): the two spellings
//! are the same program, but IDO's front end builds `x += e` with the variable as the add's first operand and loads it
//! after `e`, where `x = x + e` puts `e`'s value first (`addu $t5, $t9, $t4` against the target's
//! `addu $t5, $t4, $t9`), and the field address feeding `e` (`arg1 + idx * 2`) swapped its operands and three
//! temporaries with it. Its matched siblings (the same helper over a string, in a loop) all wrote `arg2 += ...`; the
//! saved best kept m2c's `arg2 = arg2 + ...`, and no family offered the compound form for a plain variable
//! (`deref_compound_store` covers only places behind a pointer). The rule about the operand order is read from the
//! compiled output on one function, a hypothesis about ugen.
//!
//! Offered one statement at a time and every statement at once. The operand `e` must hold no top-level operator that
//! binds as loosely as the update's own (`x = x - a + b` is not `x -= a + b`), no assignment, comma or `?:`.
use super::integer_repair_support::{edit, view};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "self_assign_compound",
    families: &["self_assign_compound"],
    needs: &["source", "name"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "self_assign_compound";
const LIMIT: usize = 8;

fn ident_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_'
}

fn ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// The binding strength of a binary operator that has a compound form (higher binds tighter); `None` for the rest.
fn compound_rank(op: &str) -> Option<u8> {
    Some(match op {
        "*" | "/" | "%" => 10,
        "+" | "-" => 9,
        "<<" | ">>" => 8,
        "&" => 5,
        "^" => 4,
        "|" => 3,
        _ => return None,
    })
}

/// Every binary operator's binding strength, the compound ones and the others.
fn rank(op: &str) -> u8 {
    compound_rank(op).unwrap_or(match op {
        "<" | ">" | "<=" | ">=" => 7,
        "==" | "!=" => 6,
        "&&" => 2,
        "||" => 1,
        _ => 0,
    })
}

/// A top-level binary operator of `t` (outside brackets): its text and its range in `t`.
struct Op {
    text: String,
    start: usize,
    end: usize,
}

/// The binary operators at the top level of `t`, or `None` when it holds an assignment, a comma, a `?:`, a `++`/`--`
/// or unbalanced brackets (nothing to rewrite there). An operator is binary when an operand (a name, a number, a
/// closing bracket) comes before it; a cast's `)` before a unary operator makes that operator look binary, which only
/// adds an operator and so can only make a site be refused.
fn top_ops(t: &[char]) -> Option<Vec<Op>> {
    let mut ops = vec![];
    let mut depth = 0i32;
    let mut operand = false;
    let mut i = 0;
    while i < t.len() {
        let c = t[i];
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        if c == '\'' || c == '"' {
            let mut j = i + 1;
            while j < t.len() && t[j] != c {
                j += if t[j] == '\\' { 2 } else { 1 };
            }
            i = j + 1;
            operand = true;
            continue;
        }
        if ident_char(c) || c == '.' {
            while i < t.len() && (ident_char(t[i]) || t[i] == '.') {
                i += 1;
            }
            operand = true;
            continue;
        }
        if matches!(c, '(' | '[') {
            depth += 1;
            operand = false;
            i += 1;
            continue;
        }
        if matches!(c, ')' | ']') {
            depth -= 1;
            if depth < 0 {
                return None;
            }
            operand = true;
            i += 1;
            continue;
        }
        if matches!(c, '{' | '}' | ';' | ',' | '?' | ':') {
            if depth == 0 || matches!(c, '{' | '}' | ';') {
                return None;
            }
            operand = false;
            i += 1;
            continue;
        }
        let two: String = t[i..(i + 2).min(t.len())].iter().collect();
        let three: String = t[i..(i + 3).min(t.len())].iter().collect();
        if two == "->" {
            i += 2;
            continue;
        }
        if two == "++" || two == "--" || three == "<<=" || three == ">>=" {
            return None;
        }
        let text = if ["<<", ">>", "<=", ">=", "==", "!=", "&&", "||"].contains(&two.as_str()) {
            two
        } else {
            c.to_string()
        };
        let len = text.chars().count();
        if len == 1 && i + 1 < t.len() && t[i + 1] == '=' && "+-*/%&|^=".contains(c) {
            return None; // an assignment (`=`, `+=`, ...)
        }
        if operand && depth == 0 {
            ops.push(Op { text, start: i, end: i + len });
        }
        operand = false;
        i += len;
    }
    if depth != 0 {
        return None;
    }
    Some(ops)
}

/// `t` with its whitespace trimmed, as its start and end in `t`.
fn trim(t: &[char], start: usize, end: usize) -> (usize, usize) {
    let (mut s, mut e) = (start, end);
    while s < e && t[s].is_whitespace() {
        s += 1;
    }
    while e > s && t[e - 1].is_whitespace() {
        e -= 1;
    }
    (s, e)
}

fn word_at(t: &[char], s: usize, e: usize, name: &[char]) -> bool {
    e - s == name.len() && t[s..e] == *name
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end.min(clean.len()));
    let mut edits: Vec<(usize, usize, Vec<char>)> = vec![];
    let mut i = lo;
    let mut prev = '{';
    let mut prev_word: Vec<char> = vec![];
    while i < hi {
        let c = clean[i];
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        if !ident_start(c) {
            prev = c;
            prev_word.clear();
            i += 1;
            continue;
        }
        let ws = i;
        while i < hi && ident_char(clean[i]) {
            i += 1;
        }
        let word = clean[ws..i].to_vec();
        let at_statement = matches!(prev, ';' | '{' | '}' | ':' | ')') || prev_word == cs("else");
        prev = 'a';
        prev_word = word.clone();
        if !at_statement || ws > 0 && clean[ws - 1] == ':' && ws > 1 && clean[ws - 2] == ':' {
            continue;
        }
        // `x = ...;`: the statement's `=` and its end.
        let mut j = i;
        while j < hi && clean[j].is_whitespace() {
            j += 1;
        }
        if j >= hi || clean[j] != '=' || clean.get(j + 1) == Some(&'=') {
            continue;
        }
        let eq = j;
        let mut k = eq + 1;
        let mut depth = 0i32;
        while k < hi {
            match clean[k] {
                '(' | '[' => depth += 1,
                ')' | ']' => depth -= 1,
                ';' if depth == 0 => break,
                '{' | '}' => break,
                _ => {}
            }
            if depth < 0 {
                break;
            }
            k += 1;
        }
        if k >= hi || clean[k] != ';' {
            continue;
        }
        let (rs, re_) = trim(clean, eq + 1, k);
        let rhs = &clean[rs..re_];
        let Some(ops) = top_ops(rhs) else { continue };
        if ops.is_empty() {
            continue;
        }
        // `x = x OP e;`: `x` alone before the first operator, which every later one out-binds.
        let first = &ops[0];
        let (fs, fe) = trim(rhs, 0, first.start);
        if let Some(r) = compound_rank(&first.text) {
            if word_at(rhs, fs, fe, &word) && ops[1..].iter().all(|o| rank(&o.text) > r) {
                let (es, ee) = trim(rhs, first.end, rhs.len());
                if es < ee {
                    let mut new = source[ws..i].to_vec();
                    new.extend(cs(&format!(" {}= ", first.text)));
                    new.extend_from_slice(&source[rs + es..rs + ee]);
                    new.push(';');
                    edits.push((ws, k + 1, new));
                    continue;
                }
            }
        }
        // `x = e OP x;` with a commutative OP: `x` alone after the last operator, which every earlier one out-binds.
        let last = &ops[ops.len() - 1];
        let (ls, le) = trim(rhs, last.end, rhs.len());
        if ["+", "*", "&", "|", "^"].contains(&last.text.as_str()) && word_at(rhs, ls, le, &word) {
            let r = rank(&last.text);
            if ops[..ops.len() - 1].iter().all(|o| rank(&o.text) > r) {
                let (es, ee) = trim(rhs, 0, last.start);
                if es < ee {
                    let mut new = source[ws..i].to_vec();
                    new.extend(cs(&format!(" {}= ", last.text)));
                    new.extend_from_slice(&source[rs + es..rs + ee]);
                    new.push(';');
                    edits.push((ws, k + 1, new));
                }
            }
        }
    }
    if edits.is_empty() {
        return vec![];
    }
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    let mut push = |child: Vec<char>, out: &mut Vec<(Vec<char>, Vec<char>)>| {
        if child != source && !out.iter().any(|(_, c)| *c == child) {
            out.push((cs(FAMILY), child));
        }
    };
    if edits.len() > 1 {
        push(edit(source, &edits), &mut out);
    }
    for e in &edits {
        push(edit(source, std::slice::from_ref(e)), &mut out);
    }
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "self_assign_compound.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn parameter_update_becomes_compound() {
        // The shape of the IDO 5.3 glyph helper (40 -> 0): only the update's spelling changes.
        let src = "s32 f(u8 *arg1, s32 arg2, u8 arg4) {\n    g(arg2);\n    arg2 = arg2 + (*((s16 *) (((s8 *) (arg1 + ((*(D + arg4)) * 2))) + 4)));\n    return arg2;\n}\n";
        let out = texts(src);
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("    arg2 += (*((s16 *) (((s8 *) (arg1 + ((*(D + arg4)) * 2))) + 4)));\n"));
        assert!(out[0].contains("g(arg2);"));
    }

    #[test]
    fn every_operator_and_the_commutative_form() {
        let src = "void f(s32 a, s32 b, u32 m) {\n    a = a << 2;\n    m = m & ~b;\n    b = b * 3 + 0;\n    a = b * 4 + a;\n}\n";
        let out = texts(src);
        let all = &out[0];
        assert!(all.contains("a <<= 2;"));
        assert!(all.contains("m &= ~b;"));
        assert!(all.contains("a += b * 4;"));
        // `b * 3 + 0` is not `b *= 3 + 0`.
        assert!(all.contains("b = b * 3 + 0;"));
        // every site at once, then one child per site
        assert_eq!(out.len(), 4);
    }

    #[test]
    fn refuses_what_is_not_the_same_program() {
        let src = "void f(s32 a, s32 b, s32 *p) {\n    a = a - b + 1;\n    a = b - a;\n    a = a + b, b = 0;\n    a = a ? b : 1;\n    a = a + b++;\n    p[0] = p[0] + 1;\n    for (a = 0; a < b; a = a + 1) { g(); }\n    s32 c = c + 1;\n}\n";
        assert!(texts(src).is_empty());
        // a commutative update with the variable last is the compound form too
        let out = texts("void f(s32 a, s32 b) {\n    b = a + b;\n}\n");
        assert_eq!(out, vec!["void f(s32 a, s32 b) {\n    b += a;\n}\n".to_string()]);
    }

    #[test]
    fn statement_after_else_label_and_if() {
        let src = "void f(s32 a, s32 b) {\n    if (b) a = a | 4; else a = a ^ 1;\nL: a = a % 7;\n}\n";
        let out = texts(src);
        assert!(out[0].contains("if (b) a |= 4; else a ^= 1;"));
        assert!(out[0].contains("L: a %= 7;"));
    }
}
