//! Rust-only repair: the function's own parameters passed on to a call through a pointer that was given none.
//!
//! A decompiler writes `temp();` when nothing loads the argument registers before the call, but a parameter that is
//! still in the first one is how `callback(self)` compiles: the compiler then keeps that register for it and loads the
//! pointer into the next (agbcc: `ldr r1, [r0, #0x20]; cmp r1, #0; ...; bl _call_via_r1`, where `temp()` loads r0).
//! Three near misses of one GBA game were exact from this alone.
//!
//! One child per count of leading parameters, passed at every call through an unprototyped function-pointer local, then
//! each call on its own with the first parameter.
use super::integer_repair_support::{edit, view};
use super::{cs, escape, RustRepairMeta};
use super::pattern_repairs::{group, re, span};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "indirect_call_passthrough",
    families: &["indirect_call_passthrough"],
    needs: &["source", "name"],
    order: 22,
    lanes: &["draft", "beam", "local"],
    archs: &["arm"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "indirect_call_passthrough";
const PARAMETERS: usize = 4;
const LIMIT: usize = 12;
type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

/// The parameters' names, read from the definition's list; none when a parameter can't be named (a function type).
fn parameters(t: &[char], opening: usize) -> Vec<String> {
    let Some(close) = t[..opening].iter().rposition(|&c| c == ')') else { return vec![] };
    let mut depth = 0i64;
    let Some(open) = (0..=close).rev().find(|&i| {
        match t[i] {
            ')' => depth += 1,
            '(' => depth -= 1,
            _ => {}
        }
        depth == 0
    }) else {
        return vec![];
    };
    let mut names = vec![];
    for piece in s(&t[open + 1..close]).split(',') {
        if piece.contains('(') {
            break;
        }
        let word = piece.trim().rsplit(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).next().unwrap_or("").to_string();
        if word.is_empty() || word == "void" {
            break;
        }
        names.push(word);
    }
    names
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let t = &part.clean;
    let (top, end) = (part.opening + 1, part.end.saturating_sub(1));
    let names = parameters(t, part.opening);
    if names.is_empty() {
        return vec![];
    }
    let body = &t[top..end];
    let pointer = re(r"\(\s*\*\s*([A-Za-z_]\w*)\s*\)\s*\(\s*\)\s*;");
    let mut calls: Vec<usize> = vec![];
    for declared in pointer.find_all(body) {
        let variable = group(body, &declared, 1).to_vec();
        let call = re(&format!(r"(?<![\w.>*])\b{}\s*\(\s*\)", escape(&variable).iter().collect::<String>()));
        for hit in call.find_all(body) {
            // The `)` the arguments go before.
            calls.push(top + span(&hit, 0).1 - 1);
        }
    }
    calls.sort();
    calls.dedup();
    let mut out: Vec<(Text, Text)> = vec![];
    let pass = |at: &[usize], count: usize| {
        let arguments = cs(&names[..count].join(", "));
        edit(source, &at.iter().map(|&k| (k, k, arguments.clone())).collect::<Vec<_>>())
    };
    if calls.is_empty() {
        return out;
    }
    for count in 1..=names.len().min(PARAMETERS) {
        out.push((cs(FAMILY), pass(&calls, count)));
    }
    if calls.len() > 1 {
        out.extend(calls.iter().map(|&k| (cs(FAMILY), pass(&[k], 1))));
    }
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "indirect_call_passthrough.variants" => {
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
    fn passes_leading_parameters_to_the_pointer_call() {
        let src = "s32 f(void *self, s32 n) {\n    M2C_UNK (*temp_r1)();\n\n    temp_r1 = *(M2C_UNK (**)())self;\n    if (temp_r1 != NULL) {\n        temp_r1();\n    }\n    other();\n    return -1;\n}\n";
        let out = variants(&cs(src), &cs("f"));
        assert_eq!(out.len(), 2);
        assert_eq!(s(&out[0].1), src.replace("temp_r1();\n    }", "temp_r1(self);\n    }"));
        assert_eq!(s(&out[1].1), src.replace("temp_r1();\n    }", "temp_r1(self, n);\n    }"));
    }

    #[test]
    fn needs_a_parameter_and_a_pointer() {
        assert!(variants(&cs("void f(void) {\n    void (*p)();\n    p();\n}\n"), &cs("f")).is_empty());
        assert!(variants(&cs("void f(s32 a) {\n    g();\n}\n"), &cs("f")).is_empty());
    }
}
