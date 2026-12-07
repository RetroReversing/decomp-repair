//! guarded_or_else_arm_split: a guarded disjunction that has an `else`, written as one guarded arm per term, each with
//! its own copy of the body:
//!
//! ```text
//! } else if (g && (a || (g && b))) {        } else if ((g) && (a)) {
//!     S                                  ->     S
//! } else {                                  } else if ((g) && ((g && b))) {
//!     T                                         S
//! }                                         } else {
//!                                               T
//!                                           }
//! ```
//!
//! m2c folds the original's two `else if (g && a) S else if (g && b) S` arms into one test, repeating the guard inside
//! the group. Compiled as one test, the inner `g` is proved again and dropped and the field load is kept for both
//! compares; the target re-tests `g` (`li v0,K; bne v1,v0`) and reloads the field before the second compare, which
//! only two separate arms give (their identical bodies are still merged into one block). SN GCC 2.7.2 (as0004, -O1)
//! on a 429-instruction N64 scene-slot builder: 491 -> 16, then exact with its stack-array read fixed (hypothesis:
//! jump threading drops the re-test; not traced in the compiler source). `or_arm_split` splits the guarded form only
//! when no `else` follows, and the flat `(g && a) || (g && b)` form; this is the `else` case.
use super::c_scan::close;
use super::csource::{blank, find, strip};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "guarded_or_else_arm_split";
const LIMIT: usize = 12;
const BODY: usize = 600;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 1001,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;
type Site = (usize, usize, Text);

fn skip_space(clean: &[char], mut at: usize, hi: usize) -> usize {
    while at < hi && clean[at].is_whitespace() {
        at += 1;
    }
    at
}

fn sites(source: &[char], lo: usize, hi: usize) -> Vec<Site> {
    let clean = blank(source);
    let hi = hi.min(clean.len());
    let mut out = vec![];
    let mut at = lo;
    while at + 3 < hi {
        let word_start = at == 0 || !(clean[at - 1].is_ascii_alphanumeric() || clean[at - 1] == '_');
        let open = skip_space(&clean, at + 2, hi);
        if !(word_start && clean[at..].starts_with(&['i', 'f']) && clean.get(open) == Some(&'(')) {
            at += 1;
            continue;
        }
        let Some(end) = close(&clean, open as isize, &['('], &[')']).filter(|e| *e > 0).map(|e| e as usize) else {
            at += 1;
            continue;
        };
        let brace = skip_space(&clean, end + 1, hi);
        let tail = if clean.get(brace) == Some(&'{') {
            close(&clean, brace as isize, &['{'], &['}']).filter(|e| *e > 0).map(|e| e as usize)
        } else {
            None
        };
        let Some(tail) = tail else {
            at = open + 1;
            continue;
        };
        let after = skip_space(&clean, tail + 1, hi);
        let has_else = clean[after.min(hi)..hi].starts_with(&['e', 'l', 's', 'e'])
            && !clean.get(after + 4).is_some_and(|c| c.is_ascii_alphanumeric() || *c == '_');
        let body = &source[brace..tail + 1];
        if has_else && tail - brace <= BODY && !clean[brace..tail + 1].contains(&':') {
            if let Some((guard, base, spans)) = super::or_arm_split::guarded_group(&clean[open + 1..end]) {
                let g = strip(&source[open + 1..open + 1 + guard]);
                let arms: Vec<Text> = spans
                    .iter()
                    .map(|(a, b)| {
                        let mut t = cs("if ((");
                        t.extend_from_slice(g);
                        t.extend(cs(") && ("));
                        t.extend_from_slice(strip(&source[open + 1 + base + a..open + 1 + base + b]));
                        t.extend(cs(")) "));
                        t.extend_from_slice(body);
                        t
                    })
                    .collect();
                out.push((at, tail + 1, arms.join(&cs(" else ")[..])));
            }
        }
        at = open + 1;
    }
    out
}

fn apply(source: &[char], picks: &[&Site]) -> Text {
    let mut s = source.to_vec();
    for (a, b, t) in picks.iter().rev() {
        let mut n = s[..*a].to_vec();
        n.extend_from_slice(t);
        n.extend_from_slice(&s[*b..]);
        s = n;
    }
    s
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(span) = find(source, name) else { return vec![] };
    if !source.windows(2).any(|w| w == ['|', '|']) {
        return vec![];
    }
    let found = sites(source, span.0, span.1);
    let mut apart: Vec<&Site> = vec![];
    for s in &found {
        if apart.last().map_or(true, |l| s.0 >= l.1) {
            apart.push(s);
        }
    }
    let mut picks: Vec<Vec<&Site>> = vec![];
    if apart.len() > 1 {
        picks.push(apart);
    }
    picks.extend(found.iter().map(|s| vec![s]));
    picks.iter().take(LIMIT).map(|p| (cs(FAMILY), apply(source, p))).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "guarded_or_else_arm_split.variants" => {
            Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn splits_the_guarded_group_before_an_else() {
        let src = "void f(s32 *p) {\n    if (x == 1) {\n        y = 0;\n    } else if ((page == 0x16) && ((p[4] == page) || ((page == 0x16) && (p[4] == 0x19)))) {\n        y = 1;\n    } else {\n        y = 2;\n    }\n}\n";
        let out = all(src);
        assert_eq!(out.len(), 1);
        assert!(out[0].contains(
            "} else if (((page == 0x16)) && ((p[4] == page))) {\n        y = 1;\n    } else if (((page == 0x16)) && (((page == 0x16) && (p[4] == 0x19)))) {\n        y = 1;\n    } else {\n        y = 2;\n    }"
        ), "{}", out[0]);
    }

    #[test]
    fn leaves_groups_without_else_and_labelled_bodies() {
        assert!(all("void f(void) {\n    if (g && (a || b)) {\n        y = 1;\n    }\n}\n").is_empty());
        assert!(all("void f(void) {\n    if (g && (a || b)) {\nL:\n        y = 1;\n    } else {\n        y = 2;\n    }\n}\n").is_empty());
    }
}
