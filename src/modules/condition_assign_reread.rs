//! Rust-only repair: a read assigned to a local inside an `if` condition, written as the read itself in the condition
//! and again where the body uses the local.
//!
//! KMC GCC 2.7.2 (`-O2 -g`): `if (a->anim != (x = t[14])) { call(a, x & 0xFFFF); }` pins the loaded word in its own
//! pseudo, which the first scheduler hoists above the other load of the compare. The target loads `a->anim` first,
//! which is what `if (a->anim != t[14]) { call(a, t[14] & 0xFFFF); }` gives (cse reuses the one load). Found on a
//! 354-instruction movement handler (a two-arm turn test, 120 -> 0 after `or_arm_split` made the arms).
//! The local must be assigned only in such conditions and read only in the body of the `if` that assigned it, and
//! the array it reads must not be written in that body.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, close_paren, finditer, group, re, Edit};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "condition_assign_reread",
    families: &["condition_assign_reread"],
    needs: &["source", "name"],
    order: 97,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const LIMIT: usize = 6;

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn text(t: &[char]) -> String {
    t.iter().collect()
}

fn words(t: &[char], w: &str) -> Vec<usize> {
    let w: Vec<char> = w.chars().collect();
    let mut out = vec![];
    let mut i = 0;
    while i + w.len() <= t.len() {
        if t[i..i + w.len()] == w[..] && (i == 0 || !is_word(t[i - 1])) && t.get(i + w.len()).is_none_or(|c| !is_word(*c)) {
            out.push(i);
            i += w.len();
        } else {
            i += 1;
        }
    }
    out
}

struct Site {
    open: usize,   // `(` of `(x = E)`
    after: usize,  // one past its `)`
    value: String, // E
    body: (usize, usize),
}

fn reread(source: &[char], clean: &[char], region: (usize, usize), out: &mut Vec<Text>) {
    let head = re(&format!(r"\(\s*(?P<x>{i})\s*=(?!=)\s*(?P<e>{i}\s*\[\s*\w+\s*\])\s*\)", i = IDENT));
    let mut by_var: Vec<(String, Vec<Site>)> = vec![];
    for hit in finditer(&head, clean, region.0, region.1) {
        let (x, e) = (text(group(clean, &hit, 1)), text(group(clean, &hit, 2)));
        let (open, after) = (hit[0].unwrap(), hit[1].unwrap());
        // the `if (` whose condition holds the hit, and its braced body
        let before = &clean[region.0..open];
        let Some(m) = finditer(&re(r"\bif\s*\("), before, 0, before.len()).into_iter().last() else { continue };
        let if_open = region.0 + m[1].unwrap() - 1;
        let Some(cond_end) = close_paren(clean, if_open) else { continue };
        if cond_end <= after {
            continue;
        }
        let mut b = cond_end;
        while clean.get(b).is_some_and(|c| c.is_whitespace()) {
            b += 1;
        }
        if clean.get(b) != Some(&'{') {
            continue;
        }
        let Some(e_end) = close(clean, b, '{', '}') else { continue };
        let site = Site { open, after, value: e, body: (b, e_end) };
        match by_var.iter_mut().find(|(n, _)| *n == x) {
            Some((_, v)) => v.push(site),
            None => by_var.push((x, vec![site])),
        }
    }
    for (x, sites) in by_var {
        let decl = re(&format!(r"(?m)^[ \t]*[A-Za-z_][\w ]*?[\s*]+{x}\s*;[ \t]*\n"));
        let Some(d) = decl.search(clean, 0) else { continue };
        let mut edits: Vec<Edit> = vec![];
        let mut ok = true;
        for o in words(&clean[region.0..region.1], &x) {
            let at = region.0 + o;
            if at >= d[0].unwrap() && at < d[1].unwrap() {
                continue;
            }
            if let Some(s) = sites.iter().find(|s| at > s.open && at < s.after) {
                // the assigned name inside `(x = E)`: handled by the whole-group edit
                let _ = s;
                continue;
            }
            match sites.iter().find(|s| at > s.body.0 && at < s.body.1) {
                Some(s) => {
                    let base: String = s.value.chars().take_while(|c| is_word(*c)).collect();
                    let body = &clean[s.body.0..at];
                    let written = re(&format!(r"\b{base}\b\s*(?:\[[^\]]*\])?\s*(?:[-+*/&|^]|<<|>>)?=[^=]")).search(body, 0).is_some();
                    if written {
                        ok = false;
                        break;
                    }
                    edits.push((at, at + x.len(), cs(&s.value)));
                }
                None => {
                    ok = false;
                    break;
                }
            }
        }
        if !ok {
            continue;
        }
        for s in &sites {
            edits.push((s.open, s.after, cs(&format!("({})", s.value))));
        }
        edits.push((d[0].unwrap(), d[1].unwrap(), vec![]));
        edits.sort();
        out.push(edit(source, &edits));
    }
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let region = (part.opening + 1, part.end);
    let mut v = vec![];
    reread(source, &part.clean, region, &mut v);
    v.truncate(LIMIT);
    v.into_iter().filter(|t| t != source).map(|t| (cs("condition_assign_reread"), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "condition_assign_reread.variants" => {
            let v = variants(&text_of(a[0]), &text_of(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

fn text_of(s: &str) -> Text {
    super::fmt::text(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn a_condition_assignment_is_read_where_it_is_used() {
        let src = "void f(void *a, s32 *t, f32 k) {\n    s32 x;\n    if (k > 0.0f && a->anim != (x = t[14])) {\n        g(a, x & 0xFFFF, 0);\n    } else if (k < 0.0f && a->anim != (x = t[15])) {\n        g(a, x & 0xFFFF, 0);\n    }\n}\n";
        let out = run(src);
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("a->anim != (t[14])") && out[0].contains("g(a, t[14] & 0xFFFF, 0)"));
        assert!(out[0].contains("g(a, t[15] & 0xFFFF, 0)") && !out[0].contains("s32 x;"));
    }

    #[test]
    fn a_local_read_outside_its_body_is_kept() {
        let src = "void f(void *a, s32 *t) {\n    s32 x;\n    if (a->anim != (x = t[14])) {\n        g(a, 0);\n    }\n    h(x);\n}\n";
        assert!(run(src).is_empty());
    }

    #[test]
    fn an_array_written_in_the_body_is_kept() {
        let src = "void f(void *a, s32 *t) {\n    s32 x;\n    if (a->anim != (x = t[14])) {\n        t[14] = 0;\n        g(a, x);\n    }\n}\n";
        assert!(run(src).is_empty());
    }
}
