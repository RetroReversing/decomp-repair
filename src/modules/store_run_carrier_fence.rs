//! Rust-only repair: a run of stores at constant offsets from one global (`M2C_FIELD(&gFlag, u8 *, 0) = 0;
//! M2C_FIELD(&gFlag, s8 *, -5) = 5; ...`) written through a variable that holds the global's address, set in a
//! one-shot scope (`do { arg = (s32) &gFlag; } while (0); M2C_FIELD(arg, u8 *, 0) = 0; ...`): a local the function
//! passes to calls elsewhere (whose register is an argument register), or a pointer of its own.
//!
//! SN GCC 2.7.2 (`-O1`, a 593-instruction N64 menu state machine): the target's base is `$a0`
//! (`lui $a0; addiu $a0; sb $zero, 0($a0); li $v0, 5; sb $v0, -5($a0)`). cse makes the shared base itself, a
//! block-local quantity that local-alloc gives the first free register (`$v0`, the 5 then `$v1`); a user pointer set
//! plainly is folded back into the symbol (`sb %lo(D_X-5)($at)`), and one set in a `do { } while (0)` keeps its
//! register. The original reused the variable that carries a call's first argument elsewhere (`pushMenuSelection(arg)`):
//! a global pseudo with a copy preference for `$a0`, which global.c honours (35 -> 0 with the other edits).
//!
//! Children: one per such carrier (a local passed alone as a call's argument, not read again before it is set), and
//! one with a block-scoped pointer of its own.
use super::integer_repair_support::{edit, view_with_defines, IDENT};
use super::pattern_repairs::{finditer, group, re, span, Edit};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

const FAMILY: &str = "store_run_carrier_fence";
const LIMIT: usize = 12;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "store_run_carrier_fence",
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 1505,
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

/// One store line through `&SYM` at a constant offset: (line start, line end, symbol, offset of the `&`, end of the
/// symbol name).
fn store_line(clean: &[char], at: usize, end: usize) -> Option<(usize, usize, String, usize, usize)> {
    let field = re(&format!(
        r"\A[ \t]*(?:M2C_FIELD\s*\(\s*((?&)\s*({IDENT}))\s*,[^,;\n]+,\s*-?(?:0[xX][0-9a-fA-F]+|\d+)\s*\)|\(\s*\(\s*[^()]*\*\s*\)\s*((?&)\s*({IDENT}))\s*\)\s*\[\s*-?(?:0[xX][0-9a-fA-F]+|\d+)\s*\])\s*=[^=;\n][^;\n]*;[ \t]*\n"
    ));
    let m = field.search(&clean[at..end], 0)?;
    let (amp, sym) = if m[2].is_some() { (span(&m, 1), group(&clean[at..end], &m, 2)) } else { (span(&m, 3), group(&clean[at..end], &m, 4)) };
    Some((at, at + m[1].unwrap(), text(sym), at + amp.0, at + amp.1))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some((part, defines)) = view_with_defines(source, name) else { return vec![] };
    let clean = &part.clean;
    // Locals with a plain integer or pointer type: `T name;` at the top of the body.
    let decl = re(&format!(r"(?m)^[ \t]*((?:(?:unsigned|signed)\s+)?{IDENT}(?:\s*\*+)?)\s*(?<![\w*])\s*({IDENT})\s*;[ \t]*\n"));
    let mut locals: Vec<(String, String, usize)> = vec![];
    for d in finditer(&decl, clean, part.opening + 1, part.end) {
        let kind = text(group(clean, &d, 1));
        let var = text(group(clean, &d, 2));
        if ["return", "goto", "break", "continue"].contains(&kind.as_str()) || kind.starts_with("struct") {
            continue;
        }
        let scalar = re(r"\A(?:(?:unsigned|signed)\s+)?(?:[su]32|int|long|M2C_UNK(?:32)?)$").search(&cs(&kind), 0).is_some()
            || kind.contains('*');
        if scalar && !defines.iter().any(|x| x.split(|c: char| !ident_char(c)).any(|w| w == var)) {
            locals.push((kind, var, span(&d, 0).1));
        }
    }
    // Children per run, taken in turn so a run late in the body is not crowded out by the carriers of an early one.
    let mut runs: Vec<Vec<Text>> = vec![];
    let mut at = part.opening + 1;
    while at < part.end {
        let line_end = (at..part.end).find(|&k| clean[k] == '\n').map_or(part.end, |k| k + 1);
        let Some(first) = store_line(clean, at, part.end) else {
            at = line_end;
            continue;
        };
        let mut run = vec![first.clone()];
        let mut next = first.1;
        while let Some(more) = store_line(clean, next, part.end) {
            if more.2 != first.2 {
                break;
            }
            next = more.1;
            run.push(more);
        }
        at = next;
        if run.len() < 2 {
            continue;
        }
        let sym = first.2.clone();
        let indent: String = source[first.0..].iter().take_while(|&&c| c == ' ' || c == '\t').collect();
        let mut mine: Vec<Text> = vec![];
        let through = |var: &str| -> Vec<Edit> { run.iter().map(|r| (r.3, r.4, cs(var))).collect() };
        // Carriers: passed alone as a call's argument somewhere, not in the run, and set before any later read.
        for (kind, var, decl_end) in &locals {
            let all = mentions(clean, var, *decl_end, part.end);
            if all.iter().any(|&m| first.0 <= m && m < next) {
                continue;
            }
            let argument = all.iter().any(|&m| {
                let before = clean[..m].iter().rev().find(|c| !c.is_whitespace()).copied();
                let after = clean[m + var.len()..].iter().find(|c| !c.is_whitespace()).copied();
                matches!(before, Some('(') | Some(',')) && matches!(after, Some(')') | Some(','))
                    && clean[..m].iter().rev().take_while(|&&c| c != ';' && c != '{' && c != '}').any(|&c| c == '(')
                    && re(&format!(r"{IDENT}\s*\([^;]*$")).search(&clean[clean[..m].iter().rposition(|&c| c == ';' || c == '{' || c == '}').map_or(0, |p| p + 1)..m], 0).is_some()
            });
            if !argument {
                continue;
            }
            if let Some(&later) = all.iter().find(|&&m| m >= next) {
                let rest: String = clean[later + var.len()..clean.len().min(later + var.len() + 3)].iter().collect();
                let rest = rest.trim_start();
                if !(rest.starts_with('=') && !rest.starts_with("==")) {
                    continue; // read again before it is set: its value would change
                }
            }
            let mut edits = through(var);
            edits.push((first.0, first.0, cs(&format!("{indent}do {{ {var} = ({kind}) &{sym}; }} while (0);\n"))));
            let child = edit(source, &edits);
            if child != source && !mine.contains(&child) {
                mine.push(child);
            }
        }
        // A pointer of its own, in a block around the run.
        let mut fresh = String::from("base");
        while !mentions(clean, &fresh, part.opening, part.end).is_empty() {
            fresh.push('_');
        }
        let mut edits = through(&fresh);
        edits.push((first.0, first.0, cs(&format!("{indent}{{\n{indent}    u8 *{fresh};\n{indent}    do {{ {fresh} = (u8 *) &{sym}; }} while (0);\n"))));
        edits.push((next, next, cs(&format!("{indent}}}\n"))));
        let child = edit(source, &edits);
        if child != source && !mine.contains(&child) {
            mine.push(child);
        }
        runs.push(mine);
    }
    let mut out: Vec<(Text, Text)> = vec![];
    for k in 0..runs.iter().map(Vec::len).max().unwrap_or(0) {
        for run in &runs {
            if let Some(child) = run.get(k) {
                if out.len() < LIMIT && !out.iter().any(|(_, t)| t == child) {
                    out.push((cs(FAMILY), child.clone()));
                }
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "store_run_carrier_fence.variants" => {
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

    const MENU: &str = "#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))\nextern s32 gFlag;\nvoid push(s32);\nvoid panel(s32);\n\ns32 f(s32 mode) {\n    s32 arg;\n    s32 count;\n\n    switch (mode) {\n    case 5:\n        arg = 3;\n        push(arg);\n        break;\n    case 8:\n        panel(mode);\n        M2C_FIELD(&gFlag, u8 *, 0) = 0U;\n        M2C_FIELD(&gFlag, s8 *, -5) = 5;\n        M2C_FIELD(&gFlag, s8 *, -6) = 0;\n        break;\n    }\n    count = mode;\n    return count;\n}\n";

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| text(&t)).collect()
    }

    #[test]
    fn the_call_carrier_holds_the_base_in_a_scope() {
        let out = run(MENU);
        assert!(out.iter().any(|t| t.contains("        do { arg = (s32) &gFlag; } while (0);\n        M2C_FIELD(arg, u8 *, 0) = 0U;\n        M2C_FIELD(arg, s8 *, -5) = 5;\n        M2C_FIELD(arg, s8 *, -6) = 0;\n")), "{out:?}");
        assert!(!out.iter().any(|t| t.contains("count = (s32)")), "{out:?}");
        assert!(out.iter().any(|t| t.contains("    u8 *base;\n            do { base = (u8 *) &gFlag; } while (0);\n        M2C_FIELD(base, u8 *, 0)")), "{out:?}");
    }

    #[test]
    fn a_carrier_read_after_the_run_stays() {
        let src = MENU.replace("    count = mode;\n", "    count = arg;\n");
        assert!(!run(&src).iter().any(|t| t.contains("arg = (s32) &gFlag")));
    }

    #[test]
    fn one_store_is_not_a_run() {
        let src = MENU.replace("        M2C_FIELD(&gFlag, s8 *, -5) = 5;\n        M2C_FIELD(&gFlag, s8 *, -6) = 0;\n", "");
        assert!(run(&src).is_empty());
    }
    #[test]
    fn a_later_run_is_not_crowded_out_by_an_early_one() {
        // an early run with more carriers than the limit has room for, then the run that matters
        let locals: String = (0..14).map(|k| format!("    s32 c{k};\n")).collect();
        let calls: String = (0..14).map(|k| format!("        push(c{k});\n")).collect();
        let src = MENU
            .replace("    s32 count;\n", &format!("    s32 count;\n{locals}"))
            .replace("    case 5:\n", &format!("    case 4:\n{calls}        M2C_FIELD(&gEarly, u8 *, 0) = 1;\n        M2C_FIELD(&gEarly, u8 *, 1) = 2;\n        break;\n    case 5:\n"));
        let out = run(&src);
        assert!(out.len() <= LIMIT);
        assert!(out.iter().any(|t| t.contains("&gFlag; } while (0);")), "{out:?}");
    }
}
