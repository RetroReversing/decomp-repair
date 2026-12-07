//! arm_store_base_pointer: an `if`/`else` whose two arms both store an element of one global array `G[..] = ...`,
//! rewritten with a pointer local `T *G_base = G;` declared in a block around the `if` and the arms' stores written
//! through it, while the condition keeps reading the global itself. Hypothesis (not checked in the compiler source):
//! with the stores through a register-held base, GCC 2.7.2's cse keeps `&G` in a register and addresses the
//! condition's constant element through it (`lbu $v0, 0xb($a1)`), where the plain global spelling folds that
//! element into its own `lui %hi(G+0xb)` pair. Found on a slot-menu step (SN GCC 2.7.2 `-O1`: 1055 to 0 after
//! `join_tail_arm_split` had split a shared `(idx + n) % 4` store into the arms). Three children: only the stores'
//! targets through the local (the one that matched there), every use in the arms, and every use in the then arm
//! with only the store's target in the else arm.

use super::csource::{blank, find};
use super::pattern_repairs::{close, finditer, group, re, span};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "arm_store_base_pointer",
    families: &["arm_store_base_pointer"],
    needs: &["source", "name"],
    order: 158,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "arm_store_base_pointer";
const LIMIT: usize = 9;
type S = Vec<char>;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// Global arrays declared `extern T name[...];` with a one-word element type.
fn arrays(clean: &[char]) -> Vec<(String, String)> {
    let decl = re(r"\bextern\s+((?:unsigned\s+|signed\s+)?[A-Za-z_]\w*)\s+([A-Za-z_]\w*)\s*\[[^\]\[;]*\]\s*;");
    finditer(&decl, clean, 0, clean.len())
        .iter()
        .map(|m| (st(group(clean, m, 1)), st(group(clean, m, 2))))
        .filter(|(t, _)| !matches!(t.as_str(), "struct" | "union" | "enum" | "volatile" | "const"))
        .collect()
}

fn word_at(t: &[char], at: usize, w: &[char]) -> bool {
    t.len() >= at + w.len()
        && &t[at..at + w.len()] == w
        && (at == 0 || !(t[at - 1].is_alphanumeric() || t[at - 1] == '_' || t[at - 1] == '.' || t[at - 1] == '>' || t[at - 1] == '&'))
        && t.get(at + w.len()).map_or(true, |c| !(c.is_alphanumeric() || *c == '_'))
}

/// Uses `G[` inside `arm` (clean text), each with whether it starts a store `G[..] = ...`.
fn uses(arm: &[char], g: &[char]) -> Vec<(usize, bool)> {
    let mut out = vec![];
    let mut i = 0;
    while i + g.len() <= arm.len() {
        if word_at(arm, i, g) {
            let mut j = i + g.len();
            while j < arm.len() && arm[j].is_whitespace() {
                j += 1;
            }
            if arm.get(j) == Some(&'[') {
                let Some(end) = close(arm, j, '[', ']') else { return vec![] };
                let mut k = end;
                while k < arm.len() && arm[k].is_whitespace() {
                    k += 1;
                }
                let store = arm.get(k) == Some(&'=') && arm.get(k + 1) != Some(&'=');
                let mut b = i;
                while b > 0 && arm[b - 1].is_whitespace() {
                    b -= 1;
                }
                let starts = b == 0 || matches!(arm[b - 1], ';' | '{' | '}');
                out.push((i, store && starts));
                i = end;
                continue;
            }
        }
        i += 1;
    }
    out
}

fn skip_ws(t: &[char], mut i: usize) -> usize {
    while i < t.len() && t[i].is_whitespace() {
        i += 1;
    }
    i
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(S, S)> {
    let Some((lo, hi)) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let hi = hi.min(clean.len());
    let globals = arrays(&clean[..lo]);
    if globals.is_empty() {
        return vec![];
    }
    let iff = re(r"\bif\s*\(");
    let mut out: Vec<(S, S)> = vec![];
    for m in finditer(&iff, &clean, lo, hi) {
        let (start, open) = span(&m, 0);
        let Some(cond_end) = close(&clean, open - 1, '(', ')') else { continue };
        let then_open = skip_ws(&clean, cond_end);
        if clean.get(then_open) != Some(&'{') {
            continue;
        }
        let Some(then_end) = close(&clean, then_open, '{', '}') else { continue };
        let e = skip_ws(&clean, then_end);
        if !(clean.len() >= e + 4 && st(&clean[e..e + 4]) == "else") {
            continue;
        }
        let else_open = skip_ws(&clean, e + 4);
        if clean.get(else_open) != Some(&'{') {
            continue;
        }
        let Some(else_end) = close(&clean, else_open, '{', '}') else { continue };
        if else_end > hi {
            continue;
        }
        for (ty, g) in &globals {
            let gc = cs(g);
            let local = format!("{g}_base");
            if st(&clean[lo..hi]).contains(&local) {
                continue;
            }
            let a = uses(&clean[then_open..then_end], &gc);
            let b = uses(&clean[else_open..else_end], &gc);
            if !a.iter().any(|u| u.1) || !b.iter().any(|u| u.1) {
                continue;
            }
            // (then arm: every use?, else arm: every use?)
            for (all_a, all_b) in [(false, false), (true, true), (true, false)] {
                let mut at: Vec<usize> = vec![];
                at.extend(a.iter().filter(|u| all_a || u.1).map(|u| then_open + u.0));
                at.extend(b.iter().filter(|u| all_b || u.1).map(|u| else_open + u.0));
                at.sort_unstable_by(|x, y| y.cmp(x));
                let mut text: S = source[start..else_end].to_vec();
                for p in &at {
                    let p = p - start;
                    text.splice(p..p + gc.len(), local.chars());
                }
                let mut s: S = source[..start].to_vec();
                s.extend(cs(&format!("{{\n    {ty} *{local} = {g};\n    ")));
                s.extend(text);
                s.extend(cs("\n    }"));
                s.extend_from_slice(&source[else_end..]);
                if s != source && !out.iter().any(|o| o.1 == s) {
                    out.push((cs(FAMILY), s));
                }
            }
        }
    }
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "arm_store_base_pointer.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "extern u8 idx[];\nvoid f(void) {\n    if (idx[0xB] != 0) {\n        idx[0] = (idx[0] + 5) % 4;\n    } else {\n        idx[0] = (idx[0] + 3) % 4;\n    }\n}\n";

    #[test]
    fn writes_the_arm_stores_through_a_base_local() {
        let res = variants(&cs(SRC), &cs("f"));
        assert_eq!(res.len(), 3);
        let t: String = res[0].1.iter().collect();
        assert!(t.contains("{\n    u8 *idx_base = idx;\n    if (idx[0xB] != 0) {"), "{t}");
        assert!(t.contains("idx_base[0] = (idx[0] + 5) % 4;"), "{t}");
        assert!(t.contains("idx_base[0] = (idx[0] + 3) % 4;"), "{t}");
        let all: String = res[1].1.iter().collect();
        assert!(all.contains("idx_base[0] = (idx_base[0] + 3) % 4;"), "{all}");
        assert!(all.contains("if (idx[0xB] != 0)"), "{all}");
        let mixed: String = res[2].1.iter().collect();
        assert!(mixed.contains("idx_base[0] = (idx_base[0] + 5) % 4;"), "{mixed}");
        assert!(mixed.contains("idx_base[0] = (idx[0] + 3) % 4;"), "{mixed}");
    }

    #[test]
    fn leaves_an_if_whose_else_arm_stores_nothing_there() {
        let src = "extern u8 idx[];\nvoid f(void) {\n    if (idx[1]) {\n        idx[0] = 1;\n    } else {\n        g();\n    }\n}\n";
        assert!(variants(&cs(src), &cs("f")).is_empty());
    }

    #[test]
    fn leaves_a_comparison_alone() {
        let src = "extern u8 idx[];\nvoid f(void) {\n    if (x) {\n        y = idx[0] == 1;\n    } else {\n        y = idx[0] == 2;\n    }\n}\n";
        assert!(variants(&cs(src), &cs("f")).is_empty());
    }
}
