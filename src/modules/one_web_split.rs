//! Rust twin of `one_web_split.py`: ONE assignment web of a shared local given a name of its own.
//!
//! Also (`paired_webs`) two webs that follow each other moved together onto one new local, and (`stepped_web`) an arm's in-place step of a loop's reloaded local, `c -= 0x20;`, as a fresh local
//! (`c_1 = c - 0x20;`) that the rest of the arm reads. The loop's test assigns the local afresh (`while ((c = *text)
//! != 0)`), so the stepped value is only ever read by the rest of that arm: written in place, local-alloc ties the new
//! web to the loaded value's pseudo. SN GCC 2.7.2 `-O2` (a 177-instruction N64 text-draw loop): the byte load took
//! `$s2`, a call-saved register, where the target loads into `$a0` and steps into `$s2` (35); split, 0. The child is
//! made only when nothing else can read the stepped value: the step is a statement of a block inside the nearest
//! enclosing loop, that loop is a `while` whose test starts by assigning the local, the local is only read after the
//! step in that block and not mentioned again after the block in the loop or anywhere after the loop, the loop is in
//! no other loop, and the function has no `goto`.
use super::escape;
use super::integer_repair_support::{edit, view, IDENT};
use super::local_web_split::{apply, blocks_of, identifiers, plans_of, Plan, Web};
use super::pattern_repairs::{re, rstrip};

type Text = Vec<char>;

const FAMILY: &str = "one_web_split";
const LIMIT: usize = 16;
const PER_LOCAL: usize = 8;
const PAIRS: usize = 8;

/// `variants(source, name)`: `[(family, source)]`, one web of one local renamed.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let (_clean, plans) = plans_of(source, name, false);
    let mut found: Vec<(String, Text)> = stepped_web(source, name);
    for plan in &plans {
        if plan.webs.len() < 3 {
            continue;
        }
        let ks: Vec<usize> = plan.webs.iter().enumerate().filter(|(_, w)| w.2).map(|(k, _)| k).rev().take(PER_LOCAL).collect();
        for k in ks {
            let alone = plan.webs.iter().enumerate().map(|(i, (m, s, _, f))| (m.clone(), s.clone(), i == k, *f)).collect();
            let p = Plan { decl: plan.decl.clone(), var: plan.var.clone(), webs: alone };
            let child = apply(source, &[&p], false, &mut identifiers(source));
            if child != source {
                found.push((FAMILY.to_string(), child));
            }
        }
    }
    found.truncate(LIMIT);
    let mut pairs = paired_webs(source, &plans);
    pairs.retain(|(_, c)| !found.iter().any(|(_, f)| f == c));
    pairs.truncate(PAIRS);
    found.extend(pairs);
    found
}

/// Two webs of a shared local that follow each other, moved together onto ONE new local: the counts of two
/// consecutive loops (`n = a->count; for (i = 0; i < n; ...) ...; if (i == n) { n = b->count; for (...) ... }`) where
/// a third loop keeps the old local. KMC GCC 2.7.2 `-O2 -g` (a 204-instruction N64 cell search): each web split alone
/// stops half way (70 -> 35), because a local per web gives each a pseudo of its own; both on the same new local are
/// the two-web local the source had. Only made while another web keeps the old name.
fn paired_webs(source: &[char], plans: &[Plan]) -> Vec<(String, Text)> {
    let mut out: Vec<(String, Text)> = vec![];
    for plan in plans {
        if plan.webs.len() < 3 {
            continue;
        }
        for k in (0..plan.webs.len() - 1).rev() {
            if !(plan.webs[k].2 && plan.webs[k + 1].2) {
                continue;
            }
            let mut webs: Vec<Web> = vec![];
            for (i, (m, spans, _, f)) in plan.webs.iter().enumerate() {
                if i == k + 1 {
                    continue;
                }
                let mut spans = spans.clone();
                if i == k {
                    spans.extend(plan.webs[k + 1].1.iter().copied());
                    spans.sort();
                }
                webs.push((m.clone(), spans, i == k, *f));
            }
            let p = Plan { decl: plan.decl.clone(), var: plan.var.clone(), webs };
            let child = apply(source, &[&p], false, &mut identifiers(source));
            if child != source && !out.iter().any(|(_, c)| *c == child) {
                out.push((FAMILY.to_string(), child));
            }
        }
    }
    out
}

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// Whole-word mentions of `var` in `clean[from..to]`, not a member (`x.var`, `p->var`).
fn mentions(clean: &[char], var: &[char], from: usize, to: usize) -> Vec<usize> {
    let v = st(&escape(var));
    re(&format!(r"\b{v}\b"))
        .find_all(&clean[from..to])
        .iter()
        .map(|m| from + m[0].unwrap())
        .filter(|&at| {
            let lead = rstrip(&clean[..at]);
            !(lead.ends_with(&['.']) || lead.ends_with(&['-', '>']))
        })
        .collect()
}

/// The mention at `at` only reads the local: not assigned, stepped or addressed.
fn read_only(clean: &[char], at: usize, len: usize) -> bool {
    if re(r"\s*(?:=(?!=)|[-+*/%&|^]=|<<=|>>=|\+\+|--)").match_at(clean, at + len).is_some() {
        return false;
    }
    let lead = rstrip(&clean[..at]);
    if lead.ends_with(&['+', '+']) || lead.ends_with(&['-', '-']) {
        return false;
    }
    if lead.last() == Some(&'&') {
        let operand = rstrip(&lead[..lead.len() - 1]).last().copied();
        return operand.is_some_and(|c| c.is_alphanumeric() || c == '_' || c == ')' || c == ']');
    }
    true
}

/// The loop keyword heading the block that opens at `open`: `while`/`for`/`do`, with the `while`'s test span.
fn loop_head(clean: &[char], open: usize) -> Option<(&'static str, Option<(usize, usize)>)> {
    let lead = rstrip(&clean[..open]);
    let word = |end: usize, w: &str| {
        let w: Vec<char> = w.chars().collect();
        end >= w.len() && clean[end - w.len()..end] == w[..] && (end == w.len() || !(clean[end - w.len() - 1].is_alphanumeric() || clean[end - w.len() - 1] == '_'))
    };
    if word(lead.len(), "do") {
        return Some(("do", None));
    }
    if lead.last() != Some(&')') {
        return None;
    }
    // the parenthesis that opens the head's `(...)`
    let shut = lead.len() - 1;
    let mut depth = 0i64;
    let mut at = None;
    for k in (0..=shut).rev() {
        match clean[k] {
            ')' => depth += 1,
            '(' => {
                depth -= 1;
                if depth == 0 {
                    at = Some(k);
                    break;
                }
            }
            _ => {}
        }
    }
    let at = at?;
    let kw = rstrip(&clean[..at]).len();
    if word(kw, "while") {
        Some(("while", Some((at + 1, shut))))
    } else if word(kw, "for") {
        Some(("for", None))
    } else {
        None
    }
}

/// An arm's in-place step of a loop-reloaded local written as a fresh local (module doc).
fn stepped_web(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (opening, end) = (part.opening, part.end);
    if end > clean.len() || re(r"\bgoto\b").search(&clean[opening..end], 0).is_some() {
        return vec![];
    }
    let blocks = blocks_of(clean, opening, end);
    let enclosing = |pos: usize| -> Vec<(usize, usize)> {
        let mut out: Vec<(usize, usize)> = blocks.iter().copied().filter(|&(o, c)| o < pos && pos < c && o != opening).collect();
        out.sort_by(|a, b| b.0.cmp(&a.0));
        out
    };
    let step = re(&format!(r"({IDENT})\s*(?:(\+|-|\*|<<|>>|&|\||\^)=|=\s*({IDENT})\s*(\+|-|\*|<<|>>|&|\||\^))\s*([^;{{}}=]+?)\s*;"));
    let mut taken = identifiers(source);
    let mut out: Vec<(String, Text)> = vec![];
    for m in step.find_all(&clean[opening + 1..end - 1]) {
        let off = opening + 1;
        let (ms, me) = (off + m[0].unwrap(), off + m[1].unwrap());
        let var = &clean[off + m[2].unwrap()..off + m[3].unwrap()];
        let (op, rhs_start) = match (m[4], m[6], m[8]) {
            (Some(a), _, _) => (&clean[off + a..off + m[5].unwrap()], false),
            (None, Some(n), Some(a)) => {
                if &clean[off + n..off + m[7].unwrap()] != var {
                    continue;
                }
                (&clean[off + a..off + m[9].unwrap()], true)
            }
            _ => continue,
        };
        let value = &source[off + m[10].unwrap()..off + m[11].unwrap()];
        let value_clean = &clean[off + m[10].unwrap()..off + m[11].unwrap()];
        // a statement of its own, with a plain operand that does not read the local
        if !matches!(rstrip(&clean[..ms]).last(), Some(';') | Some('{') | Some('}'))
            || value_clean.iter().any(|c| matches!(c, '(' | '?' | ',' | '[' ))
            || !mentions(clean, var, off + m[10].unwrap(), off + m[11].unwrap()).is_empty()
            || re(r"\+\+|--").search(value_clean, 0).is_some()
        {
            continue;
        }
        // its declaration: one plain `T var;` in the function's own block
        let v = st(&escape(var));
        let decls = re(&format!(r"(?:^|(?<=[;{{}}]))\s*((?:unsigned\s+|signed\s+)?{IDENT})[ \t]+{v}\s*;")).find_all(&clean[opening + 1..end - 1]);
        if decls.len() != 1 {
            continue;
        }
        let (ds, de) = (off + decls[0][2].unwrap(), off + decls[0][1].unwrap());
        let ty = &source[off + decls[0][2].unwrap()..off + decls[0][3].unwrap()];
        if !enclosing(ds).is_empty() || ds > ms {
            continue;
        }
        let chain = enclosing(ms);
        let Some(&(_, b_close)) = chain.first() else { continue };
        // the nearest loop: a `while` whose test assigns the local first
        let mut loop_block = None;
        let mut bad = false;
        for &(o, c) in &chain {
            if let Some((kind, test)) = loop_head(clean, o) {
                if loop_block.is_none() {
                    let assigns = kind == "while"
                        && test.is_some_and(|(a, b)| re(&format!(r"\s*(?:\(\s*)*{v}\s*=(?!=)")).match_at(&clean[a..b], 0).is_some());
                    if !assigns {
                        bad = true;
                        break;
                    }
                    loop_block = Some((o, c));
                } else {
                    bad = true; // a loop around the loop
                    break;
                }
            }
        }
        let Some((_, l_close)) = loop_block else { continue };
        if bad {
            continue;
        }
        // after the step in its block: reads only; after the block, in the loop and after it: nothing
        let reads = mentions(clean, var, me, b_close);
        if reads.is_empty() || !reads.iter().all(|&at| read_only(clean, at, var.len())) {
            continue;
        }
        if !mentions(clean, var, b_close, l_close).is_empty() || !mentions(clean, var, l_close, end).is_empty() {
            continue;
        }
        let mut fresh: Text = format!("{}_1", st(var)).chars().collect();
        while taken.contains(&fresh) {
            fresh.push('_');
        }
        let operand = if rhs_start || re(&format!(r"(?:{IDENT}|0[xX][0-9a-fA-F]+|\d+\.?\d*[fFuUlL]*)\Z")).match_at(value_clean, 0).is_some() {
            st(value)
        } else {
            format!("({})", st(value))
        };
        let indent: String = {
            let line = source[..ds].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
            source[line..ds].iter().take_while(|c| **c == ' ' || **c == '\t').collect()
        };
        let mut edits: Vec<(usize, usize, Text)> = vec![
            (de, de, format!("\n{indent}{} {};", st(ty), st(&fresh)).chars().collect()),
            (ms, me, format!("{} = {} {} {};", st(&fresh), st(var), st(op), operand).chars().collect()),
        ];
        for at in reads {
            edits.push((at, at + var.len(), fresh.clone()));
        }
        let child = edit(source, &edits);
        if child != source && !out.iter().any(|(_, c)| *c == child) {
            taken.insert(fresh);
            out.push((FAMILY.to_string(), child));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s as fs, text, tuple};
    match name {
        "one_web_split.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, x)| tuple(&[fs(&f.chars().collect::<Vec<_>>()), fs(x)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(src: &str) -> Vec<String> {
        stepped_web(&src.chars().collect::<Vec<_>>(), &"f".chars().collect::<Vec<_>>()).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    const DRAW: &str = "void f(u8 *text, u8 *font, s16 x) {\n    s16 startX = x;\n    u8 c;\n\n    while ((c = *text) != 0) {\n        text++;\n        if (c == 0x20) {\n            x += font[1];\n        } else if (c == 0xA) {\n            x = startX;\n        } else {\n            c -= 0x20;\n            if (k & 8) {\n                g(font, c, x);\n            } else {\n                g(font, c, x + 1);\n            }\n            x += (font + c)[1] + 2;\n        }\n    }\n}\n";

    #[test]
    fn an_arms_step_of_a_reloaded_local_is_a_fresh_local() {
        let out = kids(DRAW);
        assert_eq!(out.len(), 1, "{out:#?}");
        let c = &out[0];
        assert!(c.contains("    u8 c;\n    u8 c_1;\n\n    while ((c = *text) != 0) {"), "{c}");
        assert!(c.contains("            c_1 = c - 0x20;\n            if (k & 8) {\n                g(font, c_1, x);\n"), "{c}");
        assert!(c.contains("                g(font, c_1, x + 1);\n") && c.contains("            x += (font + c_1)[1] + 2;\n"), "{c}");
        // the arms before it still read the loaded value
        assert!(c.contains("        if (c == 0x20) {\n"), "{c}");
        // `c = c - K;` is the same step
        let plain = kids(&DRAW.replace("c -= 0x20;", "c = c - 0x20;"));
        assert_eq!(plain.len(), 1, "{plain:#?}");
        assert!(plain[0].contains("            c_1 = c - 0x20;\n"), "{}", plain[0]);
    }

    const SEARCH: &str = "s32 f(Cell *cell, s32 *near) {\n    u32 i;\n    u32 n;\n    s32 **links;\n    s32 **refs;\n\n    n = cell->links;\n    links = cell->list;\n    for (i = 0; i < n; i++, links++) {\n        if (g(*links)) {\n            break;\n        }\n    }\n    if (i == n) {\n        n = cell->refs;\n        refs = cell->other;\n        for (i = 0; i < n; i++, refs++) {\n            if (g(*refs)) {\n                break;\n            }\n        }\n        if (i == n) {\n            h(cell);\n        }\n    }\n    n = cell->near;\n    for (i = 0; i < n; i++, near++) {\n        k(*near);\n    }\n    return 0;\n}\n";

    fn all(src: &str) -> Vec<String> {
        variants(&src.chars().collect::<Vec<_>>(), &"f".chars().collect::<Vec<_>>()).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn two_following_webs_move_together_onto_one_new_local() {
        let out = all(SEARCH);
        let both: Vec<&String> = out
            .iter()
            .filter(|c| c.contains("    n_1 = cell->links;\n") && c.contains("        n_1 = cell->refs;\n"))
            .collect();
        assert_eq!(both.len(), 1, "{out:#?}");
        let c = both[0];
        assert!(c.contains("    u32 n;\n    u32 n_1;\n"), "{c}");
        assert!(c.contains("for (i = 0; i < n_1; i++, links++)") && c.contains("for (i = 0; i < n_1; i++, refs++)"), "{c}");
        assert_eq!(c.matches("if (i == n_1) {").count(), 2, "{c}");
        // the third loop keeps the old local, and no second new local is declared
        assert!(c.contains("    n = cell->near;\n    for (i = 0; i < n; i++, near++) {"), "{c}");
        assert!(!c.contains("n_2"), "{c}");
        // the single splits are still offered
        assert!(out.iter().any(|c| c.contains("    n_1 = cell->links;\n") && c.contains("        n = cell->refs;\n")), "{out:#?}");
    }

    #[test]
    fn a_local_with_two_webs_gets_no_paired_child() {
        // nothing would keep the old name: that is only a rename
        let two = SEARCH.replace("    n = cell->near;\n    for (i = 0; i < n; i++, near++) {\n        k(*near);\n    }\n", "");
        assert!(!all(&two).iter().any(|c| c.contains("    n_1 = cell->links;\n") && c.contains("        n_1 = cell->refs;\n")));
    }

    #[test]
    fn a_step_another_read_can_see_makes_no_child() {
        // read after the arm, in the loop
        assert!(kids(&DRAW.replace("    }\n}\n", "        h(c);\n    }\n}\n")).is_empty());
        // read after the loop
        assert!(kids(&DRAW.replace("    }\n}\n", "    }\n    h(c);\n}\n")).is_empty());
        // a loop whose test does not reload it
        assert!(kids(&DRAW.replace("while ((c = *text) != 0)", "while (*text != 0)")).is_empty());
        // written again later in the arm
        assert!(kids(&DRAW.replace("x += (font + c)[1] + 2;", "c++;")).is_empty());
        // a loop around the loop
        let nested = DRAW.replace("    while ((c = *text) != 0) {", "    for (;;) {\n    while ((c = *text) != 0) {").replace("    }\n}\n", "    }\n    }\n}\n");
        assert!(kids(&nested).is_empty());
        // a goto in the function
        assert!(kids(&DRAW.replace("text++;", "text++; if (!text) goto out;").replace("    }\n}\n", "    }\nout:;\n}\n")).is_empty());
        // the step's operand reads the local
        assert!(kids(&DRAW.replace("c -= 0x20;", "c -= c;")).is_empty());
    }
}
