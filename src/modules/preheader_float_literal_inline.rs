//! Float constants m2c named after the registers the compiler hoisted them into, written back as literals inside the
//! loop that reads them:
//!
//! ```c
//! b = 10.0f;            // m2c: the preheader's `lwc1 $f23` / `lwc1 $f24`
//! t2 = 0.2f;
//! do { ... e = b - s * 20.0f; ... y -= v.y * t2; ... } while (...);
//! ```
//!
//! is `e = 10.0f - s * 20.0f; ... y -= v.y * 0.2f;`. As assignments above the loop the two loads come first, in the
//! order written; as literals in the body they are loop.c's movables, hoisted in the order the body first uses them, so
//! a constant the compiler makes itself in the body (the 2^31 of a float-to-unsigned conversion) can go ahead of them.
//! The order of those loads is also the order of the overlay's literal pool, so a wrong order costs every pool row, not
//! only the registers: a 1003-instruction SN GCC 2.8.1 ring effect was exact once both of its preheader constants were
//! written in the loop, and neither alone moved it (both are offered as one child).
//!
//! A candidate is an `f32`/`float` local assigned from a float literal as a statement before a `do`/`while`/`for`
//! whose body holds every read of it (none between the assignment and the loop, never address-taken). A local m2c gave
//! several loops (`radius = 15.0f;` before each) is a candidate for every one of them, when each of its assignments is.
//!
//! A held zero stored to two members in a row (`v.z = zero; v.x = zero;`) is the chain `v.x = v.z = 0.0f;`: two plain
//! zero stores are word stores of `$zero` in GCC, and the local was only m2c's name for the `mtc1` the chain makes. The
//! children say that first; a 295-instruction SN GCC 2.8.1 effect went 810 -> 0 with it, 2380 with the plain stores.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, close_paren, re, Edit};
use super::{cs, escape, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "preheader_float_literal_inline",
    families: &["preheader_float_literal_inline"],
    needs: &["source", "name"],
    order: 159,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "preheader_float_literal_inline";
const LITERAL: &str = r"-?(?:[0-9]+\.[0-9]*|\.[0-9]+|[0-9]+(?=[eE]))(?:[eE][-+]?[0-9]+)?[fF]?";
const LIMIT: usize = 6;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn esc(t: &[char]) -> String {
    st(&escape(t))
}

/// `(start, end)` of every loop in `clean[from..to]`, the whole statement (`do { } while ( );`, `while ( ) { }`,
/// `for ( ) { }`).
fn loops(clean: &[char], from: usize, to: usize) -> Vec<(usize, usize)> {
    let mut out = vec![];
    for m in re(r"\b(do|while|for)\b").find_all(&clean[..to]) {
        let start = m[0].unwrap();
        if start < from {
            continue;
        }
        let word: String = clean[m[2].unwrap()..m[3].unwrap()].iter().collect();
        let mut at = m[1].unwrap();
        if word != "do" {
            // a `while` that ends a `do` is not a loop of its own
            let before: String = clean[from..start].iter().rev().skip_while(|c| c.is_whitespace()).take(1).collect();
            let Some(open) = re(r"\s*\(").match_at(clean, at) else { continue };
            let Some(close_at) = close_paren(clean, open[1].unwrap() - 1) else { continue };
            if word == "while" && before == "}" && re(r"\s*;").match_at(clean, close_at).is_some() {
                continue;
            }
            at = close_at;
        }
        let Some(brace) = re(r"\s*\{").match_at(clean, at) else { continue };
        let Some(end) = close(clean, brace[1].unwrap() - 1, '{', '}') else { continue };
        let end = if word == "do" {
            let Some(tail) = re(r"\s*while\s*\(").match_at(clean, end) else { continue };
            let Some(c) = close_paren(clean, tail[1].unwrap() - 1) else { continue };
            match re(r"\s*;").match_at(clean, c) {
                Some(s) => s[1].unwrap(),
                None => continue,
            }
        } else {
            end
        };
        if end <= to {
            out.push((start, end));
        }
    }
    out
}

struct Site {
    statement: (usize, usize),
    /// The `{` of the block the assignment sits in: constants set together in one block are offered together.
    block: usize,
    reads: Vec<(usize, usize)>,
    literal: Text,
    loop_: (usize, usize),
}

/// The `{` of the block `body[at]` is in.
fn block_of(body: &[char], at: usize) -> Option<usize> {
    let mut depth = 0;
    (0..at).rev().find(|&k| {
        depth += i32::from(body[k] == '}') - i32::from(body[k] == '{');
        depth < 0
    })
}

/// Whether this text leaves no block it did not open.
fn level(text: &[char]) -> bool {
    let mut depth = 0;
    text.iter().all(|c| {
        depth += i32::from(*c == '{') - i32::from(*c == '}');
        depth >= 0
    })
}

/// `a = 0.0f; b = 0.0f;`, stores to memory in a row where the reads `at` were, as `b = a = 0.0f;`.
fn chained(source: &[char], clean: &[char], reads: &[(usize, usize)], literal: &[char]) -> Vec<Edit> {
    let store = re(r"(?m)^([ \t]*)([^;{}=\n]*[.>\]*][^;{}=\n]*?)[ ]*=[ ]*$");
    let line = |at: usize| clean[..at].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    let stores: Vec<_> = reads
        .iter()
        .filter(|r| clean.get(r.1) == Some(&';') && clean.get(r.1 + 1) == Some(&'\n'))
        .filter_map(|r| store.match_at(&clean[line(r.0)..r.0], 0).map(|m| (line(r.0), m, *r)))
        .collect();
    let mut out: Vec<Edit> = vec![];
    let mut at = 0;
    while at < stores.len() {
        let mut to = at + 1;
        while to < stores.len() && stores[to].0 == stores[to - 1].2 .1 + 2 {
            to += 1;
        }
        if to - at > 1 {
            let mut text: Text = source[stores[at].0..stores[at].0 + stores[at].1[3].unwrap()].to_vec();
            for (start, m, _) in stores[at..to].iter().rev() {
                text.extend_from_slice(&source[start + m[4].unwrap()..start + m[5].unwrap()]);
                text.extend([' ', '=', ' ']);
            }
            text.extend_from_slice(literal);
            out.push((stores[at].0, stores[to - 1].2 .1, text));
        }
        at = to;
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (from, to) = (part.opening + 1, part.end.saturating_sub(1).min(clean.len()));
    let all_loops = loops(clean, from, to);
    if all_loops.is_empty() {
        return vec![];
    }
    let body = &clean[from..to];
    let decl = re(&format!(r"(?:^|(?<=[;{{}}]))\s*(?:f32|float)\s+({IDENT})\s*;"));
    let mut sites: Vec<Site> = vec![];
    for d in decl.find_all(body) {
        let local = body[d[2].unwrap()..d[3].unwrap()].to_vec();
        let n = esc(&local);
        if re(&format!(r"(?&)\s*(?:\(\s*)*{n}\b")).search(body, 0).is_some() {
            continue;
        }
        let writes = re(&format!(
            r"(?<![\w.>]){n}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{n}\b|(?<![\w.>]){n}\s*(?:\+\+|--)"
        ))
        .find_all(body);
        let assign = re(&format!(r"(?<![\w.>]){n}\s*=\s*({LITERAL})\s*;"));
        let starts: Vec<usize> = writes.iter().map(|w| w[0].unwrap()).collect();
        let uses: Vec<(usize, usize)> = re(&format!(r"(?<![\w.>])\b{n}\b"))
            .find_all(body)
            .iter()
            .map(|m| (m[0].unwrap(), m[1].unwrap()))
            .filter(|&(s, _)| s != d[2].unwrap() && !starts.contains(&s))
            .collect();
        let mut own: Vec<Site> = vec![];
        for (k, &at) in starts.iter().enumerate() {
            let until = starts.get(k + 1).copied().unwrap_or(body.len());
            let Some(a) = assign.match_at(body, at) else { break };
            let line_start = body[..at].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
            if !body[line_start..at].iter().all(|c| c.is_whitespace()) {
                break;
            }
            let stmt_end = a[1].unwrap();
            let statement = if body.get(stmt_end) == Some(&'\n') { (line_start, stmt_end + 1) } else { (at, stmt_end) };
            let reads: Vec<(usize, usize)> = uses.iter().copied().filter(|u| u.0 >= at && u.0 < until).collect();
            // the first loop after the assignment holds every read up to the next one
            let Some(&lp) = all_loops.iter().filter(|(s, _)| from + stmt_end <= *s).min_by_key(|(s, _)| *s) else { break };
            if reads.is_empty() || !reads.iter().all(|&(s, e)| lp.0 <= from + s && from + e <= lp.1) {
                break;
            }
            if starts.len() > 1 && !level(&body[stmt_end..lp.0 - from]) {
                break; // set in a block the loop is not in: another setting may reach it
            }
            own.push(Site {
                statement: (from + statement.0, from + statement.1),
                block: block_of(body, at).map_or(from, |k| from + k),
                reads: reads.iter().map(|&(s, e)| (from + s, from + e)).collect(),
                literal: body[a[2].unwrap()..a[3].unwrap()].to_vec(),
                loop_: lp,
            });
        }
        if own.len() == starts.len() && own.iter().map(|s| s.reads.len()).sum::<usize>() == uses.len() {
            sites.extend(own);
        }
    }
    if sites.is_empty() {
        return vec![];
    }
    let edits_of = |s: &Site, chain: bool| -> Vec<Edit> {
        let lit = if s.literal.first() == Some(&'-') { cs(&format!("({})", st(&s.literal))) } else { s.literal.clone() };
        let mut e: Vec<Edit> = vec![(s.statement.0, s.statement.1, vec![])];
        let zero = s.literal.iter().all(|c| !('1'..='9').contains(c));
        let rows = if chain && zero { chained(source, clean, &s.reads, &lit) } else { vec![] };
        e.extend(s.reads.iter().filter(|r| !rows.iter().any(|w| w.0 <= r.0 && r.1 <= w.1)).map(|&(a, b)| (a, b, lit.clone())));
        e.extend(rows);
        e
    };
    let mut out: Vec<(Text, Text)> = vec![];
    let mut push = |edits: Vec<Edit>| {
        let text = edit(source, &edits);
        if text != source && !out.iter().any(|(_, t)| *t == text) {
            out.push((cs(FAMILY), text));
        }
    };
    let mut offer = |of: &[&Site]| {
        for chain in [true, false] {
            push(of.iter().flat_map(|s| edits_of(s, chain)).collect());
        }
    };
    let mut groups: Vec<((usize, usize), usize)> = vec![];
    for s in &sites {
        if !groups.contains(&(s.loop_, s.block)) {
            groups.push((s.loop_, s.block));
        }
    }
    for g in &groups {
        let members: Vec<&Site> = sites.iter().filter(|s| (s.loop_, s.block) == *g).collect();
        if members.len() > 1 {
            offer(&members);
        }
    }
    if groups.len() > 1 {
        offer(&sites.iter().collect::<Vec<_>>());
    }
    for s in sites.iter().take(LIMIT) {
        offer(&[s]);
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "preheader_float_literal_inline.variants" => {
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

    const RING: &str = "void f(f32 *v, s32 n) {\n    f32 b;\n    f32 t2;\n    f32 e;\n    s32 i;\n    i = 0;\n    if (n != 0)\n    {\n        b = 10.0f;\n        t2 = 0.2f;\n        do\n        {\n            e = b - v[i] * 20.0f;\n            v[i] = e - b;\n            v[i + 1] -= v[i] * t2;\n            i++;\n        }\n        while (i < n);\n    }\n}\n";

    #[test]
    fn both_constants_in_one_child_first() {
        let out = run(RING);
        assert_eq!(out.len(), 3, "{out:?}");
        let both = &out[0];
        assert!(!both.contains("b = 10.0f;") && !both.contains("t2 = 0.2f;"), "{both}");
        assert!(both.contains("e = 10.0f - v[i] * 20.0f;"), "{both}");
        assert!(both.contains("v[i] = e - 10.0f;"), "{both}");
        assert!(both.contains("v[i + 1] -= v[i] * 0.2f;"), "{both}");
        assert!(out[1].contains("t2 = 0.2f;") && out[1].contains("e = 10.0f - v[i]"));
        assert!(out[2].contains("b = 10.0f;") && out[2].contains("* 0.2f;"));
    }

    #[test]
    fn keeps_locals_read_outside_the_loop_or_written_twice() {
        let outside = RING.replace("    }\n}\n", "    }\n    v[0] = b;\n}\n");
        let out = run(&outside);
        assert!(out.iter().all(|t| t.contains("b = 10.0f;")), "{out:?}");
        let twice = RING.replace("            i++;\n", "            i++;\n            t2 = 0.3f;\n");
        let out = run(&twice);
        assert!(out.iter().all(|t| t.contains("t2 = 0.2f;")), "{out:?}");
        let addressed = RING.replace("            i++;\n", "            i++;\n            g(&b);\n");
        assert!(run(&addressed).iter().all(|t| t.contains("b = 10.0f;")));
    }

    #[test]
    fn outer_block_constant_is_its_own_child() {
        let src = RING.replace("    i = 0;\n", "    i = 0;\n    c = 5.0f;\n").replace("    f32 e;\n", "    f32 e;\n    f32 c;\n").replace("v[i] = e - b;", "v[i] = e - b - c;");
        let out = run(&src);
        assert!(out[0].contains("c = 5.0f;") && !out[0].contains("b = 10.0f;") && !out[0].contains("t2 = 0.2f;"), "{out:?}");
        assert!(out.iter().any(|t| !t.contains("c = 5.0f;") && t.contains("b = 10.0f;")));
    }

    const TWO_LOOPS: &str = "void f(V *p, s32 n) {\n    f32 r;\n    f32 zero;\n    s32 i;\n    r = 15.0f;\n    for (i = 0; i < n; i++) {\n        p->x += g(r);\n    }\n    r = 15.0f;\n    zero = 0.0f;\n    for (i = 0; i < n; i++) {\n        p->x += h(r);\n        p->v.z = zero;\n        p->v.x = zero;\n        k(p);\n        p->t = zero;\n    }\n}\n";

    #[test]
    fn a_local_every_loop_sets_and_a_zero_stored_twice() {
        let out = run(TWO_LOOPS);
        let all = out.iter().find(|t| !t.contains("r = 15.0f;") && !t.contains("zero = 0.0f;")).expect("one child for all");
        assert!(all.contains("g(15.0f)") && all.contains("h(15.0f)") && all.contains("p->t = 0.0f;"), "{all}");
        assert!(all.contains("        p->v.x = p->v.z = 0.0f;\n        k(p);"), "{all}");
        assert!(out.iter().any(|t| t.contains("p->v.z = 0.0f;\n        p->v.x = 0.0f;")), "{out:?}");
        // read after its loop, the second value is not the loops' own: neither assignment goes
        let after = TWO_LOOPS.replace("    }\n}\n", "    }\n    k(r);\n}\n");
        assert!(run(&after).iter().all(|t| t.matches("r = 15.0f;").count() == 2));
        // set in a block of its own, the value before it may reach the loop
        let maybe = TWO_LOOPS.replacen("    r = 15.0f;\n    zero", "    if (n > 9) {\n        r = 3.0f;\n    }\n    zero", 1);
        assert!(run(&maybe).iter().all(|t| t.contains("r = 15.0f;") && t.contains("r = 3.0f;")));
    }

    #[test]
    fn no_loop_no_children() {
        assert!(run("void f(f32 *v) {\n    f32 b;\n    b = 1.5f;\n    v[0] = b;\n}\n").is_empty());
    }
}
