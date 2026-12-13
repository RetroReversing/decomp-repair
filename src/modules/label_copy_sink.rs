//! label_copy_sink: one assignment written before every way into a label (`v = i + 1;` above each `goto next;` and above
//! the fall into `next:`) written once, after the label.
//!
//! m2c and searches spell a delay-slot value as a copy in front of each branch to its consumer, often fenced in
//! `do { } while (0);`. GCC 2.7.2's reorg fills a branch's slot from the insns before it with `update_block`, which
//! leaves a `(use (insn))` in place, and `mark_target_live_regs` adds everything such a USE sets to the registers
//! live at any later branch target that scans across it. A slot copy above a guard therefore makes its register look
//! live at an earlier branch's target, and that branch fills its slot from its target instead of its fallthrough.
//! Written once at the label, the value is stolen from the target thread (no USE: `INSN_FROM_TARGET_P`), and the
//! jumps are redirected past it. Found on an SN 2.7.2 (-O1) slot-menu cursor step (10 -> 0, together with the scale
//! of an index computed in the arm that reads it, which the family offers as a second child).
//!
//! The rewrite is only proposed when it keeps the program: every `goto L` and the fall into `L` follow one of the
//! copies in the same block with nothing writing the copy's operands in between, no other label or exit lies on the
//! way, and on every path that leaves without reaching `L` the variable is written again before it is read.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{group, re, re_m, span, Edit};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "label_copy_sink";
const INLINE_FAMILY: &str = "label_copy_sink_inline";
const INLINE_LIMIT: usize = 8;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY, INLINE_FAMILY],
    needs: &["source", "name"],
    order: 125,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const KEYWORDS: [&str; 12] = ["if", "else", "while", "do", "for", "switch", "return", "goto", "break", "continue", "sizeof", "case"];

#[derive(Clone)]
struct Copy {
    start: usize,
    end: usize,
    var: String,
    value: String,
    reads: Vec<String>,
}

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn next_nonspace(b: &[char], mut i: usize) -> Option<usize> {
    while i < b.len() && b[i].is_whitespace() {
        i += 1;
    }
    (i < b.len()).then_some(i)
}

fn prev_nonspace(b: &[char], i: usize) -> Option<usize> {
    (0..i).rev().find(|&k| !b[k].is_whitespace())
}

/// The word starting at `i`, and where it ends.
fn word_at(b: &[char], i: usize) -> (String, usize) {
    let mut e = i;
    while e < b.len() && is_word(b[e]) {
        e += 1;
    }
    (st(&b[i..e]), e)
}

/// After the word ending at `e`: is it written (`=`, `op=`, `++`, `--`)?
fn written_after(b: &[char], e: usize) -> bool {
    let Some(k) = next_nonspace(b, e) else { return false };
    match b[k] {
        '=' => b.get(k + 1) != Some(&'='),
        '+' | '-' => matches!(b.get(k + 1), Some(c) if *c == b[k] || *c == '='),
        '*' | '/' | '%' | '&' | '|' | '^' => b.get(k + 1) == Some(&'='),
        '<' | '>' => b.get(k + 1) == Some(&b[k]) && b.get(k + 2) == Some(&'='),
        _ => false,
    }
}

fn written_before(b: &[char], s: usize) -> bool {
    match prev_nonspace(b, s) {
        Some(k) if k >= 1 && matches!(b[k], '+' | '-') && b[k - 1] == b[k] => true,
        Some(k) => b[k] == '&',
        None => false,
    }
}

/// A label `W:` at a statement start (not `?:`, not `::`, not `case`).
fn is_label(b: &[char], s: usize, e: usize) -> bool {
    let Some(k) = next_nonspace(b, e) else { return false };
    if b[k] != ':' || b.get(k + 1) == Some(&':') {
        return false;
    }
    matches!(prev_nonspace(b, s).map(|p| b[p]), None | Some(';' | '{' | '}'))
}

enum Walk {
    /// The copy's value reaches nothing but `goto L` (listed) and, when the flag is set, the fall into `L`.
    Ok(Vec<usize>, bool),
    Fail,
}

/// Follow the text after `copy` to the next write of its variable on every path, collecting the `goto label`s that
/// carry its value.
fn walk(b: &[char], copy: &Copy, copies: &[Copy], label: &str) -> Walk {
    let mut depth: i64 = 0;
    let mut killed: Option<i64> = None;
    let mut gotos = vec![];
    let mut i = copy.end;
    while i < b.len() {
        let c = b[i];
        if c == '{' {
            depth += 1;
            i += 1;
            continue;
        }
        if c == '}' {
            depth -= 1;
            if killed.is_some_and(|k| depth < k) {
                killed = None;
            }
            if depth < 0 {
                // Leaving the copy's block: paths that never ran the copy may join here.
                return Walk::Fail;
            }
            i += 1;
            continue;
        }
        if !(is_word(c) && !c.is_ascii_digit()) || (i > 0 && is_word(b[i - 1])) {
            i += 1;
            continue;
        }
        if killed.is_none() && depth == 0 && copies.iter().any(|o| o.start == i && o.var == copy.var) {
            return Walk::Ok(gotos, false);
        }
        let (w, e) = word_at(b, i);
        if !KEYWORDS.contains(&w.as_str()) && w != "default" && is_label(b, i, e) {
            if w == label && killed.is_none() && depth == 0 {
                return Walk::Ok(gotos, true);
            }
            return Walk::Fail;
        }
        match w.as_str() {
            "goto" => {
                let Some(t) = next_nonspace(b, e) else { return Walk::Fail };
                let (target, te) = word_at(b, t);
                if target == label {
                    if killed.is_none() {
                        gotos.push(i);
                    }
                } else if killed.is_none() {
                    return Walk::Fail;
                }
                i = te;
                continue;
            }
            "break" | "continue" | "case" | "default" | "switch" | "asm" | "__asm__" => {
                if killed.is_none() {
                    return Walk::Fail;
                }
            }
            "return" => {
                let semi = (e..b.len()).find(|&k| b[k] == ';').unwrap_or(b.len());
                let mut k = e;
                while k < semi {
                    if is_word(b[k]) && !is_word(b[k - 1]) {
                        let (r, re_) = word_at(b, k);
                        if r == copy.var && killed.is_none() {
                            return Walk::Fail;
                        }
                        k = re_;
                    } else {
                        k += 1;
                    }
                }
                if killed.is_none() {
                    if depth == 0 {
                        return Walk::Ok(gotos, false);
                    }
                    killed = Some(depth);
                }
                i = semi;
                continue;
            }
            _ => {}
        }
        if killed.is_none() {
            if w == copy.var {
                let plain = next_nonspace(b, e).is_some_and(|k| b[k] == '=' && b.get(k + 1) != Some(&'='));
                if !plain || written_before(b, i) {
                    return Walk::Fail;
                }
                if depth == 0 {
                    return Walk::Ok(gotos, false);
                }
                killed = Some(depth);
            } else if copy.reads.contains(&w) && (written_after(b, e) || written_before(b, i)) {
                return Walk::Fail;
            }
        }
        i = e;
    }
    Walk::Ok(gotos, false)
}

fn copies(b: &[char]) -> Vec<Copy> {
    let rx = re_m(&format!(
        r"^[ \t]*(do[ \t]*\{{[ \t]*)?({IDENT})[ \t]*=(?!=)[ \t]*([^;{{}}\n]+?)[ \t]*;[ \t]*(\}}[ \t]*while[ \t]*\([ \t]*0[ \t]*\)[ \t]*;)?[ \t]*\n"
    ));
    let ident = re(IDENT);
    let mut out = vec![];
    for m in rx.find_all(b) {
        if m[2].is_some() != m[8].is_some() {
            continue;
        }
        let var = st(group(b, &m, 2));
        let value = group(b, &m, 3);
        let reads: Vec<String> = ident.find_all(value).iter().map(|h| st(group(value, h, 0))).collect();
        // The copy must be pure: no call, no memory, no self-reference.
        if reads.contains(&var) {
            continue;
        }
        if value.iter().any(|c| matches!(c, '[' | '=' | '?' | ',')) || value.windows(2).any(|w| w == ['-', '>'])
            || re(&format!(r"{IDENT}\s*\(")).search(value, 0).is_some_and(|h| {
                let (w, _) = word_at(value, span(&h, 0).0);
                !KEYWORDS.contains(&w.as_str())
            })
            || re(r"\*\s*[A-Za-z_(]").search(value, 0).is_some_and(|h| span(&h, 0).0 == 0)
        {
            continue;
        }
        let (s, e) = span(&m, 0);
        out.push(Copy { start: s + (0..e - s).find(|&k| !b[s + k].is_whitespace()).unwrap_or(0), end: e, var, value: st(value).split_whitespace().collect::<Vec<_>>().join(" "), reads });
    }
    out
}

/// The children of `reload_temp_inline` on the sunk text: the slot copy only pays once the cached temporary next to it
/// is written where it is used (an index scale set before the bound test, live across the compare in another register
/// than the target's), and each alone scores worse, so a greedy chain never takes the first step.
fn with_inlined_temps(text: &[char], name: &[char]) -> Vec<Text> {
    super::reload_temp_inline::variants(text, name).unwrap_or_default().into_iter().map(|(_, t)| t).take(INLINE_LIMIT).collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let b = part.body();
    let off = part.opening + 1;
    if re(r"\b(?:asm|__asm__|setjmp|longjmp)\b").search(b, 0).is_some() {
        return vec![];
    }
    let found = copies(b);
    let labels = re_m(&format!(r"^[ \t]*({IDENT})[ \t]*:(?!:)"));
    let mut out: Vec<(Text, Text)> = vec![];
    for lm in labels.find_all(b) {
        let label = st(group(b, &lm, 1));
        if KEYWORDS.contains(&label.as_str()) || label == "default" {
            continue;
        }
        let label_end = span(&lm, 0).1;
        let all_gotos: Vec<usize> = re(&format!(r"\bgoto\s+{label}\s*;")).find_all(b).iter().map(|h| span(h, 0).0).collect();
        let mut seen: Vec<(String, String)> = vec![];
        for c in &found {
            let key = (c.var.clone(), c.value.clone());
            if seen.contains(&key) {
                continue;
            }
            seen.push(key.clone());
            if re(&format!(r"(?&)\s*{}\b", c.var)).search(b, 0).is_some() {
                continue;
            }
            let group_: Vec<Copy> = found.iter().filter(|o| o.var == c.var && o.value == c.value && o.start < span(&lm, 0).0).cloned().collect();
            if group_.len() < 2 {
                continue;
            }
            let mut covered = vec![];
            let mut falls = false;
            let mut used = vec![];
            let mut ok = true;
            for g in &group_ {
                match walk(b, g, &found, &label) {
                    Walk::Ok(gotos, fall) => {
                        if !gotos.is_empty() || fall {
                            used.push(g.clone());
                        }
                        covered.extend(gotos);
                        falls |= fall;
                    }
                    Walk::Fail => {
                        ok = false;
                        break;
                    }
                }
            }
            if !ok || used.len() < 2 || all_gotos.iter().any(|g| !covered.contains(g)) {
                continue;
            }
            // Nothing else may fall into the label with another value.
            if !falls {
                let before = &b[..span(&lm, 0).0];
                let tail: String = st(before).trim_end().to_string();
                let jumps = re(r"(?:\bgoto\s+\w+|\breturn\b[^;]*)\s*;\s*\Z");
                if jumps.search(&cs(&tail), 0).is_none() {
                    continue;
                }
            }
            // The label must not already compute the value (a second copy would be a no-op at best).
            let indent: String = source[off + group_[0].start - (0..group_[0].start).rev().take_while(|&k| b[k] == ' ' || b[k] == '\t').count()..off + group_[0].start].iter().collect();
            let mut edits: Vec<Edit> = group_.iter().map(|g| {
                let line_start = (0..g.start).rev().find(|&k| b[k] == '\n').map(|k| k + 1).unwrap_or(0);
                (off + line_start, off + g.end, vec![])
            }).collect();
            let src_value: String = c.value.clone();
            edits.push((off + label_end, off + label_end, cs(&format!("\n{indent}{} = {};", c.var, src_value))));
            let text = edit(source, &edits);
            if text != source && out.iter().all(|(_, t)| *t != text) {
                let inlined = with_inlined_temps(&text, name);
                out.push((cs(FAMILY), text));
                for t in inlined {
                    if out.iter().all(|(_, seen)| *seen != t) {
                        out.push((cs(INLINE_FAMILY), t));
                    }
                }
            }
        }
    }
    out
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "label_copy_sink.variants" => Some(list(&variants(&text(args[0]), &text(args[1])), |(family, child)| {
            tuple(&[s(family), s(child)])
        })),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "void step(void)
{
  s32 a1;
  s32 v0;
  s32 a0;
  s32 s0;
  a1 = 0;
  top:
  s0 = cursor ^ a1;
  a0 = (s8) s0;
  do { v0 = a1 + 1; } while (0);
  if (a0 < 0)
  {
    goto next;
  }
  if (a0 < count[a1])
  {
    if (present[a0 * 15] == 0)
    {
      sound(0);
      return;
    }
  }
  a0 = (s8) s0;
  do { v0 = a1 + 1; } while (0);
  if (a0 < 0)
  {
    goto next;
  }
  if (a0 < limit)
  {
    v0 = s0 - 2;
    goto top;
  }
  do { v0 = a1 + 1; } while (0);
  next:
  a1 = v0;
  if (((s8) v0) < 2)
  {
    goto top;
  }
}
";

    fn expected() -> String {
        SOURCE.replace("  do { v0 = a1 + 1; } while (0);\n", "").replace("  next:\n", "  next:\n  v0 = a1 + 1;\n")
    }

    #[test]
    fn writes_the_slot_copy_once_after_its_label() {
        let out = variants(&cs(SOURCE), &cs("step"));
        assert!(out.contains(&(cs(FAMILY), cs(&expected()))), "{:?}", out.iter().map(|o| st(&o.1)).collect::<Vec<_>>());
    }

    #[test]
    fn offers_the_cached_scale_inlined_with_it() {
        let src = SOURCE.replace(
            "  if (a0 < count[a1])\n  {\n    if (present[a0 * 15] == 0)",
            "  s32 t; t = (u32)a0 << 4;\n  if (a0 < count[a1])\n  {\n    if (present[(t-a0)+a1] == 0)",
        );
        let out = variants(&cs(&src), &cs("step"));
        assert!(out.iter().any(|(f, t)| *f == cs(INLINE_FAMILY)
            && !st(t).contains("t = (u32)a0 << 4;")
            && !st(t).contains("do { v0 = a1 + 1; } while (0);")
            && st(t).contains("  next:\n  v0 = a1 + 1;\n")),
            "{:?}", out.iter().map(|o| st(&o.1)).collect::<Vec<_>>());
    }

    #[test]
    fn leaves_copies_that_do_not_cover_every_way_in() {
        for (old, new) in [
            // a goto reached with another value
            ("  a0 = (s8) s0;\n  do { v0 = a1 + 1; } while (0);\n  if (a0 < 0)", "  a0 = (s8) s0;\n  v0 = 7;\n  if (a0 < 0)"),
            // the operand changes between the copy and the jump
            ("  if (a0 < limit)\n", "  a1++;\n  if (a0 < limit)\n"),
            // the value is read on a path that skips the label
            ("      sound(0);", "      sound(v0);"),
            // another label between a copy and its jump
            ("  if (a0 < limit)\n", "  mid:\n  if (a0 < limit)\n"),
        ] {
            assert!(SOURCE.contains(old), "{old}");
            let src = SOURCE.replacen(old, new, 1);
            let out = variants(&cs(&src), &cs("step"));
            assert!(out.iter().all(|(f, _)| *f != cs(FAMILY)), "{new}");
        }
    }

    #[test]
    fn leaves_a_label_reached_by_an_uncovered_fall() {
        let src = SOURCE.replace("  do { v0 = a1 + 1; } while (0);\n  next:", "  v0 = 5;\n  next:");
        assert!(variants(&cs(&src), &cs("step")).is_empty());
    }
}
