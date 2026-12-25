//! Rust-only repair: a field tested and re-read in the arms read once into an existing float local that is dead there.
//!
//! ```text
//! if (p->f > 0.0f) {          k = p->f;
//!     g((1.0f - p->f) * A);   if (k > 0.0f) {
//! } else {                ->      g((1.0f - k) * A);
//!     g((p->f + 1.0f) * B);   } else {
//! }                               g((k + 1.0f) * B);
//!                             }
//! ```
//!
//! The source reused a variable it had at hand, so the load lands in that variable's saved register. Case: an N64
//! physics function under KMC GCC 2.7.2 -g, 505 -> 0; no other family picks a local that is only free at that point.
//!
//! The local is declared `f32 k;`, its next mention after the whole `if` is a plain assignment (or there is none), and
//! if the `if` sits in a loop, the loop's first mention of it is a plain assignment too. The arms make no call and do
//! not write the field. At most twelve children.
use super::arm_flow_kit::matching;
use super::integer_repair_support::view;
use super::pattern_repairs::{finditer, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "field_test_into_dead_local",
    families: &["field_test_into_dead_local"],
    needs: &["source", "name"],
    order: 99,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "field_test_into_dead_local";
const LIMIT: usize = 12;

/// Where `word` (a name or a member chain) stands whole in `text[from..]`.
fn hits(text: &str, word: &str, from: usize) -> Vec<usize> {
    let b = text.as_bytes();
    let part = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    text[from..]
        .match_indices(word)
        .map(|(p, _)| from + p)
        .filter(|&p| {
            let end = p + word.len();
            let before = p == 0 || !(part(b[p - 1]) || b[p - 1] == b'.' || text[..p].ends_with("->"));
            let after = end >= b.len() || !(part(b[end]) || b[end] == b'.' || text[end..].starts_with("->") || b[end] == b'[');
            before && after
        })
        .collect()
}

/// Whether the mention at `at` is the target of a plain `=`.
fn assigned(text: &str, at: usize, len: usize) -> bool {
    let after = text[at + len..].trim_start();
    after.starts_with('=') && !after.starts_with("==") && !text[at + len..].is_empty()
}

fn writes(text: &str, word: &str) -> bool {
    hits(text, word, 0).iter().any(|&p| {
        let after = text[p + word.len()..].trim_start();
        let before = text[..p].trim_end();
        assigned(text, p, word.len())
            || ["+=", "-=", "*=", "/=", "++", "--"].iter().any(|op| after.starts_with(op))
            || before.ends_with("++")
            || before.ends_with("--")
            || (before.ends_with('&') && !before.ends_with("&&"))
    })
}

fn has_call(text: &str) -> bool {
    let chars = cs(text);
    finditer(&re(r"\b([A-Za-z_]\w*)\s*\("), &chars, 0, chars.len()).iter().any(|m| {
        let name = &text[m[2].unwrap_or(0)..m[3].unwrap_or(0)];
        !matches!(name, "if" | "sizeof" | "while" | "for" | "switch" | "return")
    })
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let (open, end) = (part.opening, part.end.min(source.len()));
    let text: String = part.clean.iter().collect();
    if !text.is_ascii() {
        return vec![];
    }
    let clean = &part.clean;
    let locals: Vec<String> = finditer(&re(r"(?m)^[ \t]*f32[ \t]+([A-Za-z_]\w*)[ \t]*;"), clean, open, end)
        .iter()
        .filter_map(|m| Some(text[m[2]?..m[3]?].to_string()))
        .collect();
    if locals.is_empty() {
        return vec![];
    }
    // loop bodies, as (from the `{`, to its `}`)
    let loops: Vec<(usize, usize)> = finditer(&re(r"\b(?:for|while|do)\b[^;{}]*(?:;[^;{}]*;[^{}]*)?\{"), clean, open, end)
        .iter()
        .filter_map(|m| {
            let brace = m[1]? - 1;
            Some((brace, matching(clean, brace)?))
        })
        .collect();
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    let test = re(r"\bif\s*\(\s*((?:[A-Za-z_]\w*)(?:(?:->|\.)\w+)+)\s*(?:[<>]=?|[=!]=)\s*[-\w.]+\s*\)\s*\{");
    for m in finditer(&test, clean, open, end) {
        let (Some(start), Some(stop), Some(a), Some(b)) = (m[0], m[1], m[2], m[3]) else { continue };
        let field = &text[a..b];
        let before = text[open + 1..start].trim_end();
        if before.ends_with("else") || before.ends_with(')') {
            continue;
        }
        let Some(mut close) = matching(clean, stop - 1) else { continue };
        let rest = text[close + 1..].trim_start();
        if let Some(tail) = rest.strip_prefix("else") {
            if !tail.trim_start().starts_with('{') {
                continue;
            }
            let brace = close + 1 + text[close + 1..].find('{').unwrap_or(0);
            let Some(other) = matching(clean, brace) else { continue };
            close = other;
        }
        let arms = &text[stop..close];
        let reads = hits(arms, field, 0).len();
        if reads == 0 || has_call(arms) || writes(arms, field) {
            continue;
        }
        for local in &locals {
            if !hits(&text[..close], local, start).is_empty() {
                continue;
            }
            let dead_after = hits(&text[..end], local, close).first().is_none_or(|&p| assigned(&text, p, local.len()));
            let dead_around = loops.iter().filter(|(s, e)| *s < start && close < *e).all(|(s, e)| {
                hits(&text[..*e], local, *s).first().is_none_or(|&p| assigned(&text, p, local.len()))
            });
            if !dead_after || !dead_around {
                continue;
            }
            let mut spots = hits(&text[..close], field, start);
            spots.sort_unstable();
            let mut new: Vec<char> = source[..start].to_vec();
            let line = text[..start].rfind('\n').map_or("", |p| &text[p + 1..start]);
            new.extend(format!("{local} = {field};\n{}", if line.trim().is_empty() { line } else { "" }).chars());
            let mut from = start;
            for p in spots {
                new.extend_from_slice(&source[from..p]);
                new.extend(local.chars());
                from = p + field.len();
            }
            new.extend_from_slice(&source[from..]);
            out.push((cs(FAMILY), new));
            if out.len() >= LIMIT {
                return out;
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "field_test_into_dead_local.variants" => {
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
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn a_dead_local_takes_the_field() {
        let src = "void f(S *p) {\n    f32 k;\n    k = 2.0f;\n    g(k);\n    if (p->a.v > 0.0f) {\n        p->out = 1.0f - p->a.v;\n    } else {\n        p->out = p->a.v + 1.0f;\n    }\n    k = 3.0f;\n    g(k);\n}\n";
        let r = run(src);
        assert_eq!(r.len(), 1);
        assert!(r[0].contains("    k = p->a.v;\n    if (k > 0.0f) {\n        p->out = 1.0f - k;\n    } else {\n        p->out = k + 1.0f;\n    }"), "{}", r[0]);
    }

    #[test]
    fn a_live_local_is_left_alone() {
        assert!(run("void f(S *p) {\n    f32 k;\n    k = 2.0f;\n    if (p->v > 0.0f) {\n        p->out = p->v;\n    }\n    g(k);\n}\n").is_empty());
    }
}
