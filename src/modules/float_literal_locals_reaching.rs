//! Rust-only repair: every float local that only carries literals, written as the literal at each read, all in one child.
//!
//! ```text
//! a = 2.0f; b = 11.0f; c = b;                 p->x = 2.0f;
//! p->x = a; p->y = c;                   ->    p->y = 11.0f;
//! step();                                     step();
//! a = -0.5f; p->z = a;                        p->z = -0.5f;
//! ```
//!
//! A search keeps pool constants in locals set at the top of each block, one local holding several in turn. Each literal's
//! load belongs to the statement that uses it, so the first scheduler meets the loads in another order, and loop.c gives a
//! literal of the loop a pseudo of its own. One local at a time improves nothing: the order of all the loads is what differs.
//! `float_literal_local_inline` takes a local with a single literal on every path, `block_float_literal_inline` one block.
//!
//! Faithfulness: each read gets the value of the one set that reaches it. That is the last set before it whose block still
//! holds the read; the local stays when another set stands between them in a block already closed, when a loop that holds the
//! read but not the set writes the local, or when a label or a `case` lies between. A copy (`c = a`) is followed to its own
//! set; any other value moves only into a read in the very next statement. The local must be set by whole statements only and
//! never have its address taken.
//!
//! Cases: two N64 functions (SN GCC 2.8.1 -O2): an object's launch vector and a trail emitter with a counted loop.
//!
//! Rule capability considered: `inline_reads` needs a local set once, and which literal a read gets depends on the set that
//! reaches it across arms and loops, which no site can say.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, slice};
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "float_literal_locals_reaching",
    families: &["float_literal_locals_reaching"],
    needs: &["source", "name"],
    order: 93,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "float_literal_locals_reaching";
const PASSES: usize = 8; // copies of copies

type Text = Vec<char>;
type Span = (usize, usize);

fn text(x: &[char]) -> String {
    x.iter().collect()
}

struct Block {
    open: usize,
    close: usize,
    looping: bool,
    /// `do { .. } while (0);` or a bare `{ .. }`: its statements run once, in order
    fence: bool,
}

fn blocks(clean: &[char], from: usize, to: usize) -> Vec<Block> {
    let (mut out, mut open): (Vec<Block>, Vec<usize>) = (vec![], vec![]);
    let head = re(r"(?:\b(?P<l>for|while|do)\b[^{};]*|\bfor\s*\([^{}]*)\Z");
    let once = re(r"^\}\s*while\s*\(\s*0\s*\)\s*;");
    for i in from..to {
        if clean[i] == '{' {
            open.push(i);
        } else if clean[i] == '}' {
            let Some(o) = open.pop() else { continue };
            let start = o.saturating_sub(200).max(from);
            let looping = head.search(slice(clean, start, o), 0).is_some();
            let bare = o > from && clean[from..o].iter().rev().find(|c| !c.is_whitespace()).is_none_or(|c| matches!(c, ';' | '{' | '}'));
            let fence = bare || looping && once.search(slice(clean, i, (i + 60).min(clean.len())), 0).is_some();
            out.push(Block { open: o, close: i, looping: looping && !fence, fence });
        }
    }
    out
}

struct Set {
    /// the whole statement with its line
    span: Span,
    /// where its value ends: a read before this is not reached by it
    done: usize,
    value: Text,
}

struct Local {
    double: bool,
    sets: Vec<Set>,
    reads: Vec<Span>,
    decl: Option<Span>,
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    build(source, name).map(|c| vec![(cs(FAMILY), c)]).unwrap_or_default()
}

fn build(source: &[char], name: &[char]) -> Option<Text> {
    let part = view(source, name)?;
    let clean = &part.clean;
    let (start, end) = (part.opening + 1, part.end.min(clean.len()));
    let all = |rx: &str| finditer(&re(rx), clean, start, end);
    let nest = blocks(clean, start, end);
    let mut locals: BTreeMap<String, Local> = BTreeMap::new();
    let mut twice = BTreeSet::new();
    // each declaration line of plain names, with what stands before them: rewritten without the names that go
    let mut lists: Vec<(Span, Text, Vec<String>)> = vec![];
    for m in all(&format!(r"(?m)^(?P<h>[ \t]*(?P<t>f32|f64|float|double) )(?P<n>{IDENT}(?:, ?{IDENT})*);[ \t]*\n")) {
        let span = (m[0]?, m[1]?);
        let double = matches!(text(group(clean, &m, 2)).as_str(), "f64" | "double");
        let names: Vec<String> = text(group(clean, &m, 3)).split(',').map(|n| n.trim().to_string()).collect();
        for n in &names {
            if locals.insert(n.clone(), Local { double, sets: vec![], reads: vec![], decl: Some(span) }).is_some() {
                twice.insert(n.clone());
            }
        }
        lists.push((span, group(clean, &m, 1).to_vec(), names));
    }
    for m in all(&format!(r"(?m)^[ \t]*(?P<t>f32|f64|float|double) (?P<n>{IDENT}) = (?P<v>[^;{{}}]+);[ \t]*\n")) {
        let n = text(group(clean, &m, 2));
        let span = (m[0]?, m[1]?);
        let local = Local { double: matches!(text(group(clean, &m, 1)).as_str(), "f64" | "double"), sets: vec![Set { span, done: m[7]?, value: group(clean, &m, 3).to_vec() }], reads: vec![], decl: None };
        if locals.insert(n.clone(), local).is_some() {
            twice.insert(n);
        }
    }
    locals.retain(|n, _| !twice.contains(n));
    let names: Vec<String> = locals.keys().cloned().collect();
    for n in names {
        // a statement of its own: right after another one, never the body of an unbraced `if` nor part of a `for (..)`
        let mut whole = all(&format!(r"(?<![\w.>]){n} = (?P<v>[^;{{}}=]+);"));
        whole.retain(|m| {
            let from = m[0].unwrap();
            let before = slice(clean, start - 1, from);
            let depth = |c: char| before.iter().filter(|&&x| x == c).count();
            before.iter().rev().find(|c| !c.is_whitespace()).is_some_and(|c| matches!(c, ';' | '{' | '}')) && depth('(') == depth(')')
        });
        let writes = all(&format!(r"(?<![\w.>]){n}\s*(?:(?:[-+*/%&|^]|<<|>>)?=(?!=)|\+\+|--)|(?:\+\+|--|(?<!&)&)\s*{n}\b"));
        let mut sets = vec![];
        for m in &whole {
            // with its line when it has one to itself
            let (from, to) = (m[0]?, m[1]?);
            let line = from - slice(clean, start, from).iter().rev().take_while(|c| matches!(c, ' ' | '\t')).count();
            let after = to + slice(clean, to, end).iter().take_while(|c| matches!(c, ' ' | '\t')).count();
            let alone = line > 0 && clean[line - 1] == '\n' && clean.get(after) == Some(&'\n');
            sets.push(Set { span: if alone { (line, after + 1) } else { (from, after.min(to + 1)) }, done: m[3]?, value: group(clean, m, 1).to_vec() });
        }
        let initialised = locals[&n].sets.len();
        if whole.len() + initialised != writes.len() {
            locals.remove(&n);
            continue;
        }
        let local = locals.get_mut(&n)?;
        local.sets.extend(sets);
        local.sets.sort_by_key(|s| s.span.0);
        let own: Vec<usize> = writes.iter().filter_map(|m| m[0]).collect();
        local.reads = all(&format!(r"(?<![\w.>]){n}\b")).iter().filter_map(|m| Some((m[0]?, m[1]?))).filter(|r| !own.contains(&r.0) && local.decl.is_none_or(|d| r.0 < d.0 || d.1 <= r.0)).collect();
    }
    let label = re(r"(?m)^[ \t]*(?:case\b[^;{}\n]*|default[ \t]*|[A-Za-z_]\w*):(?!:)");
    // which set reaches each read of a local, or nothing when one of them is not plain
    let reached = |local: &Local| -> Option<Vec<usize>> {
        local
            .reads
            .iter()
            .map(|&(at, _)| {
                let before: Vec<usize> = (0..local.sets.len()).filter(|&k| local.sets[k].done <= at).collect();
                // the set's block still holds the read, a fence's end aside
                let holds = |k: usize| nest.iter().all(|b| !(b.open < local.sets[k].span.0 && local.sets[k].span.0 < b.close) || b.fence || at < b.close);
                let k = *before.iter().rev().find(|&&k| holds(k))?;
                let from = local.sets[k].span.1;
                let closed_between = before.iter().any(|&j| j > k);
                let looped = nest.iter().any(|b| b.looping && from <= b.open && b.open < at && at < b.close && local.sets.iter().any(|s| b.open < s.span.0 && s.span.0 < b.close));
                // a loop's own test runs again after its body
                let head = nest.iter().any(|b| b.looping && at < b.open && !slice(clean, at, b.open).iter().any(|c| *c == '}') && re(r"\b(?:for|while)\s*\(").search(slice(clean, from.min(at), at), 0).is_some() && local.sets.iter().any(|s| b.open < s.span.0 && s.span.0 < b.close));
                let labelled = from < at && label.search(slice(clean, from, at), 0).is_some();
                (!closed_between && !looped && !head && !labelled).then_some(k)
            })
            .collect()
    };
    let literal = |t: &[char], double: bool| {
        let body = text(t).trim().to_string();
        let suffix = if double { "" } else { "[fF]" };
        re(&format!(r"^(?:\(-(?:\d+\.\d*|\.\d+)(?:[eE][-+]?\d+)?{suffix}\)|-?(?:\d+\.\d*|\.\d+)(?:[eE][-+]?\d+)?{suffix})$")).search(&cs(&body), 0).is_some().then_some(body)
    };
    let mut reaching: BTreeMap<String, Vec<usize>> = locals.iter().filter_map(|(n, l)| Some((n.clone(), reached(l)?))).collect();
    let mut values: BTreeMap<(String, usize), String> = BTreeMap::new();
    for _ in 0..PASSES {
        let mut more = false;
        for (n, l) in locals.iter().filter(|(n, _)| reaching.contains_key(*n)) {
            for (k, set) in l.sets.iter().enumerate() {
                if values.contains_key(&(n.clone(), k)) {
                    continue;
                }
                let found = literal(&set.value, l.double).or_else(|| {
                    let other = text(&set.value).trim().to_string();
                    let o = locals.get(&other).filter(|o| o.double == l.double)?;
                    let r = o.reads.iter().position(|r| set.span.0 <= r.0 && r.0 < set.done)?;
                    values.get(&(other.clone(), reaching.get(&other)?[r])).cloned()
                });
                if let Some(v) = found {
                    values.insert((n.clone(), k), v);
                    more = true;
                }
            }
        }
        if !more {
            break;
        }
    }
    // any other value only moves into the one read of the next statement
    let next = |n: &str, l: &Local, k: usize| {
        let reads: Vec<usize> = (0..l.reads.len()).filter(|&r| reaching[n][r] == k).collect();
        let set = &l.sets[k];
        let simple = re(r"^[\w.>\-\s()*\[\]]+$").search(&set.value, 0).is_some() && !re(r"\w\s*\(").search(&set.value, 0).is_some() && !set.value.contains(&'\n');
        // and never across a call that might change what it reads: the reader calls nothing, or is one call taking it
        let quiet = |r: usize| {
            let stop = l.reads[r].0 + slice(clean, l.reads[r].0, end).iter().take_while(|&&c| !matches!(c, ';' | '{' | '}')).count();
            let statement = slice(clean, set.span.1, stop);
            let calls = finditer(&re(r"\w\s*\("), statement, 0, statement.len()).len();
            calls == 0 || (calls == 1 && re(&format!(r"^\s*{IDENT}\s*\(")).search(statement, 0).is_some())
        };
        reads.is_empty() || (reads.len() == 1 && simple && quiet(reads[0]) && !slice(clean, set.span.1, l.reads[reads[0]].0).iter().any(|c| matches!(c, ';' | '{' | '}')))
    };
    let mut dropped: BTreeSet<String> = BTreeSet::new();
    loop {
        let bad: Vec<String> = locals
            .iter()
            .filter(|(n, _)| reaching.contains_key(*n) && !dropped.contains(*n))
            .filter(|(n, l)| {
                let has = |k: usize| values.contains_key(&((*n).clone(), k));
                l.reads.is_empty() || !(0..l.sets.len()).any(has) || !(0..l.sets.len()).all(|k| has(k) || next(n, l, k))
            })
            .map(|(n, _)| n.clone())
            .collect();
        if bad.is_empty() {
            break;
        }
        dropped.extend(bad);
    }
    reaching.retain(|n, _| !dropped.contains(n));
    if reaching.is_empty() {
        return None;
    }
    let mut edits: Vec<(usize, usize, Text)> = vec![];
    for (n, to) in &reaching {
        let l = &locals[n];
        for (r, &k) in to.iter().enumerate() {
            let (a, b) = l.reads[r];
            // a read inside a set that goes away has gone with it
            let gone = |m: &String| locals[m].sets.iter().any(|s| s.span.0 <= a && a < s.span.1);
            if reaching.keys().any(gone) {
                continue;
            }
            let v = values.get(&(n.clone(), k)).cloned().unwrap_or_else(|| format!("({})", text(&l.sets[k].value).trim()));
            edits.push((a, b, cs(&v)));
        }
        edits.extend(l.sets.iter().map(|s| (s.span.0, s.span.1, vec![])));
    }
    for (span, head, names) in &lists {
        let left: Vec<&str> = names.iter().filter(|n| !reaching.contains_key(*n)).map(|n| n.as_str()).collect();
        if left.len() < names.len() {
            let line = if left.is_empty() { String::new() } else { format!("{}{};\n", text(head), left.join(", ")) };
            edits.push((span.0, span.1, cs(&line)));
        }
    }
    edits.sort_by_key(|e| (e.0, e.1));
    if edits.windows(2).any(|w| w[1].0 < w[0].1) {
        return None;
    }
    Some(edit(source, &edits))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text as arg, tuple};
    let [source, function] = a else {
        return None;
    };
    match name {
        "float_literal_locals_reaching.variants" => Some(list(&variants(&arg(source), &arg(function)), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn child(body: &str) -> Option<String> {
        let source = format!("void f(P *p) {{\n    f32 a;\n    f32 b;\n    f32 c;\n    s32 i;\n\n{body}}}\n");
        variants(&cs(&source), &cs("f")).first().map(|c| c.1.iter().collect())
    }

    #[test]
    fn each_read_gets_the_literal_that_reaches_it() {
        let c = child("    a = 2.0f;\n    b = 11.0f;\n    c = b;\n    p->x = a;\n    p->y = c;\n    step();\n    a = -0.5f;\n    p->z = a;\n").unwrap();
        assert_eq!(c, "void f(P *p) {\n    s32 i;\n\n    p->x = 2.0f;\n    p->y = 11.0f;\n    step();\n    p->z = -0.5f;\n}\n");
    }

    #[test]
    fn into_a_loop_that_never_sets_it_and_per_arm() {
        let c = child("    if (p->m == 1) {\n        a = 75.0f;\n        for (i = 0; i < 4; i++) {\n            g(a);\n        }\n        return;\n    }\n    a = p->x;\n    p->y = a;\n    a = 50.0f;\n    g(a);\n").unwrap();
        assert!(c.contains("g(75.0f);") && c.contains("p->y = (p->x);\n    g(50.0f);") && !c.contains("f32 a;"), "{c}");
    }

    #[test]
    fn declarations_and_sets_that_share_a_line() {
        let source = "void f(P *p) {\n    f32 a, b, c;\n\n    step(); a = p->x; p->y = a;\n    b = 2.0f;\n    a = 3.0f;\n    c = g(1);\n    h(a, b, c, c);\n}\n";
        let out: String = variants(&cs(source), &cs("f"))[0].1.iter().collect();
        assert_eq!(out, "void f(P *p) {\n    f32 c;\n\n    step(); p->y = (p->x);\n    c = g(1);\n    h(3.0f, 2.0f, c, c);\n}\n");
        // the copied field may change in the call beside its read
        assert!(child("    a = 1.0f;\n    g(a);\n    a = p->x;\n    p->y = g(p) + a;\n").is_none());
    }

    #[test]
    fn a_set_in_a_bare_block_reaches_what_follows_it() {
        let c = child("    { a = 2.0f; }\n    p->x = a;\n").unwrap();
        assert!(c.contains("p->x = 2.0f;") && !c.contains("f32 a;"), "{c}");
        assert!(child("    if (p->m) { a = 2.0f; }\n    p->x = a;\n").is_none());
    }

    #[test]
    fn nothing_where_two_sets_may_reach_the_read() {
        assert!(child("    a = 1.0f;\n    if (p->m) {\n        a = 2.0f;\n    }\n    g(a);\n").is_none());
        assert!(child("    a = 1.0f;\n    for (i = 0; i < 4; i++) {\n        g(a);\n        a = 2.0f;\n    }\n").is_none());
        assert!(child("    a = 1.0f;\n    if (p->m) {\n        goto out;\n    }\n    a = 2.0f;\nout:\n    g(a);\n").is_none());
        assert!(child("    a = 1.0f;\n    if (p->m)\n        a = 2.0f;\n    g(a);\n").is_none());
        assert!(child("    a = 1.0f;\n    g(a);\n    a += p->x;\n    g(a);\n").is_none());
    }
}
