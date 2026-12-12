//! Rust-only repair: a `do { } while (c);` loop written as a backward `goto`, and a global table the loop indexes read
//! through a local pointer set among the function's declarations.
//!
//! ```text
//! u8 *t = D_80092D08;                          u8 *t = D_80092D08;
//!                                              u16 *t_D_800881A0 = D_800881A0;
//! do {                                         loop_1: {
//!     a = (s16)D_800881A0[i & 0xFFF] >> 2; ->      a = (s16)t_D_800881A0[i & 0xFFF] >> 2;
//!     ...                                          ...
//!     if (++n == 5) { .. }                         if (++n == 5) { .. }
//! } while (p != NULL);                         } if (p != NULL) goto loop_1;
//! ```
//!
//! A `do`/`while` gives GCC 2.7.2 loop notes, and loop.c then hoists what it can out of the loop: on a 686-instruction
//! N64 collision loop (SN GCC 2.7.2, `-O2`) it hoisted the constant 5 of a counter compare, merged with the knockback
//! stores of the same constant (`combine_movables`), spilled it and rematerialised it in `$t6` where the target loads it
//! in place. The target's loop has no loop notes: a backward `goto` keeps loop.c out. Without loop.c the table base that
//! loop.c had kept in a register (`la` of a sine table) is reloaded per use, and the target instead reloads it from a
//! spilled pseudo (`lui`/`addiu $t6` after reload): a pointer local holding the table, set at the function's head, is
//! that pseudo. On that loop the two together took 410 to 475, and `counter_post_increment_store` on that child to 65 (by
//! hand: 410 to 105 to 65 the other way round); the goto alone scored 1177. The goto loop alone and the table local alone
//! are offered too.
//!
//! Each goto loop is offered once more with its body inside `do { } while (0)` (`goto_loop_weight_fence`), and so is a
//! goto loop already in the source. loop.c finds that loop phony and moves nothing, but flow counts the body's references
//! at loop depth 2, as the game's real loop had them. Doubling refs is not neutral for local-alloc's quantity priority,
//! `floor_log2(refs) * refs / life`: on the same loop a box pointer (10 refs over 110 half-insns) had outranked the
//! x-coordinate quantity (5 refs over 40), 0.27 to 0.25, and doubled they ranked 0.73 to 0.75. The `$t0`/`$a3` swap
//! that left went away, and the fence took the goto loop from 65 to 0.
//!
//! Offered for each `do` loop whose condition is not the literal `0` (a scheduling fence) and whose body has no `break`
//! or `continue` (they would leave or restart the new block differently), for each global table declared in the file
//! (`extern T NAME[...]` or `extern T *NAME`) that the body indexes and never writes through.

use super::integer_repair_support::{edit, view_with_defines, IDENT};
use super::pattern_repairs::{close, re, Edit};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "do_while_goto_loop",
    families: &["do_while_goto_loop", "goto_loop_table_local", "goto_loop_weight_fence", "loop_table_local"],
    needs: &["source", "name"],
    order: 64,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: true,
    sdk: false,
};

type Text = Vec<char>;
const LIMIT: usize = 24;
const MAX_LOOPS: usize = 4;
const MAX_TABLES: usize = 4;

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Whether the whole word `w` starts at `at`.
fn word_at(t: &[char], at: usize, w: &str) -> bool {
    let w: Vec<char> = w.chars().collect();
    at + w.len() <= t.len()
        && t[at..at + w.len()] == w[..]
        && (at == 0 || !is_ident(t[at - 1]))
        && (at + w.len() == t.len() || !is_ident(t[at + w.len()]))
}

fn skip_ws(t: &[char], mut at: usize) -> usize {
    while at < t.len() && t[at].is_whitespace() {
        at += 1;
    }
    at
}

fn has_word(t: &[char], w: &str) -> bool {
    (0..t.len()).any(|k| word_at(t, k, w))
}

fn is_decl(text: &[char]) -> bool {
    re(&format!(
        r"^\s*(?:(?:const|volatile|unsigned|signed|struct|union|register|static|extern)\s+)*{IDENT}(?:\s+|\s*\*+\s*){IDENT}\s*(?:=|;|\[|,)"
    ))
    .match_at(text, 0)
    .is_some()
}

/// Just past the `;` of the last declaration in the run that opens the body at `opening` (its `{` when there is none).
pub(crate) fn declarations_end(clean: &[char], opening: usize, end: usize) -> usize {
    let mut last = opening + 1;
    let mut at = opening + 1;
    loop {
        let start = skip_ws(clean, at);
        let Some(semi) = (start..end).find(|&k| clean[k] == ';' || clean[k] == '{' || clean[k] == '}') else { break };
        if clean[semi] != ';' || !is_decl(&clean[start..=semi]) {
            break;
        }
        last = semi + 1;
        at = semi + 1;
    }
    last
}

/// A `do { body } while (cond);`: the `do`, the body's braces, the condition's parentheses and the `;`.
struct Loop {
    start: usize,
    open: usize,
    close: usize,
    cond: (usize, usize),
    semi: usize,
}

fn loops(clean: &[char], lo: usize, hi: usize) -> Vec<Loop> {
    let mut out = vec![];
    for at in lo..hi {
        if !word_at(clean, at, "do") {
            continue;
        }
        let open = skip_ws(clean, at + 2);
        if clean.get(open) != Some(&'{') {
            continue;
        }
        let Some(past) = close(clean, open, '{', '}') else { continue };
        let w = skip_ws(clean, past);
        if !word_at(clean, w, "while") {
            continue;
        }
        let p = skip_ws(clean, w + 5);
        if clean.get(p) != Some(&'(') {
            continue;
        }
        let Some(q) = close(clean, p, '(', ')') else { continue };
        let semi = skip_ws(clean, q);
        if clean.get(semi) != Some(&';') || semi >= hi {
            continue;
        }
        out.push(Loop { start: at, open, close: past - 1, cond: (p + 1, q - 1), semi });
    }
    out
}

/// The braces of each backward-goto loop written `label: { .. } if (c) goto label;` whose body is not yet one
/// `do { } while (0)`.
fn goto_loops(clean: &[char], lo: usize, hi: usize) -> Vec<(usize, usize)> {
    let head = re(&format!(r"(?<![\w.>])({IDENT})\s*:(?!:)\s*\{{"));
    let fenced = re(r"^\s*do\s*\{");
    let mut out = vec![];
    for m in super::pattern_repairs::finditer(&head, clean, lo, hi) {
        let label: String = clean[m[2].unwrap()..m[3].unwrap()].iter().collect();
        let open = m[1].unwrap() - 1;
        let Some(past) = close(clean, open, '{', '}') else { continue };
        let tail = re(&format!(r"^\s*if\s*\(.*?\)\s*goto\s+{label}\s*;"));
        if tail.match_at(&clean[past..hi.max(past)], 0).is_none() || fenced.match_at(&clean[open + 1..past - 1], 0).is_some() {
            continue;
        }
        let body = &clean[open + 1..past - 1];
        if has_word(body, "break") || has_word(body, "continue") {
            continue;
        }
        out.push((open, past - 1));
    }
    out.truncate(MAX_LOOPS);
    out
}

/// The element type of a global table declared in `clean` as `extern T NAME[...]` or `extern T *NAME;`.
fn table_type(clean: &[char], name: &str) -> Option<Text> {
    let q = r"(?:(?:const|volatile|unsigned|signed)\s+)*";
    let array = re(&format!(r"\bextern\s+({q}{IDENT})\s+{name}\s*\["));
    let pointers = re(&format!(r"\bextern\s+({q}{IDENT}\s*\*+)\s*{name}\s*\["));
    let pointer = re(&format!(r"\bextern\s+({q}{IDENT})\s*\*\s*{name}\s*;"));
    for pattern in [array, pointers, pointer] {
        if let Some(m) = pattern.search(clean, 0) {
            return Some(clean[m[2].unwrap()..m[3].unwrap()].to_vec());
        }
    }
    None
}

/// `T *name = table;` with the stars of a pointer element type kept together (`void **p`).
fn pointer_decl(ty: &[char], local: &str, table: &str) -> String {
    let ty: String = ty.iter().collect();
    let base = ty.trim_end_matches(['*', ' ']).trim().to_string();
    let stars = ty.chars().filter(|&c| c == '*').count();
    format!("{base} {}{local} = {table};", "*".repeat(stars + 1))
}

/// Whether the subscript whose `[` is at `open` is written: assigned, compound-assigned or stepped.
fn written(clean: &[char], open: usize) -> bool {
    let Some(past) = close(clean, open, '[', ']') else { return true };
    let at = skip_ws(clean, past);
    let rest: String = clean[at..(at + 3).min(clean.len())].iter().collect();
    (rest.starts_with('=') && !rest.starts_with("=="))
        || rest.starts_with("++")
        || rest.starts_with("--")
        || ["+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", "<<=", ">>="].iter().any(|op| rest.starts_with(op))
}

/// The global tables the span indexes, each with the `[` positions of its reads; `None` for a table it writes.
fn tables(clean: &[char], lo: usize, hi: usize, function: (usize, usize)) -> Vec<(String, Text, Vec<usize>)> {
    let mut out: Vec<(String, Text, Vec<usize>)> = vec![];
    let mut rejected: Vec<String> = vec![];
    let subscript = re(&format!(r"\b({IDENT})\s*\["));
    let mut at = lo;
    while let Some(m) = subscript.search(&clean[..hi], at) {
        let (s, e) = (m[2].unwrap(), m[3].unwrap());
        at = m[1].unwrap();
        let name: String = clean[s..e].iter().collect();
        let before = clean[..s].iter().rev().find(|c| !c.is_whitespace()).copied();
        if matches!(before, Some('.') | Some('>')) || rejected.contains(&name) {
            continue;
        }
        let open = m[1].unwrap() - 1;
        // A local of the same name, or a table the loop writes, is left alone.
        let local = re(&format!(r"\b{IDENT}\s*\**\s*\b{name}\s*(?:\[|=|;|,)")).search(&clean[function.0..function.1], 0).is_some();
        let Some(ty) = table_type(clean, &name) else {
            rejected.push(name);
            continue;
        };
        if local || written(clean, open) {
            rejected.push(name.clone());
            out.retain(|(n, _, _)| *n != name);
            continue;
        }
        match out.iter_mut().find(|(n, _, _)| *n == name) {
            Some(entry) => entry.2.push(s),
            None => out.push((name, ty, vec![s])),
        }
    }
    out.truncate(MAX_TABLES);
    out
}

fn unused_name(source: &[char], stem: &str) -> String {
    let mut n = 1;
    loop {
        let name = format!("{stem}{n}");
        if !has_word(source, &name) {
            return name;
        }
        n += 1;
    }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some((part, _defines)) = view_with_defines(source, name) else { return vec![] };
    let clean = &part.clean;
    let Some(closing) = clean[..part.end.min(clean.len())].iter().rposition(|&c| c == '}') else { return vec![] };
    let (lo, hi) = (part.opening + 1, closing);
    let head = declarations_end(clean, part.opening, hi);
    let indent: String = {
        let line_start = clean[..head].iter().rposition(|&c| c == '\n').map(|k| k + 1).unwrap_or(0);
        let text: String = clean[line_start..head].iter().collect();
        let lead: String = text.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
        if head == part.opening + 1 { "    ".to_string() } else { lead }
    };
    let mut out: Vec<(&str, Text)> = vec![];
    for lp in loops(clean, lo.max(head), hi).into_iter().take(MAX_LOOPS) {
        let cond: String = source[lp.cond.0..lp.cond.1].iter().collect();
        let body = &clean[lp.open + 1..lp.close];
        if cond.trim() == "0" || has_word(body, "break") || has_word(body, "continue") {
            continue;
        }
        let label = unused_name(source, "loop_");
        let goto: Vec<Edit> = vec![
            (lp.start, lp.open + 1, cs(&format!("{label}: {{"))),
            (lp.close, lp.semi + 1, cs(&format!("}} if ({}) goto {label};", cond.trim()))),
        ];
        // The same loop with its body inside `do { } while (0)`: loop.c calls that loop phony and leaves it alone, but
        // flow still counts its references at loop depth 2, as the game's real loop had them.
        let weighted: Vec<Edit> = vec![
            (lp.start, lp.open + 1, cs(&format!("{label}: {{ do {{"))),
            (lp.close, lp.semi + 1, cs(&format!("}} while (0); }} if ({}) goto {label};", cond.trim()))),
        ];
        let found = tables(clean, lp.open + 1, lp.close, (lo, hi));
        for (table, ty, reads) in &found {
            let local = unused_name(source, &format!("t_{table}_"));
            let local = if has_word(source, &format!("t_{table}")) { local } else { format!("t_{table}") };
            let mut edits: Vec<Edit> = vec![(head, head, cs(&format!("\n{indent}{}", pointer_decl(ty, &local, table))))];
            for &r in reads {
                edits.push((r, r + table.chars().count(), cs(&local)));
            }
            let mut both = edits.clone();
            both.extend(goto.iter().cloned());
            out.push(("goto_loop_table_local", edit(source, &both)));
            let mut fenced = edits.clone();
            fenced.extend(weighted.iter().cloned());
            out.push(("goto_loop_weight_fence", edit(source, &fenced)));
            out.push(("loop_table_local", edit(source, &edits)));
        }
        out.push(("do_while_goto_loop", edit(source, &goto)));
        out.push(("goto_loop_weight_fence", edit(source, &weighted)));
    }
    for (open, close) in goto_loops(clean, lo, hi) {
        let edits: Vec<Edit> = vec![(open + 1, open + 1, cs(" do {")), (close, close, cs("} while (0); "))];
        out.push(("goto_loop_weight_fence", edit(source, &edits)));
    }
    // goto and table together first: alone each was worse on the loop that motivated this.
    out.sort_by_key(|(f, _)| match *f {
        "goto_loop_table_local" => 0,
        "goto_loop_weight_fence" => 1,
        "do_while_goto_loop" => 2,
        _ => 3,
    });
    let mut seen: Vec<Text> = vec![];
    out.into_iter()
        .filter(|(_, t)| t.as_slice() != source && !seen.contains(t) && {
            seen.push(t.clone());
            true
        })
        .take(LIMIT)
        .map(|(f, t)| (cs(f), t))
        .collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "do_while_goto_loop.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(t: &[char]) -> String {
        t.iter().collect()
    }

    fn kids(src: &str) -> Vec<(String, String)> {
        variants(&cs(src), &cs("f")).into_iter().map(|(f, t)| (s(&f), s(&t))).collect()
    }

    const SRC: &str = "extern u16 D_800881A0[0x1000];\nextern s32 D_80092358;\nextern void *D_8009B6F0[];\n\nvoid f(void) {\n    s32 i;\n    s32 a;\n    void *p;\n\n    i = 0;\n    p = D_8009B6F0[0];\n    do {\n        a = (s16)D_800881A0[(i + 0x800) & 0xFFF] >> 2;\n        g(a, (s16)D_800881A0[i & 0xFFF]);\n        if (D_80092358++ == 5) {\n            D_80092358 = 0;\n        }\n        i++;\n        p = D_8009B6F0[i];\n    } while (p != NULL);\n}\n";

    #[test]
    fn writes_the_loop_as_a_goto_with_the_table_local() {
        let k = kids(SRC);
        let (family, first) = &k[0];
        assert_eq!(family, "goto_loop_table_local", "{k:#?}");
        assert!(first.contains("    void *p;\n    u16 *t_D_800881A0 = D_800881A0;\n"), "{first}");
        assert!(first.contains("loop_1: {\n        a = (s16)t_D_800881A0[(i + 0x800) & 0xFFF] >> 2;"), "{first}");
        assert!(first.contains("g(a, (s16)t_D_800881A0[i & 0xFFF]);"), "{first}");
        assert!(first.contains("} if (p != NULL) goto loop_1;\n}"), "{first}");
        // the loop's own pointer table is indexed too
        assert!(k.iter().any(|(f, t)| f == "goto_loop_table_local" && t.contains("void **t_D_8009B6F0 = D_8009B6F0;") && t.contains("p = t_D_8009B6F0[i];")), "{k:#?}");
        assert!(k.iter().any(|(f, t)| f == "do_while_goto_loop" && t.contains("loop_1: {") && t.contains("(s16)D_800881A0[i & 0xFFF]")), "{k:#?}");
        assert!(k.iter().any(|(f, t)| f == "loop_table_local" && t.contains("    do {\n") && t.contains("t_D_800881A0[i & 0xFFF]")), "{k:#?}");
    }

    #[test]
    fn fences_a_goto_loop_body_for_its_reference_weight() {
        let k = kids(SRC);
        assert!(k.iter().any(|(f, t)| f == "goto_loop_weight_fence" && t.contains("loop_1: { do {\n") && t.contains("} while (0); } if (p != NULL) goto loop_1;")), "{k:#?}");
        let goto = "void f(void) {\n    void *p;\n\n    p = D_8009B6F0[0];\n    top: {\n        g(p);\n        p = h(p);\n    } if (p != NULL) goto top;\n}\n";
        let k = kids(goto);
        assert_eq!(k.len(), 1, "{k:#?}");
        assert!(k[0].1.contains("    top: { do {\n        g(p);\n        p = h(p);\n    } while (0); } if (p != NULL) goto top;"), "{}", k[0].1);
        // already fenced: nothing more
        assert!(kids(&k[0].1).is_empty(), "{:#?}", kids(&k[0].1));
    }

    #[test]
    fn leaves_fences_escapes_and_written_tables() {
        let fence = "void f(void) {\n    s32 a;\n\n    do { a = g(); } while (0);\n    h(a);\n}\n";
        assert!(kids(fence).is_empty());
        let escapes = SRC.replace("        i++;\n", "        if (i > 9) break;\n        i++;\n");
        assert!(kids(&escapes).is_empty(), "{:#?}", kids(&escapes));
        let writes = SRC.replace("        i++;\n", "        D_800881A0[i] = 0;\n        i++;\n");
        assert!(kids(&writes).iter().all(|(_, t)| !t.contains("t_D_800881A0")), "{:#?}", kids(&writes));
    }
}
