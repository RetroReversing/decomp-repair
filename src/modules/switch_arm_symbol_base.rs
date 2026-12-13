//! Rust-only repair: a pointer to a global set once before a `switch` (`state = (u8 *) &gHistory; switch (k) { ... }`)
//! and read by its arms and after it, set again at the head of each arm that uses it, the arm itself writing through
//! the global (`case 9: ...; state = (u8 *) &gHistory; ((u8 *) &gHistory)[0] = ((u8 *) &gHistory)[1]; ...`).
//!
//! SN GCC 2.7.2 (`-O1`, a 593-instruction N64 menu state machine): the target loads the global's address into `$s0`
//! at the start of the stores in each arm (`lui $s0; addiu $s0; lbu $v0, 1($s0); sb $v0, 0($s0)`) and passes
//! `$s0 - 3` / `$s0 - 4` to the calls after the switch. A pointer set before the switch is one global pseudo whose
//! `lui/addiu` sits above the dispatch (two rows "reordered" and two missing). Set in each arm but still written
//! through as `state[k]`, cse folds every constant offset into the symbol (`sb %lo(D_X+1)`, 1605). Written through the
//! symbol itself after the arm's own `state = ...`, cse finds the address already in `state`'s register and uses it as
//! the base, and the calls after the switch read `state` (370 -> 50).
//!
//! Children: the arms' set and their accesses through the global (the match), and the set alone (the half that
//! folds, kept so a later step can still choose it).
use super::integer_repair_support::{edit, view_with_defines, IDENT};
use super::pattern_repairs::{finditer, group, re, span, Edit};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

const FAMILY: &str = "switch_arm_symbol_base";
const SINK_ONLY: &str = "switch_arm_symbol_base_set";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "switch_arm_symbol_base",
    families: &[FAMILY, SINK_ONLY],
    needs: &["source", "name"],
    order: 1503,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn text(t: &[char]) -> String {
    t.iter().collect()
}

fn ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// The matching close of the bracket at `open` (`(`/`{`), in blanked text, before `end`.
fn close(clean: &[char], open: usize, end: usize) -> Option<usize> {
    let (o, c) = if clean[open] == '(' { ('(', ')') } else { ('{', '}') };
    let mut depth = 0i64;
    for (i, ch) in clean.iter().enumerate().take(end).skip(open) {
        if *ch == o {
            depth += 1;
        } else if *ch == c {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

/// Every whole-word mention of `word` in `clean[from..to]`, not a member (`.x`, `->x`) or a label.
fn mentions(clean: &[char], word: &str, from: usize, to: usize) -> Vec<usize> {
    let w: Vec<char> = word.chars().collect();
    let mut out = vec![];
    let mut i = from;
    while i + w.len() <= to {
        if clean[i..i + w.len()] == w[..]
            && (i == 0 || !ident_char(clean[i - 1]))
            && (i + w.len() >= clean.len() || !ident_char(clean[i + w.len()]))
        {
            let before: String = clean[from.max(i.saturating_sub(2))..i].iter().collect();
            if !before.ends_with('.') && !before.ends_with("->") {
                out.push(i);
            }
            i += w.len();
        } else {
            i += 1;
        }
    }
    out
}

fn line_start(t: &[char], at: usize) -> usize {
    t[..at].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1)
}

/// The switch's own `case`/`default` labels (depth one inside its braces): offset of each label's `case`/`default`
/// and of the `:` after it.
fn arm_labels(clean: &[char], open: usize, shut: usize) -> Vec<(usize, usize)> {
    let mut out = vec![];
    let mut depth = 0i64;
    let mut i = open;
    while i < shut {
        match clean[i] {
            '{' => depth += 1,
            '}' => depth -= 1,
            _ => {}
        }
        if depth == 1 && (i == 0 || !ident_char(clean[i - 1])) {
            for word in ["case", "default"] {
                let w: Vec<char> = word.chars().collect();
                if i + w.len() < shut && clean[i..i + w.len()] == w[..] && !ident_char(clean[i + w.len()]) {
                    if let Some(colon) = (i..shut).find(|&k| clean[k] == ':') {
                        out.push((i, colon));
                        i = colon;
                    }
                    break;
                }
            }
        }
        i += 1;
    }
    out
}

/// (edits for the full child, edits for the set-only child) for each pointer set just above a switch.
fn plans(source: &[char], name: &[char]) -> Vec<(Vec<Edit>, Vec<Edit>)> {
    let Some((part, defines)) = view_with_defines(source, name) else { return vec![] };
    let clean = &part.clean;
    let set = re(&format!(
        r"(?m)^([ \t]*)({IDENT})\s*=\s*((?:\(\s*(?:const\s+)?(?:unsigned\s+|signed\s+)?{IDENT}\s*\*\s*\)\s*)?(?&)\s*{IDENT})\s*;[ \t]*\n"
    ));
    let mut out = vec![];
    for m in finditer(&set, clean, part.opening + 1, part.end) {
        let (start, stop) = span(&m, 0);
        let pointer = text(group(clean, &m, 2));
        if defines.iter().any(|d| d.contains(&pointer)) {
            continue;
        }
        let (rs, re_) = span(&m, 3);
        let rhs: Text = source[rs..re_].to_vec();
        // Set exactly once in the function, never through its address or a step.
        let all = mentions(clean, &pointer, part.opening + 1, part.end);
        let assigned = all.iter().filter(|&&at| {
            let after: String = clean[at + pointer.len()..part.end.min(at + pointer.len() + 4)].iter().collect();
            let after = after.trim_start();
            (after.starts_with('=') && !after.starts_with("==")) || after.starts_with("++") || after.starts_with("--")
                || after.starts_with("+=") || after.starts_with("-=")
        });
        if assigned.count() != 1 || all.iter().any(|&at| at > 0 && clean[..at].iter().rev().find(|c| !c.is_whitespace()) == Some(&'&')) {
            continue;
        }
        // The next statement is the switch.
        let Some(sm) = re(r"\A\s*switch\s*\(").search(&clean[stop..part.end], 0) else { continue };
        let paren = stop + sm[1].unwrap() - 1;
        let Some(cond_end) = close(clean, paren, part.end) else { continue };
        let Some(bm) = re(r"\A\s*\{").search(&clean[cond_end + 1..part.end], 0) else { continue };
        let open = cond_end + bm[1].unwrap();
        let Some(shut) = close(clean, open, part.end) else { continue };
        if !mentions(clean, &pointer, paren, cond_end).is_empty() {
            continue; // the switch's own condition reads it
        }
        // Read after the switch, or the set has nothing to carry.
        if mentions(clean, &pointer, shut + 1, part.end).is_empty() {
            continue;
        }
        let labels = arm_labels(clean, open, shut);
        if labels.is_empty() {
            continue;
        }
        let mut full: Vec<Edit> = vec![(start, stop, vec![])];
        let mut only: Vec<Edit> = vec![(start, stop, vec![])];
        let mut arms = 0;
        for (k, &(_, colon)) in labels.iter().enumerate() {
            let arm_end = labels.get(k + 1).map_or(shut, |l| l.0);
            let uses = mentions(clean, &pointer, colon + 1, arm_end);
            let Some(&first) = uses.first() else { continue };
            let line = line_start(source, first);
            if line <= colon {
                continue; // a use on the label's own line: no statement start to set it before
            }
            let indent: Text = source[line..].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect();
            let mut setting = indent.clone();
            setting.extend(cs(&pointer));
            setting.extend(cs(" = "));
            setting.extend(rhs.iter().copied());
            setting.extend(cs(";\n"));
            full.push((line, line, setting.clone()));
            only.push((line, line, setting));
            let mut through = vec!['('];
            through.extend(rhs.iter().copied());
            through.push(')');
            for &at in &uses {
                full.push((at, at + pointer.len(), through.clone()));
            }
            arms += 1;
        }
        if arms == 0 {
            continue;
        }
        out.push((full, only));
    }
    out
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let mut out: Vec<(Text, Text)> = vec![];
    for (full, only) in plans(source, name).into_iter().take(4) {
        for (family, edits) in [(FAMILY, full), (SINK_ONLY, only)] {
            let child = edit(source, &edits);
            if child != source && !out.iter().any(|(_, t)| *t == child) {
                out.push((cs(family), child));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "switch_arm_symbol_base.variants" => {
            let v = variants(&text_of(a[0]), &text_of(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

fn text_of(a: &str) -> Text {
    super::fmt::text(a)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MENU: &str = "extern u8 gHistory;\nextern u16 gCursor;\nvoid anim(void *, s32);\n\ns32 f(s32 k, s32 n) {\n    u8 *state;\n    s32 delta;\n\n    state = (u8 *)&gHistory;\n    switch (k) {\n    case 9:\n        gCursor = gCursor == n ? 0 : gCursor + 1;\n        state[0] = state[1];\n        state[2] = 0xB;\n        delta = 0x44;\n        break;\n    case 10:\n        gCursor = gCursor == 0 ? n : gCursor - 1;\n        state[0] = state[1];\n        state[2] = 0xB;\n        delta = -0x44;\n        break;\n    default:\n        return 0;\n    }\n    anim(state - 3, delta);\n    return 1;\n}\n";

    fn run(src: &str) -> Vec<(String, String)> {
        variants(&cs(src), &cs("f")).into_iter().map(|(f, t)| (text(&f), text(&t))).collect()
    }

    #[test]
    fn each_arm_sets_the_pointer_and_writes_through_the_global() {
        let out = run(MENU);
        let full = &out.iter().find(|(f, _)| f == FAMILY).expect("full child").1;
        assert!(!full.contains("    state = (u8 *)&gHistory;\n    switch (k) {"), "{full}");
        assert!(full.contains("gCursor + 1;\n        state = (u8 *)&gHistory;\n        ((u8 *)&gHistory)[0] = ((u8 *)&gHistory)[1];\n        ((u8 *)&gHistory)[2] = 0xB;\n"), "{full}");
        assert!(full.contains("gCursor - 1;\n        state = (u8 *)&gHistory;\n        ((u8 *)&gHistory)[0]"), "{full}");
        assert!(full.contains("    anim(state - 3, delta);"), "{full}");
        let only = &out.iter().find(|(f, _)| f == SINK_ONLY).expect("set-only child").1;
        assert!(only.contains("gCursor + 1;\n        state = (u8 *)&gHistory;\n        state[0] = state[1];"), "{only}");
    }

    #[test]
    fn a_pointer_not_read_after_the_switch_stays() {
        let src = MENU.replace("anim(state - 3, delta);", "anim(0, delta);");
        assert!(run(&src).is_empty());
    }

    #[test]
    fn a_pointer_set_twice_stays() {
        let src = MENU.replace("        delta = -0x44;\n", "        delta = -0x44;\n        state = 0;\n");
        assert!(run(&src).is_empty());
    }

    #[test]
    fn a_body_define_does_not_hide_the_function() {
        let src = MENU.replace("    s32 delta;\n", "    s32 delta;\n#define other delta\n");
        assert!(run(&src).iter().any(|(f, _)| f == FAMILY));
    }

    #[test]
    fn the_registry_encoding_round_trips() {
        let out = dispatch("switch_arm_symbol_base.variants", &[&format!("u:{MENU}"), "u:f"]).unwrap();
        assert!(out.starts_with("[(") && out.ends_with(")]"));
    }
}
