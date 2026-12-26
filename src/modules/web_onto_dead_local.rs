//! web_onto_dead_local: one web of a local that holds two unrelated values, renamed onto another local of the same
//! type that is dead across it.
//!
//! ```text
//! do {                                      do {
//!     t = gTable[*p];                           acc = gTable[*p];
//!     if (send(t, 5) == 0) { return 0; }        if (send(acc, 5) == 0) { return 0; }
//! } while (*p != 0);                   ->   } while (*p != 0);
//! t = check() & gMask;                      t = check() & gMask;
//! acc = 0;                                  acc = 0;
//! ..  acc |= ..;                            ..  acc |= ..;
//! if (acc != t) { return 0; }               if (acc != t) { return 0; }
//! ```
//!
//! m2c names a local after its register, so two values that shared `$a2` come out as one variable; the source may have
//! kept the first in the variable that holds something else later. Which pseudo a value lives in decides its priority
//! in GCC's allocator (its references over its length), so the web moved onto the right variable changes which values
//! get the contested registers. `disjoint_local_merge` merges whole variables only, and the web families
//! (`one_web_split`, `local_web_split`) give a web a new name, which changes nothing by itself.
//!
//! A web here is cut at a plain `v = ..;` in the function's own block that does not read `v`: the mentions before it
//! and those from it on. The other local must have the same declared type, start with a plain set of its own, and have
//! every mention before the web or after it (then starting with a set in the function's own block). Functions with a
//! `goto` are left alone.
//!
//! The case (KMC GCC 2.7.2 `-O2`, a 101-instruction N64 password check): the rename alone scored worse (15 -> 20), and
//! so did `compound_operand_split`'s `t = check(); t &= gMask;` with the compare exchanged (15 -> 20); together 0. So
//! each renamed child is also offered with that module's children made from it (`web_onto_dead_local_split`).
//!
//! A JSON rule cannot say it: the web's extent and that the other local is dead across it are read over the whole
//! function, not at a site. Proposals; the byte judge decides.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::Edit;
use super::{cs, RustRepairMeta};
use std::collections::BTreeSet;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY, SPLIT],
    needs: &["source", "name"],
    order: 97,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "web_onto_dead_local";
const SPLIT: &str = "web_onto_dead_local_split";
/// The renames offered, and the split children made from each.
const RENAMES: usize = 6;
const SPLITS: usize = 2;
const MAX_SOURCE: usize = 120_000;

type Text = Vec<char>;

fn word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn skip(t: &[char], mut i: usize) -> usize {
    while i < t.len() && t[i].is_whitespace() {
        i += 1;
    }
    i
}

/// The last character before `i` that is no blank.
fn before(t: &[char], i: usize) -> Option<usize> {
    (0..i.min(t.len())).rev().find(|&k| !t[k].is_whitespace())
}

/// The `{` of the block that holds `at`, within `[lo, ..)`.
fn block_of(t: &[char], at: usize, lo: usize) -> Option<usize> {
    let mut depth = 0usize;
    for i in (lo..at).rev() {
        match t[i] {
            '}' => depth += 1,
            '{' if depth == 0 => return Some(i),
            '{' => depth -= 1,
            _ => {}
        }
    }
    None
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Decl,
    /// `x = ..;`
    Set,
    Changed,
    Address,
    Read,
}

/// Every whole-word mention of `name` in `[a, b)` that is no member.
fn mentions(t: &[char], name: &[char], a: usize, b: usize) -> Vec<usize> {
    let mut out = vec![];
    let mut i = a;
    while !name.is_empty() && i + name.len() <= b.min(t.len()) {
        if t[i..i + name.len()] == *name && (i == 0 || !word(t[i - 1])) && (i + name.len() >= t.len() || !word(t[i + name.len()])) {
            let member = before(t, i).is_some_and(|p| t[p] == '.' || (t[p] == '>' && p > 0 && t[p - 1] == '-'));
            if !member {
                out.push(i);
            }
            i += name.len();
        } else {
            i += 1;
        }
    }
    out
}

fn kind(t: &[char], at: usize, len: usize) -> Kind {
    let next = skip(t, at + len);
    let c = |k: usize| t.get(next + k).copied().unwrap_or(' ');
    if (c(0) == '+' && c(1) == '+') || (c(0) == '-' && c(1) == '-') {
        return Kind::Changed;
    }
    if let Some(p) = before(t, at) {
        if p > 0 && ((t[p] == '+' && t[p - 1] == '+') || (t[p] == '-' && t[p - 1] == '-')) {
            return Kind::Changed;
        }
        if t[p] == '&' && !(p > 0 && t[p - 1] == '&') && before(t, p).map_or(true, |q| !(word(t[q]) || t[q] == ')' || t[q] == ']')) {
            return Kind::Address;
        }
    }
    // a declaration: only a type's words and stars from the statement's start to the name
    let start = (0..at).rev().find(|&k| matches!(t[k], ';' | '{' | '}')).map_or(0, |k| k + 1);
    let lead = &t[start..at];
    let first = skip(t, start);
    let keyword = ["return", "else", "do", "case", "goto", "sizeof"].iter().any(|w| {
        let w: Vec<char> = w.chars().collect();
        first + w.len() <= t.len() && t[first..first + w.len()] == w[..] && !t.get(first + w.len()).is_some_and(|&ch| word(ch))
    });
    if lead.iter().all(|&ch| word(ch) || ch == '*' || ch.is_whitespace()) && lead.iter().any(|&ch| word(ch)) && !keyword {
        return if c(0) == '=' { Kind::Changed } else { Kind::Decl };
    }
    if c(0) == '=' && c(1) != '=' {
        return Kind::Set;
    }
    if (matches!(c(0), '+' | '-' | '*' | '/' | '%' | '|' | '&' | '^') && c(1) == '=') || ((c(0) == '<' || c(0) == '>') && c(1) == c(0) && c(2) == '=') {
        return Kind::Changed;
    }
    Kind::Read
}

struct Local {
    name: Text,
    kind: String,
    /// Its mentions outside its declaration, in order.
    uses: Vec<(usize, Kind)>,
}

/// The locals declared one a line with a plain type, in the order of their declarations.
fn locals(t: &[char], lo: usize, hi: usize) -> Vec<Local> {
    let mut names: BTreeSet<Text> = BTreeSet::new();
    let mut out: Vec<(usize, Local)> = vec![];
    let mut i = lo;
    while i < hi {
        if !word(t[i]) || (i > 0 && word(t[i - 1])) {
            i += 1;
            continue;
        }
        let s = i;
        while i < hi && word(t[i]) {
            i += 1;
        }
        let name = t[s..i].to_vec();
        if t[s].is_ascii_digit() || !names.insert(name.clone()) {
            continue;
        }
        let all: Vec<(usize, Kind)> = mentions(t, &name, lo, hi).into_iter().map(|m| (m, kind(t, m, name.len()))).collect();
        let declarations: Vec<usize> = all.iter().filter(|(_, k)| *k == Kind::Decl).map(|(m, _)| *m).collect();
        let [at] = declarations[..] else { continue };
        let start = (0..at).rev().find(|&k| matches!(t[k], ';' | '{' | '}')).map_or(0, |k| k + 1);
        let kind_text = t[start..at].iter().collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ");
        if t.get(skip(t, at + name.len())) != Some(&';') || ["volatile", "static", "register", "extern", "const"].iter().any(|w| kind_text.split(' ').any(|p| p == *w)) {
            continue;
        }
        if all.iter().any(|(_, k)| *k == Kind::Address) {
            continue;
        }
        out.push((at, Local { name, kind: kind_text, uses: all.into_iter().filter(|(_, k)| *k != Kind::Decl).collect() }));
    }
    out.sort_by_key(|(at, _)| *at);
    out.into_iter().map(|(_, l)| l).collect()
}

/// `name = ..;` at `at` stands at a statement's start and its value does not read `name`; `own`: in the function's block.
fn clean_set(t: &[char], name: &[char], at: usize, lo: usize, hi: usize, own: bool) -> bool {
    let Some(semi) = (at..hi).find(|&k| t[k] == ';') else { return false };
    before(t, at).is_some_and(|p| matches!(t[p], ';' | '{' | '}')) && mentions(t, name, at + name.len(), semi).is_empty() && (!own || block_of(t, at, lo - 1) == Some(lo - 1))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    if source.len() > MAX_SOURCE {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let (t, lo, hi) = (&part.clean, part.opening + 1, part.end.saturating_sub(1));
    if !mentions(t, &cs("goto"), lo, hi).is_empty() {
        return vec![];
    }
    let all = locals(t, lo, hi);
    let mut renamed: Vec<Text> = vec![];
    'locals: for v in &all {
        for k in 1..v.uses.len() {
            let (cut, how) = v.uses[k];
            if how != Kind::Set || !clean_set(t, &v.name, cut, lo, hi, true) || v.uses[0].1 != Kind::Set || !clean_set(t, &v.name, v.uses[0].0, lo, hi, false) {
                continue;
            }
            for web in [&v.uses[..k], &v.uses[k..]] {
                let (first, last) = (web[0].0, web[web.len() - 1].0);
                for w in &all {
                    let Some(&(start, started)) = w.uses.first() else { continue };
                    if w.name == v.name || w.kind != v.kind || started != Kind::Set {
                        continue;
                    }
                    let earlier = w.uses.iter().all(|(m, _)| *m < first) && clean_set(t, &w.name, start, lo, hi, false);
                    let later = w.uses.iter().all(|(m, _)| *m > last) && clean_set(t, &w.name, start, lo, hi, true);
                    if !(earlier || later) {
                        continue;
                    }
                    let edits: Vec<Edit> = web.iter().map(|(m, _)| (*m, *m + v.name.len(), w.name.clone())).collect();
                    let text = edit(source, &edits);
                    if !renamed.contains(&text) {
                        renamed.push(text);
                    }
                    if renamed.len() == RENAMES {
                        break 'locals;
                    }
                }
            }
        }
    }
    let mut out: Vec<(Text, Text)> = renamed.iter().map(|text| (cs(FAMILY), text.clone())).collect();
    for text in &renamed {
        for (_, split) in super::compound_operand_split::variants(text, name).into_iter().take(SPLITS) {
            if !out.iter().any(|(_, have)| *have == split) {
                out.push((cs(SPLIT), split));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "web_onto_dead_local.variants" => {
            let get = |i: usize| text(a.get(i).copied().unwrap_or("\"\""));
            Some(list(&variants(&get(0), &get(1)), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(source: &str) -> Vec<(String, String)> {
        variants(&cs(source), &cs("f")).into_iter().map(|(f, t)| (f.iter().collect(), t.iter().collect())).collect()
    }

    fn source(kind: &str, between: &str) -> String {
        format!("s32 f(u8 *p) {{\n    u32 t;\n    {kind} acc;\n    s32 i;\n\n    do {{\n        t = gTable[*p];\n        p += 1;\n        if (send(t, 5) == 0) {{\n            return 0;\n        }}\n    }} while (*p != 0);\n    t = check() & gMask;\n{between}    acc = 0;\n    for (i = 0; i < 4; i++) {{\n        acc |= bit(i) << i;\n    }}\n    if (acc != t) {{\n        return 0;\n    }}\n    return 1;\n}}\n")
    }

    #[test]
    fn the_first_web_moves_onto_the_local_set_after_it() {
        let k = kids(&source("u32", ""));
        assert_eq!(k.iter().filter(|(f, _)| f == FAMILY).count(), 1, "{k:?}");
        let (family, text) = &k[0];
        assert_eq!(family, FAMILY);
        assert!(text.contains("        acc = gTable[*p];\n") && text.contains("if (send(acc, 5) == 0)"), "{text}");
        // the second web keeps its name
        assert!(text.contains("    t = check() & gMask;\n    acc = 0;\n") && text.contains("if (acc != t)"), "{text}");
    }

    #[test]
    fn the_masked_call_split_is_offered_on_the_renamed_child() {
        let k = kids(&source("u32", ""));
        let split: Vec<&String> = k.iter().filter(|(f, _)| f == SPLIT).map(|(_, t)| t).collect();
        assert!(!split.is_empty(), "{k:?}");
        assert!(split.iter().all(|t| t.contains("acc = gTable[*p];") && t.contains("    t = check();\n    t &= gMask;\n")), "{split:?}");
        assert!(split.iter().any(|t| t.contains("if (t != acc)")), "{split:?}");
    }

    #[test]
    fn a_local_that_is_live_or_typed_otherwise_is_not_taken() {
        // read before it is set again, another type, a goto in the function
        assert!(kids(&source("u32", "    use(acc);\n")).is_empty());
        assert!(kids(&source("s32", "")).is_empty());
        assert!(kids(&source("u32", "    if (t == 0) {\n        goto out;\n    }\nout:\n")).is_empty());
        // one web only: the second set reads the first value
        let one = source("u32", "").replace("t = check() & gMask;", "t = t & gMask;");
        assert!(kids(&one).is_empty(), "{:?}", kids(&one));
    }
}
