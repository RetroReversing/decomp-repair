//! Rust-only repair: the stores of a display-list command that m2c wrote once after an `if`/`else` join, written in
//! each arm (with the value each arm chose), so the arms' commands become whole `w0`/`w1` records.
//!
//! ```text
//! if (c) {                                if (c) {
//!     a = G; q = G + 8;                       { CMD(G++, W0a, W1a); CMD(G++, E3001801, 0x40); }
//!     M2C_FIELD(a, s32 *, 0) = W0a;
//!     G = q; G = q + 8;               ->  } else {
//!     v = 0x40;                               { CMD(G++, W0b, W1b); CMD(G++, E3001801, 0xC0); }
//!     M2C_FIELD(a, s32 *, 4) = W1a;       }
//! } else { ...; v = 0xC0; ... }
//! M2C_FIELD(q, s32 *, 0) = 0xE3001801;
//! M2C_FIELD(q, s32 *, 4) = v;
//! ```
//!
//! Both arms of the original wrote two commands with the same first word of the second one and a different second
//! word, but the scheduler can sink the common store of `w0` below the join and keep the arm's choice in a register
//! (`v`), which m2c reads back as one command's stores after the join. The target writes whole commands in each arm,
//! and the join's stores keep `q` and `v` alive across it (a 2,900-instruction N64 renderer, SN GCC 2.8.1: the one
//! `if (var_s7 != 0)` of this shape scored about 2,000 worse than the same arms written out). `global_command_run`
//! already turns a straight run of cursor stores into `__repair_cmd` records but stops at the join and at the
//! `v = K;` between the arm's stores.
//!
//! Read: an `if { } else { }` followed directly by `M2C_FIELD(q, T, k) = value;` stores whose pointer `q` is assigned
//! in both arms, where every other name in the values is a local the arm sets once to a number (read nowhere else in the
//! function). Each arm gets the stores with its numbers written in and loses the assignments; the arms' cursor runs
//! (and parenthesised `p + 8` steps) are then converted with `global_command_run`, and the child is offered when every
//! store of `q` went with them.
use super::csource::sub;
use super::global_command_run;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, close_paren, finditer, group, re, re_m, Edit};
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "join_command_into_arms",
    families: &["join_command_into_arms"],
    needs: &["source", "name"],
    order: 61,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "join_command_into_arms";
const MAX_SITES: usize = 6;
const NUMBER: &str = r"-?(?:0[xX][0-9a-fA-F]+|\d+)[uU]?";

type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn word(name: &str) -> crate::pyre::Regex {
    re(&format!(r"(?<![\w.>]){}(?!\w)", s(&escape(&cs(name)))))
}

fn skip_ws(t: &[char], mut i: usize) -> usize {
    while i < t.len() && t[i].is_whitespace() {
        i += 1;
    }
    i
}

/// One `if`/`else` with its join stores: arm blocks `(open, past close)`, the stores `(start, end, pointer, value)`.
struct Site {
    arms: [(usize, usize); 2],
    joins: Vec<(usize, usize, String, Text)>,
}

fn sites(clean: &[char], lo: usize, hi: usize) -> Vec<Site> {
    let store = re(&format!(r"M2C_FIELD\(\s*({IDENT})\s*,\s*[^,()]+,\s*{NUMBER}\s*\)\s*=\s*([^;]*);"));
    let mut out = vec![];
    for m in finditer(&re(r"\bif\s*\("), clean, lo, hi) {
        let open = m[1].unwrap() - 1;
        let Some(after) = close_paren(clean, open) else { continue };
        let a = skip_ws(clean, after);
        if clean.get(a) != Some(&'{') {
            continue;
        }
        let Some(a_end) = close(clean, a, '{', '}') else { continue };
        let e = skip_ws(clean, a_end);
        if s(&clean[e..(e + 4).min(clean.len())]) != "else" {
            continue;
        }
        let b = skip_ws(clean, e + 4);
        if clean.get(b) != Some(&'{') {
            continue;
        }
        let Some(b_end) = close(clean, b, '{', '}') else { continue };
        let mut joins = vec![];
        let mut at = skip_ws(clean, b_end);
        while let Some(j) = store.match_at(clean, at) {
            if j[1].unwrap() > hi {
                break;
            }
            let ptr = s(group(clean, &j, 1));
            joins.push((j[0].unwrap(), j[1].unwrap(), ptr, group(clean, &j, 2).to_vec()));
            at = skip_ws(clean, j[1].unwrap());
        }
        if !joins.is_empty() {
            out.push(Site { arms: [(a, a_end), (b, b_end)], joins });
        }
    }
    out
}

/// The arm's interior with the join's stores appended (each value's names replaced by the arm's numbers), the assignments
/// of those names dropped and parenthesised steps unwrapped; `None` when an arm does not fit.
fn rewrite_arm(source: &[char], clean: &[char], arm: (usize, usize), index: usize, names: &[String], pointers: &[String], joins: &[(usize, usize, String, Text)]) -> Option<Text> {
    let interior = &source[arm.0 + 1..arm.1 - 1];
    let cinterior = &clean[arm.0 + 1..arm.1 - 1];
    let split = cinterior.iter().rposition(|c| *c == '\n')? + 1;
    let mut values: Vec<(String, String)> = vec![];
    let mut kept: Text = vec![];
    let unwrap = re(&format!(r"=\s*\(\s*({IDENT}\s*\+\s*{NUMBER})\s*\)\s*;"));
    let mut indent = String::new();
    for line in interior[..split].split_inclusive(|c| *c == '\n') {
        let mut dropped = false;
        for n in names {
            let assign = re(&format!(r"^[ \t]*{}[ \t]*=[ \t]*({NUMBER})[ \t]*;[ \t]*\n$", s(&escape(&cs(n)))));
            if let Some(m) = assign.search(line, 0) {
                if values.iter().any(|(k, _)| k == n) {
                    return None;
                }
                values.push((n.clone(), s(group(line, &m, 1))));
                dropped = true;
            }
        }
        if dropped {
            continue;
        }
        if !line.iter().all(|c| c.is_whitespace()) {
            indent = s(&line[..line.iter().take_while(|c| **c == ' ' || **c == '\t').count()]);
        }
        let fixed = unwrap_parens(&unwrap, line);
        kept.extend_from_slice(&fixed);
    }
    if values.len() != names.len() {
        return None;
    }
    for (a, b, _, value) in joins {
        let mut text = value.clone();
        for (n, k) in &values {
            text = sub(&word(n), &text, &cs(k));
        }
        let head = &source[*a..*b - 1 - value.len()];
        kept.extend(cs(&format!("{indent}{}{};\n", s(head), s(&text))));
    }
    // the pointer each arm shares with the join gets a name per arm, so each arm's run owns its temporaries
    let mut decls = String::new();
    // (global_command_run reads only `temp_` names as the cursor's temporaries, and each arm's must be its own)
    let local = re_m(&format!(r"^[ \t]*void[ \t]*\*[ \t]*({IDENT})[ \t]*;"));
    for m in finditer(&local, &cinterior[..split], 0, split) {
        let n = s(group(&cinterior[..split], &m, 1));
        let own = format!("temp_{n}_arm{index}");
        kept = sub(&word(&n), &kept, &cs(&own));
    }
    for p in pointers {
        let own = format!("temp_{p}_arm{index}");
        kept = sub(&word(p), &kept, &cs(&own));
        decls.push_str(&format!("{indent}void *{own};\n"));
    }
    let first_nl = kept.iter().position(|c| *c == '\n').map_or(0, |p| p + 1);
    let mut text = kept[..first_nl].to_vec();
    text.extend(cs(&decls));
    text.extend_from_slice(&kept[first_nl..]);
    text.extend_from_slice(&interior[split..]);
    Some(text)
}

fn unwrap_parens(re_unwrap: &crate::pyre::Regex, line: &[char]) -> Text {
    let mut out = vec![];
    let mut at = 0;
    for m in re_unwrap.find_all(line) {
        out.extend_from_slice(&line[at..m[0].unwrap()]);
        out.extend(cs(&format!("= {};", s(group(line, &m, 1)))));
        at = m[1].unwrap();
    }
    out.extend_from_slice(&line[at..]);
    out
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end);
    let mut out: Vec<(Text, Text)> = vec![];
    let ident = re(&format!(r"(?<![\w.>])({IDENT})\b"));
    for site in sites(clean, lo, hi).into_iter().take(MAX_SITES) {
        // the names the values read: set once to a number in each arm, read nowhere else
        let mut names: Vec<String> = vec![];
        let mut pointers: Vec<String> = vec![];
        let mut ok = true;
        for (_, _, ptr, value) in &site.joins {
            if !pointers.contains(ptr) {
                pointers.push(ptr.clone());
            }
            for m in finditer(&ident, value, 0, value.len()) {
                let n = s(group(value, &m, 1));
                let assigned = site.arms.iter().all(|a| {
                    re_m(&format!(r"^[ \t]*{}[ \t]*=[ \t]*{NUMBER}[ \t]*;", s(&escape(&cs(&n))))).search(&clean[a.0..a.1], 0).is_some()
                });
                if assigned {
                    if !names.contains(&n) {
                        names.push(n);
                    }
                } else if site.arms.iter().any(|a| re_m(&format!(r"^[ \t]*{}[ \t]*=[^=]", s(&escape(&cs(&n))))).search(&clean[a.0..a.1], 0).is_some()) {
                    ok = false;
                }
            }
        }
        for p in &pointers {
            let assigned = site.arms.iter().all(|a| re_m(&format!(r"^[ \t]*{}[ \t]*=[^=]", s(&escape(&cs(p))))).search(&clean[a.0..a.1], 0).is_some());
            if !assigned {
                ok = false;
            }
        }
        for p in &pointers {
            let total = finditer(&word(p), clean, lo, hi).len();
            let decls = re_m(&format!(r"^[ \t]*[\w ]+\*?[ \t]*\*?{}[ \t]*;", s(&escape(&cs(p))))).find_all(&clean[lo..hi]).len();
            let inside: usize = site.arms.iter().map(|a| finditer(&word(p), clean, a.0, a.1).len()).sum::<usize>()
                + site.joins.iter().map(|(a, b, _, _)| finditer(&word(p), clean, *a, *b).len()).sum::<usize>();
            if total > decls + inside {
                ok = false;
            }
        }
        // a name read anywhere but its assignment in the arms and the join's stores
        for n in &names {
            let total = finditer(&word(n), clean, lo, hi).len();
            let decls = re_m(&format!(r"^[ \t]*[\w ]+\*?[ \t]*{}[ \t]*;", s(&escape(&cs(n))))).find_all(&clean[lo..hi]).len();
            let used = 2 + site.joins.iter().map(|(a, b, _, _)| finditer(&word(n), clean, *a, *b).len()).sum::<usize>();
            if total > decls + used {
                ok = false;
            }
        }
        if !ok {
            continue;
        }
        let mut edits: Vec<Edit> = vec![];
        let mut fits = true;
        for (index, arm) in site.arms.into_iter().enumerate() {
            match rewrite_arm(source, clean, arm, index, &names, &pointers, &site.joins) {
                Some(text) => edits.push((arm.0 + 1, arm.1 - 1, text)),
                None => fits = false,
            }
        }
        if !fits {
            continue;
        }
        for (a, b, _, _) in &site.joins {
            let start = clean[..*a].iter().rposition(|c| *c == '\n').map_or(*a, |p| p + 1);
            let end = if clean.get(*b) == Some(&'\n') { *b + 1 } else { *b };
            edits.push((if clean[start..*a].iter().all(|c| *c == ' ' || *c == '\t') { start } else { *a }, end, vec![]));
        }
        let child = edit(source, &edits);
        let Some(done) = global_command_run::variants(&child, name) else { continue };
        for (_, text) in done {
            let Some(after) = view(&text, name) else { continue };
            let left = pointers.iter().any(|p| {
                re(&format!(r"M2C_FIELD\(\s*{}\s*,", s(&escape(&cs(p))))).search(&after.clean[after.opening..after.end], 0).is_some()
            });
            if !left && text != source && !out.iter().any(|(_, t)| *t == text) {
                out.push((cs(FAMILY), text));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "join_command_into_arms.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "extern void *gDisplayListPtr;\nvoid f(s32 c) {\n    void *p;\n    void *q;\n    s32 v;\n    if (c != 0) {\n        void *a1;\n        a1 = gDisplayListPtr;\n        q = gDisplayListPtr + 8;\n        M2C_FIELD(a1, s32 *, 0) = 0xE7000000;\n        gDisplayListPtr = q;\n        gDisplayListPtr = q + 8;\n        v = 0x40;\n        M2C_FIELD(a1, s32 *, 4) = 0;\n    } else {\n        void *a2;\n        a2 = gDisplayListPtr;\n        q = gDisplayListPtr + 8;\n        M2C_FIELD(a2, s32 *, 0) = 0xE7000000;\n        gDisplayListPtr = q;\n        v = 0xC0;\n        M2C_FIELD(a2, s32 *, 4) = 0;\n        gDisplayListPtr = (q + 8);\n    }\n    M2C_FIELD(q, s32 *, 0) = 0xE3001801;\n    M2C_FIELD(q, s32 *, 4) = v;\n    sMask = 0;\n}\n";

    #[test]
    fn writes_the_join_stores_in_each_arm_as_whole_commands() {
        let res = variants(&cs(SRC), &cs("f"));
        assert_eq!(res.len(), 1, "{res:?}");
        let t = s(&res[0].1);
        assert!(!t.contains("M2C_FIELD(q"), "{t}");
        assert!(t.contains("_g->w0 = 0xE3001801; _g->w1 = (u32) (0x40);"), "{t}");
        assert!(t.contains("_g->w0 = 0xE3001801; _g->w1 = (u32) (0xC0);"), "{t}");
        assert_eq!(t.matches("__repair_cmd *_g").count(), 4, "{t}");
        assert!(t.contains("sMask = 0;"), "{t}");
        assert!(!t.contains("v = 0x"), "{t}");
    }

    #[test]
    fn leaves_a_value_an_arm_does_not_set_to_a_number() {
        let src = SRC.replace("v = 0xC0;", "v = g();");
        assert!(variants(&cs(&src), &cs("f")).is_empty());
        let later = SRC.replace("sMask = 0;", "sMask = v;");
        assert!(variants(&cs(&later), &cs("f")).is_empty());
    }

    #[test]
    fn leaves_a_pointer_one_arm_does_not_set() {
        let src = SRC.replace("        q = gDisplayListPtr + 8;\n        M2C_FIELD(a2", "        M2C_FIELD(a2");
        assert!(variants(&cs(&src), &cs("f")).is_empty());
    }
}
