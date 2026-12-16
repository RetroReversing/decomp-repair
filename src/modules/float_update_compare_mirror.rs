//! Rust-only repair: a float update by a product (`x = x - a * b`) and the comparison that tests it
//! (`if (0.0 >= (f64)(x = ...))`, or an `if` on the next line), written together the other way: the update
//! compound (`x -= a * b`), the product's factors exchanged (`b * a`) and the comparison's literal moved to
//! the right with its operator mirrored (`(f64)(x -= b * a) <= 0.0`).
//!
//! IDO 5.3 (`-O1 -mips1`, an N64 display-list fader, 20 -> 0): every one of the three edits changes which
//! float registers the conversion, the factor load and the product take, and no subset of them gives the
//! target's (each alone scored 20, 20 and 40; each pair 20 or 40; all three 0). A chain that takes one
//! improving step at a time never reaches it, so the whole combination is one child, with every subset
//! beside it for the functions that need fewer. Why IDO's allocation follows the written order is a
//! hypothesis (the expression tree's operand order decides the order the front end creates its
//! temporaries), not read from the compiler's source, which is not public.
//!
//! Every edit keeps the meaning: `x = x - e` is `x -= e`, a float product is commutative, and the literal
//! side of the comparison has no effect, so mirroring the operator only exchanges which side is written first.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re, span, Edit};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "float_update_compare_mirror",
    families: &["float_update_compare_mirror"],
    needs: &["source", "name"],
    order: 86,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;
const FAMILY: &str = "float_update_compare_mirror";
const LIMIT: usize = 28;
/// One factor: an optional cast, then a name, a field chain or a literal.
const FACTOR: &str = r"(?:\(\s*[A-Za-z_]\w*(?:\s*\*)*\s*\)\s*)?[A-Za-z_0-9.][\w.]*(?:(?:->|\.)\w+)*";
const LITERAL: &str = r"-?(?:\d+\.\d*|\.\d+|\d+)(?:[eE][+-]?\d+)?[fF]?";

fn j(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

fn mirror(op: &str) -> &'static str {
    match op {
        "<" => ">",
        ">" => "<",
        "<=" => ">=",
        ">=" => "<=",
        "==" => "==",
        _ => "!=",
    }
}

/// One update by a product, found in the function: where it is and its parts.
struct Update {
    start: usize,
    end: usize,
    target: Text,
    op: char,
    compound: bool,
    left: Text,
    right: Text,
}

impl Update {
    /// The update written with the chosen edits.
    fn text(&self, compound: bool, commute: bool) -> Text {
        let (a, b) = if commute { (&self.right, &self.left) } else { (&self.left, &self.right) };
        let product = j(&[a, &cs(" * "), b]);
        if compound {
            j(&[&self.target, &cs(" "), &[self.op], &cs("= "), &product])
        } else {
            j(&[&self.target, &cs(" = "), &self.target, &cs(" "), &[self.op], &cs(" "), &product])
        }
    }
}

fn updates(source: &[char], clean: &[char], lo: usize, hi: usize) -> Vec<Update> {
    let target = r"[A-Za-z_]\w*(?:(?:->|\.)\w+)*";
    // `x = x - a * b` and `x -= a * b`, the product optionally in parentheses
    let plain = re(&format!(r"(?<![\w.>])({target})\s*=(?!=)\s*\1\s*([+-])\s*(\(\s*)?({FACTOR})\s*\*\s*({FACTOR})"));
    let compound = re(&format!(r"(?<![\w.>])({target})\s*([+-])=\s*(\(\s*)?({FACTOR})\s*\*\s*({FACTOR})"));
    let mut out = vec![];
    for (pattern, is_compound) in [(&plain, false), (&compound, true)] {
        for hit in finditer(pattern, clean, lo, hi) {
            let (s, mut e) = span(&hit, 0);
            let skip = |mut i: usize| {
                while i < hi && clean[i].is_whitespace() {
                    i += 1;
                }
                i
            };
            if hit[6].is_some() {
                let i = skip(e);
                if i >= hi || clean[i] != ')' {
                    continue;
                }
                e = i + 1;
            }
            // the product is the whole right side: the statement or the enclosing parentheses end here
            let i = skip(e);
            if i >= hi || !matches!(clean[i], ';' | ')') {
                continue;
            }
            let (ls, le) = span(&hit, 4);
            let (rs, rend) = span(&hit, 5);
            out.push(Update {
                start: s,
                end: e,
                target: group(source, &hit, 1).to_vec(),
                op: group(clean, &hit, 2)[0],
                compound: is_compound,
                left: source[ls..le].to_vec(),
                right: source[rs..rend].to_vec(),
            });
        }
    }
    out.sort_by_key(|u| u.start);
    out
}

/// The comparison that tests the update: `if (LIT op E)` whose `E` holds the update, or names its target
/// when the update is the statement just before the `if`. Returns (start of LIT, end of E, op, LIT).
fn comparison(clean: &[char], lo: usize, hi: usize, u: &Update) -> Option<(usize, usize, String, Text)> {
    let head = re(&format!(r"\bif\s*\(\s*({LITERAL})\s*(<=|>=|==|!=|<(?![<=])|>(?![>=]))\s*"));
    let name: String = u.target.iter().collect();
    for hit in finditer(&head, clean, lo, hi) {
        let (ls, _) = span(&hit, 1);
        let (_, oe) = span(&hit, 2);
        // the `(` after `if`
        let open = (hit[0].unwrap()..ls).rev().find(|&i| clean[i] == '(')?;
        let mut depth = 0i32;
        let mut close = None;
        for (i, &c) in clean.iter().enumerate().take(hi).skip(open) {
            match c {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        close = Some(i);
                        break;
                    }
                }
                ';' | '{' | '}' => break,
                _ => {}
            }
        }
        let close = close?;
        let operand = &clean[oe..close];
        let text: String = operand.iter().collect();
        // a single comparison: no other operator at the top of the condition
        if ["&&", "||", "?", ","].iter().any(|k| text.contains(k)) {
            continue;
        }
        let names = re(&format!(r"(?<![\w.>]){}\b", regex_escape(&name))).search(&operand.to_vec(), 0).is_some();
        let inside = u.start >= oe && u.end <= close;
        let before = u.end <= hit[0].unwrap() && {
            let gap: String = clean[u.end..hit[0].unwrap()].iter().collect();
            gap.trim() == ";"
        };
        if names && (inside || before) {
            let lit = clean[ls..span(&hit, 1).1].to_vec();
            return Some((ls, close, group(clean, &hit, 2).iter().collect(), lit));
        }
    }
    None
}

fn regex_escape(t: &str) -> String {
    t.chars().flat_map(|c| if c.is_ascii_alphanumeric() || c == '_' { vec![c] } else { vec!['\\', c] }).collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let (lo, hi) = (part.opening, part.end);
    let text: String = clean[..hi].iter().collect();
    if !["f32", "f64", "float", "double"].iter().any(|k| text.contains(k)) {
        return vec![];
    }
    let mut out: Vec<(Text, Text)> = vec![];
    let mut seen = std::collections::HashSet::new();
    for u in updates(source, clean, lo, hi) {
        let cmp = comparison(clean, lo, hi, &u);
        // (compound, commute, mirror): the whole set first, then the smaller ones
        let mut choices = vec![];
        for mask in (1u8..8).rev() {
            let (c, k, m) = (mask & 1 != 0, mask & 2 != 0, mask & 4 != 0);
            if (c && u.compound) || (m && cmp.is_none()) {
                continue;
            }
            choices.push((c, k, m));
        }
        choices.sort_by_key(|&(c, k, m)| std::cmp::Reverse(c as u8 + k as u8 + m as u8));
        for (c, k, m) in choices {
            let updated = u.text(u.compound || c, k);
            let edits: Vec<Edit> = match (&cmp, m) {
                (Some((cs_, ce, op, lit)), true) => {
                    let opstart = cs_ + lit.len();
                    let after = (opstart..*ce).find(|&i| !clean[i].is_whitespace()).unwrap_or(opstart) + op.len();
                    let es = (after..*ce).find(|&i| !clean[i].is_whitespace()).unwrap_or(after);
                    let ee = (es..*ce).rev().find(|&i| !clean[i].is_whitespace()).map_or(es, |i| i + 1);
                    let operand: Text = if u.start >= es && u.end <= ee {
                        j(&[&source[es..u.start], &updated, &source[u.end..ee]])
                    } else {
                        source[es..ee].to_vec()
                    };
                    let compare = j(&[&operand, &cs(" "), &cs(mirror(op)), &cs(" "), &source[*cs_..cs_ + lit.len()]]);
                    if u.start >= es && u.end <= ee {
                        vec![(*cs_, ee, compare)]
                    } else {
                        vec![(u.start, u.end, updated), (*cs_, ee, compare)]
                    }
                }
                _ => vec![(u.start, u.end, updated)],
            };
            let cand = edit(source, &edits);
            if cand != source && seen.insert(cand.clone()) {
                out.push((cs(FAMILY), cand));
            }
        }
    }
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_update_compare_mirror.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("func")).iter().map(|(_, t)| t.iter().collect()).collect()
    }

    const FADER: &str = "extern f32 D_E8;\nextern f32 D_EC;\nextern s32 tick(void);\n\ns32 func(void) {\n    register s32 n;\n    n = tick();\n    if (0.0 >= (f64)(D_EC = D_EC - ((f32)n * D_E8))) {\n        return 1;\n    }\n    return 0;\n}\n";

    #[test]
    fn offers_all_three_edits_together_first() {
        let r = all(FADER);
        assert!(r[0].contains("if ((f64)(D_EC -= D_E8 * (f32)n) <= 0.0) {"), "{r:?}");
        assert_eq!(r.len(), 7, "{r:?}");
        assert!(r.iter().any(|t| t.contains("if (0.0 >= (f64)(D_EC -= (f32)n * D_E8)) {")), "{r:?}");
        assert!(r.iter().any(|t| t.contains("if ((f64)(D_EC = D_EC - (f32)n * D_E8) <= 0.0) {")), "{r:?}");
    }

    #[test]
    fn mirrors_the_test_on_the_next_line() {
        let src = "extern f32 g;\nextern f32 k;\ns32 func(s32 n) {\n    g = g - (f32)n * k;\n    if (0.0f < g) {\n        return 1;\n    }\n    return 0;\n}\n";
        let r = all(src);
        assert!(r[0].contains("    g -= k * (f32)n;\n    if (g > 0.0f) {"), "{r:?}");
    }

    #[test]
    fn a_lone_update_gets_only_its_own_edits() {
        let src = "extern f32 g;\ns32 func(f32 a, f32 b) {\n    g += a * b;\n    return 0;\n}\n";
        let r = all(src);
        assert_eq!(r, vec!["extern f32 g;\ns32 func(f32 a, f32 b) {\n    g += b * a;\n    return 0;\n}\n".to_string()]);
    }

    #[test]
    fn leaves_other_conditions_and_integer_functions_alone() {
        let src = "extern f32 g;\ns32 func(s32 n, s32 m) {\n    if (0.0 >= (f64)(g = g - (f32)n * 2.0f) && m) {\n        return 1;\n    }\n    return 0;\n}\n";
        assert!(all(src).iter().all(|t| !t.contains("<= 0.0")));
        assert!(all("s32 func(s32 a, s32 b, s32 x) {\n    x = x - a * b;\n    return x;\n}\n").is_empty());
    }
}
