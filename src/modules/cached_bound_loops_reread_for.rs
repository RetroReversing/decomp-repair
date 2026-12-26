//! Rust-only repair: m2c's guarded do/while loops over a cached bound and base, as the `for` loops that read them.
//!
//! ```text
//! n = p->count;                               for (i = 0; i < p->count; i++) {
//! i = 0;                                          if ((p->flags[i] & 0xF8) == 0) {
//! if (n != 0) {                                       return p->values[i];
//!     q = p->flags;                               }
//!     do {                               ->   }
//!         if ((q[i] & 0xF8) == 0) {
//!             return p->values[i];
//!         }
//!         i++;
//!     } while (i < n);
//! }
//! ```
//!
//! GCC's loop pass moves a member the loop never changes out in front of it and tests the bound once on entry, and m2c writes
//! down that result. A bound kept in a local the source never had is one variable set twice as long: the copy the pass
//! makes (`lw v0; beqz v0; move a1, v0`) is missing. Every such loop of the function changes in one child, as the locals
//! are shared (KMC GCC 2.7.2 -O2 -g, a slot lookup: 2270 -> 1157).
//!
//! Two more steps are written on top where the function shows them:
//! - a loop m2c left empty (`do { i++; } while (i < n);`), its test folded to a constant that the target still branches on
//!   (`move v0, zero; bnez v0`): the body of a loop beside it, whose mask is `m = x & K`, under a guard `x & G` with
//!   `G & K == 0`. `t[i] & m & G` is always zero, which the compiler finds out only after the loop is laid out (220).
//! - `m = x & K; if (m != 0) { loop }` as `if (x & K) { m = x & K; loop }`: the test has a value of its own (0).
//!
//! Only loops that store nothing and call nothing change, so reading the member again reads the same value. Why no rule: a
//! rule edits a site by its text; whether a local lives only in such loops, and the body one loop lends another, take
//! the whole function.
use super::goto_structure_repairs::{indent_of, Arena};
use super::integer_repair_support::{address_taken, edit, view, IDENT, NUMBER};
use super::pattern_repairs::{close, re, slice, Edit};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "cached_bound_loops_reread_for",
    families: &["cached_bound_loops_reread_for"],
    needs: &["source", "name", "asm"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;
type Span = (usize, usize);

const FAMILY: &str = "cached_bound_loops_reread_for";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn number(t: &str) -> Option<i64> {
    let t = t.trim().trim_end_matches(['u', 'U', 'l', 'L']);
    match t.strip_prefix("0x").or(t.strip_prefix("0X")) {
        Some(h) => i64::from_str_radix(h, 16).ok(),
        None => t.parse().ok(),
    }
}

/// `X = E;` as its two texts.
fn assignment(t: &[char]) -> Option<(String, String)> {
    let m = re(&format!(r"({IDENT})\s*=(?!=)\s*([^;]*?)\s*;\Z")).match_at(t, 0)?;
    Some((st(&t[m[2]?..m[3]?]), st(&t[m[4]?..m[5]?])))
}

fn named(name: &str) -> String {
    format!(r"(?<![\w.>]){name}\b")
}

fn mentions(t: &[char], name: &str) -> bool {
    re(&named(name)).search(t, 0).is_some()
}

/// Reads memory or a value, and does nothing else.
fn pure(value: &str) -> bool {
    let t = cs(&value.replace("M2C_FIELD(", "("));
    !value.is_empty() && re(r"\w\s*\((?!\s*[*(&\w])|(?<![=!<>])=(?!=)|\+\+|--|\?|,\s*\w+\s*\(|\b\w+\((?=[^*]*\))").search(&t, 0).is_none()
}

fn reads_memory(value: &str) -> bool {
    value.contains("->") || value.contains('[') || value.contains("M2C_FIELD(") || value.starts_with('*') || value.contains('.')
}

fn wrapped(value: &str) -> String {
    if re(r"[\w.\->\[\]]+\Z").match_at(&cs(value), 0).is_some() || re(r"M2C_FIELD\([^()]*\)\Z").match_at(&cs(value), 0).is_some() {
        value.to_string()
    } else {
        format!("({value})")
    }
}

/// One loop: the statements it replaces, its counter, bound and bases, and what it runs.
struct Loop {
    at: Span,
    counter: String,
    bound: (String, String),
    bases: Vec<(String, String)>,
    body: Option<Span>,
    /// The statement of the `if` it hangs in, innermost first.
    above: Vec<usize>,
}

struct Reader<'a> {
    source: &'a [char],
    clean: &'a [char],
    arena: &'a Arena,
    unsigned: Vec<String>,
}

impl Reader<'_> {
    fn text(&self, s: usize) -> &[char] {
        &self.clean[self.arena.sts[s].start..self.arena.sts[s].end]
    }

    fn collect(&self, list: usize, above: &[usize], out: &mut Vec<Loop>) {
        for (k, &s) in self.arena.lists[list].iter().enumerate() {
            let x = &self.arena.sts[s];
            if x.kind == "if" {
                if let Some(l) = self.read(list, k, above) {
                    out.push(l);
                    continue;
                }
            }
            let mut path = vec![s];
            path.extend_from_slice(above);
            for p in [&x.body, &x.then, &x.other].into_iter().flatten() {
                self.collect(p.list, &path, out);
            }
        }
    }

    fn read(&self, list: usize, k: usize, above: &[usize]) -> Option<Loop> {
        let lists = &self.arena.lists;
        let s = lists[list][k];
        let x = &self.arena.sts[s];
        if x.other.is_some() {
            return None;
        }
        let (a, b) = x.cond?;
        let m = re(&format!(r"\s*({IDENT})\s*(?:(!=|>)\s*0\s*)?\Z")).match_at(&self.clean[a..b], 0)?;
        let bound = st(&self.clean[a + m[2]?..a + m[3]?]);
        let above_zero = m[4].is_some_and(|p| self.clean[a + p] == '>');
        if !above_zero && !self.unsigned.contains(&bound) {
            return None;
        }
        let inner = &lists[x.then.as_ref()?.list];
        let (&last, first) = inner.split_last()?;
        let d = &self.arena.sts[last];
        if d.kind != "do" {
            return None;
        }
        let mut sets: Vec<(String, String)> = vec![];
        for &f in first {
            sets.push(assignment(self.text(f))?);
        }
        let mut start = x.start;
        for &f in lists[list][..k].iter().rev() {
            if self.arena.sts[f].kind != "simple" {
                break;
            }
            let Some(set) = assignment(self.text(f)) else { break };
            let ours = set.0 == bound || set.1 == "0" || mentions(&self.clean[d.start..d.end], &set.0);
            if !ours || sets.iter().any(|y| y.0 == set.0) || !pure(&set.1) {
                break;
            }
            sets.push(set);
            start = self.arena.sts[f].start;
        }
        let (a, b) = d.cond?;
        let m = re(&format!(r"\s*({IDENT})\s*<\s*{bound}\s*\Z")).match_at(&self.clean[a..b], 0)?;
        let counter = st(&self.clean[a + m[2]?..a + m[3]?]);
        let steps = &lists[d.body.as_ref()?.list];
        let (&step, rest) = steps.split_last()?;
        re(&format!(r"(?:{counter}\s*(?:\+\+|\+=\s*1)|\+\+\s*{counter})\s*;\Z")).match_at(self.text(step), 0)?;
        let body = match (rest.first(), rest.last()) {
            (Some(&p), Some(&q)) => Some((self.arena.sts[p].start, self.arena.sts[q].end)),
            _ => None,
        };
        let at = sets.iter().position(|y| y.0 == counter && y.1 == "0")?;
        sets.remove(at);
        let at = sets.iter().position(|y| y.0 == bound)?;
        let value = sets.remove(at).1;
        if !reads_memory(&value) || !pure(&value) || sets.iter().any(|y| !pure(&y.1) || !reads_memory(&y.1)) {
            return None;
        }
        if let Some((a, b)) = body {
            let t = &self.clean[a..b];
            // no store, no call, no other way round
            let quiet = st(t).replace("M2C_FIELD(", "(");
            if re(r"(?<![=!<>])=(?!=)|\+\+|--|\b(?:continue|break|goto|asm)\b|\b(?!if\b|return\b|for\b|while\b)[A-Za-z_]\w*\s*\(").search(&cs(&quiet), 0).is_some() {
                return None;
            }
        }
        Some(Loop { at: (start, x.end), counter, bound: (bound, value), bases: sets, body, above: above.to_vec() })
    }
}

/// `text` with each base read where it came from.
fn based(text: &[char], bases: &[(String, String)]) -> String {
    let mut out = text.to_vec();
    for (name, value) in bases {
        let edits: Vec<Edit> = re(&named(name)).find_all(&out).iter().map(|m| (m[0].unwrap(), m[1].unwrap(), cs(&wrapped(value)))).collect();
        out = edit(&out, &edits);
    }
    st(&out)
}

/// `n` less columns before each line after the first.
fn moved(text: &str, less: usize) -> String {
    let mut lines = text.split('\n');
    let mut out = lines.next().unwrap_or("").to_string();
    for l in lines {
        let blank = l.len() - l.trim_start_matches(' ').len();
        out.push('\n');
        out.push_str(&l[blank.min(less)..]);
    }
    out
}

/// The body an empty loop lost: a filled loop's, its mask `m = x & K` read under this one's guard `x & G`.
fn lent(r: &Reader, empty: &Loop, loops: &[Loop], whole: &[char]) -> Option<(String, String, usize)> {
    let guard = r.arena.sts[*empty.above.first()?].cond?;
    let mask = format!(r"\(*\s*({IDENT})\s*&\s*({NUMBER})\s*\)*\s*(?:!=\s*0\s*)?\)*\Z");
    let g = &r.clean[guard.0..guard.1];
    let m = re(&mask).match_at(g, 0)?;
    let (x, bits) = (st(&g[m[2]?..m[3]?]), st(&g[m[4]?..m[5]?]));
    for other in loops.iter().filter(|l| l.counter == empty.counter && l.bound.1 == empty.bound.1) {
        let Some((a, b)) = other.body else { continue };
        let text = cs(&based(&r.source[a..b], &other.bases));
        let Some(m) = re(r"if\s*\((?P<c>[^(){};]*)\)\s*\{\s*return\b[^{};]*;\s*\}\Z").match_at(&text, 0) else { continue };
        let (c, d) = (m[2]?, m[3]?);
        let terms: Vec<String> = st(&text[c..d]).split('&').map(|t| t.trim().to_string()).collect();
        for held in terms.iter().filter(|t| re(&format!(r"{IDENT}\Z")).match_at(&cs(t), 0).is_some()) {
            let sets = re(&format!(r"{}\s*=(?!=)\s*([^;]*?)\s*;", named(held))).find_all(whole);
            let [set] = &sets[..] else { continue };
            let value = st(&whole[set[2]?..set[3]?]);
            let v = cs(&value);
            let Some(k) = re(&mask).match_at(&v, 0) else { continue };
            if st(&v[k[2]?..k[3]?]) != x || number(&st(&v[k[4]?..k[5]?]))? & number(&bits)? != 0 {
                continue;
            }
            let mut kept: Vec<String> = terms.iter().filter(|t| *t != held && number(t).is_none()).cloned().collect();
            if kept.is_empty() {
                continue;
            }
            kept.push(held.clone());
            kept.push(bits.clone());
            let depth = indent_of(r.source, a).len();
            return Some((format!("{held} = {value};"), [st(&text[..c]), kept.join(" & "), st(&text[d..])].concat(), depth));
        }
    }
    None
}

/// The target still branches on a register it has just cleared.
fn constant_branch(asm: &[char]) -> bool {
    re(r"\b(?:addu|or|move)\s+(\$\w+),\s*\$zero(?:,\s*\$zero)?[ \t]*\n[^\n]*\bbnez\s+\1,").search(asm, 0).is_some()
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(&'static str, Text)> {
    found(source, name, asm).unwrap_or_default().into_iter().map(|t| (FAMILY, t)).collect()
}

fn found(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<Text>> {
    let part = view(source, name)?;
    let end = close(&part.clean, part.opening, '{', '}')?;
    let body = slice(&part.clean, part.opening, end).to_vec();
    if re(r"\bdo\s*\{").search(&body, 0).is_none() {
        return None;
    }
    let mut arena = Arena::empty();
    let top = arena.parse(&part.clean, part.opening + 1, end - 1).ok()?;
    let mut locals = vec![];
    let mut unsigned = vec![];
    for m in re(&format!(r"(?<=[;{{}}])\s*((?:unsigned\s+)?{IDENT}(?:\s*\*+\s*|\s+))({IDENT})\s*;")).find_all(&body) {
        let (ty, n) = (st(&body[m[2]?..m[3]?]), st(&body[m[4]?..m[5]?]));
        if ty.trim() == "return" || ty.trim() == "goto" || address_taken(&body, &cs(&n)) {
            continue;
        }
        if ty.starts_with('u') && !ty.contains('*') {
            unsigned.push(n.clone());
        }
        locals.push((n, (part.opening + m[2]?, part.opening + m[1]?)));
    }
    let r = Reader { source, clean: &part.clean, arena: &arena, unsigned };
    let mut loops = vec![];
    r.collect(top, &[], &mut loops);
    // a cached value that anything outside such loops reads stays, and its loop with it
    loop {
        let before = loops.len();
        let spans: Vec<Span> = loops.iter().map(|l| l.at).collect();
        let outside = |n: &String| {
            let Some(own) = locals.iter().find(|l| l.0 == *n).map(|l| l.1) else { return true };
            re(&named(n)).find_all(&body).iter().any(|m| {
                let p = part.opening + m[0].unwrap();
                !(own.0 <= p && p < own.1) && !spans.iter().any(|s| s.0 <= p && p < s.1)
            })
        };
        let bad: Vec<bool> = loops.iter().map(|l| outside(&l.bound.0) || l.bases.iter().any(|b| outside(&b.0))).collect();
        let mut k = 0;
        loops.retain(|_| {
            k += 1;
            !bad[k - 1]
        });
        if loops.len() == before {
            break;
        }
    }
    if loops.is_empty() {
        return None;
    }
    let evidence = constant_branch(asm);
    let mut out: Vec<Text> = vec![];
    for (fill, own) in [(true, true), (true, false), (false, true), (false, false)] {
        let mut edits: Vec<Edit> = vec![];
        let mut filled = false;
        for l in &loops {
            let pad = st(&indent_of(source, l.at.0));
            let head = format!("for ({0} = 0; {0} < {1}; {0}++) {{", l.counter, l.bound.1);
            let loan = if fill && evidence && l.body.is_none() { lent(&r, l, &loops, &body) } else { None };
            let text = match (l.body, loan) {
                (Some((a, b)), _) => {
                    let depth = indent_of(source, a).len();
                    format!("{head}\n{pad}    {}\n{pad}}}", moved(&based(&source[a..b], &l.bases), depth.saturating_sub(pad.len() + 4)))
                }
                (None, Some((set, inner, depth))) => {
                    filled = true;
                    format!("{set}\n{pad}{head}\n{pad}    {}\n{pad}}}", moved(&inner, depth.saturating_sub(pad.len() + 4)))
                }
                (None, None) => format!("{head}\n{pad}}}"),
            };
            edits.push((l.at.0, l.at.1, cs(&text)));
        }
        let mut tested = false;
        if own {
            for l in &loops {
                if let Some(two) = own_test(&r, l, top) {
                    if !edits.iter().any(|e| two.iter().any(|t| e.0 < t.1 && t.0 < e.1)) {
                        edits.extend(two);
                        tested = true;
                    }
                }
            }
        }
        if filled != fill || tested != own {
            continue;
        }
        edits.sort_by_key(|e| (e.0, e.1));
        let t = edit(source, &edits);
        if !out.contains(&t) {
            out.push(t);
        }
    }
    Some(out)
}

/// `m = E; if (m != 0) { loop }` with `E` tested and `m` set inside.
fn own_test(r: &Reader, l: &Loop, top: usize) -> Option<Vec<Edit>> {
    let &s = l.above.first()?;
    let x = &r.arena.sts[s];
    if x.kind != "if" || x.other.is_some() {
        return None;
    }
    let list = l.above.get(1).map_or(Some(top), |&p| {
        let y = &r.arena.sts[p];
        [&y.body, &y.then, &y.other].into_iter().flatten().map(|p| p.list).find(|&q| r.arena.lists[q].contains(&s))
    })?;
    let k = r.arena.lists[list].iter().position(|&q| q == s)?;
    let p = r.arena.lists[list][k.checked_sub(1)?];
    let (name, value) = assignment(r.text(p))?;
    if !pure(&value) || reads_memory(&value) || re(&format!(r"{IDENT}\Z|{NUMBER}\Z")).match_at(&cs(&value), 0).is_some() {
        return None;
    }
    let (a, b) = x.cond?;
    re(&format!(r"\s*{name}\s*(?:!=\s*0\s*)?\Z")).match_at(&r.clean[a..b], 0)?;
    // read again only inside
    let (from, to) = (x.start, x.end);
    let rest = re(&named(&name)).find_all(r.clean).iter().any(|m| m[0].unwrap() >= to);
    if rest {
        return None;
    }
    let first = *r.arena.lists[x.then.as_ref()?.list].first()?;
    let f = r.arena.sts[first].start;
    if f < from {
        return None;
    }
    let pad = st(&indent_of(r.source, f));
    let start = r.arena.sts[p].start;
    let set = st(&r.source[start..r.arena.sts[p].end]);
    if f == l.at.0 {
        // the loop's own edit begins here: set the local at the end of the opening brace instead
        let open = x.then.as_ref()?.open;
        return Some(vec![(start, from, vec![]), (a, b, cs(&value)), (open + 1, open + 1, cs(&format!("\n{pad}{set}")))]);
    }
    Some(vec![(start, from, vec![]), (a, b, cs(&value)), (f, f, cs(&format!("{set}\n{pad}")))])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "cached_bound_loops_reread_for.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&v, |(f, x)| tuple(&[s(&cs(f)), s(x)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOOKUP: &str = "s32 f(Rec *p, u32 key) {\n    u32 n;\n    u32 i;\n    u8 *q;\n    u32 m;\n\n    if (key & 0xF8) {\n        n = p->count;\n        i = 0;\n        if (n != 0) {\n            do {\n                i++;\n            } while (i < n);\n        }\n    } else {\n        m = key & 7;\n        if (m != 0) {\n            n = p->count;\n            i = 0;\n            if (n != 0) {\n                q = p->flags;\n                do {\n                    if (q[i] & 7 & m) {\n                        return p->values[i];\n                    }\n                    i++;\n                } while (i < n);\n            }\n        }\n    }\n    return p->values[0];\n}\n";
    const ASM: &str = "    addu $v0, $zero, $zero\n    bnez $v0, .L80000100\n     sll $v0, $a2, 2\n";

    fn run(src: &str, asm: &str) -> Vec<String> {
        variants(&cs(src), &cs("f"), &cs(asm)).into_iter().map(|(_, t)| st(&t)).collect()
    }

    #[test]
    fn the_loops_read_their_members() {
        let out = run(LOOKUP, "");
        assert_eq!(out.len(), 2);
        assert!(out[1].contains("    if (key & 0xF8) {\n        for (i = 0; i < p->count; i++) {\n        }\n    } else {\n        m = key & 7;\n        if (m != 0) {\n            for (i = 0; i < p->count; i++) {\n                if (p->flags[i] & 7 & m) {\n                    return p->values[i];\n                }\n            }\n        }\n    }\n"), "{}", out[1]);
        assert!(out[0].contains("if (key & 7) {\n            m = key & 7;\n            for (i = 0;"), "{}", out[0]);
    }

    #[test]
    fn an_empty_loop_the_target_still_tests_in_takes_its_neighbours_body() {
        let out = run(LOOKUP, ASM);
        assert_eq!(out.len(), 4);
        assert!(out[0].contains("        m = key & 7;\n        for (i = 0; i < p->count; i++) {\n            if (p->flags[i] & m & 0xF8) {\n                return p->values[i];\n            }\n        }\n    } else {"), "{}", out[0]);
        // masks that share a bit could be true: nothing is lent
        assert_eq!(run(&LOOKUP.replace("0xF8", "0xF9"), ASM).len(), 2);
    }

    #[test]
    fn a_loop_that_stores_or_calls_or_a_bound_read_later_is_left() {
        let one = "s32 f(Rec *p, u8 *d) {\n    u32 n;\n    u32 i;\n\n    n = p->count;\n    i = 0;\n    if (n != 0) {\n        do {\n            BODY\n            i++;\n        } while (i < n);\n    }\n    return i;\n}\n";
        assert_eq!(run(&one.replace("BODY", "if (d[i] == 0) return i;"), "").len(), 1);
        assert!(run(&one.replace("BODY", "d[i] = 0;"), "").is_empty());
        assert!(run(&one.replace("BODY", "g(i);"), "").is_empty());
        assert!(run(&one.replace("BODY", "if (d[i] == 0) return i;").replace("return i;\n}", "return n;\n}"), "").is_empty());
        // a signed bound below zero runs the do/while once
        assert!(run(&one.replace("BODY", "if (d[i] == 0) return i;").replace("u32 n", "s32 n"), "").is_empty());
        assert_eq!(run(&one.replace("BODY", "if (d[i] == 0) return i;").replace("u32 n", "s32 n").replace("n != 0", "n > 0"), "").len(), 1);
    }
}
