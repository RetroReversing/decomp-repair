//! Rust-only repair: a local that a `switch`'s arms set for the code after the switch (`case 9: ...; v = 0x44; break;
//! case 10: ...; v = -0x44; break; } anim(..., v, ...);`) but that the function also uses for another value elsewhere,
//! given a local of its own for that web, and the other web's sets (and the calls that read it) each put in a one-shot
//! scope (`do { v = -0xA0; } while (0);`) so its references weigh more.
//!
//! SN GCC 2.7.2 (`-O1`, a 593-instruction N64 menu state machine): the target passes the switch's `0x44`/`-0x44` in
//! `$v0`, a short local quantity, while the function's other use of the name (`-0xA0` passed to two calls in two arms)
//! lives in `$s4`. One variable for both is one global pseudo in a saved register (`addiu $s4, $zero, 0x44`). Split,
//! the switch's web is block-local, but the remaining pseudo then ranks below a pointer the arms keep (`$s4`/`$s5`
//! swapped: global.c orders by `floor_log2(refs) * refs / live`); `flow.c` counts a reference inside a loop (a
//! `do { } while (0)` is one) once more, and both sets plus the call at their join in one-shot scopes lift it past the
//! pointer (50 -> 35; split alone 105, scopes alone 50).
//!
//! Children: the split alone, the split with the other web's constant sets in scopes, and that with each call that
//! passes the variable (and all of them) in a scope as well.
use super::integer_repair_support::{edit, view_with_defines, IDENT};
use super::pattern_repairs::{finditer, group, re, span, Edit};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

const SPLIT: &str = "switch_result_web_split";
const WEIGHT: &str = "switch_result_web_weight";
const LIMIT: usize = 10;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "switch_result_web_weight",
    families: &[SPLIT, WEIGHT],
    needs: &["source", "name"],
    order: 1504,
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

/// Whether the mention at `at` is the target of a plain assignment (`v = ...`, not `==`).
fn assigned_at(clean: &[char], at: usize, len: usize) -> bool {
    let rest: String = clean[at + len..clean.len().min(at + len + 3)].iter().collect();
    let rest = rest.trim_start();
    rest.starts_with('=') && !rest.starts_with("==")
}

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

/// The `{` of the innermost block holding `at`.
fn enclosing(clean: &[char], from: usize, at: usize) -> Option<usize> {
    let mut depth = 0i64;
    let mut i = at;
    while i > from {
        i -= 1;
        match clean[i] {
            '}' => depth += 1,
            '{' if depth > 0 => depth -= 1,
            '{' => return Some(i),
            _ => {}
        }
    }
    None
}

/// The statement lines (start, end past its newline) in `clean[from..to]` that are a whole `v = K;`.
fn constant_sets(source: &[char], clean: &[char], var: &str, from: usize, to: usize) -> Vec<(usize, usize)> {
    let pat = re(&format!(r"(?m)^[ \t]*{var}\s*=\s*-?(?:0[xX][0-9a-fA-F]+|\d+)\s*;[ \t]*\n"));
    finditer(&pat, clean, from, to).iter().map(|m| span(m, 0)).filter(|&(s, _)| source[s..].iter().take_while(|c| **c == ' ' || **c == '\t').count() + s < to).collect()
}

/// The statement lines in `clean[from..to]` that are one call reading `var` as an argument (`f(a, var, b);`).
fn calls_reading(clean: &[char], var: &str, from: usize, to: usize) -> Vec<(usize, usize)> {
    let pat = re(&format!(r"(?m)^[ \t]*{IDENT}\s*\([^;{{}}\n]*\b{var}\b[^;{{}}\n]*\)\s*;[ \t]*\n"));
    finditer(&pat, clean, from, to).iter().map(|m| span(m, 0)).collect()
}

fn scoped(source: &[char], (s, e): (usize, usize)) -> Edit {
    let line: Text = source[s..e].to_vec();
    let indent: Text = line.iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect();
    let body: String = text(&line[indent.len()..]).trim_end().to_string();
    let mut out = indent;
    out.extend(cs(&format!("do {{ {body} }} while (0);\n")));
    (s, e, out)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some((part, defines)) = view_with_defines(source, name) else { return vec![] };
    let clean = &part.clean;
    let decl = re(&format!(
        r"(?m)^([ \t]*)((?:(?:unsigned|signed)\s+)?(?:[su](?:8|16|32)|int|short|char|long|M2C_UNK(?:8|16|32)?))\s+({IDENT})\s*;[ \t]*\n"
    ));
    let mut out: Vec<(Text, Text)> = vec![];
    let mut push = |family: &str, child: Text, out: &mut Vec<(Text, Text)>| {
        if child != source && !out.iter().any(|(_, t)| *t == child) && out.len() < LIMIT {
            out.push((cs(family), child));
        }
    };
    for d in finditer(&decl, clean, part.opening + 1, part.end) {
        let var = text(group(clean, &d, 3));
        let kind = text(group(clean, &d, 2));
        let (_, decl_end) = span(&d, 0);
        let indent = text(group(source, &d, 1));
        if defines.iter().any(|x| x.split(|c: char| !ident_char(c)).any(|w| w == var)) {
            continue;
        }
        let all = mentions(clean, &var, decl_end, part.end);
        if all.iter().any(|&at| clean[..at].iter().rev().find(|c| !c.is_whitespace()) == Some(&'&')) {
            continue;
        }
        for sw in finditer(&re(r"\bswitch\s*\("), clean, decl_end, part.end) {
            let paren = span(&sw, 0).1 - 1;
            let Some(cond_end) = close(clean, paren, part.end) else { continue };
            let Some(bm) = re(r"\A\s*\{").search(&clean[cond_end + 1..part.end], 0) else { continue };
            let open = cond_end + bm[1].unwrap();
            let Some(shut) = close(clean, open, part.end) else { continue };
            let Some(block) = enclosing(clean, part.opening, span(&sw, 0).0) else { continue };
            let Some(block_end) = close(clean, block, part.end) else { continue };
            // The web: sets in the arms, reads after the switch up to the end of its block, nothing else there.
            let inside: Vec<usize> = all.iter().copied().filter(|&at| open < at && at < shut).collect();
            let after: Vec<usize> = all.iter().copied().filter(|&at| shut < at && at < block_end).collect();
            if inside.is_empty() || after.is_empty() || after.iter().any(|&at| assigned_at(clean, at, var.len())) {
                continue;
            }
            let last = *after.last().unwrap();
            if re(&format!(r"(?m)^[ \t]*{IDENT}\s*:(?!:)")).search(&clean[shut..last], 0).is_some() {
                continue; // a label between the switch and the reads: another path may bring the other web
            }
            let outside = all.iter().filter(|&&at| at < span(&sw, 0).0 || at > block_end).count();
            if outside == 0 {
                continue;
            }
            // Every arm that leaves through `break` sets it first; the others leave by `goto`/`return`.
            let labels = arm_labels(clean, open, shut);
            let mut ok = !labels.is_empty();
            for (k, &(_, colon)) in labels.iter().enumerate() {
                let arm_end = labels.get(k + 1).map_or(shut, |l| l.0);
                let arm: String = clean[colon + 1..arm_end].iter().collect();
                let sets: Vec<usize> = inside.iter().copied().filter(|&at| colon < at && at < arm_end && assigned_at(clean, at, var.len())).collect();
                let reads_first = inside.iter().copied().filter(|&at| colon < at && at < arm_end).min();
                let leaves = arm.contains("break") || k + 1 == labels.len() && !arm.trim_end().ends_with(';');
                if sets.is_empty() {
                    let tail = arm.trim_end();
                    if leaves || !(tail.contains("goto") || tail.contains("return")) || reads_first.is_some() {
                        ok = false;
                    }
                } else if reads_first != sets.first().copied() {
                    ok = false; // read before its set in the arm
                }
            }
            if !ok {
                continue;
            }
            let mut fresh = format!("{var}_2");
            while !mentions(clean, &fresh, part.opening, part.end).is_empty() {
                fresh.push('_');
            }
            let mut split: Vec<Edit> = vec![(decl_end, decl_end, cs(&format!("{indent}{kind} {fresh};\n")))];
            for &at in inside.iter().chain(after.iter()) {
                split.push((at, at + var.len(), cs(&fresh)));
            }
            push(SPLIT, edit(source, &split), &mut out);
            // The other web's constant sets, and the calls reading it, in one-shot scopes.
            let region = |s: usize| s < span(&sw, 0).0 || s > block_end;
            let sets: Vec<(usize, usize)> = constant_sets(source, clean, &var, part.opening + 1, part.end).into_iter().filter(|&(s, _)| region(s)).collect();
            if sets.is_empty() {
                continue;
            }
            let calls: Vec<(usize, usize)> = calls_reading(clean, &var, part.opening + 1, part.end).into_iter().filter(|&(s, _)| region(s)).collect();
            let mut base = split.clone();
            base.extend(sets.iter().map(|&r| scoped(source, r)));
            push(WEIGHT, edit(source, &base), &mut out);
            let mut every = base.clone();
            for &call in calls.iter().rev() {
                let mut one = base.clone();
                one.push(scoped(source, call));
                push(WEIGHT, edit(source, &one), &mut out);
                every.push(scoped(source, call));
            }
            if calls.len() > 1 {
                push(WEIGHT, edit(source, &every), &mut out);
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "switch_result_web_weight.variants" => {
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

    const MENU: &str = "void panel(void *, s32);\nvoid anim(void *, s32);\nextern u8 gA, gB, gC;\n\ns32 f(s32 mode, s32 k) {\n    s32 v;\n\n    switch (mode) {\n    case 4:\n        v = -0xA0;\n        panel(&gA, v);\n        goto join;\n    case 8:\n        v = -0xA0;\n        panel(&gB, v);\njoin:\n        anim(&gC, v);\n        break;\n    }\n    {\n        switch (k) {\n        case 9:\n            v = 0x44;\n            break;\n        case 10:\n            v = -0x44;\n            break;\n        default:\n            return 0;\n        }\n        anim(&gA, v);\n    }\n    return 1;\n}\n";

    fn run(src: &str) -> Vec<(String, String)> {
        variants(&cs(src), &cs("f")).into_iter().map(|(f, t)| (text(&f), text(&t))).collect()
    }

    #[test]
    fn the_switchs_web_gets_its_own_local_and_the_other_weighs_more() {
        let out = run(MENU);
        let split = &out.iter().find(|(f, _)| f == SPLIT).expect("split").1;
        assert!(split.contains("    s32 v;\n    s32 v_2;\n"), "{split}");
        assert!(split.contains("            v_2 = 0x44;\n") && split.contains("        anim(&gA, v_2);\n"), "{split}");
        assert!(split.contains("        v = -0xA0;\n        panel(&gA, v);"), "{split}");
        let weighted: Vec<&String> = out.iter().filter(|(f, _)| f == WEIGHT).map(|(_, t)| t).collect();
        assert!(weighted.iter().any(|t| t.contains("        do { v = -0xA0; } while (0);\n        panel(&gA, v);")
            && t.contains("        do { anim(&gC, v); } while (0);\n") && !t.contains("do { panel(")), "{weighted:?}");
    }

    #[test]
    fn an_arm_that_breaks_without_setting_it_stops_the_split() {
        let src = MENU.replace("        default:\n            return 0;\n", "        default:\n            break;\n");
        assert!(run(&src).is_empty());
    }

    #[test]
    fn a_label_before_the_reads_stops_the_split() {
        let src = MENU.replace("        }\n        anim(&gA, v);\n", "        }\nlate:\n        anim(&gA, v);\n");
        assert!(run(&src).is_empty());
    }

    #[test]
    fn a_variable_used_only_for_the_switch_stays() {
        let src = MENU.replace("v = -0xA0;", "k = -0xA0;").replace("panel(&gA, v);", "panel(&gA, k);").replace("panel(&gB, v);", "panel(&gB, k);").replace("anim(&gC, v);", "anim(&gC, k);");
        assert!(run(&src).is_empty());
    }
}
