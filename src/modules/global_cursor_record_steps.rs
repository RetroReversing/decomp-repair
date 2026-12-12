//! Rust-only repair: records written through a local copy of a global cursor, with the cursor re-published as the
//! address of the next record (`vp = G; vp[0].y = ..; G = &vp[1]; vp[1].x = ..; ..; G = &vp[4];`), written as the
//! game's own steps of the global cursor (`G->y = ..; G++; *(s16 *)G = ..; ..; G++;`).
//!
//! ```text
//! *(s16 *)G = W->x0;                 *(s16 *)G = W->x0;
//! vp = G;                            G->y = -W->y0;
//! vp[0].y = -W->y0;                  G->z = z;
//! vp[0].z = z;               ->      G++;
//! G = &vp[1];                        *(s16 *)G = W->x1;
//! vp[1].x = W->x1;                   G->y = -W->y0;
//! vp[1].y = -W->y0;                  G++;
//! G = &vp[2];
//! ```
//!
//! On a 643-instruction particle renderer (SN GCC 2.7.2 `-G0 -mips3 -O2`, N64) the saved best wrote its four vertices
//! through `vp` with the cursor published between them, and the compiler held every publication back to the end of the
//! call-free block (three `sw` of the cursor out of place). The same writes through the global cursor itself, with its
//! first member stored the way the block's first store already spells it (`*(s16 *)G = ..`, a store the compiler
//! treats as a scalar rather than a structure member), put each publication right after the next vertex's first load
//! as the target has it: 2580 -> 2040. Through `G->x` for that member it stayed 2580, so the scalar spelling is offered
//! first. Hypothesis (from the scheduled output, not read in sched.c): a store through a member of a varying address
//! and the cursor's own store are independent memory to the scheduler, so `vp`'s stores float past the publications,
//! while the scalar first store keeps each publication beside the record it opens.
//!
//! Offered when a block holds `P = G;` (P a local pointer named nowhere else) followed by simple statements that use
//! `P` only as `P[k].member` with one `k` each (never decreasing) and `G` only in publications `G = &P[k];`, with no
//! call, `return` or label among them, and the last publication at or past the last record written.

use super::cs;
use super::goto_structure_repairs::{indent_of, Arena};
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{re, Edit};
use super::RustRepairMeta;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "global_cursor_record_steps",
    families: &["global_cursor_record_steps"],
    needs: &["source", "name"],
    order: 64,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: true,
    sdk: false,
};

const FAMILY: &str = "global_cursor_record_steps";
const LIMIT: usize = 8;

type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Where `word` stands as a whole identifier in `text`, not as a member (`.word`, `->word`).
fn uses(text: &[char], word: &[char]) -> Vec<usize> {
    let mut out = vec![];
    if word.is_empty() || text.len() < word.len() {
        return out;
    }
    for i in 0..=text.len() - word.len() {
        if &text[i..i + word.len()] != word {
            continue;
        }
        if i > 0 && ident_char(text[i - 1]) {
            continue;
        }
        if i + word.len() < text.len() && ident_char(text[i + word.len()]) {
            continue;
        }
        let before: String = text[..i].iter().rev().take_while(|c| c.is_whitespace()).collect();
        let lead = i - before.chars().count();
        if lead > 0 && text[lead - 1] == '.' {
            continue;
        }
        if lead > 1 && text[lead - 1] == '>' && text[lead - 2] == '-' {
            continue;
        }
        out.push(i);
    }
    out
}

fn skip_ws(t: &[char], mut i: usize) -> usize {
    while i < t.len() && t[i].is_whitespace() {
        i += 1;
    }
    i
}

/// `P [ k ] .` at `at` (the start of `P`): `(k, end of the '.')`.
fn record_access(text: &[char], at: usize, p: &[char]) -> Option<(usize, usize)> {
    let mut i = skip_ws(text, at + p.len());
    if text.get(i) != Some(&'[') {
        return None;
    }
    i = skip_ws(text, i + 1);
    let digits = i;
    while i < text.len() && text[i].is_ascii_digit() {
        i += 1;
    }
    if i == digits {
        return None;
    }
    let k: usize = s(&text[digits..i]).parse().ok()?;
    i = skip_ws(text, i);
    if text.get(i) != Some(&']') {
        return None;
    }
    i = skip_ws(text, i + 1);
    if text.get(i) != Some(&'.') {
        return None;
    }
    Some((k, i + 1))
}

/// The line span of a statement standing alone on its line(s), with its newline; else the statement itself.
fn whole_lines(source: &[char], start: usize, end: usize) -> (usize, usize) {
    let line = source[..start].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
    if !source[line..start].iter().all(|c| *c == ' ' || *c == '\t') {
        return (start, end);
    }
    let mut stop = end;
    while stop < source.len() && (source[stop] == ' ' || source[stop] == '\t') {
        stop += 1;
    }
    if stop < source.len() && source[stop] == '\n' {
        return (line, stop + 1);
    }
    if stop == source.len() {
        return (line, stop);
    }
    (start, end)
}

struct Written {
    start: usize,
    end: usize,
    record: usize,
    member: Option<Text>,
    accesses: Vec<(usize, usize)>,
}

enum Step {
    Publish(usize, usize, usize),
    Write(Written),
    Other,
}

fn identifier_at(text: &[char], i: usize) -> Option<(Text, usize)> {
    if i >= text.len() || !(text[i].is_ascii_alphabetic() || text[i] == '_') {
        return None;
    }
    let mut j = i;
    while j < text.len() && ident_char(text[j]) {
        j += 1;
    }
    Some((text[i..j].to_vec(), j))
}

fn has_call(text: &[char]) -> bool {
    let call = re(r"[A-Za-z_]\w*\s*\(");
    let mut i = 0;
    while let Some(m) = call.search(text, i) {
        let a = m[0].unwrap();
        let b = m[1].unwrap();
        let word: String = text[a..b].iter().take_while(|c| ident_char(**c)).collect();
        let joined = a > 0 && ident_char(text[a - 1]);
        if !joined && word != "sizeof" {
            return true;
        }
        i = b;
    }
    false
}

/// The children for the run of `ids` after `P = G;` (at `ids[0]`).
fn rewrite(source: &[char], clean: &[char], arena: &Arena, ids: &[usize], before: &[usize], p: &[char], g: &[char], lo: usize, hi: usize) -> Vec<Text> {
    let publish = re(&format!(r"\s*{}\s*=\s*&\s*{}\s*\[\s*(\d+)\s*\]\s*;\s*\Z", s(g), s(p)));
    let mut steps: Vec<Step> = vec![];
    let mut p_count = 0;
    for &id in &ids[1..] {
        let st = &arena.sts[id];
        let text = &clean[st.start..st.end];
        let pu = uses(text, p);
        let gu = uses(text, g);
        if st.kind != "simple" {
            if !pu.is_empty() || !gu.is_empty() || st.kind == "label" || st.kind == "case" || st.kind == "goto" {
                return vec![];
            }
            steps.push(Step::Other);
            continue;
        }
        if re(r"\s*(?:return|goto)\b").match_at(text, 0).is_some() || has_call(text) {
            return vec![];
        }
        if let Some(m) = publish.match_at(text, 0) {
            let k: usize = s(&text[m[2].unwrap()..m[3].unwrap()]).parse().unwrap_or(usize::MAX);
            if k == usize::MAX {
                return vec![];
            }
            p_count += 1;
            steps.push(Step::Publish(st.start, st.end, k));
            continue;
        }
        if !gu.is_empty() {
            return vec![];
        }
        if pu.is_empty() {
            steps.push(Step::Other);
            continue;
        }
        let mut record = None;
        let mut accesses = vec![];
        for &at in &pu {
            let Some((k, after)) = record_access(text, at, p) else { return vec![] };
            if record.is_some_and(|r| r != k) {
                return vec![];
            }
            record = Some(k);
            accesses.push((st.start + at, st.start + after));
        }
        p_count += pu.len();
        let lead = skip_ws(text, 0);
        let member = if pu[0] == lead {
            let after = accesses[0].1 - st.start;
            identifier_at(text, skip_ws(text, after)).and_then(|(name, end)| {
                let e = skip_ws(text, end);
                (text.get(e) == Some(&'=') && text.get(e + 1) != Some(&'=')).then_some(name)
            })
        } else {
            None
        };
        steps.push(Step::Write(Written { start: st.start, end: st.end, record: record.unwrap(), member, accesses }));
    }
    // P is named only by its declaration, `P = G;` and the run.
    let body = &clean[lo..hi];
    if uses(body, p).len() != p_count + 2 {
        return vec![];
    }
    let decl = re(&format!(r"\s*(?:const\s+)?[A-Za-z_]\w*\s*\*\s*{}\s*;\s*\Z", s(p)));
    let declared: Vec<(usize, usize)> = arena
        .sts
        .iter()
        .filter(|st| st.kind == "simple" && st.start >= lo && st.end <= hi && decl.match_at(&clean[st.start..st.end], 0).is_some())
        .map(|st| (st.start, st.end))
        .collect();
    if declared.len() != 1 {
        return vec![];
    }
    let mut last_publish = None;
    let mut cur = 0usize;
    let mut written_any_later = false;
    for step in &steps {
        match step {
            Step::Publish(_, _, k) => last_publish = Some(*k),
            Step::Write(w) => {
                if w.record < cur {
                    return vec![];
                }
                cur = w.record;
                written_any_later |= w.record > 0;
            }
            Step::Other => {}
        }
    }
    let Some(last) = last_publish else { return vec![] };
    if last < cur || !written_any_later {
        return vec![];
    }
    // The block's first-member store, already spelled through the cursor before the copy: `*(T *)G = ..;`.
    let scalar = re(&format!(r"\s*\*\s*\(\s*([^()]*?\*)\s*\)\s*{}\s*=[^=]", s(g)));
    let spelled: Option<Text> = before.iter().rev().find_map(|&id| {
        let st = &arena.sts[id];
        let text = &clean[st.start..st.end];
        scalar.match_at(text, 0).map(|m| source[st.start + m[2].unwrap()..st.start + m[3].unwrap()].to_vec())
    });
    let first_fields: Vec<&Text> = steps
        .iter()
        .filter_map(|step| match step {
            Step::Write(w) if w.record == 0 => w.member.as_ref(),
            _ => None,
        })
        .collect();
    let mut out = vec![];
    let forms: Vec<Option<&Text>> = if spelled.is_some() { vec![spelled.as_ref(), None] } else { vec![None] };
    for form in forms {
        let mut edits: Vec<Edit> = vec![];
        let st0 = &arena.sts[ids[0]];
        let (a, b) = whole_lines(source, st0.start, st0.end);
        edits.push((a, b, vec![]));
        let (da, db) = whole_lines(source, declared[0].0, declared[0].1);
        edits.push((da, db, vec![]));
        let mut cur = 0usize;
        let mut last_end = 0;
        let mut indent = vec![];
        for step in &steps {
            match step {
                Step::Publish(start, end, _) => {
                    let (a, b) = whole_lines(source, *start, *end);
                    edits.push((a, b, vec![]));
                }
                Step::Write(w) => {
                    indent = indent_of(source, w.start);
                    let mut text: Text = vec![];
                    while cur < w.record {
                        text.extend(cs(&format!("{}++;\n", s(g))));
                        text.extend_from_slice(&indent);
                        cur += 1;
                    }
                    let first = w.record > 0 && form.is_some() && w.member.as_ref().is_some_and(|m| !first_fields.contains(&m));
                    let mut pos = w.start;
                    for (i, &(a, b)) in w.accesses.iter().enumerate() {
                        text.extend_from_slice(&source[pos..a]);
                        if i == 0 && first {
                            let (_, end) = identifier_at(source, skip_ws(source, b)).unwrap();
                            text.extend(cs(&format!("*({}){}", s(form.unwrap()), s(g))));
                            pos = end;
                        } else {
                            text.extend(cs(&format!("{}->", s(g))));
                            pos = b;
                        }
                    }
                    text.extend_from_slice(&source[pos..w.end]);
                    edits.push((w.start, w.end, text));
                    last_end = w.end;
                }
                Step::Other => {}
            }
        }
        let mut tail: Text = vec![];
        while cur < last {
            tail.push('\n');
            tail.extend_from_slice(&indent);
            tail.extend(cs(&format!("{}++;", s(g))));
            cur += 1;
        }
        edits.push((last_end, last_end, tail));
        out.push(edit(source, &edits));
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = part.clean.clone();
    let Some(closing) = clean[..part.end.min(clean.len())].iter().rposition(|&c| c == '}') else { return vec![] };
    let (lo, hi) = (part.opening + 1, closing);
    let mut arena = Arena::empty();
    let Ok(top) = arena.parse(&clean, lo, hi) else { return vec![] };
    let mut lists = vec![];
    arena.blocks(top, &mut lists);
    let copy = re(r"\s*([A-Za-z_]\w*)\s*=\s*([A-Za-z_]\w*)\s*;\s*\Z");
    let mut out: Vec<Text> = vec![];
    for list in lists {
        let ids = arena.lists[list].clone();
        for (pos, &id) in ids.iter().enumerate() {
            let st = &arena.sts[id];
            if st.kind != "simple" {
                continue;
            }
            let text = &clean[st.start..st.end];
            let Some(m) = copy.match_at(text, 0) else { continue };
            let p = text[m[2].unwrap()..m[3].unwrap()].to_vec();
            let g = text[m[4].unwrap()..m[5].unwrap()].to_vec();
            if p == g {
                continue;
            }
            out.extend(rewrite(source, &clean, &arena, &ids[pos..], &ids[..pos], &p, &g, lo, hi));
        }
    }
    let mut seen: Vec<Text> = vec![];
    out.into_iter()
        .filter(|t| t.as_slice() != source && !seen.contains(t) && {
            seen.push(t.clone());
            true
        })
        .take(LIMIT)
        .map(|t| (cs(FAMILY), t))
        .collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "global_cursor_record_steps.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| s(&t)).collect()
    }

    const SRC: &str = "void f(s32 z) {\n    Work *work;\n    Vtx *vp;\n\n    *(s16 *) D_8009B804 = D_801EA27C->x0;\n    work = D_801EA27C;\n    vp = D_8009B804;\n    vp[0].y = -work->y0;\n    vp[0].z = z;\n    D_8009B804 = &vp[1];\n    vp[1].x = work->x1;\n    vp[1].y = -work->y0;\n    vp[1].z = z;\n    D_8009B804 = &vp[2];\n}\n";

    #[test]
    fn steps_the_global_cursor_with_the_first_member_spelled_as_the_block_does() {
        let k = kids(SRC);
        let want = "void f(s32 z) {\n    Work *work;\n\n    *(s16 *) D_8009B804 = D_801EA27C->x0;\n    work = D_801EA27C;\n    D_8009B804->y = -work->y0;\n    D_8009B804->z = z;\n    D_8009B804++;\n    *(s16 *)D_8009B804 = work->x1;\n    D_8009B804->y = -work->y0;\n    D_8009B804->z = z;\n    D_8009B804++;\n}\n";
        assert_eq!(k[0], want, "{k:#?}");
        // the member form is the second child
        assert!(k[1].contains("    D_8009B804++;\n    D_8009B804->x = work->x1;\n"), "{k:#?}");
        assert_eq!(k.len(), 2);
    }

    #[test]
    fn publishes_ahead_of_the_writes_it_covers() {
        // the last publication comes before the last record's writes, as in the saved best this was found on
        let src = SRC.replace("    vp[1].x = work->x1;\n    vp[1].y = -work->y0;\n    vp[1].z = z;\n    D_8009B804 = &vp[2];\n", "    vp[1].x = work->x1;\n    D_8009B804 = &vp[2];\n    vp[1].y = -work->y0;\n    vp[1].z = z;\n");
        let k = kids(&src);
        assert!(k[0].ends_with("    *(s16 *)D_8009B804 = work->x1;\n    D_8009B804->y = -work->y0;\n    D_8009B804->z = z;\n    D_8009B804++;\n}\n"), "{k:#?}");
    }

    #[test]
    fn declines_reads_of_the_cursor_and_other_uses_of_the_copy() {
        // the cursor read between the publications
        let read = SRC.replace("    vp[1].z = z;\n", "    vp[1].z = D_8009B804->z;\n");
        assert!(kids(&read).is_empty());
        // the copy used as a plain pointer
        let passed = SRC.replace("    vp[1].z = z;\n", "    vp[1].z = z;\n    q = vp;\n");
        assert!(kids(&passed).is_empty());
        // a record written again after the cursor moved past it
        let back = SRC.replace("    vp[1].z = z;\n", "    vp[1].z = z;\n    vp[0].z = z;\n");
        assert!(kids(&back).is_empty());
        // a call might read the cursor
        let call = SRC.replace("    vp[1].z = z;\n", "    vp[1].z = h(z);\n");
        assert!(kids(&call).is_empty());
        // the cursor left behind the last record written
        let behind = SRC.replace("    D_8009B804 = &vp[2];\n", "    D_8009B804 = &vp[0];\n");
        assert!(kids(&behind).is_empty());
        // left on the last record written: no step after it
        let on = SRC.replace("    D_8009B804 = &vp[2];\n", "    D_8009B804 = &vp[1];\n");
        assert!(kids(&on)[0].ends_with("    D_8009B804->z = z;\n}\n"), "{:#?}", kids(&on));
    }

    #[test]
    fn without_a_spelled_first_store_offers_the_member_form() {
        let src = SRC.replace("    *(s16 *) D_8009B804 = D_801EA27C->x0;\n", "");
        let k = kids(&src);
        assert_eq!(k.len(), 1, "{k:#?}");
        assert!(k[0].contains("    D_8009B804++;\n    D_8009B804->x = work->x1;\n"), "{k:#?}");
    }
}
