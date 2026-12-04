//! Rust-only repair: a literal stored after a call, held in a local assigned before that call.
//!
//! `p = alloc(); if (p->on) { p->on = 0; p->frame = 0; }` makes agbcc load the 0 beside the stores. A local assigned
//! before the call lives across it, so it takes a saved register: the function pushes one register more and the `movs`
//! comes first. Four sibling constructors of one GBA game (old_agbcc `-mthumb-interwork -O2`) were exact with only this
//! (245 -> 0). `constant_store_local` assigns its locals beside the first store, which is after the call.
//!
//! Children, per stored value (compared as a number, so m2c's `0U` and `0` are one): the local initialised in its
//! declaration at the top of the body; then assigned just before the nearest call ahead of the first store, when that
//! is another place. Then every such value at once, at the top.
use super::constant_store_local::{indent, reaches, stores, Store};
use super::integer_repair_support::{edit, view};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "literal_local_before_call",
    families: &["literal_local_before_call"],
    needs: &["source", "name"],
    order: 21,
    lanes: &["draft", "beam", "local"],
    archs: &["arm"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "literal_local_before_call";
const VALUES: usize = 4;
type Text = Vec<char>;

fn ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// The number a stored literal spells (`0U`, `0x0` and `0` alike), or its text when it is too large to read.
fn number(value: &str) -> String {
    let (sign, digits) = match value.strip_prefix('-') {
        Some(rest) => (-1i128, rest.trim_start()),
        None => (1, value),
    };
    let digits = digits.trim_end_matches(['u', 'U', 'l', 'L']);
    let read = match digits.strip_prefix("0x").or_else(|| digits.strip_prefix("0X")) {
        Some(hex) => i128::from_str_radix(hex, 16),
        None if digits.len() > 1 && digits.starts_with('0') => i128::from_str_radix(&digits[1..], 8),
        None => digits.parse(),
    };
    read.map_or_else(|_| value.to_string(), |n| (sign * n).to_string())
}

/// Where the statements holding a named call begin, in `top..end`, in order.
fn calls(t: &[char], top: usize, end: usize) -> Vec<usize> {
    let mut found = vec![];
    let (mut depth, mut start, mut i) = (0i64, top, top);
    while i < end {
        match t[i] {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '{' | '}' | ';' if depth == 0 => start = i + 1,
            c if ident_char(c) && !ident_char(t[i - 1]) => {
                let mut j = i;
                while j < end && ident_char(t[j]) {
                    j += 1;
                }
                let word: String = t[i..j].iter().collect();
                let mut k = j;
                while k < end && t[k].is_whitespace() {
                    k += 1;
                }
                let keyword = ["if", "while", "for", "switch", "return", "sizeof", "do", "else"].contains(&word.as_str());
                if k < end && t[k] == '(' && !c.is_ascii_digit() && !keyword && !word.starts_with("M2C_") {
                    // `s32 f(s32);` declared in the body is no call: a type name comes before it.
                    let mut a = start;
                    while a < i && t[a].is_whitespace() {
                        a += 1;
                    }
                    let before: String = t[a..i].iter().collect();
                    let declares = before.trim_end().ends_with(|c: char| ident_char(c) || c == '*')
                        && !before.trim_end().ends_with("return")
                        && !before.trim_end().ends_with("else")
                        && !before.contains(['=', '(']);
                    if !declares && found.last() != Some(&a) {
                        found.push(a);
                    }
                }
                i = j;
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    found
}

/// Whether `t` holds nothing but declarations without values.
fn declarations(t: &[char]) -> bool {
    let text: String = t.iter().collect();
    !text.contains(['=', '(', '{', '}', '+', '-'])
        && text.split(';').all(|piece| {
            let piece = piece.trim();
            piece.is_empty() || piece.contains(|c: char| c.is_whitespace() || c == '*') && !piece.starts_with("return ")
        })
}

/// The child with a local per group: initialised in its declaration at the top, or (`before`) assigned there.
fn child(source: &[char], clean: &[char], top: usize, found: &[Store], groups: &[&Vec<usize>], names: &[String], before: Option<usize>) -> Text {
    let mut declare = String::new();
    let mut assign = String::new();
    let mut edits = vec![];
    let lead = before.map(|at| indent(clean, at)).unwrap_or_default();
    for (group, name) in groups.iter().zip(names) {
        let value = &found[group[0]].value;
        match before {
            None => declare.push_str(&format!("\n    s32 {name} = {value};")),
            Some(_) => {
                declare.push_str(&format!("\n    s32 {name};"));
                assign.push_str(&format!("{name} = {value};{lead}"));
            }
        }
        for &k in group.iter() {
            edits.push((found[k].at.0, found[k].at.1, cs(name)));
        }
    }
    edits.push((top, top, cs(&declare)));
    if let Some(at) = before {
        edits.push((at, at, cs(&assign)));
    }
    edit(source, &edits)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let t = &part.clean;
    let (top, end) = (part.opening + 1, part.end.saturating_sub(1));
    let text: String = t.iter().collect();
    let words: std::collections::HashSet<&str> = text.split(|c| !ident_char(c)).collect();
    let names: Vec<String> = (0..64).map(|n| format!("held{n}_")).filter(|w| !words.contains(w.as_str())).take(VALUES).collect();
    if names.len() < VALUES {
        return vec![];
    }
    let found = stores(t, top, end);
    let called = calls(t, top, end);
    let mut values: Vec<(String, Vec<usize>)> = vec![];
    for (k, store) in found.iter().enumerate() {
        let value = number(&store.value);
        match values.iter_mut().find(|(v, _)| *v == value) {
            Some((_, group)) => group.push(k),
            None => values.push((value, vec![k])),
        }
    }
    // Only a value first stored after a call can have lived across one.
    values.retain(|(_, group)| called.iter().any(|&at| at < found[group[0]].start));
    // The most stored first: a register held across a call pays for itself with its uses.
    values.sort_by_key(|(_, group)| std::cmp::Reverse(group.len()));
    values.truncate(VALUES);
    let mut out: Vec<(Text, Text)> = vec![];
    let mut push = |text: Text| {
        if !out.iter().any(|(_, seen)| *seen == text) {
            out.push((cs(FAMILY), text));
        }
    };
    for (_, group) in &values {
        let first = &found[group[0]];
        push(child(source, t, top, &found, &[group], &names, None));
        let at = *called.iter().rev().find(|&&at| at < first.start).expect("retained above");
        let from = Store { start: at, at: first.at, value: first.value.clone() };
        // With only declarations ahead of the call, the declaration already puts the value there.
        if !declarations(&t[top..at]) && reaches(t, &from, &found[group[group.len() - 1]]) {
            push(child(source, t, top, &found, &[group], &names, Some(at)));
        }
    }
    if values.len() > 1 {
        let groups: Vec<&Vec<usize>> = values.iter().map(|(_, g)| g).collect();
        push(child(source, t, top, &found, &groups, &names, None));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "literal_local_before_call.variants" => {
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
        variants(&cs(src), &cs("f")).iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn a_zero_stored_after_a_call_is_held_before_it() {
        let src = "void f(u8 *a) {\n    u8 *p;\n\n    p = alloc(0x74);\n    if (p[8] != 0) {\n        p[8] = 0U;\n        p[9] = 0;\n    }\n}\n";
        let out = run(src);
        assert_eq!(out, vec!["void f(u8 *a) {\n    s32 held0_ = 0U;\n    u8 *p;\n\n    p = alloc(0x74);\n    if (p[8] != 0) {\n        p[8] = held0_;\n        p[9] = held0_;\n    }\n}\n".to_string()]);
    }

    #[test]
    fn a_later_call_also_gets_the_value_beside_it() {
        let out = run("void f(u8 *a) {\n    a[0] = a[1];\n    g(a);\n    a[2] = 5;\n}\n");
        assert_eq!(out.len(), 2, "{out:?}");
        assert_eq!(out[1], "void f(u8 *a) {\n    s32 held0_;\n    a[0] = a[1];\n    held0_ = 5;\n    g(a);\n    a[2] = held0_;\n}\n");
    }

    #[test]
    fn nothing_without_an_earlier_call() {
        assert!(run("void f(u8 *a) {\n    s32 g(s32);\n    if (a) a[0] = 0;\n    a[1] = M2C_FIELD(a, u8 *, 2);\n    a[2] = 0;\n    g(1);\n}\n").is_empty());
    }
}
