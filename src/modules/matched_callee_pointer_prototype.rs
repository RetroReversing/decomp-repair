//! Rust-only repair: a callee's local prototype respelled from its matched prototype where m2c guessed integers.
//!
//! m2c declares a callee from how its registers are used at the call, so a callee that takes a pointer gets `s32`, and
//! one that returns nothing gets `s32` too (`s32 func_X(s32, s32);` where the matched callee is `void func_X(s32 *, s32)`).
//! In an N64 SN64 GCC 2.8.1 game about forty open functions carried such prototypes. The arity half is
//! `call_arity_from_registers` (registers set before each `jal`) and `callee_arity_trim` (the matched definition's
//! parameter count); a result nobody reads is `discarded_result_void`; integer widths are `matched_integer_prototype`.
//! What none of them did is take the pointer-ness and the `void` return from the callee's matched prototype (its definition
//! in `callees`, or its declaration in `header`), which changes the argument conversions and the call's result handling.
//!
//! The rewrite only touches the source's own top-level prototype of a callee the function calls, only when the matched
//! prototype has the same parameter count, and:
//!   - a parameter the source declares without `*` that the matched one declares with `*` takes the matched type (a
//!     pointer to a type the source does not know becomes `void *`, so the child still compiles);
//!   - a non-`void` return becomes `void` when the matched one is `void` and every call in the function is a statement.
//!
//! `header_prototype_conflict_dropped`: one child without the prototypes the source writes with other types than the
//! project header does (`void g(Buf *, u8 **);` under the header's `void g(S_g_arg0 *, s32 *);`). C refuses the pair
//! (`conflicting types for`), and a toolchain that then retries the file as C++ takes it as an overload: the function is
//! built by the other front end, which lost a loop's branch-likely fills (SN GCC 2.8.1, a formatted-print core of 337
//! instructions: 3075 -> 175). The calls keep their arguments: C only warns about the pointer types.
use super::csource::{blank, find};
use super::integer_repair_support::split_args;
use super::pattern_repairs::{finditer, group, re, re_m, span, splice, Edit};
use super::{cs, escape, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "matched_callee_pointer_prototype",
    families: &["matched_callee_pointer_prototype", "header_prototype_conflict_dropped"],
    needs: &["source", "name", "header", "callees"],
    order: 98,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "matched_callee_pointer_prototype";
const DROPPED: &str = "header_prototype_conflict_dropped";
const LIMIT: usize = 6;
const NOT_CALLS: [&str; 10] = ["if", "while", "for", "switch", "return", "sizeof", "do", "else", "case", "defined"];
const TYPE_WORDS: [&str; 23] = [
    "void", "char", "short", "int", "long", "float", "double", "signed", "unsigned", "const", "volatile", "s8", "u8", "s16", "u16",
    "s32", "u32", "s64", "u64", "f32", "f64", "struct", "union",
];
const SCALARS: [&str; 19] = [
    "void", "char", "short", "int", "long", "float", "double", "signed", "unsigned", "s8", "u8", "s16", "u16", "s32", "u32", "s64",
    "u64", "f32", "f64",
];

fn trim(t: &[char]) -> String {
    t.iter().collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ")
}

fn params(list: &[char]) -> Vec<String> {
    let t = trim(list);
    if t.is_empty() || t == "void" {
        return vec![];
    }
    let c = cs(&t);
    split_args(&c).into_iter().map(|(a, b)| trim(&c[a..b])).collect()
}

/// A parameter's type with its name dropped (`s32 *ptr` -> `s32 *`, `unsigned int` kept whole).
fn param_type(p: &str) -> String {
    let p = p.trim();
    let tail = p.rfind(|c: char| !(c.is_alphanumeric() || c == '_')).map_or(0, |i| i + 1);
    let last = &p[tail..];
    if tail == 0 || last.is_empty() || TYPE_WORDS.contains(&last) {
        return p.to_string();
    }
    let head = p[..tail].trim_end();
    if head.is_empty() || head == "struct" || head == "union" {
        return p.to_string();
    }
    head.to_string()
}

fn pointer(t: &str) -> bool {
    t.contains('*') || t.contains('[')
}

fn is_void(ret: &str) -> bool {
    ret.split_whitespace().filter(|w| !matches!(*w, "static" | "extern" | "inline")).collect::<Vec<_>>() == ["void"]
}

/// The pointer type to write: the matched one when the source can name its base, else `void *`.
fn spell_pointer(ty: &str, source: &[char]) -> String {
    let base = ty.split(|c: char| c == '*' || c.is_whitespace()).filter(|w| !w.is_empty() && !matches!(*w, "const" | "volatile"));
    let known = base.clone().all(|w| {
        SCALARS.contains(&w) || w == "struct" || w == "union" || re(&format!(r"\b{}\b", escape(&cs(w)).iter().collect::<String>()))
            .search(&blank(source), 0)
            .is_some()
    });
    if known && !ty.contains('[') { ty.to_string() } else { "void *".to_string() }
}

/// The callees the function calls, in order of first call.
fn called(body: &[char], name: &[char]) -> Vec<Text> {
    let mut out: Vec<Text> = vec![];
    for m in finditer(&re(r"(?<![\w.>])([A-Za-z_]\w*)\s*\("), body, 0, body.len()) {
        let n = group(body, &m, 1).to_vec();
        let s: String = n.iter().collect();
        if n != name && !NOT_CALLS.contains(&s.as_str()) && !TYPE_WORDS.contains(&s.as_str()) && !out.contains(&n) {
            out.push(n);
        }
    }
    out
}

/// `(return type, parameter list)` of `callee`'s one matched prototype: its definition in `callees`, else its one
/// declaration in `header`.
fn matched(callee: &str, header: &[char], callees: &[char]) -> Option<(String, Vec<String>)> {
    let e: String = escape(&cs(callee)).iter().collect();
    for (text, end) in [(callees, r"\{"), (header, ";")] {
        let clean = blank(text);
        let hits = finditer(&re_m(&format!(r"^[ \t]*([A-Za-z_][\w \t*]*?)[ \t*]*?(\**)[ \t]*\b{e}[ \t]*\(([^(){{}};]*)\)\s*{end}")), &clean, 0, clean.len());
        if hits.len() == 1 {
            let ret = format!("{}{}", trim(group(&clean, &hits[0], 1)), if group(&clean, &hits[0], 2).is_empty() { String::new() } else { format!(" {}", trim(group(&clean, &hits[0], 2))) });
            return Some((ret, params(group(&clean, &hits[0], 3))));
        }
    }
    None
}

/// Every call of `callee` in `body` is a whole statement (its result unused).
fn statement_calls(body: &[char], callee: &str) -> bool {
    let e: String = escape(&cs(callee)).iter().collect();
    finditer(&re(&format!(r"(?<![\w.>]){e}\s*\(")), body, 0, body.len()).iter().all(|m| {
        let at = span(m, 0).0;
        let before = body[..at].iter().rposition(|c| !c.is_whitespace());
        before.map_or(true, |p| matches!(body[p], ';' | '{' | '}' | ')' | ':'))
            && !body[..at].iter().rev().take_while(|c| !matches!(c, ';' | '{' | '}')).collect::<String>().contains('=')
    })
}

/// The words and stars of a type, storage words left out.
fn words(t: &str) -> Vec<String> {
    let spaced = t.replace('*', " * ").replace('[', " [");
    spaced.split_whitespace().filter(|w| !matches!(*w, "extern" | "static" | "inline" | "const")).map(str::to_string).collect()
}

/// The source without its prototypes that say other types than the header's one prototype of the same function.
fn without_conflicts(source: &[char], clean: &[char], fs: usize, fe: usize, header: &[char]) -> Option<Text> {
    let mut edits: Vec<Edit> = vec![];
    let line = r"^([ \t]*[A-Za-z_][\w \t*]*?)\b([A-Za-z_]\w*)[ \t]*\(([^(){};]*)\)[ \t]*;[ \t]*\n?";
    for m in finditer(&re_m(line), clean, 0, clean.len()) {
        let (at, end) = span(&m, 0);
        let callee: String = group(clean, &m, 2).iter().collect();
        let given = trim(group(clean, &m, 1));
        if (at >= fs && at < fe) || words(&given).is_empty() || NOT_CALLS.iter().any(|w| given.split_whitespace().any(|g| g == *w)) {
            continue;
        }
        let Some((ret, theirs)) = matched(&callee, header, &[]) else { continue };
        let list = group(clean, &m, 3);
        let mine = params(list);
        let empty = trim(list).is_empty(); // `g()` agrees with any parameters
        let same = empty || (mine.len() == theirs.len() && mine.iter().zip(&theirs).all(|(a, b)| words(&param_type(a)) == words(&param_type(b))));
        if !same || words(&given) != words(&ret) {
            edits.push((at, end, vec![]));
        }
    }
    if edits.is_empty() {
        return None;
    }
    edits.reverse();
    Some(splice(source.to_vec(), &edits))
}

pub fn variants(source: &[char], name: &[char], header: &[char], callees: &[char]) -> Vec<(Text, Text)> {
    let Some((fs, fe)) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let body = clean[fs..fe].to_vec();
    let mut edits: Vec<Edit> = vec![];
    let mut out = vec![];
    for callee in called(&body, name) {
        let c: String = callee.iter().collect();
        let Some((mret, mparams)) = matched(&c, header, callees) else { continue };
        let e: String = escape(&callee).iter().collect();
        let decls: Vec<_> = finditer(&re_m(&format!(r"^([ \t]*(?:(?:extern|static)[ \t]+)*)([A-Za-z_][\w \t*]*?)[ \t]*\b{e}[ \t]*\(([^(){{}};]*)\)[ \t]*;")), &clean, 0, clean.len())
            .into_iter()
            .filter(|m| span(m, 0).1 <= fs || span(m, 0).0 >= fe)
            .collect();
        let [decl] = decls.as_slice() else { continue };
        let sret = trim(group(&clean, decl, 2));
        let sparams = params(group(&clean, decl, 3));
        if sparams.len() != mparams.len() {
            continue;
        }
        let mut changed = false;
        let mut types: Vec<String> = vec![];
        for (s, m) in sparams.iter().zip(&mparams) {
            let mt = param_type(m);
            if !pointer(s) && pointer(&mt) {
                types.push(spell_pointer(&mt, source));
                changed = true;
            } else {
                types.push(s.clone());
            }
        }
        let mut ret = sret.clone();
        if is_void(&mret) && !is_void(&sret) && statement_calls(&body, &c) {
            ret = "void".to_string();
            changed = true;
        }
        if !changed {
            continue;
        }
        let list = if types.is_empty() { "void".to_string() } else { types.join(", ") };
        let star = if ret.ends_with('*') { "" } else { " " };
        let line = format!("{}{ret}{star}{c}({list});", group(source, decl, 1).iter().collect::<String>());
        let edit: Edit = (span(decl, 0).0, span(decl, 0).1, cs(&line));
        out.push((cs(FAMILY), splice(source.to_vec(), &[edit.clone()])));
        edits.push(edit);
        if out.len() >= LIMIT {
            break;
        }
    }
    if edits.len() > 1 {
        edits.sort();
        edits.reverse();
        out.push((cs(FAMILY), splice(source.to_vec(), &edits)));
    }
    if let Some(child) = without_conflicts(source, &clean, fs, fe, header) {
        if out.iter().all(|(_, made)| *made != child) {
            out.push((cs(DROPPED), child));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "matched_callee_pointer_prototype.variants" => {
            let opt = |i: usize| a.get(i).map_or(vec![], |h| if *h == "none" { vec![] } else { text(h) });
            let v = variants(&text(a[0]), &text(a[1]), &opt(2), &opt(3));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(src: &str, header: &str, callees: &str) -> Vec<String> {
        let made = variants(&cs(src), &cs("f"), &cs(header), &cs(callees));
        made.iter().filter(|(family, _)| *family == cs(FAMILY)).map(|(_, t)| t.iter().collect()).collect()
    }

    const SRC: &str = "s32 func_80001000(s32, s32);\n\nvoid f(s32 *arg0) {\n    func_80001000(arg0, 3);\n}\n";

    #[test]
    fn pointer_and_void_from_matched_definition() {
        let v = kids(SRC, "", "void func_80001000(s32 *p, s32 n) {\n    *p = n;\n}\n");
        assert_eq!(v, vec!["void func_80001000(s32 *, s32);\n\nvoid f(s32 *arg0) {\n    func_80001000(arg0, 3);\n}\n"]);
    }

    #[test]
    fn header_prototype_used_when_no_definition() {
        let v = kids(SRC, "void func_80001000(s32 *, s32);\n", "");
        assert_eq!(v.len(), 1);
        assert!(v[0].starts_with("void func_80001000(s32 *, s32);"));
    }

    #[test]
    fn result_read_keeps_return_type() {
        let src = "s32 func_80001000(s32, s32);\n\ns32 f(s32 *arg0) {\n    return func_80001000(arg0, 3);\n}\n";
        let v = kids(src, "void func_80001000(s32 *, s32);\n", "");
        assert_eq!(v.len(), 1);
        assert!(v[0].starts_with("s32 func_80001000(s32 *, s32);"));
    }

    #[test]
    fn unknown_struct_pointer_becomes_void_pointer() {
        let v = kids(SRC, "", "void func_80001000(Actor *a, s32 n) {\n}\n");
        assert!(v[0].starts_with("void func_80001000(void *, s32);"));
    }

    #[test]
    fn arity_mismatch_or_agreement_left_alone() {
        assert!(kids(SRC, "void func_80001000(s32 *);\n", "").is_empty());
        let same = "void func_80001000(s32 *, s32);\n\nvoid f(s32 *arg0) {\n    func_80001000(arg0, 3);\n}\n";
        assert!(kids(same, "void func_80001000(s32 *, s32);\n", "").is_empty());
    }

    #[test]
    fn two_callees_also_combined() {
        let src = "s32 g(s32);\ns32 h(s32);\n\nvoid f(void) {\n    g(1);\n    h(2);\n}\n";
        let v = kids(src, "void g(u8 *);\nvoid h(s32);\n", "");
        assert_eq!(v.len(), 3);
        assert!(v[2].starts_with("void g(u8 *);\nvoid h(s32);"));
    }

    fn dropped(src: &str, header: &str) -> Option<String> {
        let made = variants(&cs(src), &cs("f"), &cs(header), &[]);
        made.iter().find(|(family, _)| *family == cs(DROPPED)).map(|(_, t)| t.iter().collect())
    }

    #[test]
    fn a_prototype_the_header_writes_otherwise_is_dropped() {
        let header = "void g(S_g_arg0 *, s32 *, u8, u8 *);\ns32 h(s32 a);\nextern u8 *k(void);\n";
        let src = "void g(Buf *, u8 **, u8, u8 *);\ns32 h(s32);\nextern u8 *k();\nstatic s32 own(s32);\n\nvoid f(void) {\n    g(0, 0, 1, k());\n}\n";
        assert_eq!(dropped(src, header).unwrap(), src.replace("void g(Buf *, u8 **, u8, u8 *);\n", ""));
        // the return type counts too, a parameter's name and `extern` don't
        let ret = src.replace("Buf *, u8 **", "S_g_arg0 *x, s32 *y").replace("s32 h(s32);", "void h(s32);");
        assert_eq!(dropped(&ret, header).unwrap(), ret.replace("void h(s32);\n", ""));
        assert!(dropped(&ret.replace("void h(s32);", "extern s32 h(s32 n);"), header).is_none());
        assert!(dropped(src, "").is_none());
    }
}
