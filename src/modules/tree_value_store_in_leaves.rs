//! Rust-only repair: a local that every leaf of a `switch` or an `if` tree sets and one store after the tree reads, written as
//! the store in each leaf.
//!
//! ```text
//! switch (rank) {                              switch (rank) {
//! case 1:                                      case 1:
//!     if (f & 8) { v = -1; } else { v = 4; }       if (f & 8) { G = -1; } else { G = 4; }
//!     break;                                ->     break;
//! default:                                     default:
//!     v = 9;                                       G = 9;
//! }                                            }
//! G = v;
//! ```
//!
//! Why (KMC GCC 2.7.2 `-O2`): jump2 joins equal stores at the ends of the leaves, so the target still shows one store most
//! leaves share, and m2c reads that as a value stored after the tree. But a leaf whose constant already sits in a register
//! keeps a store of its own, and leaves of other arms that store the same global share it too. An N64 menu routine
//! with three such switches: 10125 -> 0, all leaves together.
//!
//! Not a rule: the leaves are at any depth and in any number, and every path has to set the local.
//!
//! Offered when the tree has a `default` or an `else` on every path, each path ends with the assignment, the local is
//! named nowhere else in the tree, and nothing in the function reads it but such stores.

use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{close, close_paren, group, re, rstrip};
use super::{escape, RustRepairMeta};

const FAMILY: &str = "tree_value_store_in_leaves";
const IDENT: &str = r"[A-Za-z_]\w*";
const LIMIT: usize = 8;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 641,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;
type Edit = (usize, usize, Text);

fn t(x: &str) -> Text {
    x.chars().collect()
}

fn string(x: &[char]) -> String {
    x.iter().collect()
}

/// The assignments that end each path of a tree.
struct Leaves<'a> {
    clean: &'a [char],
    local: String,
    /// Each `local = VALUE;`: its span and the value's.
    found: Vec<((usize, usize), (usize, usize))>,
}

impl Leaves<'_> {
    fn starts(&self, at: usize, end: usize, pattern: &str) -> Option<usize> {
        re(pattern).match_at(&self.clean[at..end], 0).map(|m| at + m[1].unwrap())
    }

    fn skip(&self, at: usize, end: usize) -> usize {
        (at..end).find(|&i| !self.clean[i].is_whitespace()).unwrap_or(end)
    }

    fn names(&self, from: usize, to: usize) -> bool {
        re(&format!(r"\b{}\b", self.local)).search(&self.clean[from..to], 0).is_some()
    }

    /// Where the statement at `at` ends; `None` at a label or an unbalanced bracket.
    fn stop(&self, at: usize, end: usize) -> Option<usize> {
        if self.clean[at] == '{' {
            return close(self.clean, at, '{', '}').filter(|&e| e <= end);
        }
        if let Some(open) = self.starts(at, end, r"(?:if|switch|while|for)\s*\(") {
            let after = self.skip(close_paren(self.clean, open - 1)?, end);
            let stop = if after < end { self.stop(after, end)? } else { return None };
            let next = self.skip(stop, end);
            return match self.starts(at, end, r"if\b").and(self.starts(next, end, r"else\b")) {
                Some(other) => self.stop(self.skip(other, end), end),
                None => Some(stop),
            };
        }
        if self.starts(at, end, r"do\b").is_some() || self.starts(at, end, &format!(r"(?:case\b|default\b|{IDENT}\s*:(?!:))")).is_some() {
            return None;
        }
        let stop = (at..end).find(|&i| self.clean[i] == ';')?;
        (!self.clean[at..stop].iter().any(|c| matches!(c, '{' | '}'))).then_some(stop + 1)
    }

    /// Whether the statements in `at..end` end by setting the local on every path, and name it nowhere else.
    fn sequence(&mut self, at: usize, end: usize) -> bool {
        let mut at = self.skip(at, end);
        while at < end {
            let Some(stop) = self.stop(at, end) else { return false };
            let next = self.skip(stop, end);
            if next >= end {
                return self.statement(at, stop);
            }
            if self.names(at, stop) {
                return false;
            }
            at = next;
        }
        false
    }

    fn statement(&mut self, at: usize, end: usize) -> bool {
        if self.clean[at] == '{' {
            return self.sequence(at + 1, end - 1);
        }
        if let Some(open) = self.starts(at, end, r"if\s*\(") {
            let Some(after) = close_paren(self.clean, open - 1).filter(|&a| !self.names(open, a)) else { return false };
            let then = self.skip(after, end);
            let Some(stop) = self.stop(then, end) else { return false };
            let Some(other) = self.starts(self.skip(stop, end), end, r"else\b") else { return false };
            return self.statement(then, stop) && self.statement(self.skip(other, end), end);
        }
        if let Some(open) = self.starts(at, end, r"switch\s*\(") {
            let Some(after) = close_paren(self.clean, open - 1).filter(|&a| !self.names(open, a)) else { return false };
            let body = self.skip(after, end);
            return self.clean.get(body) == Some(&'{') && self.cases(body + 1, end - 1);
        }
        let local = self.local.clone();
        let Some(m) = re(&format!(r"^{local}\s*=(?!=)\s*([^;]*);\Z")).match_at(&self.clean[at..end], 0) else { return false };
        let value = (at + m[2].unwrap(), at + m[3].unwrap());
        if self.names(value.0, value.1) {
            return false;
        }
        self.found.push(((at, end), value));
        true
    }

    fn cases(&mut self, at: usize, end: usize) -> bool {
        let mut at = self.skip(at, end);
        let mut default = false;
        while at < end {
            // the labels of one arm
            let from = at;
            while let Some(after) = self.starts(at, end, r"(?:case\b[^:;{}]*|default\s*):") {
                default |= self.starts(at, end, r"default\b").is_some();
                at = self.skip(after, end);
            }
            if at == from {
                return false;
            }
            let body = at;
            let mut last = at;
            loop {
                if at >= end || self.starts(at, end, r"(?:case|default)\b").is_some() {
                    // only the last arm may leave without a `break`
                    if at < end {
                        return false;
                    }
                    break;
                }
                if let Some(after) = self.starts(at, end, r"break\s*;") {
                    at = self.skip(after, end);
                    break;
                }
                let Some(stop) = self.stop(at, end) else { return false };
                last = stop;
                at = self.skip(stop, end);
            }
            if !self.sequence(body, last) {
                return false;
            }
        }
        default
    }
}

/// Where the `switch` or the `if` chain whose last brace is at `end - 1` starts.
fn tree_start(clean: &[char], opening: usize, end: usize) -> Option<usize> {
    let mut end = end;
    loop {
        let mut depth = 0i64;
        let open = (opening + 1..end).rev().find(|&i| {
            depth += (clean[i] == '}') as i64 - (clean[i] == '{') as i64;
            depth == 0
        })?;
        let mut head = rstrip(&clean[..open]);
        if head.last() == Some(&')') {
            let hits = re(r"\b(?:if|switch|while|for)\s*\(").find_all(&clean[opening..open]);
            let hit = hits.iter().rev().find(|m| close_paren(clean, opening + m[1].unwrap() - 1) == Some(head.len()))?;
            let at = opening + hit[0]?;
            head = rstrip(&clean[..at]);
            if !head.ends_with(&['e', 'l', 's', 'e']) {
                return Some(at);
            }
        }
        if !head.ends_with(&['e', 'l', 's', 'e']) {
            return None;
        }
        let before = rstrip(&head[..head.len() - 4]);
        if before.last() != Some(&'}') {
            return None;
        }
        end = before.len();
    }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let (clean, opening, end) = (&part.clean, part.opening, part.end);
    let body = &clean[opening..end];
    let store = re(&format!(r"(?<=\}})(\s*)({IDENT}(?:\[[^\]\n;]*\]|(?:->|\.){IDENT})*)\s*=\s*((?:\(\s*\w+\s*\)\s*)?)({IDENT})\s*;"));
    // each store after a tree: the local it reads and the edits that move it
    let mut sites: Vec<(String, Vec<Edit>)> = vec![];
    for m in store.find_all(body) {
        let local = string(group(body, &m, 4));
        let named = string(&escape(&t(&local)));
        let to = group(body, &m, 2);
        if re(&format!(r"\b{named}\b")).search(to, 0).is_some() || re(&format!(r"[;{{]\s*(?:(?:un)?signed\s+)?{IDENT}\s+{named}\s*[;,=]")).search(body, 0).is_none() {
            continue;
        }
        let tree_end = opening + m[0].unwrap();
        let Some(start) = tree_start(clean, opening, tree_end) else { continue };
        let mut leaves = Leaves { clean, local: named, found: vec![] };
        if !leaves.statement(start, tree_end) || leaves.found.len() < 2 {
            continue;
        }
        let cast = group(body, &m, 3);
        // a cast binds only the first operand of `a >> 6`
        let leaf = |value: &[char]| {
            let bare = cast.is_empty() || re(r"\s*-?\s*[\w.]+\s*\Z").match_at(value, 0).is_some();
            if bare { value.to_vec() } else { [&t("("), value, &t(")")].concat() }
        };
        let mut edits: Vec<Edit> = leaves
            .found
            .iter()
            .map(|&((a, b), value)| (a, b, [to, &t(" = "), cast, &leaf(&source[value.0..value.1]), &t(";")].concat()))
            .collect();
        edits.push((tree_end, opening + m[1].unwrap(), vec![]));
        sites.push((local, edits));
    }
    // every read of the local is one of those stores
    let sound = |local: &str| {
        let named = string(&escape(&t(local)));
        let reads = re(&format!(r"(?<![\w.>]){named}\b(?!\s*=(?!=))")).find_all(body).len();
        let declared = re(&format!(r"[;{{]\s*(?:(?:un)?signed\s+)?{IDENT}\s+{named}\s*;")).find_all(body).len();
        reads == declared + sites.iter().filter(|s| s.0 == local).count()
    };
    let sites: Vec<Vec<Edit>> = sites.iter().filter(|s| sound(&s.0)).map(|s| s.1.clone()).collect();
    let mut out = vec![];
    if sites.len() > 1 {
        out.push(sites.concat());
    }
    out.extend(sites);
    out.into_iter().take(LIMIT).map(|edits| (FAMILY.to_string(), edit(source, &edits))).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "tree_value_store_in_leaves.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, x)| tuple(&[s(&t(f)), s(x)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MENU: &str = "void menu(s32 f) {\n    s32 v;\n    switch (rank) {\n    case 1:\n    case 4:\n        if (f & 8) {\n            step();\n            v = -1;\n        } else if (f & 4) {\n            v = 3;\n        } else {\n            v = 4;\n        }\n        break;\n    default:\n        v = 9;\n        break;\n    }\n    G = v;\n    end();\n}\n";

    fn children(source: &str) -> Vec<String> {
        variants(&t(source), &t("menu")).into_iter().map(|(_, x)| string(&x)).collect()
    }

    #[test]
    fn each_leaf_of_the_tree_stores_its_own_value() {
        let out = children(MENU);
        assert_eq!(out.len(), 1, "{out:?}");
        assert_eq!(out[0], MENU.replace("    G = v;\n", "").replace("v = -1", "G = -1").replace("v = 3", "G = 3").replace("v = 4", "G = 4").replace("v = 9", "G = 9"));
        let ifs = children("void menu(s32 f) {\n    s32 v;\n    if (f) {\n        v = 1;\n    } else {\n        v = 2;\n    }\n    p->m = (s16) v;\n}\n");
        assert!(ifs[0].contains("        p->m = (s16) 1;\n    } else {\n        p->m = (s16) 2;\n    }\n}"), "{}", ifs[0]);
        // two trees over one local: together first, then each alone
        let two = children(&MENU.replace("    end();\n", "    if (f) {\n        v = 1;\n    } else {\n        v = 2;\n    }\n    H = v;\n"));
        assert_eq!(two.len(), 3);
        assert!(!two[0].contains("v = ") && two[0].contains("H = 2;"), "{}", two[0]);
    }

    #[test]
    fn a_path_that_does_not_set_the_local_leaves_the_store() {
        assert!(children(&MENU.replace("default:", "case 2:")).is_empty());
        assert!(children(&MENU.replace("        break;\n    default", "    default")).is_empty(), "it falls through");
        assert!(children(&MENU.replace("v = 4;", "step();")).is_empty());
        assert!(children(&MENU.replace("step();", "step(v);")).is_empty());
        assert!(children(&MENU.replace("end();", "end(v);")).is_empty());
        assert!(children(&MENU.replace("v = 4;", "goto out;")).is_empty());
    }
    #[test]
    fn a_cast_covers_the_whole_leaf() {
        let out = children("void menu(s32 f) {\n    s32 v;\n    if (f) {\n        v = f >> 6;\n    } else {\n        v = 2;\n    }\n    G = (s8) v;\n}\n");
        assert!(out[0].contains("G = (s8) (f >> 6);") && out[0].contains("G = (s8) 2;"), "{}", out[0]);
    }
}
