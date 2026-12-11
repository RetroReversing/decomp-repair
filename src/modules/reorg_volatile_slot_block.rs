//! Rust-only repair: a counter guard whose branch delay slot the target fills from the fall-through, while ours takes
//! a zero `move` from above the run of global stores before it.
//!
//! GCC 2.7.2's reorg.c (`fill_simple_delay_slots`) first scans backwards from a conditional branch for an insn it can
//! move into the slot, and only when that finds nothing does it take the first insn of the fall-through
//! (`addiu $a2,$a0,4`). The scan stops at a label, but a run of `G = 0;` stores to globals does not stop it: each store
//! is two words (`lui $at; sw`), so it is skipped, and the counter's `move $t0,$zero` above them is taken. What blocks
//! the scan is reorg's resource bookkeeping: `resource_conflicts_p` makes *any* resource set that holds a volatile
//! memory reference conflict with everything, and `mark_set_resources` / `mark_referenced_resources` *assign*
//! `res->volatil` from each MEM they see (the last one wins, it is not an OR). So a volatile store as the first of the
//! run (the last one the backward scan marks) rejects the `move` just above it, and a volatile load of the guard's
//! bound above that (`needed.volatil`, kept because no later load resets it) rejects every earlier `move`, back to the
//! call. Read the bound into a local *before* the stores, so its volatile `lhu` keeps its place above them.
//!
//! Two allocation facts come with it. cse makes a zero counter equivalent to the oldest register already holding 0
//! and combine then moves that register's set next to the guard (where reorg takes it), so the counter must be set
//! before any other zero local the guarded loop reads: `i = 0;` goes in front of the statement that sets `n = 0;`.
//! And that other local (`n`, set early, live across the stores) must out-rank the counter in global.c's
//! `floor_log2 (refs) * refs / live_length`; references are weighted by loop depth (flow.c) and a `do { } while (0);`
//! is a loop that emits nothing, so `n = 0;` is wrapped several deep: scaffolding, it changes no behaviour.
//!
//! A 184-instruction level loader (SN64 GCC 2.7.2, `-G0 -mips3 -O2`) went 60 -> 35 with the bound local, the two
//! `volatile` qualifiers and the counter moved (each alone 60, 120 or 240), and 35 -> 0 with `n = 0;` five deep
//! (one to four deep stay 35). One child per guard `if (I < P->F) {` preceded by `I = 0;` and a run of `G = K;`
//! stores to extern globals: without the weight ladder, and with it one to six deep.
use super::integer_repair_support::{edit, view_with_defines};
use super::pattern_repairs::{finditer, group, re, span, Edit};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "reorg_volatile_slot_block",
    families: &["reorg_volatile_slot_block"],
    needs: &["source", "name"],
    order: 23,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "reorg_volatile_slot_block";
const DEPTHS: [usize; 7] = [0, 1, 2, 3, 4, 5, 6];
type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Whether `name` occurs as a whole word in `t`.
fn has_word(t: &[char], name: &str) -> bool {
    let n: Vec<char> = name.chars().collect();
    if n.is_empty() || t.len() < n.len() {
        return false;
    }
    (0..=t.len() - n.len()).any(|i| {
        t[i..i + n.len()] == n[..] && (i == 0 || !ident_char(t[i - 1])) && t.get(i + n.len()).map_or(true, |&c| !ident_char(c))
    })
}

/// The statements that are direct children of the block opened at `open` (index of its `{`): `(start, end)` with `end`
/// just past the statement's last character. A `}` closes a compound statement unless `else` or `while` follows.
fn statements(t: &[char], open: usize) -> Vec<(usize, usize)> {
    let mut out = vec![];
    let mut depth = 0i64;
    let mut parens = 0i64;
    let mut start: Option<usize> = None;
    let mut i = open + 1;
    while i < t.len() {
        let c = t[i];
        if start.is_none() && !c.is_whitespace() {
            if c == '}' && depth == 0 {
                break;
            }
            start = Some(i);
        }
        match c {
            '(' => parens += 1,
            ')' => parens -= 1,
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth < 0 {
                    break;
                }
                if depth == 0 && parens == 0 {
                    let next = (i + 1..t.len()).find(|&k| !t[k].is_whitespace()).unwrap_or(t.len());
                    let word: String = t[next..].iter().take_while(|c| ident_char(**c)).collect();
                    if word != "else" && word != "while" {
                        if let Some(a) = start.take() {
                            out.push((a, i + 1));
                        }
                    }
                }
            }
            ';' if depth == 0 && parens == 0 => {
                if let Some(a) = start.take() {
                    out.push((a, i + 1));
                }
            }
            _ => {}
        }
        i += 1;
    }
    out
}

/// The `{` of the innermost block that encloses `at`.
fn enclosing_open(t: &[char], top: usize, at: usize) -> Option<usize> {
    let mut stack = vec![];
    for (i, &c) in t.iter().enumerate().take(at).skip(top) {
        if c == '{' {
            stack.push(i);
        } else if c == '}' {
            stack.pop();
        }
    }
    stack.pop()
}

/// The whitespace that indents the line holding `at`.
fn indent_at(t: &[char], at: usize) -> String {
    let line = t[..at].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    t[line..at].iter().take_while(|c| **c == ' ' || **c == '\t').collect()
}

/// `NAME = VALUE;` with a plain identifier on the left: `(name, value)`.
fn simple_assignment(stmt: &[char]) -> Option<(String, String)> {
    let text = s(stmt);
    let body = text.trim().strip_suffix(';')?;
    let (left, right) = body.split_once('=')?;
    let (left, right) = (left.trim(), right.trim());
    if left.is_empty() || !left.chars().all(ident_char) || left.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    if right.is_empty() || right.starts_with('=') || left.ends_with(['!', '<', '>', '+', '-', '*', '/', '|', '&', '^', '%']) {
        return None;
    }
    Some((left.to_string(), right.to_string()))
}

/// An integer literal (`0`, `0x10`, `-1`).
fn literal(v: &str) -> bool {
    let v = v.trim_start_matches('-').trim();
    !v.is_empty() && v.starts_with(|c: char| c.is_ascii_digit()) && v.chars().all(|c| c.is_ascii_alphanumeric())
}

/// Offset just past `extern ` in the file-scope declaration of global `g` (outside the function), and whether it is
/// volatile already.
fn extern_site(t: &[char], from: usize, to: usize, g: &str) -> Option<(usize, bool)> {
    let pat = re(&format!(r"(?m)^[ \t]*(extern[ \t]+)([^;{{}}()]*?)\b{g}[ \t]*(?:\[[^\]]*\][ \t]*)?;"));
    for m in finditer(&pat, t, 0, t.len()) {
        let (a, _) = span(&m, 0);
        if a >= from && a < to {
            continue;
        }
        let ty = s(group(t, &m, 2));
        return Some((span(&m, 1).1, ty.split_whitespace().any(|w| w == "volatile")));
    }
    None
}

/// Offset of the type of a struct member `field` declared outside the function, and whether it is volatile already.
fn field_site(t: &[char], from: usize, to: usize, field: &str) -> Option<(usize, bool)> {
    let pat = re(&format!(r"([{{;][ \t\n]*)((?:volatile[ \t]+)?)([A-Za-z_]\w*(?:[ \t]+[A-Za-z_]\w*)*)[ \t]+{field}[ \t]*(?:\[[^\]]*\][ \t]*)?;"));
    for m in finditer(&pat, t, 0, t.len()) {
        let (a, _) = span(&m, 0);
        if a >= from && a < to {
            continue;
        }
        let ty = s(group(t, &m, 3));
        if ty.split_whitespace().any(|w| matches!(w, "return" | "extern" | "typedef" | "goto")) {
            continue;
        }
        let already = !group(t, &m, 2).is_empty() || ty.split_whitespace().any(|w| w == "volatile");
        return Some((span(&m, 2).0, already));
    }
    None
}

/// A local name not used anywhere in the source.
fn fresh(source: &[char], base: &str) -> String {
    let mut name = format!("{base}_bound");
    let mut k = 2;
    while has_word(source, &name) {
        name = format!("{base}_bound{k}");
        k += 1;
    }
    name
}

fn wrap(stmt: &str, depth: usize) -> String {
    let mut out = stmt.to_string();
    for _ in 0..depth {
        out = format!("do {{ {out} }} while (0);");
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some((part, _)) = view_with_defines(source, name) else { return vec![] };
    let t = &part.clean;
    let (top, end) = (part.opening + 1, part.end.saturating_sub(1));
    let guard = re(r"\bif[ \t]*\([ \t]*([A-Za-z_]\w*)[ \t]*<[ \t]*([A-Za-z_]\w*)[ \t]*->[ \t]*([A-Za-z_]\w*)[ \t]*\)[ \t\n]*\{");
    let mut out: Vec<(Text, Text)> = vec![];
    for m in finditer(&guard, t, top, end) {
        let (at, _) = span(&m, 0);
        let (counter, pointer, field) = (s(group(t, &m, 1)), s(group(t, &m, 2)), s(group(t, &m, 3)));
        let Some(open) = enclosing_open(t, part.opening, at) else { continue };
        let stmts = statements(t, open);
        let Some(k) = stmts.iter().position(|&(a, _)| a == at) else { continue };
        // The run of `G = K;` stores to extern globals right before the guard.
        let mut first = k;
        while first > 0 {
            let (a, b) = stmts[first - 1];
            match simple_assignment(&t[a..b]) {
                Some((g, v)) if literal(&v) && g != counter && extern_site(t, part.opening, part.end, &g).is_some() => first -= 1,
                _ => break,
            }
        }
        if first == k || first == 0 {
            continue;
        }
        // The counter's `I = 0;` right before the run.
        let (ca, cb) = stmts[first - 1];
        match simple_assignment(&t[ca..cb]) {
            Some((c, v)) if c == counter && v == "0" => {}
            _ => continue,
        }
        let (run_start, _) = stmts[first];
        let g1 = simple_assignment(&t[stmts[first].0..stmts[first].1]).unwrap().0;
        let Some((extern_at, extern_volatile)) = extern_site(t, part.opening, part.end, &g1) else { continue };
        let Some((field_at, field_volatile)) = field_site(t, part.opening, part.end, &field) else { continue };
        // The guarded block, and an earlier `Z = 0;` of a local it reads.
        let Some(brace) = (span(&m, 0).1.saturating_sub(1)..end).find(|&i| t[i] == '{') else { continue };
        let Some(close) = statements(t, open).get(k).map(|&(_, b)| b) else { continue };
        let guarded = &t[brace..close];
        let zero = re(r"(?<![=!<>\w.>])([A-Za-z_]\w*)[ \t]*=[ \t]*0[ \t]*;");
        let mut other: Option<(usize, usize, String)> = None;
        for z in finditer(&zero, t, top, ca) {
            let name = s(group(t, &z, 1));
            if name == counter || !has_word(guarded, &name) || extern_site(t, part.opening, part.end, &name).is_some() {
                continue;
            }
            let (za, zb) = span(&z, 0);
            let before = t[top..za].iter().rev().find(|c| !c.is_whitespace()).copied();
            if !matches!(before, Some(';' | '{' | '}') | None) {
                continue;
            }
            other = Some((za, zb, name));
        }
        let Some((za, zb, zname)) = other else { continue };
        // The top-level statement of the guard's block that holds `Z = 0;`: the counter moves in front of it.
        let Some(&(host, _)) = stmts[..first - 1].iter().find(|&&(a, b)| a <= za && zb <= b) else { continue };
        if has_word(&t[host..ca], &counter) {
            continue;
        }
        let bound = fresh(source, &field);
        let indent = indent_at(t, at);
        let host_indent = indent_at(t, host);
        let (pa, _) = span(&m, 2);
        let (_, fb) = span(&m, 3);
        let mut base: Vec<Edit> = vec![
            (top, top, cs(&format!("\n    int {bound};"))),
            (host, host, cs(&format!("{counter} = 0;\n{host_indent}"))),
            (ca, run_start, vec![]),
            (run_start, run_start, cs(&format!("{bound} = {pointer}->{field};\n{indent}"))),
            (pa, fb, cs(&bound)),
        ];
        if !extern_volatile {
            base.push((extern_at, extern_at, cs("volatile ")));
        }
        if !field_volatile {
            base.push((field_at, field_at, cs("volatile ")));
        }
        for depth in DEPTHS {
            let mut edits = base.clone();
            if depth > 0 {
                edits.push((za, zb, cs(&wrap(&format!("{zname} = 0;"), depth))));
            }
            let child = edit(source, &edits);
            if child != source && !out.iter().any(|(_, c)| *c == child) {
                out.push((cs(FAMILY), child));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "reorg_volatile_slot_block.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).iter().map(|(_, t)| s(t)).collect()
    }

    const LOADER: &str = "typedef struct { u16 count; u16 pad; Ent ent[1]; } List;\nextern s32 gFirst;\nextern s32 gSecond;\nextern List *gList;\nextern Ent *gSlots[4];\nextern s16 gMode[8];\n\nvoid f(void)\n{\n  List *list;\n  Ent *e;\n  s32 i;\n  s32 n;\n\n  list = gList;\n  {\n    do { gMode[0] = 0x4E22; n = 0; } while (0);\n  }\n  i = 0;\n  gFirst = 0;\n  gSecond = 0;\n  if (i < list->count) {\n    e = list->ent;\n    do {\n      gSlots[n] = e;\n      if (n < 3) {\n        n++;\n      }\n      e++;\n      i++;\n    } while (i < gList->count);\n  }\n}\n";

    #[test]
    fn reads_the_bound_early_and_blocks_the_backward_scan() {
        let out = run(LOADER);
        assert_eq!(out.len(), 7, "{out:?}");
        let t = &out[0];
        assert!(t.contains("{ volatile u16 count;"), "{t}");
        assert!(t.contains("extern volatile s32 gFirst;"), "{t}");
        assert!(t.contains("extern s32 gSecond;"), "{t}");
        assert!(t.contains("\n    int count_bound;"), "{t}");
        assert!(t.contains("  i = 0;\n  {\n    do { gMode[0] = 0x4E22; n = 0; } while (0);"), "{t}");
        assert!(t.contains("  count_bound = list->count;\n  gFirst = 0;\n  gSecond = 0;\n  if (i < count_bound) {"), "{t}");
        assert!(!t.contains("  }\n  i = 0;\n"), "{t}");
    }

    #[test]
    fn offers_the_zero_local_weight_ladder_one_to_six_deep() {
        let out = run(LOADER);
        let five = "do { do { do { do { do { n = 0; } while (0); } while (0); } while (0); } while (0); } while (0);";
        assert!(out[5].contains(&format!("do {{ gMode[0] = 0x4E22; {five} }} while (0);")), "{}", out[5]);
        assert!(out[6].contains(&format!("do {{ {five} }} while (0);")), "{}", out[6]);
        assert!(out[1].contains("do { gMode[0] = 0x4E22; do { n = 0; } while (0); } while (0);"), "{}", out[1]);
    }

    #[test]
    fn keeps_qualifiers_already_there() {
        let src = LOADER.replace("{ u16 count;", "{ volatile u16 count;").replace("extern s32 gFirst;", "extern volatile s32 gFirst;");
        let out = run(&src);
        assert_eq!(out.len(), 7);
        assert!(!out[0].contains("volatile volatile"), "{}", out[0]);
    }

    #[test]
    fn leaves_guards_without_the_shape() {
        // No counter set right before the stores.
        assert!(run(&LOADER.replace("  i = 0;\n  gFirst", "  gFirst")).is_empty());
        // The stores are to a local, not a global.
        assert!(run(&LOADER.replace("extern s32 gFirst;\n", "").replace("  s32 n;\n", "  s32 n;\n  s32 gFirst;\n")).is_empty());
        // The counter is read between the zero local and the guard.
        assert!(run(&LOADER.replace("  list = gList;\n  {\n", "  list = gList;\n  {\n    gMode[1] = i;\n")).is_empty());
        // No other zero local the loop reads.
        assert!(run(&LOADER.replace("gSlots[n] = e;", "gSlots[0] = e;").replace("if (n < 3) {\n        n++;\n      }", "")).is_empty());
    }
}
