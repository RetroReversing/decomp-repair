//! Rust-only repair: take out an `unused_parameter` again, alone and with the other parameters copied into locals.
//!
//! `unused_parameter_insert` puts a parameter the body never reads between the ones it does, to move a later argument
//! one register on. A search that keeps such a child because it ties or helps once is then stuck with a signature the
//! target does not have: its entry takes the next argument from the very next register. Dropping the parameter alone
//! leaves the entry copies in declaration order, so it scores no better; the target copied the later argument first,
//! which the source says by copying both into locals, the later one first.
//!
//! Children: the parameter dropped; and dropped with every other parameter the body reads copied into a local at the
//! top of the body, last parameter first, the body reading the locals.
//!
//! Measured with a GBA game's `old_agbcc -mthumb-interwork -O2`: a 32-instruction two-argument call guard went 10 -> 0
//! with the second child (dropping alone stays at 10, and no chain of two other families reached it from the saved
//! source).

use super::escape;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re, slice, Edit};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "unused_parameter_drop",
    families: &["unused_parameter_drop"],
    needs: &["source", "name"],
    order: 1000,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "unused_parameter_drop";
const UNUSED: &str = "unused_parameter";
const PARAMETERS: usize = 4;

type Text = Vec<char>;

fn text(s: &[char]) -> String {
    s.iter().collect()
}

fn mentions(body: &[char], name: &str) -> bool {
    !finditer(&re(&format!(r"(?<![\w.])(?<!->){name}\b")), body, 0, body.len()).is_empty()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let n: String = escape(name).iter().collect();
    let Some(found) = finditer(&re(&format!(r"\b{n}\s*\(")), &part.clean, 0, part.opening).pop() else { return vec![] };
    let start = found[1].unwrap();
    let Some(close) = slice(&part.clean, start, part.opening).iter().rposition(|&c| c == ')') else { return vec![] };
    let list = text(slice(&part.clean, start, start + close));
    if list.contains('(') || list.contains('[') || list.contains("...") || !list.is_ascii() {
        return vec![];
    }
    let body = slice(&part.clean, part.opening, part.end);
    // (declaration as written, type, name)
    let declaration = re(r"^\s*(.*?[\s*])([A-Za-z_]\w*)\s*$");
    let mut parameters: Vec<(String, String, String)> = vec![];
    for written in list.split(',') {
        let chars: Text = written.chars().collect();
        let Some(m) = declaration.search(&chars, 0) else { return vec![] };
        let kind = text(&chars[m[2].unwrap()..m[3].unwrap()]).trim().to_string();
        let parameter = text(&chars[m[4].unwrap()..m[5].unwrap()]);
        parameters.push((written.trim().to_string(), kind, parameter));
    }
    let unused: Vec<usize> = (0..parameters.len())
        .filter(|&i| parameters[i].2.starts_with(UNUSED) && !mentions(body, &parameters[i].2))
        .collect();
    if unused.is_empty() || unused.len() == parameters.len() {
        return vec![];
    }
    let kept: Vec<&(String, String, String)> =
        parameters.iter().enumerate().filter(|(i, _)| !unused.contains(i)).map(|(_, p)| p).collect();
    let signature = kept.iter().map(|p| p.0.as_str()).collect::<Vec<_>>().join(", ");
    let drop: Edit = (start, start + close, cs(&signature));
    let mut out = vec![(cs(FAMILY), edit(source, std::slice::from_ref(&drop)))];
    let read: Vec<_> = kept.iter().filter(|p| mentions(body, &p.2)).collect();
    if read.len() < 2 || read.len() > PARAMETERS {
        return out;
    }
    let mut edits = vec![drop];
    let mut copies = String::new();
    for (_, kind, parameter) in read.iter().rev().map(|p| &***p) {
        let local = format!("{parameter}_entry");
        if mentions(body, &local) {
            return out;
        }
        let space = if kind.ends_with('*') { "" } else { " " };
        copies.push_str(&format!("\n    {kind}{space}{local} = {parameter};"));
        for m in finditer(&re(&format!(r"(?<![\w.])(?<!->){parameter}\b")), &part.clean, part.opening, part.end) {
            edits.push((m[0].unwrap(), m[1].unwrap(), cs(&local)));
        }
    }
    edits.push((part.opening + 1, part.opening + 1, cs(&copies)));
    out.push((cs(FAMILY), edit(source, &edits)));
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "unused_parameter_drop.variants" => {
            let v = variants(&super::fmt::text(a[0]), &super::fmt::text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn children(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f")).iter().map(|(_, t)| text(t)).collect()
    }

    #[test]
    fn drops_it_and_copies_the_others_last_first() {
        let out = children("void f(void *arg0, f32 unused_parameter, u8 *arg1) {\n    if (arg1[1] == 3) {\n        g(arg1, arg0);\n    }\n    ((Rec *) arg0)->arg1 = 0;\n}\n");
        assert_eq!(out.len(), 2);
        assert_eq!(out[0], "void f(void *arg0, u8 *arg1) {\n    if (arg1[1] == 3) {\n        g(arg1, arg0);\n    }\n    ((Rec *) arg0)->arg1 = 0;\n}\n");
        assert_eq!(out[1], "void f(void *arg0, u8 *arg1) {\n    u8 *arg1_entry = arg1;\n    void *arg0_entry = arg0;\n    if (arg1_entry[1] == 3) {\n        g(arg1_entry, arg0_entry);\n    }\n    ((Rec *) arg0_entry)->arg1 = 0;\n}\n");
    }

    #[test]
    fn one_parameter_read_is_only_dropped() {
        let out = children("void f(s32 unused_parameter, s32 a) {\n    g(a);\n}\n");
        assert_eq!(out, vec!["void f(s32 a) {\n    g(a);\n}\n"]);
    }

    #[test]
    fn keeps_a_parameter_that_is_read_or_otherwise_named() {
        assert!(children("void f(s32 unused_parameter, s32 a) {\n    g(unused_parameter, a);\n}\n").is_empty());
        assert!(children("void f(s32 b, s32 a) {\n    g(a);\n}\n").is_empty());
        assert!(children("void f(s32 unused_parameter) {\n}\n").is_empty());
    }
}
