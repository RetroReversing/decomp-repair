//! float_forwarded_argument.py: restore a float argument that the target forwards to two joined calls. Complete for every argument.
use super::cs;
use super::goto_structure_repairs::{paths, Arena};
use super::integer_repair_support::{edit, view, View, IDENT};
use super::mips_returns::instructions;
use super::pattern_repairs::{close, finditer, group, re, re_m, slice};
use super::wave24a_util::{fullmatch, st};

type Text = Vec<char>;

const FAMILY: &str = "float_forwarded_argument";
const FLOAT: &str = r"(?:f32|float)";

fn row_is(r: &[char], s: &str) -> bool {
    r.iter().copied().eq(s.chars())
}

fn has_forwarded_register(rows: &[Text], producer: &[char], sink: &[char]) -> bool {
    let want = format!("jal {}", st(producer));
    let calls: Vec<usize> = (0..rows.len().saturating_sub(1)).filter(|&i| row_is(&rows[i], &want)).collect();
    if calls.len() != 1 {
        return false;
    }
    let at = calls[0];
    let Some(forward) = fullmatch(r"mov\.s\s+\$(?:f12|fa0),\s*(\$f\w+)", &rows[at + 1]) else { return false };
    let window = &rows[(at + 2).min(rows.len())..(at + 8).min(rows.len())];
    let starts = |r: &Text, p: &str| r.starts_with(&cs(p));
    let Some(sink_at) = window.iter().position(|r| starts(r, "jal ") || starts(r, "jalr ")) else { return false };
    if !row_is(&window[sink_at], &format!("jal {}", st(sink))) {
        return false;
    }
    let prepare = &window[..sink_at];
    let fwd = format!("mfc1 $a1, {}", st(group(&rows[at + 1], &forward, 1)));
    prepare.iter().any(|r| row_is(r, &fwd)) && prepare.iter().any(|r| row_is(r, "mfc1 $a2, $f0") || row_is(r, "mfc1 $a2, $fv0"))
}

fn candidate(part: &View, source: &[char], rows: &[Text], arena: &Arena, branch: usize, cont: usize, before: isize) -> Option<Text> {
    let clean = &part.clean;
    let (b, c) = (&arena.sts[branch], &arena.sts[cont]);
    if b.kind != "if" || c.kind != "simple" {
        return None;
    }
    let direct = |p: &Option<super::goto_structure_repairs::Part>| -> Option<Vec<usize>> {
        let p = p.as_ref()?;
        if p.block && !arena.lists[p.list].is_empty() { Some(arena.lists[p.list].clone()) } else { None }
    };
    let then = direct(&b.then)?;
    let other = direct(&b.other)?;
    let sink = fullmatch(&format!(r"({IDENT})\(\s*({IDENT}),\s*({IDENT}),\s*({IDENT})\s*\)\s*;"), slice(clean, c.start, c.end))?;
    let sc = slice(clean, c.start, c.end);
    let last_other = &arena.sts[*other.last().unwrap()];
    let producer = fullmatch(&format!(r"({IDENT})\s*=\s*({IDENT})\(\s*\)\s*;"), slice(clean, last_other.start, last_other.end))?;
    let pc = slice(clean, last_other.start, last_other.end);
    let (s1, s2, s3, s4) = (group(sc, &sink, 1), group(sc, &sink, 2), group(sc, &sink, 3), group(sc, &sink, 4));
    let (p1, p2) = (group(pc, &producer, 1), group(pc, &producer, 2));
    if s4 != p1 {
        return None;
    }
    let zero_pat = format!(r"{}\s*=\s*0\.0[fF]\s*;", st(p1));
    let zero = *then.iter().find(|&&s| fullmatch(&zero_pat, slice(clean, arena.sts[s].start, arena.sts[s].end)).is_some())?;
    if !has_forwarded_register(rows, p2, s1) {
        return None;
    }
    if re(&format!(r"\b{}\s*\(", st(p2))).find_all(clean).len() != 2 {
        return None;
    }
    let jump = re(r"\b(?:goto|return|break|continue)\b");
    for &s in then.iter().chain(other.iter()) {
        let stmt = &arena.sts[s];
        if matches!(stmt.kind, "goto" | "jump" | "label" | "case") || jump.search(slice(clean, stmt.start, stmt.end), 0).is_some() {
            return None;
        }
    }
    let body = part.body();
    for name in [p1, s3] {
        let n = st(name);
        if re_m(&format!(r"^[ \t]*{FLOAT}\s+{n}\s*;")).find_all(body).len() != 1 || re(&format!(r"(?&)\s*\(*\s*{n}\b")).search(body, 0).is_some() {
            return None;
        }
    }
    if re(&format!(r"\b{}\b", st(p1))).find_all(body).len() != 4 {
        return None;
    }
    // _prototype: exactly one declaration before the function
    let end = if before < 0 { clean.len().saturating_sub(1) } else { before as usize };
    let head = &clean[..end.min(clean.len())];
    let protos = finditer(&re_m(&format!(r"^\s*(?:extern\s+)?{FLOAT}\s+{}\(\s*(void)\s*\)\s*;", st(p2))), head, 0, head.len());
    if protos.len() != 1 {
        return None;
    }
    let proto = &protos[0];
    let args = format!("{}, {}", st(s2), st(s3));
    let zero_call = cs(&format!("{}({args}, 0.0f);", st(s1)));
    let init_call = format!("{} = {}({});", st(p1), st(p2), st(s3));
    let last_then = &arena.sts[*then.last().unwrap()];
    let nl = source[..last_then.start].iter().rposition(|&ch| ch == '\n').map_or(-1isize, |p| p as isize);
    let column = (last_then.start as isize - nl - 1) as usize;
    let then_end = last_then.end;
    let zs = &arena.sts[zero];
    let zero_edits = if zero == *then.last().unwrap() {
        vec![(zs.start, then_end, zero_call)]
    } else {
        let mut ins = cs("\n");
        ins.extend(std::iter::repeat(' ').take(column));
        ins.extend(zero_call);
        vec![(zs.start, zs.end, vec![]), (then_end, then_end, ins)]
    };
    let mut repl = cs(&format!("{init_call}\n"));
    repl.extend(std::iter::repeat(' ').take(column));
    repl.extend_from_slice(&source[c.start..c.end]);
    let mut edits = vec![(proto[2].unwrap(), proto[3].unwrap(), cs("f32"))];
    edits.extend(zero_edits);
    edits.push((last_other.start, last_other.end, repl));
    edits.push((c.start, c.end, vec![]));
    Some(edit(source, &edits))
}

/// `variants(source, name, asm)`.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let has = |n: &str| asm.windows(n.len()).any(|w| w.iter().copied().eq(n.chars()));
    let part = if !asm.is_empty() && has("mov.s") && has("mfc1") { view(source, name) } else { None };
    let Some(part) = part else { return vec![] };
    let Some(end) = close(&part.clean, part.opening, '{', '}').filter(|&e| e != 0) else { return vec![] };
    let mut arena = Arena::empty();
    let Ok(root) = arena.parse(&part.clean, part.opening + 1, end - 1) else { return vec![] };
    let rows = instructions(asm);
    let before = part.clean[..part.opening].iter().rposition(|&c| c == '\n').map_or(-1isize, |p| p as isize);
    let mut all = vec![];
    paths(&arena, root, &[], &mut all);
    let mut choices: Vec<(Text, Text)> = vec![];
    for (s, trail) in all {
        let t = trail.last().unwrap();
        let siblings = &arena.lists[t.list];
        if arena.sts[s].kind != "if" || t.idx + 1 == siblings.len() {
            continue;
        }
        if let Some(c) = candidate(&part, source, &rows, &arena, s, siblings[t.idx + 1], before) {
            choices.push((cs(FAMILY), c));
        }
    }
    choices.truncate(3);
    choices
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_forwarded_argument.variants" => {
            if a.len() != 3 || a[0] == "none" || a[1] == "none" {
                return Some("ni".into());
            }
            let asm = if a[2] == "none" { vec![] } else { text(a[2]) };
            Some(list(&variants(&text(a[0]), &text(a[1]), &asm), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
