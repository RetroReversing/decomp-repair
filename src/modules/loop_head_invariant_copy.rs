//! loop_head_invariant_copy: a literal a `for` loop only reads (`y = 0x4E;` before the loop, `y + i * 42` in the
//! arms) reaches the loop as a copy made at the top of the body (`base = 0x4E;` before it, `y = base;` first in the
//! body), optionally after a loop-top local for the body's first `x + K` operand (`xs = x + 0x14;`), and, when the
//! literal's variable also counted an earlier loop (m2c's shared "phase" local), that earlier loop counts with the
//! `for` loop's own counter.
//!
//! KMC GCC 2.7.2 -O1 (an 875-instruction N64 menu drawer, 80 -> 0, all three only together):
//! - local-alloc.c `update_equiv_regs` doubles the live length of a pseudo set once to a constant (REG_EQUIV), so
//!   `y = 0x4E;` loses its saved register to the loop's hoisted argument constants (0xA, 0xE, ...) and is
//!   rematerialised at every use; a copy `y = base;` has no constant note (cse does not know `base` in the loop's
//!   block), keeps the register, and reload still writes `li $s2, 0x4E` because `base` itself is the equivalence.
//! - loop.c hoists the copy as a movable in loop order, so its `li` lands among the hoisted argument values; the
//!   target had it after `x + 0x14`, which therefore is a loop-top statement too.
//! - the earlier delay loop counted with the same pseudo as `y` (s2 in the build, s1 in the target): it counts with
//!   the loop's counter `i`.
//! Each part alone scores worse (2695 for the split, 210 without the offset local), so the full set is one child.
use super::csource::find;
use super::pattern_repairs::re;
use super::{cs, RustRepairMeta};

const FAMILY: &str = "loop_head_invariant_copy";
const LIMIT: usize = 12;
const BASES: &[&str] = &["base", "start", "origin", "first"];
const OFFSETS: &[&str] = &["xs", "px", "ox", "left"];

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 158,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

/// Whether `w` occurs in `text` as a whole word.
fn has_word(text: &str, w: &str) -> bool {
    word_spans(text, w).next().is_some()
}

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Byte spans of `w` as a whole word in `text`.
fn word_spans<'a>(text: &'a str, w: &'a str) -> impl Iterator<Item = (usize, usize)> + 'a {
    text.match_indices(w).filter_map(move |(i, _)| {
        let before = text[..i].chars().next_back();
        let after = text[i + w.len()..].chars().next();
        if before.map_or(true, |c| !is_word(c)) && after.map_or(true, |c| !is_word(c)) {
            Some((i, i + w.len()))
        } else {
            None
        }
    })
}

fn replace_word(text: &str, w: &str, by: &str) -> String {
    let mut out = String::new();
    let mut last = 0;
    for (a, b) in word_spans(text, w).collect::<Vec<_>>() {
        out.push_str(&text[last..a]);
        out.push_str(by);
        last = b;
    }
    out.push_str(&text[last..]);
    out
}

/// Whether `text` assigns `w` (`w = `, `w += `, `w++`, `++w`, ...), not counting `==`.
fn assigns(text: &str, w: &str) -> bool {
    for (_, b) in word_spans(text, w) {
        let rest = text[b..].trim_start();
        if rest.starts_with("++") || rest.starts_with("--") {
            return true;
        }
        if let Some(r) = rest.strip_prefix('=') {
            if !r.starts_with('=') {
                return true;
            }
        }
        for op in ["+=", "-=", "*=", "/=", "|=", "&=", "^=", "<<=", ">>=", "%="] {
            if rest.starts_with(op) {
                return true;
            }
        }
    }
    for (a, _) in word_spans(text, w) {
        let head = text[..a].trim_end();
        if head.ends_with("++") || head.ends_with("--") {
            return true;
        }
    }
    false
}

fn full(p: &str, text: &str) -> Option<Vec<String>> {
    let t = cs(text);
    let m = re(p).match_at(&t, 0)?;
    if m[1]? != t.len() {
        return None;
    }
    Some((0..m.len() / 2).map(|k| match (m[2 * k], m[2 * k + 1]) {
        (Some(a), Some(b)) => t[a..b].iter().collect(),
        _ => String::new(),
    }).collect())
}

const LITERAL: &str = r"(?:0[xX][0-9A-Fa-f]+|\d+)";

/// `name = literal;` alone on a line: the literal.
fn literal_set(line: &str, name: &str) -> Option<String> {
    full(&format!(r"[ \t]*{name}[ \t]*=[ \t]*({LITERAL})[ \t]*;[ \t]*"), line).map(|g| g[1].clone())
}

/// `TYPE name;` alone on a line: (indent, type).
fn declaration(line: &str, name: &str) -> Option<(String, String)> {
    full(&format!(r"([ \t]*)([A-Za-z_][\w \t\*]*?)[ \t]+{name}[ \t]*;[ \t]*"), line).map(|g| (g[1].clone(), g[2].clone()))
}

/// Every `TYPE ...;` declaration of `name` in the body lines: (line, type), the declaration may share its line.
fn declared_type(lines: &[String], name: &str) -> Option<(usize, String)> {
    for (k, l) in lines.iter().enumerate() {
        for part in l.split(';') {
            if let Some(g) = full(&format!(r"[ \t{{]*((?:unsigned |signed |const )?[A-Za-z_]\w*)[ \t\*]*[ \t]{name}[ \t]*"), part) {
                if !["return", "goto", "case", "else"].contains(&g[1].as_str()) {
                    return Some((k, g[1].clone()));
                }
            }
        }
    }
    None
}

fn indent(text: &str) -> String {
    text.chars().take_while(|c| *c == ' ' || *c == '\t').collect()
}

/// One `for` loop: header line, last line (with the closing brace), counter.
struct Loop {
    head: usize,
    last: usize,
    counter: String,
}

fn loops(lines: &[String]) -> Vec<Loop> {
    let mut out = Vec::new();
    for (h, l) in lines.iter().enumerate() {
        let t = l.trim_end();
        if !t.ends_with('{') {
            continue;
        }
        let Some(at) = t.find("for (").or_else(|| t.find("for(")) else {
            continue;
        };
        if at > 0 && is_word(t[..at].chars().next_back().unwrap()) {
            continue;
        }
        let after = &t[at + t[at..].find('(').unwrap() + 1..];
        let counter: String = after.trim_start().chars().take_while(|c| is_word(*c)).collect();
        if counter.is_empty() || !after.trim_start()[counter.len()..].trim_start().starts_with('=') {
            continue;
        }
        let mut depth = 0i32;
        let mut last = None;
        'scan: for (k, line) in lines.iter().enumerate().skip(h) {
            let start = if k == h { t.rfind('{').unwrap() } else { 0 };
            for c in line[start..].chars() {
                match c {
                    '{' => depth += 1,
                    '}' => {
                        depth -= 1;
                        if depth == 0 {
                            last = Some(k);
                            break 'scan;
                        }
                    }
                    _ => {}
                }
            }
        }
        if let Some(last) = last {
            if last > h {
                out.push(Loop { head: h, last, counter });
            }
        }
    }
    out
}

/// The first `W + K` operand in the loop body with `W` a local set to a literal before the loop and never in it.
fn offset_operand(lines: &[String], lp: &Loop, skip: &[&str]) -> Option<(String, String)> {
    let rx = re(&format!(r"(?<![\w.>*/\-])([A-Za-z_]\w*)[ \t]*\+[ \t]*({LITERAL})(?![\w*/\[(])"));
    let body: String = lines[lp.head + 1..lp.last].join("\n");
    let t = cs(&body);
    let mut pos = 0;
    while let Some(m) = rx.search(&t, pos) {
        let w: String = t[m[2]?..m[3]?].iter().collect();
        let k: String = t[m[4]?..m[5]?].iter().collect();
        pos = m[1]?;
        if skip.contains(&w.as_str()) || assigns(&body, &w) {
            continue;
        }
        if (0..lp.head).rev().any(|z| literal_set(&lines[z], &w).is_some()) {
            return Some((w, k));
        }
    }
    None
}

fn variants_of(lines: &[String]) -> Vec<Vec<String>> {
    let mut out: Vec<Vec<String>> = Vec::new();
    let text = lines.join("\n");
    for lp in loops(lines) {
        let body: String = lines[lp.head + 1..lp.last].join("\n");
        let after: String = lines[lp.last + 1..].join("\n");
        let base = BASES.iter().find(|b| !has_word(&text, b));
        let off = OFFSETS.iter().find(|b| !has_word(&text, b));
        let (Some(base), Some(off)) = (base, off) else {
            continue;
        };
        // the literal locals the loop only reads, last set just before it
        for z in (0..lp.head).rev() {
            let Some(g) = full(r"[ \t]*([A-Za-z_]\w*)[ \t]*=[ \t]*(?:0[xX][0-9A-Fa-f]+|\d+)[ \t]*;[ \t]*", &lines[z]) else {
                continue;
            };
            let v = &g[1];
            if *v == lp.counter || !has_word(&body, v) || assigns(&body, v) || has_word(&after, v) {
                continue;
            }
            if (z + 1..lp.head).any(|k| has_word(&lines[k], v)) || has_word(&lines[lp.head], v) {
                continue;
            }
            let Some((dline, ty)) = declared_type(lines, v) else {
                continue;
            };
            if dline >= z {
                continue;
            }
            let lit = literal_set(&lines[z], v).unwrap();
            // an earlier loop counting with the same local, where the loop's counter is free
            let first = (dline + 1..z).find(|&k| has_word(&lines[k], v) && declaration(&lines[k], v).is_none());
            let phase = first.filter(|&f| {
                (f..z).any(|k| assigns(&lines[k], v)) && !(f..z).any(|k| has_word(&lines[k], &lp.counter))
            });
            let offset = offset_operand(lines, &lp, &[v.as_str(), lp.counter.as_str()]);
            let inner = indent(lines.get(lp.head + 1).map(|s| s.as_str()).unwrap_or(""));
            let inner = if inner.len() > indent(&lines[lp.head]).len() { inner } else { format!("{}    ", indent(&lines[lp.head])) };
            let mut shapes: Vec<(bool, bool)> = vec![(false, false)];
            if offset.is_some() {
                shapes.push((false, true));
            }
            if phase.is_some() {
                shapes.push((true, false));
                if offset.is_some() {
                    shapes.push((true, true));
                }
            }
            for (split, with_offset) in shapes {
                let mut new = lines.to_vec();
                let mut head_lines: Vec<String> = Vec::new();
                let mut decls = vec![format!("    {ty} {base};")];
                if with_offset {
                    let (w, k) = offset.clone().unwrap();
                    let wty = declared_type(lines, &w).map(|(_, t)| t).unwrap_or_else(|| "s32".into());
                    decls.push(format!("    {wty} {off};"));
                    head_lines.push(format!("{inner}{off} = {w} + {k};"));
                    let pat = format!("{w} + {k}");
                    for line in new.iter_mut().take(lp.last).skip(lp.head + 1) {
                        *line = replace_operand(line, &pat, off);
                    }
                }
                head_lines.push(format!("{inner}{v} = {base};"));
                new[z] = format!("{}{base} = {lit};", indent(&lines[z]));
                if split {
                    for line in new.iter_mut().take(z).skip(phase.unwrap()) {
                        *line = replace_word(line, v, &lp.counter);
                    }
                }
                let mut result: Vec<String> = Vec::new();
                for (k, l) in new.into_iter().enumerate() {
                    result.push(l);
                    if k == dline {
                        result.extend(decls.iter().cloned());
                    }
                    if k == lp.head {
                        result.extend(head_lines.iter().cloned());
                    }
                }
                if !out.contains(&result) && out.len() < LIMIT {
                    out.push(result);
                }
            }
            break;
        }
    }
    // the most complete shape first: it is the one that pays off
    out.reverse();
    out
}

/// `line` with every `pat` operand (not inside a longer word or a tighter operator) replaced by `by`.
fn replace_operand(line: &str, pat: &str, by: &str) -> String {
    let mut out = String::new();
    let mut last = 0;
    for (i, _) in line.match_indices(pat).collect::<Vec<_>>() {
        if i < last {
            continue;
        }
        let before = line[..i].trim_end().chars().next_back();
        let after = line[i + pat.len()..].trim_start().chars().next();
        let tight_before = matches!(before, Some(c) if is_word(c) || "*/.->".contains(c));
        let tight_after = matches!(after, Some(c) if is_word(c) || "*/[(".contains(c))
            || line[i + pat.len()..].chars().next().map_or(false, is_word);
        if tight_before || tight_after {
            continue;
        }
        out.push_str(&line[last..i]);
        out.push_str(by);
        last = i + pat.len();
    }
    out.push_str(&line[last..]);
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((a, b)) = find(source, name) else {
        return vec![];
    };
    let body: String = source[a..b].iter().collect();
    if !body.contains("for") {
        return vec![];
    }
    let ends_nl = body.ends_with('\n');
    let lines: Vec<String> = body.trim_end_matches('\n').split('\n').map(String::from).collect();
    let mut out = Vec::new();
    for v in variants_of(&lines) {
        let mut text = v.join("\n");
        if ends_nl {
            text.push('\n');
        }
        let mut t: Vec<char> = source[..a].to_vec();
        t.extend(text.chars());
        t.extend_from_slice(&source[b..]);
        if t != source {
            out.push((cs(FAMILY), t));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_head_invariant_copy.variants" => {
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
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    const SEED: &str = "void f(void *g, u16 n)\n{\n    s32 i;\n    s32 phase;\n    s32 x;\n\n    phase = 0;\n    if (flag == 1) {\n        return;\n    }\n    do {\n        phase++;\n    } while (phase < 4);\n    setup(g);\n    x = 0x10;\n    phase = 0x4E;\n    for (i = 0; i < 1; i++) {\n        if (tab[i] == 2) { draw(g, x + 0x14, phase + i * 42 - 4, 0xE); }\n        if (tab[i] == 3) { draw(g, x + 0x12, phase + i * 42 - 6, 0xE); }\n    }\n    draw(g, 0x42, 0xC6, 0xE);\n}\n";

    #[test]
    fn copies_the_literal_at_the_loop_head_with_the_offset_and_the_counter_split() {
        let out = all(SEED);
        assert_eq!(out.len(), 4);
        let full = &out[0];
        assert!(full.contains("    s32 phase;\n    s32 base;\n    s32 xs;\n"));
        assert!(full.contains("    i = 0;\n    if (flag == 1)"));
        assert!(full.contains("        i++;\n    } while (i < 4);"));
        assert!(full.contains("    base = 0x4E;\n    for (i = 0; i < 1; i++) {\n        xs = x + 0x14;\n        phase = base;\n"));
        assert!(full.contains("draw(g, xs, phase + i * 42 - 4, 0xE)"));
        assert!(full.contains("draw(g, x + 0x12, phase"));
        // the copy alone keeps the earlier loop and the operand
        let plain = &out[3];
        assert!(plain.contains("    phase = 0;\n") && plain.contains("phase++;"));
        assert!(plain.contains("        phase = base;\n        if (tab[i] == 2) { draw(g, x + 0x14,"));
    }

    #[test]
    fn needs_a_literal_the_loop_only_reads() {
        let written = SEED.replace("phase + i * 42 - 6", "phase++");
        assert!(all(&written).iter().all(|t| !t.contains("phase = base;")));
        let after = SEED.replace("draw(g, 0x42, 0xC6, 0xE);", "draw(g, phase, 0xC6, 0xE);");
        assert!(all(&after).iter().all(|t| !t.contains("phase = base;")));
    }

    #[test]
    fn no_split_when_the_counter_is_busy_before() {
        let busy = SEED.replace("    setup(g);\n", "    setup(g, i);\n");
        let out = all(&busy);
        assert_eq!(out.len(), 2);
        assert!(out.iter().all(|t| t.contains("phase++;")));
    }
}
