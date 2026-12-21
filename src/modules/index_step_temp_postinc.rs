//! Rust-only repair: a counter read by one statement and then stepped through a temporary (`p = s + i; t = i + 1; i = t;
//! ... while (s[t] != 0);`) written as the post-increment it came from (`p = s + i++; ... while (s[i] != 0);`).
//!
//! A text-width loop in an N64 game (SN GCC 2.7.2, `-G0 -mips3 -O2`, 24 instructions) walks a string with an `s16`
//! index: `width += font[text[i++] - 0x1F] + 1;`. The target copies the index first and steps the copy (`move $v1,$a2;
//! sll $v0,$v1,16; ...; addiu $v1,$v1,1; move $a2,$v1`), because the post-increment of a narrow variable keeps the old
//! value in a register of its own. m2c names the stepped value instead (`t = i + 1; i = t;`), and then the compiler
//! reads the index straight from the variable: no copy, two instructions short (465). A search had hidden the loss
//! behind `do { } while (0)` fences and an alias of the string around the reader (40), where nothing improved on it.
//!
//! Neither half shows alone: with the fences kept the post-increment is worse (40 -> 855), and with the fences opened but
//! the temporary kept it is worse too (40 -> 465); both together match (0). So the fold is offered on the source as it is
//! and on its plain form (`scaffold_strip::plain`). `do_while_step_temp_collapse` folds the same temporary to the
//! statement `i = i + 1;`, which does not give the copy, and `counter_copy_chain_postinc` reads a chain of calls.
//!
//! Faithful: the reader is the statement right before the step, runs whenever the step does (only the ends of bare or
//! one-shot blocks lie between), and reads the counter once, unconditionally. Every other read of the temporary comes
//! after the step in the same block (or in that `do` body's own condition), with no write of the counter and no label on
//! the way, so the counter still holds the temporary's value there. Both locals have the same type.
use super::integer_repair_support::{edit, locals_for, macro_argument_mentions, refs, view, Decl, View, IDENT};
use super::pattern_repairs::{close, close_paren, finditer, re, Edit};
use super::{cs, scaffold_strip, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "index_step_temp_postinc",
    families: &["index_step_temp_postinc"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "index_step_temp_postinc";
const LIMIT: usize = 8;

type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

/// Whether the reference at `at` writes the local: an assignment (compound too), or a `++`/`--` on either side.
fn writes(clean: &[char], at: (usize, usize)) -> bool {
    let after: String = clean[at.1..].iter().filter(|c| !c.is_whitespace()).take(3).collect();
    let before: String = clean[..at.0].iter().rev().filter(|c| !c.is_whitespace()).take(2).collect();
    if after.starts_with("++") || after.starts_with("--") || before == "++" || before == "--" {
        return true;
    }
    if after.starts_with('=') {
        return !after.starts_with("==");
    }
    after.starts_with("<<=") || after.starts_with(">>=")
        || (after.starts_with(['+', '-', '*', '/', '%', '&', '|', '^']) && after.chars().nth(1) == Some('='))
}

/// The `{` of the innermost block holding `at`.
fn block_open(clean: &[char], opening: usize, at: usize) -> Option<usize> {
    let mut depth = 0i32;
    for k in (opening..at).rev() {
        match clean[k] {
            '}' => depth += 1,
            '{' if depth == 0 => return Some(k),
            '{' => depth -= 1,
            _ => {}
        }
    }
    None
}

/// The word right before `at` (spaces skipped) is `do`.
fn after_do(clean: &[char], at: usize) -> bool {
    re(r"\bdo\s*\Z").search(&clean[..at], 0).is_some()
}

/// The end (just past the `;`) of the last statement that runs right before `at`, stepping out of the bare `{ }` and
/// `do { } while (0);` blocks it may close; `None` when a conditional or a loop ends there.
fn statement_end_before(clean: &[char], opening: usize, mut at: usize) -> Option<usize> {
    let one_shot = re(r"\}\s*while\s*\(\s*0\s*\)\s*;\Z");
    loop {
        while at > opening && clean[at - 1].is_whitespace() {
            at -= 1;
        }
        let mut looped = false;
        let brace = match clean.get(at.checked_sub(1)?)? {
            '}' => at - 1,
            ';' => match one_shot.search(&clean[opening..at], 0) {
                Some(m) => {
                    looped = true;
                    opening + m[0].unwrap()
                }
                None => return Some(at),
            },
            _ => return None,
        };
        let open = block_open(clean, opening, brace)?;
        if open <= opening {
            return None;
        }
        let head = clean[..open].iter().rev().find(|c| !c.is_whitespace()).copied()?;
        // `break` leaves a one-shot block early, so what ends it would not always have run.
        let breaks = re(r"\b(?:break|continue)\b").search(&clean[open..brace], 0).is_some();
        if (looped && (!after_do(clean, open) || breaks)) || (!looped && !matches!(head, ';' | '{' | '}')) {
            return None;
        }
        at = brace;
    }
}

struct Site {
    edits: Vec<Edit>,
}

/// The rewrite of one `t = i + 1; i = t;`, or `None` where it would not be the same program.
fn fold(part: &View, locals: &[Decl], m: &[Option<usize>]) -> Option<Site> {
    let clean = &part.clean;
    let at = |k: usize| m[k].unwrap();
    let (start, stop) = (at(0), at(1));
    let (temp, counter) = (&clean[at(2)..at(3)], &clean[at(4)..at(5)]);
    let sign = clean[at(6)];
    if temp == counter {
        return None;
    }
    let local = |name: &[char]| locals.iter().find(|d| d.name(part) == name);
    let (t, i) = (local(temp)?, local(counter)?);
    let words = |d: &Decl| s(d.type_(part)).split_whitespace().collect::<Vec<_>>().join(" ");
    if words(t) != words(i) {
        return None;
    }

    // The reader: the statement that runs right before the step, reading the counter once.
    let end = statement_end_before(clean, part.opening, start)?;
    let from = (part.opening..end - 1).rev().find(|&k| matches!(clean[k], ';' | '{' | '}'))? + 1;
    let reader = &clean[from..end];
    let depth = reader.iter().try_fold(0i32, |d, c| match c {
        '(' => Some(d + 1),
        ')' if d == 0 => None,
        ')' => Some(d - 1),
        _ => Some(d),
    });
    let refused = r"\?|&&|\|\||\b(?:if|else|while|for|do|switch|case|default|return|goto|sizeof)\b";
    if depth != Some(0) || re(refused).search(reader, 0).is_some() {
        return None;
    }
    let inside = |d: &Decl| refs(part, d).into_iter().filter(|r| from <= r.0 && r.0 < end).collect::<Vec<_>>();
    let reads = inside(i);
    if reads.len() != 1 || writes(clean, reads[0]) || !inside(t).is_empty() {
        return None;
    }
    // A macro may read its argument twice; m2c's M2C_FIELD reads it once.
    let shown = cs(&s(reader).replace("M2C_FIELD", "         "));
    let word = re(&format!(r"\b{}\b", s(counter)));
    if macro_argument_mentions(clean, &shown, &word) || macro_argument_mentions(&part.source, &shown, &word) {
        return None;
    }

    // Where the counter still holds the temporary's value: the rest of the step's block, and the condition of its `do`.
    let open = block_open(clean, part.opening, start)?;
    let shut = close(clean, open, '{', '}')? - 1;
    let mut limit = shut;
    if after_do(clean, open) {
        if let Some(w) = re(r"\}\s*while\s*\(").match_at(clean, shut) {
            limit = close_paren(clean, w[1].unwrap() - 1)?;
        }
    }
    let (mut edits, mut last) = (vec![], stop);
    for r in refs(part, t) {
        if start <= r.0 && r.0 < stop {
            continue;
        }
        if r.0 < stop || r.0 >= limit || writes(clean, r) {
            return None;
        }
        last = last.max(r.1);
        edits.push((r.0, r.1, counter.to_vec()));
    }
    if edits.is_empty() || refs(part, i).into_iter().any(|r| stop <= r.0 && r.0 < last && writes(clean, r)) {
        return None;
    }
    if re(&format!(r"(?:[;{{}}]\s*{IDENT}|\bcase\b[^;:]*|\bdefault)\s*:")).search(&clean[stop - 1..last], 0).is_some() {
        return None;
    }
    // A `continue` above the step reaches the condition without it.
    if last > shut && re(r"\bcontinue\b").search(&clean[open..start], 0).is_some() {
        return None;
    }
    edits.push((reads[0].1, reads[0].1, cs(if sign == '+' { "++" } else { "--" })));
    let line = |a: usize, b: usize| {
        let head = (0..a).rev().find(|&k| clean[k] == '\n').map_or(0, |k| k + 1);
        let tail = (b..clean.len()).find(|&k| clean[k] == '\n').map_or(clean.len(), |k| k + 1);
        let alone = part.source[head..a].iter().chain(&part.source[b..tail]).all(|c| c.is_whitespace());
        if alone { (head, tail) } else { (a, b) }
    };
    for (a, b) in [(start, stop), (t.start, t.end)] {
        let (a, b) = line(a, b);
        edits.push((a, b, vec![]));
    }
    Some(Site { edits })
}

/// Every site of `source` folded alone, and all of them together when there are several.
fn folds(source: &[char], name: &[char]) -> Vec<Text> {
    let step = re(&format!(r"\b({IDENT})\s*=\s*({IDENT})\s*([+-])\s*(?:1|0x1)\s*;\s*\2\s*=\s*\1\s*;"));
    let sites = |text: &[char]| -> Vec<Text> {
        let Some(part) = view(text, name) else { return vec![] };
        let hits = finditer(&step, &part.clean, part.opening, part.end);
        if hits.is_empty() {
            return vec![];
        }
        let locals = locals_for(&part);
        hits.iter().filter_map(|m| fold(&part, &locals, m)).map(|x| edit(text, &x.edits)).collect()
    };
    let mut out = sites(source);
    if out.len() > 1 {
        let mut all = out[0].clone();
        while let Some(next) = sites(&all).into_iter().next() {
            all = next;
        }
        out.push(all);
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let step = re(&format!(r"\b({IDENT})\s*=\s*({IDENT})\s*[+-]\s*(?:1|0x1)\s*;"));
    if step.search(source, 0).is_none() {
        return vec![];
    }
    let mut found = folds(source, name);
    if let Some(Some(plain)) = scaffold_strip::plain(source, name, &[]) {
        found.extend(folds(&plain, name));
    }
    let mut out: Vec<(Text, Text)> = vec![];
    for child in found {
        if out.len() < LIMIT && child != source && !out.iter().any(|(_, c)| *c == child) {
            out.push((cs(FAMILY), child));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s as fs, text, tuple};
    match name {
        "index_step_temp_postinc.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[fs(f), fs(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f")).into_iter().map(|(_, c)| s(&c)).collect()
    }

    fn wrap(body: &str) -> String {
        format!("s16 f(s32 a, u8 *q) {{\n    s16 t;\n    s16 i;\n    s16 w;\n    u8 *p;\n    i = 0;\n    w = 0;\n{body}    return w;\n}}\n")
    }

    const LOOP: &str = "    if (*q != 0) {\n        do {\n            p = q + i;\n            t = i + 1;\n            i = t;\n            w += *p + 1;\n        } while (*(q + t) != 0);\n    }\n";

    #[test]
    fn folds_the_step_into_the_reader() {
        let out = run(&wrap(LOOP));
        assert!(out[0].contains("p = q + i++;\n            w += *p + 1;\n        } while (*(q + i) != 0);"), "{}", out[0]);
        assert!(!out[0].contains("s16 t;") && !out[0].contains("i = t"), "{}", out[0]);
    }

    #[test]
    fn folds_with_the_search_s_fences_opened_in_one_child() {
        let fenced = LOOP.replace(
            "p = q + i;",
            "do { { u8 *g; do { g = q; } while (0); p = g + i; } } while (0);",
        );
        let out = run(&wrap(&format!("    do {{ {} }} while (0);\n", fenced.trim())));
        assert!(out.len() >= 2, "{out:?}");
        assert!(out[0].contains("while (0)") && out[0].contains("p = g + i++;"), "{}", out[0]);
        let plain = out.iter().find(|c| !c.contains("while (0)")).expect("a child with the fences opened");
        assert!(plain.contains("+ i++;") && plain.contains("while (*(q + i) != 0)") && !plain.contains("t ="), "{plain}");
    }

    #[test]
    fn steps_down_and_through_a_plain_statement_reader() {
        let out = run(&wrap("    while (q[i] != 0) {\n        w += q[i];\n        t = i - 1;\n        i = t;\n        g(t);\n    }\n"));
        assert!(out[0].contains("w += q[i--];\n        g(i);"), "{}", out[0]);
    }

    fn refuses(body: &str) {
        let out = run(&wrap(body));
        assert!(out.is_empty(), "{out:?}");
    }

    #[test]
    fn refuses_a_reader_that_does_not_always_read_once() {
        for reader in ["p = q + i + i;", "w = a ? i : 0;", "w = a && i;", "if (a) w = i;", "w = a;", "i = q[i];", "w = q[t] + i;"] {
            refuses(&LOOP.replace("p = q + i;", reader));
        }
        // the reader closes a conditional block, so it may not have run
        refuses(&LOOP.replace("p = q + i;", "if (a) { p = q + i; }"));
        refuses(&LOOP.replace("p = q + i;", "do { if (a) break; p = q + i; } while (0);"));
    }

    #[test]
    fn refuses_a_macro_that_may_read_its_argument_twice() {
        let twice = format!("#define SQ(x) ((x) * (x))\n{}", wrap(&LOOP.replace("p = q + i;", "w = SQ(i);")));
        assert!(run(&twice).is_empty());
    }

    #[test]
    fn refuses_where_the_counter_no_longer_holds_the_temporary() {
        refuses(&LOOP.replace("w += *p + 1;", "i = 0;"));
        refuses(&LOOP.replace("w += *p + 1;", "i += 2;"));
        refuses(&LOOP.replace("p = q + i;", "if (a) continue;\n            p = q + i;"));
        refuses(&LOOP.replace("w += *p + 1;", "again: w += *p + 1;"));
        refuses(&format!("{LOOP}    w += t;\n"));
    }

    #[test]
    fn refuses_a_temporary_of_another_type() {
        assert!(run(&wrap(LOOP).replace("s16 t;", "s32 t;")).is_empty());
    }
}
