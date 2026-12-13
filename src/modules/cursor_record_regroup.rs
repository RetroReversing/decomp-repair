//! Rust-only repair: the member stores of one record written through a cursor (`P->x = ..; ..; P++;`) put back
//! together, with the statements a search interleaved into them moved after the cursor's step, in the record's
//! declaration order, and (as a second child) with each record's first member stored through the cast cursor
//! (`*(s16 *)P = ..;`, as `first_member_plain_store` writes it).
//!
//! GCC 2.7.2's scheduler (sched.c `true_dependence`/`output_dependence`) lets a store marked "in struct"
//! (`MEM_IN_STRUCT_P`: a member access) through a varying pointer pass any access to a scalar global, but keeps
//! two stores through two varying pointers in order. A display-list builder that writes four vertices through a
//! global vertex cursor and a `gSPModifyVertex` command through the display-list cursor after each one therefore
//! shows each vertex's stores before its command in the target, in whatever order the scheduler likes inside the
//! vertex, while the cursor updates (scalar global stores) float. A statement-order hill climb on such a function
//! interleaves a command into the middle of a vertex and moves its fields around until the scheduler's tie-breaks
//! happen to come close; it then stalls, because the store that really decides where the global updates land is
//! the vertex's `x` (first member) spelt through the cast pointer, which is not in struct and keeps the later
//! global stores behind it. Each edit alone is no better (the regrouped vertex 2326 against the climbed 1121, the
//! cast alone 1121); together they are exact.
//!
//! Evidence: a 481-instruction N64 image blitter (SN64 GCC 2.7.2, `-G0 -mips3 -O2`), 1121 -> 0
//! (docs/learnings/function/vertex-record-regroup-and-first-member-cast.md in decompdecomp).
//!
//! Offered for a cursor `P` (a plain name declared as a pointer to a struct the source or header defines, stepped
//! by a `P++;` statement in the function) when a run of one-line statements in one block is the record's member
//! stores ended by `P++;` with other statements in between, or with the stores out of declaration order. The
//! statements moved after the step must not name `P`, assign a name the moved stores read, or call a function
//! (a macro defined in the text is read through its body); a moved store's value must not read memory. Children:
//! the runs regrouped in their own order, in declaration order, and each of those with the first-member stores of
//! every run of `P` written through the cast cursor.
use super::integer_repair_support::{view, IDENT};
use super::pattern_repairs::{close, finditer, group, re, span};
use super::{cs, RustRepairMeta};
use std::collections::BTreeSet;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "cursor_record_regroup",
    families: &["cursor_record_regroup"],
    needs: &["source", "name", "header"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "cursor_record_regroup";
const LIMIT: usize = 6;
const SCALAR: &str = r"(?:unsigned\s+(?:char|short|int|long)|signed\s+(?:char|short|int)|[su](?:8|16|32)|f32|char|short|int|long|float)";

type Text = Vec<char>;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// A struct's members in declaration order, each `(name, Some(scalar type))` or `(name, None)` for a pointer,
/// array or anything else.
type Members = Vec<(String, Option<String>)>;

/// Every struct the text defines, by the names a pointer type can use (`Name`, `struct Tag`), with its members.
fn structs(text: &[char]) -> Vec<(String, Members)> {
    let mut out = vec![];
    let opening = re(&format!(r"\b(typedef\s+)?struct(?:\s+({IDENT}))?\s*\{{"));
    let after = re(&format!(r"\s*({IDENT})\s*;"));
    let scalar = re(&format!(r"^\s*(?:volatile\s+|const\s+)*({SCALAR})\s*$"));
    let ident = re(IDENT);
    for m in finditer(&opening, text, 0, text.len()) {
        let brace = span(&m, 0).1 - 1;
        let Some(end) = close(text, brace, '{', '}') else { continue };
        let inner = &text[brace + 1..end - 1];
        if inner.contains(&'{') || inner.contains(&'(') {
            continue;
        }
        let mut members: Members = vec![];
        let mut ok = true;
        for decl in st(inner).split(';') {
            let decl = decl.trim();
            if decl.is_empty() {
                continue;
            }
            let pieces: Vec<&str> = decl.split(',').collect();
            // the first piece holds the type and the first declarator
            let first: Text = cs(pieces[0]);
            let names = finditer(&ident, &first, 0, first.len());
            let Some(last) = names.iter().rev().find(|n| {
                // the declarator's name: the last identifier not inside brackets
                let (s, _) = span(n, 0);
                first[..s].iter().filter(|&&c| c == '[').count() == first[..s].iter().filter(|&&c| c == ']').count()
            }) else {
                ok = false;
                break;
            };
            let (ns, ne) = span(last, 0);
            let kind = st(&first[..ns]);
            let kind_ok = scalar.search(&cs(&kind), 0).map(|k| st(group(&cs(&kind), &k, 1)).split_whitespace().collect::<Vec<_>>().join(" "));
            for (i, piece) in pieces.iter().enumerate() {
                let declarator: Text = if i == 0 { first[ns..].to_vec() } else { cs(piece.trim()) };
                let plain = i == 0 && first[ne..].iter().all(|c| c.is_whitespace());
                let name = if i == 0 {
                    st(&first[ns..ne])
                } else {
                    let Some(n) = ident.search(&declarator, 0) else {
                        ok = false;
                        break;
                    };
                    st(group(&declarator, &n, 0))
                };
                let simple = if i == 0 { plain } else { st(&declarator).trim() == name };
                let kind = if simple && !kind.contains('*') { kind_ok.clone() } else { None };
                members.push((name, kind));
            }
            if !ok {
                break;
            }
        }
        if !ok || members.is_empty() {
            continue;
        }
        if m[4].is_some() {
            out.push((format!("struct {}", st(group(text, &m, 2))), members.clone()));
        }
        if m[2].is_some() {
            if let Some(name) = after.match_at(text, end) {
                out.push((st(group(text, &name, 1)), members));
            }
        }
    }
    out
}

/// The struct type each plain pointer name is declared with; the last declaration wins, so a local shadows a global.
fn pointers(text: &[char], kinds: &[(String, Members)]) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = vec![];
    let decl = re(&format!(r"(?<![\w])((?:struct\s+)?{IDENT})\s*\*\s*({IDENT})\s*(?=[;,=)\[])"));
    for m in finditer(&decl, text, 0, text.len()) {
        let kind: String = st(group(text, &m, 1)).split_whitespace().collect::<Vec<_>>().join(" ");
        let name = st(group(text, &m, 2));
        out.retain(|(n, _)| *n != name);
        if kinds.iter().any(|(k, _)| *k == kind) {
            out.push((name, kind));
        }
    }
    out
}

/// `NAME -> body` for every `#define NAME(` (function-like) in the text, continued lines joined.
fn macros(text: &[char]) -> Vec<(String, String)> {
    let mut out = vec![];
    let define = re(&format!(r"#[ \t]*define[ \t]+({IDENT})\("));
    for m in finditer(&define, text, 0, text.len()) {
        let (_, me) = span(&m, 0);
        let mut end = me;
        while end < text.len() {
            if text[end] == '\n' && (end == 0 || text[end - 1] != '\\') {
                break;
            }
            end += 1;
        }
        out.push((st(group(text, &m, 1)), st(&text[me..end])));
    }
    out
}

fn has_word(text: &str, word: &str) -> bool {
    let chars: Text = cs(text);
    let w: Text = cs(word);
    if w.is_empty() || chars.len() < w.len() {
        return false;
    }
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    (0..=chars.len() - w.len()).any(|i| {
        chars[i..i + w.len()] == w[..]
            && (i == 0 || !is_word(chars[i - 1]))
            && (i + w.len() == chars.len() || !is_word(chars[i + w.len()]))
    })
}

/// Names a statement assigns (`a = `, `a += `, `a++`, `++a`).
fn written(text: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let t = cs(text);
    let assign = re(&format!(r"({IDENT})\s*(?:<<|>>|[-+*/%&|^])?=(?!=)"));
    let post = re(&format!(r"({IDENT})\s*(?:\+\+|--)"));
    let pre = re(&format!(r"(?:\+\+|--)\s*({IDENT})"));
    for r in [&assign, &post, &pre] {
        for m in finditer(r, &t, 0, t.len()) {
            out.insert(st(group(&t, &m, 1)));
        }
    }
    out
}

/// The identifiers a statement calls (`name(`), keywords and casts aside.
fn called(text: &str) -> Vec<String> {
    let t = cs(text);
    let call = re(&format!(r"({IDENT})\s*\("));
    finditer(&call, &t, 0, t.len())
        .iter()
        .map(|m| st(group(&t, m, 1)))
        .filter(|n| !matches!(n.as_str(), "sizeof" | "if" | "while" | "for" | "switch" | "return"))
        .collect()
}

/// Whether an expression reads memory: a member access, an index, or a unary `*`.
fn reads_memory(text: &str) -> bool {
    if text.contains("->") || text.contains('[') {
        return true;
    }
    let t: Text = cs(text);
    for (i, &c) in t.iter().enumerate() {
        if c != '*' {
            continue;
        }
        let prev = t[..i].iter().rev().find(|c| !c.is_whitespace());
        match prev {
            None => return true,
            Some(p) if "=(,+-*/%&|^!~<>?:".contains(*p) => return true,
            _ => {}
        }
    }
    false
}

#[derive(Clone)]
struct Line {
    start: usize,
    end: usize, // past the newline (or the text's end)
    text: String,
}

enum Kind {
    Store(usize, usize), // member index, value start in the trimmed line
    Step,
    Other,
    Barrier,
}

struct Run {
    lines: Vec<usize>, // indices into the line table, first store to the step
    stores: Vec<(usize, usize)>, // (line index, member index), in order
    others: Vec<usize>,
    step: usize,
}

fn classify(line: &str, pointer: &str, members: &Members) -> Kind {
    let t = line.trim();
    if t.is_empty() {
        return Kind::Other;
    }
    if t.contains('{') || t.contains('}') || !t.ends_with(';') || t.starts_with('#') || t.ends_with(":;") {
        return Kind::Barrier;
    }
    let tc = cs(t);
    let control = re(r"^(?:return|break|continue|goto|if|else|while|for|do|switch|case|default)\b");
    if control.search(&tc, 0).is_some() {
        return Kind::Barrier;
    }
    let step = re(&format!(r"^(?:{pointer}\s*\+\+|\+\+\s*{pointer}|{pointer}\s*\+=\s*1)\s*;$"));
    if step.search(&tc, 0).is_some() {
        return Kind::Step;
    }
    let member = re(&format!(r"^{pointer}\s*->\s*({IDENT})\s*=(?!=)"));
    if let Some(m) = member.search(&tc, 0) {
        let field = st(group(&tc, &m, 1));
        if let Some(i) = members.iter().position(|(n, _)| *n == field) {
            return Kind::Store(i, span(&m, 0).1);
        }
        return Kind::Barrier;
    }
    let cast = re(&format!(r"^\*\s*\(\s*{SCALAR}\s*\*\s*\)\s*{pointer}\s*=(?!=)"));
    if let Some(m) = cast.search(&tc, 0) {
        return Kind::Store(0, span(&m, 0).1);
    }
    Kind::Other
}

/// The record runs of `pointer` in the function body's lines; `None` entries are runs that may not move.
fn runs(lines: &[Line], pointer: &str, members: &Members, defined: &[(String, String)]) -> Vec<Run> {
    let mut out = vec![];
    let mut current: Option<Run> = None;
    for (i, line) in lines.iter().enumerate() {
        match classify(&line.text, pointer, members) {
            Kind::Store(m, _) => {
                let run = current.get_or_insert(Run { lines: vec![], stores: vec![], others: vec![], step: 0 });
                run.lines.push(i);
                run.stores.push((i, m));
            }
            Kind::Step => {
                if let Some(mut run) = current.take() {
                    run.lines.push(i);
                    run.step = i;
                    out.push(run);
                }
            }
            Kind::Other => {
                if let Some(run) = current.as_mut() {
                    let text = line.text.trim();
                    if has_word(text, pointer) {
                        current = None;
                        continue;
                    }
                    run.lines.push(i);
                    run.others.push(i);
                }
            }
            Kind::Barrier => current = None,
        }
    }
    // the moves must keep the program: what moves after the step neither names the cursor nor changes what the
    // stores read, and calls nothing but macros whose bodies leave the cursor alone
    out.retain(|run| {
        let Some(first_other) = run.others.first() else { return true };
        let mut writes = BTreeSet::new();
        for &o in &run.others {
            let text = lines[o].text.trim();
            for name in called(text) {
                match defined.iter().find(|(n, _)| *n == name) {
                    Some((_, body)) if !has_word(body, pointer) => {}
                    _ => return false,
                }
            }
            writes.extend(written(text));
        }
        run.stores.iter().filter(|(l, _)| l > first_other).all(|&(l, _)| {
            let text = lines[l].text.trim();
            let value = text.split_once('=').map(|(_, v)| v).unwrap_or("");
            !reads_memory(value) && called(value).is_empty() && !writes.iter().any(|w| has_word(value, w))
        })
    });
    out
}

/// The function with each run of `pointer` rewritten (`sorted`: stores in declaration order; `cast`: the first
/// member's stores through the cast cursor).
fn rewrite(source: &[char], lines: &[Line], runs: &[Run], pointer: &str, members: &Members, sorted: bool, cast: bool) -> Text {
    let first_type = members.first().and_then(|(_, k)| k.clone());
    let store_text = |l: usize, m: usize| -> String {
        let text = &lines[l].text;
        if !(cast && m == 0) {
            return text.clone();
        }
        let Some(kind) = &first_type else { return text.clone() };
        let indent: String = text.chars().take_while(|c| c.is_whitespace()).collect();
        let body = text.trim_start();
        let tc = cs(body);
        let member = re(&format!(r"^{pointer}\s*->\s*{IDENT}\s*="));
        match member.search(&tc, 0) {
            Some(mm) => format!("{indent}*({kind} *){pointer} ={}", st(&tc[span(&mm, 0).1..])),
            None => text.clone(),
        }
    };
    let mut out: Text = vec![];
    let mut at = 0;
    for run in runs {
        let first = lines[run.lines[0]].start;
        let last = lines[run.step].end;
        out.extend_from_slice(&source[at..first]);
        let mut stores = run.stores.clone();
        let repeated = stores.iter().map(|&(_, m)| m).collect::<BTreeSet<_>>().len() != stores.len();
        if sorted && !repeated {
            stores.sort_by_key(|&(_, m)| m);
        }
        let mut pieces: Vec<String> = stores.iter().map(|&(l, m)| store_text(l, m)).collect();
        pieces.push(lines[run.step].text.clone());
        pieces.extend(run.others.iter().map(|&o| lines[o].text.clone()));
        let joined = pieces.join("\n");
        out.extend(joined.chars());
        // keep what ended the step's line (a newline, or nothing at the text's end)
        let tail_start = lines[run.step].start + lines[run.step].text.chars().count();
        out.extend_from_slice(&source[tail_start..last]);
        at = last;
    }
    out.extend_from_slice(&source[at..]);
    out
}

/// `variants(source, name, header)`: `[(family, new_source)]`, at most `LIMIT`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let mut context = header.to_vec();
    context.push('\n');
    context.extend_from_slice(clean);
    let kinds = structs(&context);
    if kinds.is_empty() {
        return vec![];
    }
    let mut defined = macros(header);
    defined.extend(macros(source));
    // the body's lines, read in the comment-free copy, written back from the source
    let (lo, hi) = (part.opening + 1, part.end.saturating_sub(1));
    let mut lines: Vec<Line> = vec![];
    let mut s = lo;
    while s < hi {
        let mut e = s;
        while e < hi && clean[e] != '\n' {
            e += 1;
        }
        let end = if e < hi { e + 1 } else { e };
        if source[s..e] == clean[s..e] {
            lines.push(Line { start: s, end, text: st(&source[s..e]) });
        } else {
            // a line with a comment is a barrier: the text the source keeps is not the statement alone
            lines.push(Line { start: s, end, text: "{".to_string() });
        }
        s = end;
    }
    let body = st(&clean[lo..hi]);
    let mut out: Vec<(Text, Text)> = vec![];
    for (pointer, kind) in pointers(&context, &kinds) {
        if !has_word(&body, &pointer) {
            continue;
        }
        let Some((_, members)) = kinds.iter().rev().find(|(k, _)| *k == kind) else { continue };
        let found = runs(&lines, &pointer, members, &defined);
        if found.is_empty() {
            continue;
        }
        for sorted in [false, true] {
            let plain = rewrite(source, &lines, &found, &pointer, members, sorted, false);
            if plain.as_slice() == source {
                continue;
            }
            for cast in [false, true] {
                let candidate = if cast { rewrite(source, &lines, &found, &pointer, members, sorted, true) } else { plain.clone() };
                if candidate.as_slice() != source && !out.iter().any(|(_, t)| *t == candidate) {
                    out.push((cs(FAMILY), candidate));
                }
                if out.len() >= LIMIT {
                    return out;
                }
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "cursor_record_regroup.variants" => {
            let [source, fname, header] = a else { return None };
            Some(list(&variants(&text(source), &text(fname), &text(header)), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str, header: &str) -> Vec<String> {
        variants(&cs(src), &cs("f"), &cs(header)).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    const HEADER: &str = "typedef struct { s16 x, y, z; u16 flag; s16 s, t; u16 rg, ba; } V;\ntypedef struct { u32 w0; u32 w1; } G;\nextern V *cur;\nextern G *dl;\n#define CMD(pkt, v) { G *_g = (pkt); _g->w0 = 0xB2; _g->w1 = (v); }\n";

    #[test]
    fn regroups_a_vertex_split_by_a_command_and_casts_its_first_member() {
        // the climbed order: a command in the middle of the second vertex, its fields out of order
        let src = "void f(s32 a, s32 b, s32 k) {\n    *(s16 *)cur = a;\n    cur->y = b;\n    cur++;\n    CMD(dl++, k++);\n    cur->x = a;\n    cur->rg = 1;\n    cur->y = b;\n    CMD(dl++, k++);\n    cur->z = -5;\n    cur++;\n}\n";
        let got = run(src, HEADER);
        assert_eq!(got.len(), 4, "{got:#?}");
        assert_eq!(
            got[0],
            "void f(s32 a, s32 b, s32 k) {\n    *(s16 *)cur = a;\n    cur->y = b;\n    cur++;\n    CMD(dl++, k++);\n    cur->x = a;\n    cur->rg = 1;\n    cur->y = b;\n    cur->z = -5;\n    cur++;\n    CMD(dl++, k++);\n}\n"
        );
        // declaration order, and the first member through the cast cursor in every record
        assert_eq!(
            got[3],
            "void f(s32 a, s32 b, s32 k) {\n    *(s16 *)cur = a;\n    cur->y = b;\n    cur++;\n    CMD(dl++, k++);\n    *(s16 *)cur = a;\n    cur->y = b;\n    cur->z = -5;\n    cur->rg = 1;\n    cur++;\n    CMD(dl++, k++);\n}\n"
        );
    }

    #[test]
    fn sorts_a_record_whose_fields_are_out_of_order() {
        let src = "void f(s32 a) {\n    cur->y = a;\n    cur->x = a;\n    cur++;\n}\n";
        let got = run(src, HEADER);
        assert_eq!(got[0], "void f(s32 a) {\n    cur->x = a;\n    cur->y = a;\n    cur++;\n}\n");
        assert_eq!(got[1], "void f(s32 a) {\n    *(s16 *)cur = a;\n    cur->y = a;\n    cur++;\n}\n");
    }

    #[test]
    fn keeps_moves_that_would_change_the_program() {
        // the statement in between changes what a later store reads
        assert!(run("void f(s32 a, s32 k) {\n    cur->x = a;\n    k++;\n    cur->y = k;\n    cur++;\n}\n", HEADER).is_empty());
        // a real call may read the record
        assert!(run("void f(s32 a) {\n    cur->x = a;\n    g(a);\n    cur->y = a;\n    cur++;\n}\n", HEADER).is_empty());
        // a moved store that reads memory
        assert!(run("void f(s32 *p) {\n    cur->x = 1;\n    CMD(dl++, 2);\n    cur->y = *p;\n    cur++;\n}\n", HEADER).is_empty());
        // the statement in between names the cursor
        assert!(run("void f(s32 a) {\n    cur->x = a;\n    dl->w1 = (u32)cur;\n    cur->y = a;\n    cur++;\n}\n", HEADER).is_empty());
        // nothing to do: already grouped and in order
        assert!(run("void f(s32 a) {\n    cur->x = a;\n    cur->y = a;\n    cur++;\n    CMD(dl++, a);\n}\n", HEADER).is_empty());
        // a block boundary inside the run
        assert!(run("void f(s32 a) {\n    cur->y = a;\n    if (a) {\n    cur->x = a;\n    cur++;\n    }\n}\n", HEADER).is_empty());
    }
}
