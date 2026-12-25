//! Adjacent stores of one plain value written as a chained assignment: `A = v; B = v;` -> `B = A = v;`.
//!
//! m2c writes every store on its own line. Under IDO 5.3 `-O2` the two forms compile differently: in
//! `B = A = v;` uopt materialises the inner destination's address (`lui $v0; addiu $v0; sw $a0, ($v0)`) and
//! keeps it in a uopt register, then stores the outer one `lui $at; sw %lo(B)($at)`; written as two statements
//! both stores are `lui $at; sw %lo(..)($at)`. On an N64 puzzle game's two-global setter (11 instructions) the
//! two separate pairs scored 570, one pair chained 315, both chained 0 (and the function's profile had to move
//! from `-O1` to `-O2`: at `-O1` the chain is worse). Hypothesis, not read in the compiler (IDO has no source):
//! the assignment's value is a use of the inner store, which makes its address an expression uopt keeps.
//!
//! Children, in order: every run in the function chained at once (the steps only pay off together when a
//! function has several), then each run of two or more adjacent stores of the same value chained alone, then
//! each run with its destinations in the opposite order (the store order changes; the judge decides).
//! The value must be an identifier or a numeric literal, each destination a plain lvalue (a name, `*(T *)&name`,
//! a member or a constant subscript) that does not name the value or another destination's base.
use super::csource::unbraced_body;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "same_value_store_chain";
const LIMIT: usize = 8;
const PAIR_LIMIT: usize = 12;
type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 162,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

/// One store line: its span (line start .. after `;`), its indent, destination and value.
struct Store {
    /// the unbraced body of an `if` or a loop: no chain starts with it
    alone: bool,
    start: usize,
    end: usize,
    indent: Text,
    dest: Text,
    value: Text,
}

fn text(t: &[char]) -> String {
    t.iter().collect()
}

/// The variable a destination writes as a whole (`D` in `D` or `*(s32 *)&D`); `None` for a member or element.
fn whole(dest: &[char]) -> Option<String> {
    let rx = re(&format!(r"^\s*(?:\*\s*\([^()]*\)\s*&\s*)?({IDENT})\s*$"));
    let hit = rx.search(dest, 0)?;
    Some(text(group(dest, &hit, 1)))
}

fn names(t: &[char], word: &str) -> bool {
    re(&format!(r"(?<![\w]){word}(?![\w])")).search(t, 0).is_some()
}

fn stores(source: &[char], clean: &[char], opening: usize, end: usize) -> Vec<Store> {
    let dest = format!(
        r"(?:\*\s*\(\s*{IDENT}(?:\s+{IDENT})*\s*\*\s*\)\s*&\s*{IDENT}|{IDENT}(?:\s*(?:->|\.)\s*{IDENT}|\s*\[\s*(?:0[xX][0-9a-fA-F]+|\d+)\s*\])*)"
    );
    let value = format!(r"(?:-?{IDENT}|-?(?:0[xX][0-9a-fA-F]+|\d+)[uUlL]*|-?\d+\.\d*[fF]?)");
    let rx = re_m(&format!(r"^([ \t]*)({dest})\s*=\s*({value})\s*;"));
    let mut out = vec![];
    for hit in finditer(&rx, clean, opening + 1, end) {
        let (s, e) = (hit[0].unwrap(), hit[1].unwrap());
        // only whitespace may follow on the line
        let rest: String = clean[e..end].iter().take_while(|&&c| c != '\n').collect();
        if !rest.trim().is_empty() {
            continue;
        }
        out.push(Store {
            alone: unbraced_body(clean, s),
            start: s,
            end: e,
            indent: group(source, &hit, 1).to_vec(),
            dest: group(source, &hit, 2).to_vec(),
            value: group(source, &hit, 3).to_vec(),
        });
    }
    out
}

/// Whether `dest` may join a chain holding `earlier`: not the same destination, not naming the value, and no
/// destination writes a variable the other one reads (`p = v; p->x = v;` would be unsequenced as a chain).
fn fits(dest: &[char], earlier: &[&Text], value_word: Option<&str>) -> bool {
    if value_word.map_or(false, |w| names(dest, w)) {
        return false;
    }
    let mine = whole(dest);
    earlier.iter().all(|other| {
        text(other).split_whitespace().collect::<String>() != text(dest).split_whitespace().collect::<String>()
            && mine.as_ref().map_or(true, |w| !names(other, w))
            && whole(other).map_or(true, |w| !names(dest, &w))
    })
}

/// Maximal runs (index ranges, length >= 2) of adjacent stores of the same value whose destinations may chain.
fn runs(source: &[char], all: &[Store]) -> Vec<(usize, usize)> {
    let mut out = vec![];
    let mut i = 0;
    while i < all.len() {
        let value = text(&all[i].value);
        let word = value.trim_start_matches('-').to_string();
        let ident = re(&format!(r"^{IDENT}$")).search(&cs(&word), 0).is_some();
        let w = if ident { Some(word.as_str()) } else { None };
        if all[i].alone || !fits(&all[i].dest, &[], w) {
            i += 1;
            continue;
        }
        let mut j = i + 1;
        while j < all.len()
            && text(&all[j].value) == value
            && source[all[j - 1].end..all[j].start].iter().all(|c| c.is_whitespace())
            && fits(&all[j].dest, &all[i..j].iter().map(|s| &s.dest).collect::<Vec<_>>(), w)
        {
            j += 1;
        }
        if j - i >= 2 {
            out.push((i, j));
        }
        i = j.max(i + 1);
    }
    out
}

/// The chained statement for stores `i..j`: the last destination outermost, so the first store happens first.
fn chain(all: &[Store], i: usize, j: usize, reverse: bool) -> (usize, usize, Text) {
    let mut dests: Vec<&Text> = all[i..j].iter().map(|s| &s.dest).collect();
    if !reverse {
        dests.reverse();
    }
    let mut t = all[i].indent.clone();
    for d in dests {
        t.extend_from_slice(d);
        t.extend(cs(" = "));
    }
    t.extend_from_slice(&all[i].value);
    t.push(';');
    (all[i].start, all[j - 1].end, t)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let body = &part.clean[part.opening..part.end];
    if re(r"\b(?:volatile|asm|__asm__)\b").search(body, 0).is_some() {
        return vec![];
    }
    let all = stores(source, &part.clean, part.opening, part.end);
    let found = runs(source, &all);
    if found.is_empty() {
        return vec![];
    }
    let mut out: Vec<(Text, Text)> = vec![];
    let mut push = |o: Text, out: &mut Vec<(Text, Text)>| {
        if o != source && !out.iter().any(|(_, t)| t == &o) {
            out.push((cs(FAMILY), o));
        }
    };
    if found.len() > 1 {
        let edits: Vec<_> = found.iter().map(|&(i, j)| chain(&all, i, j, false)).collect();
        push(edit(source, &edits), &mut out);
    }
    for &(i, j) in &found {
        push(edit(source, &[chain(&all, i, j, false)]), &mut out);
    }
    for &(i, j) in &found {
        push(edit(source, &[chain(&all, i, j, true)]), &mut out);
    }
    out.truncate(LIMIT);
    // a run of three or more may be one plain store and one chain (`a = 0; c = b = 0;`): each adjacent pair, both
    // orders, those whose destinations share a base first
    let base = |d: &Text| {
        let t = text(d);
        t.rsplit_once("->").map(|(b, _)| b).or_else(|| t.rsplit_once('.').map(|(b, _)| b)).unwrap_or("").to_string()
    };
    let mut pairs: Vec<usize> = found.iter().filter(|&&(i, j)| j - i >= 3).flat_map(|&(i, j)| i..j - 1).collect();
    pairs.sort_by_key(|&k| base(&all[k].dest).is_empty() || base(&all[k].dest) != base(&all[k + 1].dest));
    let most = out.len() + PAIR_LIMIT;
    for k in pairs {
        for reverse in [false, true] {
            push(edit(source, &[chain(&all, k, k + 2, reverse)]), &mut out);
        }
    }
    out.truncate(most);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "same_value_store_chain.variants" => {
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
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    const SETTER: &str = "extern s32 A;\nextern s32 B;\nextern s32 C;\nextern s32 D;\n\
void f(s32 arg0, s32 arg1) {\n    *(s32 *)&C = arg0;\n    A = arg0;\n    *(s32 *)&D = arg1;\n    B = arg1;\n}\n";

    #[test]
    fn chains_both_pairs_first_then_each() {
        let out = run(SETTER);
        assert!(out[0].contains("    A = *(s32 *)&C = arg0;\n    B = *(s32 *)&D = arg1;\n}"), "{}", out[0]);
        assert!(out[1].contains("    A = *(s32 *)&C = arg0;\n    *(s32 *)&D = arg1;\n    B = arg1;"));
        assert!(out[2].contains("    A = arg0;\n    B = *(s32 *)&D = arg1;"));
        assert!(out.iter().any(|t| t.contains("*(s32 *)&C = A = arg0;")));
        assert!(out.len() <= LIMIT);
    }

    #[test]
    fn plain_names_and_runs_of_three() {
        let out = run("void f(s32 v) {\n    a = v;\n    b.x = v;\n    c[2] = v;\n    d = 1;\n}\n");
        assert_eq!(out[0], "void f(s32 v) {\n    c[2] = b.x = a = v;\n    d = 1;\n}\n");
        let members = run("void f(s32 v) {\n    p->a = v;\n    p->b = v;\n}\n");
        assert_eq!(members[0], "void f(s32 v) {\n    p->b = p->a = v;\n}\n");
        let lit = run("void f(void) {\n    a = 0;\n    b = 0;\n}\n");
        assert_eq!(lit[0], "void f(void) {\n    b = a = 0;\n}\n");
    }

    #[test]
    fn a_run_of_three_also_chains_each_adjacent_pair() {
        let out = run("void f(s32 v) {\n    p->o->x = 0;\n    C.a = 0;\n    C.b = 0;\n}\n");
        assert!(out.iter().any(|t| t.contains("    p->o->x = 0;\n    C.b = C.a = 0;")), "{out:?}");
        assert!(out.iter().any(|t| t.contains("    C.a = p->o->x = 0;\n    C.b = 0;")));
    }

    #[test]
    fn declines_unsafe_shapes() {
        // different values, a destination naming the value, a pointer and its member, one destination twice, a call,
        // a non-adjacent pair, a volatile
        assert!(run("void f(s32 v, s32 w) {\n    a = v;\n    b = w;\n}\n").is_empty());
        assert!(run("void f(s32 v) {\n    p[v] = v;\n    v = v;\n}\n").is_empty());
        assert!(run("void f(s32 v) {\n    p = v;\n    p->b = v;\n}\n").is_empty());
        assert!(run("void f(s32 v) {\n    a = v;\n    a = v;\n}\n").is_empty());
        assert!(run("void f(s32 v) {\n    a = g(v);\n    b = g(v);\n}\n").is_empty());
        assert!(run("void f(s32 v) {\n    a = v;\n    g();\n    b = v;\n}\n").is_empty());
        assert!(run("void f(s32 v) {\n    volatile s32 x;\n    a = v;\n    b = v;\n}\n").is_empty());
    }

    #[test]
    fn an_unbraced_body_keeps_its_own_statement() {
        let src = "void f(s32 p, s32 *v) {\n    if (p)\n        v[0] = p;\n    v[1] = p;\n    v[2] = p;\n}\n";
        let out = run(src);
        assert!(!out.is_empty() && out.iter().all(|t| t.contains("        v[0] = p;\n")), "{out:?}");
    }
}
