//! A test that is never true, `if ((u16)(u32) x & 0x10000) ...`, placed where its arm changes what GCC's Thumb register
//! allocators see. It leaves no instruction: combine knows a `u16` has no bit 16 and folds the test, and jump2 deletes the arm,
//! but only after both allocators and reload ran. Until then the arm is code like any other, so what it says decides:
//!
//! * `x = 0;` / `x++;`: another set of `x`, so its value is not known past the test, and `x` is live up to it (a longer life lowers
//!   its place in global.c's order and adds conflicts);
//! * `y = 0;`: the same for `y`, kept live over what stands between;
//! * `y = (T) x;`: one more reference to `x` and `y`, in one-shot loops two or four more, when no real statement can carry the weight;
//! * `if (x) y = 0;` with a real test, where `y` is set again before it is read: the store is dead and goes with its test, too;
//! * `*(u16 *) p = y;`: a store that may change any member, so no pass carries a value read before it past the join;
//! * nothing at all, under a test of a member: the load goes too, but late, and Thumb's reload has turned one register further;
//! * two or three words read through `x` and live together: local-alloc gives them r0, r1 (r2), so every value live across the
//!   arm loses those registers.
//!
//! `moves` lists each of them after every statement of the function and of the `static` helpers it calls; `variants` offers the ones
//! that test what the statement before has just set, the places where the matched sources of the games this came from have them.
use super::fence_depths::{every_site, is_local, Kind};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{contains, finditer, re, slice};
use super::scoped_locals::{read, Locals, Var};
use super::{cs, escape, RustRepairMeta};
use crate::scan::py_isspace;
use std::collections::HashSet;

type Text = Vec<char>;

const FAMILY: &str = "never_true_arm";
/// Children one pass offers; `moves` lists every one, for a search that has the time.
const LIMIT: usize = 48;
const MOST: usize = 12000;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "never_true_arm",
    families: &["never_true_arm"],
    needs: &["source", "name"],
    order: 182,
    lanes: &["beam", "local"],
    archs: &["arm"],
    directives: false,
    sdk: false,
};

fn plain(name: &[char]) -> String {
    name.iter().collect()
}

/// The bits the n-th test asks for: one of the upper half each, then two and more together, no two tests the same.
fn mask(n: usize) -> usize {
    let several = |v: &usize| v.count_ones() > 1;
    if n < 12 { 0x10000 << n } else { (3usize..0x7FFF).filter(several).nth(n - 12).unwrap_or(3) << 16 }
}

/// `x` as a word.
fn word(v: &Var) -> String {
    if v.stars > 0 { format!("(u32) {}", plain(&v.name)) } else { plain(&v.name) }
}

/// (rank, place, text) of the arms for one function of the file.
fn arms(source: &[char], owner: &[char], bit: usize) -> Vec<(usize, usize, String)> {
    let Some(l) = read(source, owner) else { return vec![] };
    let clean = &l.part.clean;
    let mut out = vec![];
    let mut seen = HashSet::new();
    for site in every_site(source, owner) {
        if site.kind != Kind::Statement || site.start < l.part.opening || site.end > l.part.end || !seen.insert(site.end) {
            continue;
        }
        let before = (0..site.start).rev().find(|&k| !py_isspace(clean[k])).map_or('{', |k| clean[k]);
        let after = (site.end..clean.len()).find(|&k| !py_isspace(clean[k])).unwrap_or(site.end);
        // the body of an `if` without braces, or what an `else` belongs to: no statement fits after it
        if !matches!(before, ';' | '{' | '}' | ':') || clean[after..].starts_with(&['e', 'l', 's', 'e']) || clean[site.start] == '{' {
            continue;
        }
        // two at one place turn reload's round robin two steps; a third is only more of the same
        let crowded = re(r"\s*if \(\((?:u16|s32)\)[^;{}]*;\s*if \(\((?:u16|s32)\)").match_at(clean, site.end).is_some();
        if crowded {
            continue;
        }
        // behind a loop or an `if`, a place no statement ends at
        // (one test may stand there already)
        let behind = re(r"\}\s*(?:if \(\(u16\)[^;{}]*;)?\s*\Z").search(slice(clean, 0, site.start), site.start.saturating_sub(80));
        if let Some(m) = behind.filter(|_| re(r"while\b").match_at(clean, site.start).is_none()) {
            let at = m[0].unwrap() + 1;
            place(&l, at, at, bit, &mut out);
        }
        place(&l, site.start, site.end, bit, &mut out);
    }
    out
}

/// The locals that hold something at `at`: set by the statement before it, live there, or set on every way to it.
fn known(l: &Locals, start: usize, at: usize) -> Vec<(usize, usize)> {
    let first = l.steps.iter().filter(|s| start <= s.span.0 && s.span.1 <= at).flat_map(|s| s.writes.iter().copied()).collect::<HashSet<_>>();
    let next = (at..l.part.end).find(|&k| !py_isspace(l.part.clean[k])).and_then(|k| l.step_at(k));
    // the last statement of a block: what is wanted after it
    let last = l.steps.iter().filter(|s| start <= s.span.0 && s.span.1 <= at && s.span.0 < s.span.1).max_by_key(|s| s.span.1);
    let mut out = vec![];
    for (k, v) in l.vars.iter().enumerate() {
        let shown = l.known(&v.name, at) == Some(k);
        if !shown || v.pinned || v.bytes().is_none() {
            continue;
        }
        if first.contains(&k) {
            out.push((0, k));
        } else if next.map_or(last.is_some_and(|s| s.live_out.contains(&k)), |n| l.steps[n].live_in.contains(&k)) {
            out.push((1, k));
        } else if v.param || l.steps.iter().any(|s| s.span.1 <= at && s.writes.contains(&k)) {
            out.push((2, k));
        }
    }
    out
}

fn place(l: &Locals, start: usize, at: usize, bit: usize, out: &mut Vec<(usize, usize, String)>) {
    let values = known(l, start, at);
    // a real test whose arm sets a local nobody reads before it is set again: flow deletes the store and jump2 the test, but
    // its label stood there for cse and combine, which forget at a label what they knew of a register set more than once
    let next = (at..l.part.end).find(|&k| !py_isspace(l.part.clean[k])).and_then(|k| l.step_at(k));
    let idle = next.and_then(|n| {
        (0..l.vars.len()).find(|&k| {
            let v = &l.vars[k];
            l.known(&v.name, at) == Some(k) && !v.pinned && !v.param && v.stars == 0 && v.bytes().is_some() && !l.steps[n].live_in.contains(&k)
        })
    });
    if let Some(y) = idle {
        for &(near, x) in values.iter().filter(|v| v.0 < 2 && v.1 != y) {
            out.push((near * 10 + 5, at, format!(" if ({}) {} = 0;", plain(&l.vars[x].name), plain(&l.vars[y].name))));
        }
    }
    // a member the statement before or the three behind name: a load that goes with its test, but not before reload's round robin counted it
    let clean = &l.part.clean;
    let ahead = (at..l.part.end).filter(|&k| clean[k] == ';').nth(2).map_or(l.part.end, |k| k + 1);
    let mut paths: Vec<Text> = vec![];
    for (s, e) in [(start, at), (at, ahead)] {
        for m in finditer(&re(&format!(r"(?<![\w.>&*])(?<!& )(?<!\* )({IDENT}(?:(?:->|\.){IDENT})+)(?!\s*(?:->|\.|\(|\[|\w))")), clean, s, e) {
            let path = clean[m[2].unwrap()..m[3].unwrap()].to_vec();
            // a local in front must be known here
            let first: Text = path.iter().copied().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
            let mine = l.vars.iter().any(|v| v.name == first);
            if paths.len() < 3 && !paths.contains(&path) && (!mine || values.iter().any(|k| l.vars[k.1].name == first)) {
                paths.push(path);
            }
        }
    }
    for p in paths {
        out.push((9, at, format!(" if ((u16)(u32) {} & {:#X}) ;", plain(&p), mask(bit))));
    }
    for &(near, x) in &values {
        let v = &l.vars[x];
        let me = plain(&v.name);
        // a `u32` in between, or the front end folds the test of a value that is a `u16` already
        let bits = format!("if ((u16)(u32) {me} & {:#X})", mask(bit));
        // what a byte or halfword was just loaded into is not negative: combine finds that out in another place than the bit
        let loaded = near == 0 && v.stars == 0 && v.bytes() == Some(4) && {
            let load = re(&format!(r"{}\s*=\s*\*\s*\(\s*(?:volatile\s+)?v?u(?:8|16)\s*\*\s*\)[^;+\-*/|&^<>]*;", escape(&v.name).iter().collect::<String>()));
            load.match_at(clean, start).is_some()
        };
        let base = near * 10;
        let test = bits.clone();
        for test in std::iter::once(bits).chain(loaded.then(|| format!("if ((s32) {me} < 0)"))) {
            out.push((base, at, format!(" {test} {me} = 0;")));
            // a value nobody reads again: its longer life is all there is to it
            if near < 2 {
                out.push((base + 1, at, format!(" {test} {me}++;")));
            }
            for &(other, y) in &values {
                let w = &l.vars[y];
                // the loaded value from any local that holds something, one that nobody reads again too: more weight for it
                if loaded && y != x && w.bytes() == Some(4) {
                    let take = |depth: usize| format!(" {test} {{ {}{me} = ({}) {};{} }}", "do { ".repeat(depth), v.spelled(), word(w), " } while (0);".repeat(depth));
                    out.extend((0..3).map(|n| (base + 6 + other + n, at, take(n))));
                }
                if y == x || other == 2 {
                    continue;
                }
                let you = plain(&w.name);
                out.push((base + 4 + other, at, format!(" {test} {you} = 0;")));
                // a write to memory nothing is known of: gcse and cse forget the loads they knew, and read them again behind it
                if v.stars > 0 && !w.pinned {
                    out.push((base + 7 + other, at, format!(" {test} *(u16 *) {me} = {}{you};", if w.stars > 0 { "(u32) " } else { "" })));
                }
                if v.bytes() == Some(4) && w.bytes() == Some(4) {
                    let give = |depth: usize| format!(" {test} {{ {}{you} = ({}) {};{} }}", "do { ".repeat(depth), w.spelled(), word(v), " } while (0);".repeat(depth));
                    out.push((base.min(10) + 6 + other, at, give(0)));
                    if near < 2 {
                        out.push((base + 8 + other, at, give(1)));
                        out.push((base + 8 + other, at, give(2)));
                    }
                }
            }
        }
        if v.bytes() == Some(4) && near < 2 {
            let through = |n: usize| format!("((u32 *) {me})[{n}]");
            let cast = if v.stars > 0 { format!("({}) ", v.spelled()) } else { String::new() };
            out.push((base + 3, at, format!(" {test} {{ u32 a__ = {}; u32 b__ = {}; {me} = {cast}(a__ + b__); }}", through(1), through(2))));
            out.push((base + 3, at, format!(" {test} {{ u32 a__ = {}; u32 b__ = {}; u32 c__ = {}; {me} = {cast}(a__ + b__ + c__); }}", through(1), through(2), through(3))));
        }
    }
}

/// The function and the `static` helpers it calls, those a helper calls too.
pub fn owners(source: &[char], name: &[char]) -> Vec<Text> {
    let mut out = vec![name.to_vec()];
    let mut at = 0;
    while at < out.len() && out.len() < 12 {
        let Some(part) = view(source, &out[at]) else { break };
        let body = part.body();
        for m in finditer(&re(&format!(r"\b({IDENT})\s*\(")), body, 0, body.len()) {
            let callee = body[m[2].unwrap()..m[3].unwrap()].to_vec();
            if !out.contains(&callee) && view(source, &callee).is_some_and(|h| is_local(&h)) {
                out.push(callee);
            }
        }
        at += 1;
    }
    out
}

/// Every arm at every place, the likeliest first.
pub fn moves(source: &[char], name: &[char]) -> Vec<Text> {
    listed(source, name, MOST, (0, usize::MAX))
}

/// Every arm at the places between two characters of the file: a long function has more of them than one list can hold.
pub fn within(source: &[char], name: &[char], from: usize, to: usize) -> Vec<Text> {
    listed(source, name, MOST, (from, to))
}

fn listed(source: &[char], name: &[char], limit: usize, places: (usize, usize)) -> Vec<Text> {
    if !contains(source, "u32") {
        return vec![];
    }
    // a bit of its own for every test, or cse sees the second is the first
    let bit = re(r"\bif\s*\(\s*\(u16\)\s*(?:\(u32\)\s*)?\(?\w+\)?\s*&").find_all(source).len();
    let mut all: Vec<(usize, usize, String)> = owners(source, name).iter().flat_map(|o| arms(source, o, bit)).collect();
    all.retain(|a| (places.0..places.1).contains(&a.1));
    all.sort_by_key(|a| a.0);
    all.into_iter().take(limit).map(|(_, at, text)| edit(source, &[(at, at, cs(&text))])).collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    listed(source, name, LIMIT, (0, usize::MAX)).into_iter().map(|t| (cs(FAMILY), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "never_true_arm.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        "never_true_arm.within" => Some(list(&within(&text(a[0]), &text(a[1]), a.get(2)?.parse().ok()?, a.get(3)?.parse().ok()?), |t| s(t))),
        "never_true_arm.moves" => Some(list(&moves(&text(a[0]), &text(a[1])), |t| s(t))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(source: &str) -> Vec<String> {
        moves(&cs(source), &cs("f")).into_iter().map(|t| t.into_iter().collect()).collect()
    }

    const F: &str = "typedef unsigned int u32;\nstatic inline u16 *lift(u16 *e, u32 b) {\n    e = (u16 *)(*e + b);\n    return e;\n}\nstatic inline u16 *get(T *t, u32 b) {\n    return lift(t->e, b);\n}\nvoid f(T *o, u32 b) {\n    T *s;\n    s = o;\n    if (o->x)\n        g(s);\n    else\n        g(o);\n    h(get(s, b));\n}\n";

    #[test]
    fn tests_what_was_just_set_first() {
        let out = all(F);
        assert!(out[0].contains("e = (u16 *)(*e + b);") && out.iter().any(|t| t.contains("s = o; if ((u16)(u32) s & 0x10000) s++;\n")), "{}", out[0]);
        assert!(variants(&cs(F), &cs("f")).len() <= LIMIT);
    }

    #[test]
    fn reaches_the_helpers_and_keeps_out_of_unbraced_bodies() {
        let out = all(F);
        assert!(out.iter().any(|t| t.contains("(*e + b); if ((u16)(u32) e & 0x10000) e = 0;")));
        assert!(!out.iter().any(|t| t.contains("g(s); if") || t.contains("g(o); if ((u16)(u32) s & 0x10000) s = 0;\n    h")) || out.iter().any(|t| t.contains("g(o); if")), "after the whole if/else only");
    }

    #[test]
    fn weights_another_local_and_blocks_registers() {
        let out = all(F);
        assert!(out.iter().any(|t| t.contains("{ do { do { b = (u32) (u32) s; } while (0); } while (0); }")));
        assert!(out.iter().any(|t| t.contains("{ u32 a__ = ((u32 *) s)[1]; u32 b__ = ((u32 *) s)[2]; s = (T *) (a__ + b__); }")));
    }

    #[test]
    fn a_real_test_sets_only_a_local_that_is_dead_there() {
        let out = all("s32 f(u8 *p) {\n    s32 k;\n    s32 y;\n    k = p[1];\n    g(k);\n    y = p[2];\n    h(k, y);\n    return k;\n}\n").join("\n");
        assert!(!out.contains("if (k) y = 0;"), "no u32 in the file, no advice");
        let out = all("typedef unsigned int u32;\ns32 f(u8 *p) {\n    s32 k;\n    s32 y;\n    k = p[1];\n    g(k);\n    y = p[2];\n    h(k, y);\n    return k;\n}\n");
        assert!(out.iter().any(|t| t.contains("k = p[1]; if (k) y = 0;")) && !out.iter().any(|t| t.contains("y = p[2]; if (k) y = 0;")), "{out:#?}");
    }

    #[test]
    fn a_test_can_stand_behind_a_loop_and_write_to_memory() {
        let out = all("typedef unsigned int u32;\nvoid f(u8 *p, u32 n) {\n    u32 k;\n    k = 1;\n    while (n) {\n        g(p, n--);\n    }\n    h(p, k);\n}\n");
        assert!(out.iter().any(|t| t.contains("    } if ((u16)(u32) p & 0x10000) k = 0;\n    h(p, k);")), "{out:#?}");
        assert!(out.iter().any(|t| t.contains("k = 1; if ((u16)(u32) p & 0x10000) *(u16 *) p = k;")), "{out:#?}");
    }

    #[test]
    fn a_member_is_tested_beside_the_statements_that_name_it() {
        let out = all("typedef unsigned int u32;\nvoid f(T *p, u32 n) {\n    { T *q = p; q->a = 0; }\n    G.b = n;\n    h(p, &G.c);\n}\n");
        assert!(out.iter().any(|t| t.contains("G.b = n; if ((u16)(u32) G.b & 0x10000) ;\n    h(")), "{out:#?}");
        assert!(out.iter().any(|t| t.contains("q->a = 0; if ((u16)(u32) q->a & 0x10000) ; }")), "{out:#?}");
        assert!(!out.iter().any(|t| t.contains(") G.c &") || t.contains("} if ((u16)(u32) q->a")), "{out:#?}");
    }

    #[test]
    fn a_loaded_halfword_is_tested_for_its_sign_too() {
        let out = all("typedef unsigned int u32;\nvoid f(u32 e, u32 b) {\n    e = *(u16 *) e;\n    e += b;\n    g(e);\n}\n");
        assert!(out.iter().any(|t| t.contains("e = *(u16 *) e; if ((s32) e < 0) e = 0;")), "{out:#?}");
        assert!(out.iter().any(|t| t.contains("if ((s32) e < 0) { do { do { b = (u32) e; } while (0); } while (0); }")), "{out:#?}");
        assert!(out.iter().any(|t| t.contains("if ((s32) e < 0) { do { e = (u32) b; } while (0); }")), "{out:#?}");
        assert!(!out.iter().any(|t| t.contains("e += b; if ((s32) e < 0)")), "{out:#?}");
    }

    #[test]
    fn the_last_statement_of_a_block_knows_what_is_read_after_it() {
        let out = all("typedef unsigned int u32;\nvoid f(u8 *p, u32 n) {\n    u32 k;\n    k = 1;\n    if (n) {\n        g(p);\n    }\n    h(k);\n}\n");
        assert!(out.iter().any(|t| t.contains("g(p); if ((u16)(u32) p & 0x10000) k = 0;\n    }")), "{out:#?}");
        let out = all("typedef unsigned int u32;\nvoid f(u8 *p, u32 n) {\n    u32 k;\n    k = 1;\n    if (n) {\n        g(p);\n    } if ((u16)(u32) p & 0x10000) k = 0;\n    h(k);\n}\n");
        assert!(out.iter().any(|t| t.contains("} if ((u16)(u32) p & 0x20000) k = 0; if ((u16)(u32) p & 0x10000) k = 0;")), "{out:#?}");
    }

    #[test]
    fn a_stretch_of_the_source_can_be_asked_for() {
        let (src, at) = (cs(F), F.find("s = o;").unwrap());
        let some = within(&src, &cs("f"), at, at + 8);
        assert!(!some.is_empty() && some.len() < all(F).len());
        assert!(some.iter().all(|t| t.iter().collect::<String>().contains("s = o; if (")));
    }

    #[test]
    fn one_place_takes_two_tests() {
        let one = F.replace("s = o;", "s = o; if ((u16)(u32) s & 0x10000) s = 0;");
        assert!(all(&one).iter().any(|t| t.contains("s = o; if ((u16)(u32) o & 0x20000) o = 0; if ((u16)(u32) s & 0x10000) s = 0;")));
        let two = one.replace("s = o;", "s = o; if ((u16)(u32) o & 0x20000) o = 0;");
        assert!(!all(&two).iter().any(|t| t.contains("s = o; if ((u16)(u32) o & 0x40000)")));
    }

    #[test]
    fn a_second_test_takes_another_bit() {
        let out = all(&F.replace("s = o;", "s = o; if ((u16)(u32) s & 0x10000) s = 0;"));
        assert!(out.iter().all(|t| t.contains("& 0x20000)")));
        let out = all(&F.replace("s = o;", "s = o; if ((u16)(u32)(s) & (0x10000 << 0)) s = 0;"));
        assert!(out.iter().all(|t| t.contains("& 0x20000)")));
        let masks: HashSet<usize> = (0..300).map(mask).collect();
        assert!(masks.len() == 300 && masks.iter().all(|m| m & 0xFFFF == 0 && *m < 1 << 31));
    }
}
