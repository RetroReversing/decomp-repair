//! Rust-only repair: a value m2c chooses in an `if` tree with jumps between its arms, then stores (or passes, or returns)
//! once, written at each leaf of the tree, two leaves of one test as a `?:`.
//!
//! ```text
//! if (p != 0) {                                 if (p != 0) {
//!     if (t != 0) {                                 if (t != 0) {
//!         if (x == 1) v = 3; else goto l;               G = (x == 1) ? 3 : D;
//!     } else {                                      } else {
//!         v = 1;                        ->              G = 1;
//!     }                                             }
//!     G = v;                                    } else {
//! } else {                                          G = (x == 1) ? 3 : D;
//!     if (x == 1) w = 3; else { l: w = D; }     }
//!     G = w;
//! }
//! ```
//!
//! GCC's cross-jumping merges the equal arms of a tree the source wrote out, and m2c shows that as a jump into the other
//! arm with the value in a carrier local. Copying the arm (`goto_arm_statement_copy`), moving the store into the arms
//! (`join_tail_arm_split`) and the `?:` (`ternary_argument`) each make the code worse or no better alone (320 -> 810 -> 660
//! -> 150 on a settings routine built with KMC GCC 2.7.2), so this writes the end of the three as one child.
//!
//! Every path from the tree's head is walked: it may test side-effect-free conditions and set plain locals, and ends with
//! one statement that reads the carrier. Declined unless a jump goes into the tree's own arms, when the leaves' statements
//! differ in more than the value, or when a carrier is read afterwards.
use std::collections::{BTreeSet, HashMap};

use super::goto_structure_repairs::{indent_of, paths, Arena, TI};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, re, slice, Edit};
use super::pure_ladder_one_condition::{bare, changes, converted, grouped, has_call, not, parts, read_in, st, through, types, Env};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "goto_value_tree_into_leaves",
    families: &["goto_value_tree_into_leaves"],
    needs: &["source", "name"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

const FAMILY: &str = "goto_value_tree_into_leaves";
const LIMIT: usize = 4;
const MAX_LEAVES: usize = 12;

#[derive(Clone, PartialEq, Debug)]
enum Tree {
    /// the statement's text before the value, the value, the text after it
    Leaf(String, String, String),
    Test(String, Box<Tree>, Box<Tree>),
}

struct Walk<'a> {
    clean: &'a [char],
    arena: &'a Arena,
    trails: &'a [Vec<TI>],
    types: &'a HashMap<String, String>,
    root: usize,
    steps: usize,
    leaves: usize,
    carriers: BTreeSet<String>,
    /// Where the last statement the paths read ends.
    end: usize,
    after: usize,
}

impl Walk<'_> {
    fn assign(&mut self, text: &str, env: &mut Env) -> Option<()> {
        let t = cs(text.trim());
        let m = re(&format!(r"({IDENT})\s*=(?!=)\s*")).match_at(&t, 0)?;
        let name = st(&t[m[2]?..m[3]?]);
        let ty = self.types.get(&name)?.clone();
        let value = st(&t[m[1]?..]);
        if changes(&value) || has_call(&value) {
            return None;
        }
        self.carriers.insert(name.clone());
        env.insert(name, converted(&bare(&through(&value, env)), &ty));
        Some(())
    }

    fn test(&mut self, text: &str, env: Env, yes: &[TI], no: &[TI]) -> Option<Tree> {
        let t = bare(text);
        let commas = parts(&t, ",");
        let mut env = env;
        for c in &commas[..commas.len() - 1] {
            self.assign(c, &mut env)?;
        }
        let last = &commas[commas.len() - 1];
        if changes(last) || has_call(last) {
            return None;
        }
        let shown = bare(&through(last, &env));
        let a = self.from(yes, env.clone())?;
        let b = self.from(no, env)?;
        Some(if a == b { a } else { Tree::Test(shown, Box::new(a), Box::new(b)) })
    }

    fn from(&mut self, trail: &[TI], env: Env) -> Option<Tree> {
        let mut env = env;
        let mut trail = trail.to_vec();
        let mut left = false;
        loop {
            self.steps += 1;
            if self.steps > 1500 {
                return None;
            }
            let at = *trail.last()?;
            let Some(&s) = self.arena.lists[at.list].get(at.idx) else {
                if left {
                    return None;
                }
                trail.pop();
                let up = trail.last_mut()?;
                let owner = up.owner?;
                if !matches!(self.arena.sts[owner].kind, "if" | "block") {
                    return None;
                }
                left = owner == self.root;
                *up = TI { list: up.list, idx: up.idx + 1, owner: None };
                continue;
            };
            let kind = self.arena.sts[s].kind;
            if left && kind != "simple" {
                return None;
            }
            match kind {
                "label" => {}
                "goto" => {
                    let target = self.arena.sts[s].target.clone()?;
                    let label = (0..self.arena.sts.len()).find(|&l| self.arena.sts[l].kind == "label" && self.arena.name(l) == target.as_slice())?;
                    if self.arena.sts[label].start < self.arena.sts[s].start || self.arena.sts[label].start >= self.arena.sts[self.root].end {
                        return None;
                    }
                    trail = self.trails[label].clone();
                }
                "simple" => {
                    let raw = st(slice(self.clean, self.arena.sts[s].start, self.arena.sts[s].end));
                    let text = raw.trim().trim_end_matches(';').trim().to_string();
                    if text.is_empty() || re(&format!(r"{IDENT}\s+\**{IDENT}\Z")).match_at(&cs(&text), 0).is_some() && !text.starts_with("return") {
                        // a declaration goes with the tree
                    } else if self.assign(&text, &mut env).is_none() {
                        let t = cs(&text);
                        let word = re(&format!(r"(?<![\w.>]){IDENT}"));
                        let reads: Vec<_> = word.find_all(&t).into_iter().filter(|m| env.contains_key(&st(&t[m[0].unwrap()..m[1].unwrap()]))).collect();
                        let [m] = reads.as_slice() else { return None };
                        let (a, b) = (m[0]?, m[1]?);
                        // stored with a cast in front (m2c's, to the type of the place): the store converts
                        let cast = re(r"(?<![=!<>])=\s*(\(\s*(?:s8|u8|s16|u16)\s*\)\s*)\Z").search(&t[..a], 0).filter(|_| b == t.len());
                        let front = st(&t[..cast.map_or(a, |m| m[2].unwrap())]);
                        let back = st(&t[b..]);
                        let value = env.get(&st(&t[a..b]))?.clone();
                        let value = if alone(&front, &back) { value } else { grouped(&value) };
                        self.leaves += 1;
                        if left {
                            self.after += 1;
                        }
                        self.end = self.end.max(self.arena.sts[s].end);
                        // nothing else happens on the way out of the tree
                        let mut idx = at.idx + 1;
                        let mut up = trail.clone();
                        while !left {
                            let here = *up.last()?;
                            if self.arena.lists[here.list].get(idx).is_some() {
                                return None;
                            }
                            up.pop();
                            left = up.last()?.owner == Some(self.root);
                            idx = up.last()?.idx + 1;
                        }
                        return (self.leaves <= MAX_LEAVES).then(|| Tree::Leaf(front, value, back));
                    }
                }
                "block" => {
                    let body = self.arena.sts[s].body.clone()?;
                    trail.last_mut()?.owner = Some(s);
                    trail.push(TI { list: body.list, idx: 0, owner: None });
                    continue;
                }
                "if" => {
                    let (a, b) = self.arena.sts[s].cond?;
                    let text = st(slice(self.clean, a, b));
                    let mut inside = trail.clone();
                    inside.last_mut()?.owner = Some(s);
                    let mut then = inside.clone();
                    then.push(TI { list: self.arena.sts[s].then.as_ref()?.list, idx: 0, owner: None });
                    let other = match &self.arena.sts[s].other {
                        Some(o) => {
                            inside.push(TI { list: o.list, idx: 0, owner: None });
                            inside
                        }
                        None => {
                            trail.last_mut()?.idx += 1;
                            trail
                        }
                    };
                    return self.test(&text, env, &then, &other);
                }
                _ => return None,
            }
            trail.last_mut()?.idx += 1;
        }
    }
}

/// Between `front` and `back` stands a whole expression: no operator next to it.
fn alone(front: &str, back: &str) -> bool {
    let f = front.trim_end();
    let before = f.ends_with("return") || f.ends_with([',', '(']) || (f.ends_with('=') && !f.ends_with("=="));
    before && matches!(back.trim_start().chars().next(), None | Some(',' | ')'))
}

/// The tree's text. `choose`: a test of two leaves as `?:`.
fn written(tree: &Tree, pad: &str, choose: bool, out: &mut String) {
    match tree {
        Tree::Leaf(a, v, b) => out.push_str(&format!("{pad}{a}{v}{b};\n")),
        Tree::Test(c, yes, no) => {
            if let (true, Tree::Leaf(a, v, b), Tree::Leaf(x, w, y)) = (choose, &**yes, &**no) {
                if a == x && b == y {
                    let value = format!("({c}) ? {v} : {w}");
                    let value = if alone(a, b) { value } else { format!("({value})") };
                    out.push_str(&format!("{pad}{a}{value}{b};\n"));
                    return;
                }
            }
            let deeper = format!("{pad}    ");
            out.push_str(&format!("{pad}if ({c}) {{\n"));
            written(yes, &deeper, choose, out);
            out.push_str(&format!("{pad}}} else {{\n"));
            written(no, &deeper, choose, out);
            out.push_str(&format!("{pad}}}\n"));
        }
    }
}

fn front(tree: &Tree) -> (&str, &str) {
    match tree {
        Tree::Leaf(a, _, b) => (a, b),
        Tree::Test(_, yes, _) => front(yes),
    }
}

fn alike(tree: &Tree, like: (&str, &str)) -> bool {
    match tree {
        Tree::Leaf(a, _, b) => (a.trim(), b.trim()) == (like.0.trim(), like.1.trim()),
        Tree::Test(_, yes, no) => alike(yes, like) && alike(no, like),
    }
}

fn flipped(tree: Tree) -> Tree {
    match tree {
        Tree::Test(c, yes, no) => {
            let (yes, no) = (flipped(*yes), flipped(*no));
            if c.contains("!=") && matches!((&yes, &no), (Tree::Leaf(..), Tree::Leaf(..))) {
                Tree::Test(not(&c), Box::new(no), Box::new(yes))
            } else {
                Tree::Test(c, Box::new(yes), Box::new(no))
            }
        }
        leaf => leaf,
    }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(&'static str, Text)> {
    found(source, name).unwrap_or_default().into_iter().map(|t| (FAMILY, t)).collect()
}

fn found(source: &[char], name: &[char]) -> Option<Vec<Text>> {
    let part = view(source, name)?;
    let end = close(&part.clean, part.opening, '{', '}')?;
    let body = slice(&part.clean, part.opening, end);
    if re(r"\bgoto\b").search(body, 0).is_none() || re(r"\b(?:asm|__asm__)\b").search(body, 0).is_some() {
        return None;
    }
    let mut arena = Arena::empty();
    let top = arena.parse(&part.clean, part.opening + 1, end - 1).ok()?;
    let mut all = vec![];
    paths(&arena, top, &[], &mut all);
    let mut trails = vec![vec![]; arena.sts.len()];
    for (s, trail) in all {
        trails[s] = trail;
    }
    let types = types(&part.clean, part.opening, end);
    let mut out: Vec<Text> = vec![];
    let mut done = 0;
    for root in 0..arena.sts.len() {
        let sts = &arena.sts;
        if sts[root].kind != "if" || sts[root].other.is_none() || sts[root].start < done {
            continue;
        }
        let labels = arena.labels(&[root]);
        let jumps: Vec<usize> = (0..sts.len()).filter(|&g| sts[g].kind == "goto" && labels.iter().any(|&l| sts[g].target.as_deref() == Some(arena.name(l)))).collect();
        if jumps.is_empty() || jumps.iter().any(|&g| sts[g].start < sts[root].start || sts[g].start >= sts[root].end) {
            continue;
        }
        let mut walk = Walk { clean: &part.clean, arena: &arena, trails: &trails, types: &types, root, steps: 0, leaves: 0, carriers: BTreeSet::new(), end: sts[root].end, after: 0 };
        let Some(tree) = walk.from(&trails[root], Env::new()) else { continue };
        if walk.leaves < 3 || (walk.after != 0 && walk.after != walk.leaves) || !alike(&tree, front(&tree)) {
            continue;
        }
        let outside = [slice(&part.clean, part.opening, sts[root].start), slice(&part.clean, walk.end, end)].concat();
        if walk.carriers.iter().any(|c| read_in(&outside, c)) {
            continue;
        }
        done = walk.end;
        let pad = st(&indent_of(source, sts[root].start));
        for (tree, choose) in [(flipped(tree.clone()), true), (tree, false)] {
            let mut text = String::new();
            written(&tree, &pad, choose, &mut text);
            let edits: Vec<Edit> = vec![(sts[root].start, walk.end, cs(text.trim()))];
            let t = edit(source, &edits);
            if out.len() < LIMIT && !out.contains(&t) {
                out.push(t);
            }
        }
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "goto_value_tree_into_leaves.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, x)| tuple(&[s(&cs(f)), s(x)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TREE: &str = "extern s16 G;\nextern s8 D;\nvoid f(int p, int t, int x) {\n    s8 v;\n\n    if (p != 0) {\n        if (t != 0) {\n            if (x == 1) {\n                v = 3;\n            } else {\n                goto block_8;\n            }\n        } else {\n            v = 1;\n        }\n        G = (s16) v;\n    } else {\n        s8 w;\n        if (x == 1) {\n            w = 3;\n        } else {\nblock_8:\n            w = D;\n        }\n        G = (s16) w;\n    }\n}\n";

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn a_jump_into_the_other_arms_value_is_the_store_at_each_leaf() {
        let out = run(TREE);
        assert_eq!(out.len(), 2);
        assert!(
            out[0].contains("    if (p != 0) {\n        if (t != 0) {\n            G = (x == 1) ? 3 : (s8) D;\n        } else {\n            G = 1;\n        }\n    } else {\n        G = (x == 1) ? 3 : (s8) D;\n    }\n}\n"),
            "{}", out[0]
        );
        assert!(!out[1].contains("goto") && !out[1].contains('?'), "{}", out[1]);
    }

    #[test]
    fn a_store_after_the_tree_moves_to_the_leaves() {
        let src = "void g(int, int);\nvoid f(int p, int x) {\n    s32 v;\n\n    if (p != 0) {\n        if (x == 1) {\n            goto block_2;\n        }\n        v = 4;\n    } else {\nblock_2:\n        v = 5;\n    }\n    g(p, v);\n    g(0, 0);\n}\n";
        let out = run(src);
        assert!(out[0].contains("    if (p != 0) {\n        g(p, (x == 1) ? 5 : 4);\n    } else {\n        g(p, 5);\n    }\n    g(0, 0);\n"), "{}", out[0]);
    }

    #[test]
    fn a_choice_beside_an_operator_keeps_its_parentheses() {
        let out = run(&TREE.replace("G = (s16) v;", "G = D & v;").replace("G = (s16) w;", "G = D & w;"));
        assert!(out[0].contains("G = D & ((x == 1) ? 3 : ((s8) D));") && out[0].contains("G = D & 1;"), "{}", out[0]);
    }

    #[test]
    fn a_value_read_later_or_an_effect_on_a_path_is_left_alone() {
        assert!(run(&TREE.replace("        G = (s16) w;\n    }\n", "        G = (s16) w;\n    }\n    D = v;\n")).is_empty());
        assert!(run(&TREE.replace("v = 1;", "v = 1;\n            D = 2;")).is_empty());
        assert!(run(&TREE.replace("goto block_8;", "v = 2;")).is_empty());
    }
}
