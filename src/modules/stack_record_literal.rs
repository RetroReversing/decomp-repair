//! Rust-only repair: a stack record filled member by member and then copied, written as the constructor expression
//! the game assigned, with the record that only the expression fills declared in a block of its own.
//!
//! m2c (and a search's retyping) writes the game's `r = (Rect){0, 0, w, h};` as stores into a scratch record and a
//! whole-record copy: `t.w = w; t.h = h; t.x = 0; t.y = 0; r = t;`. GCC expands a constructor expression into a temp
//! of its own and copies it, so the instructions agree, but which slot the temp gets and which stores the prologue's
//! `sw $ra` may pass do not: the copy (`movstrsi`, a BLKmode move) depends on every store before it, and a named
//! scratch record shifts the temps. On an SN 2.8.1 N64 function (`-G0 -mips3 -O2`, 70 instructions) the member stores
//! scored 60 (`sw $ra` four rows late), the constructor expressions 8 (the temps one record up), and the constructor
//! with the second destination declared in a block opened at its assignment 0.
//!
//! The family fires only on a flat record type the source or header defines (`typedef struct { s16 x, y, w, h; } T;`,
//! scalar members), a run of plain statements that assigns every member of one local exactly once followed by the
//! copy of that local into another local of the same type. Children: each run alone, every run, and every run with
//! one destination's declaration moved into a block opened at its literal (each destination alone, then all), so a
//! step that only pays with the scope is one child.
use super::integer_repair_support::view;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "stack_record_literal",
    families: &["stack_record_literal"],
    needs: &["source", "name", "header"],
    order: 89,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "stack_record_literal";
const LIMIT: usize = 12;

type Text = Vec<char>;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn is_ident(t: &str) -> bool {
    let mut c = t.chars();
    matches!(c.next(), Some(f) if f == '_' || f.is_ascii_alphabetic()) && c.all(|x| x == '_' || x.is_ascii_alphanumeric())
}

/// Flat record typedefs: name -> member names in declaration order. A member that is an array, a pointer to
/// function, a bit-field or a nested record is not flat: the type is skipped.
fn records(text: &str) -> Vec<(String, Vec<String>)> {
    let mut out = vec![];
    let mut at = 0;
    while let Some(k) = text[at..].find("typedef") {
        let s = at + k;
        at = s + 7;
        let rest = &text[at..];
        let r = rest.trim_start();
        let Some(r) = r.strip_prefix("struct") else { continue };
        let Some(open) = r.find('{') else { continue };
        if !r[..open].trim().is_empty() && !is_ident(r[..open].trim()) {
            continue;
        }
        let Some(close) = r[open..].find('}').map(|c| c + open) else { continue };
        let inner = &r[open + 1..close];
        if inner.contains('{') {
            continue;
        }
        let tail = &r[close + 1..];
        let Some(semi) = tail.find(';') else { continue };
        let tname = tail[..semi].trim();
        if !is_ident(tname) {
            continue;
        }
        let mut members = vec![];
        let mut flat = true;
        for decl in inner.split(';') {
            let decl = decl.trim();
            if decl.is_empty() {
                continue;
            }
            if decl.contains(['[', '(', ':', '*']) {
                flat = false;
                break;
            }
            let words: Vec<&str> = decl.split(',').collect();
            let first: Vec<&str> = words[0].split_whitespace().collect();
            if first.len() < 2 || first[..first.len() - 1].iter().any(|w| matches!(*w, "struct" | "union" | "enum")) {
                flat = false;
                break;
            }
            members.push(first[first.len() - 1].to_string());
            for w in &words[1..] {
                members.push(w.trim().to_string());
            }
        }
        if flat && !members.is_empty() && members.iter().all(|m| is_ident(m)) {
            out.push((tname.to_string(), members));
        }
    }
    out
}

/// A statement of the body at brace depth 0: (start, end past `;`, its text trimmed).
#[derive(Clone)]
struct Stmt {
    start: usize,
    end: usize,
    text: String,
}

/// The body's statements, split at `;` outside parentheses. Anything inside braces is one opaque item (its text
/// starts with `{`), so a run never crosses a block.
fn statements(clean: &[char], from: usize, to: usize) -> Vec<Stmt> {
    let mut out = vec![];
    let (mut depth, mut paren, mut start) = (0i32, 0i32, from);
    let mut i = from;
    while i < to {
        match clean[i] {
            '(' => paren += 1,
            ')' => paren -= 1,
            '{' => {
                if depth == 0 {
                    start = i;
                }
                depth += 1
            }
            '}' => {
                depth -= 1;
                if depth == 0 {
                    out.push(Stmt { start, end: i + 1, text: "{".into() });
                    start = i + 1;
                }
            }
            ';' if depth == 0 && paren == 0 => {
                let raw = st(&clean[start..i]);
                let lead = raw.len() - raw.trim_start().len();
                out.push(Stmt { start: start + raw[..lead].chars().count(), end: i + 1, text: raw.trim().to_string() });
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    out
}

fn mentions(text: &str, name: &str) -> bool {
    let b = text.as_bytes();
    let mut at = 0;
    while let Some(k) = text[at..].find(name) {
        let s = at + k;
        let e = s + name.len();
        let before = s == 0 || !(b[s - 1] == b'_' || b[s - 1].is_ascii_alphanumeric());
        let after = e == b.len() || !(b[e] == b'_' || b[e].is_ascii_alphanumeric());
        if before && after {
            return true;
        }
        at = e;
    }
    false
}

/// `t.member = value` -> (t, member, value).
fn member_store(text: &str) -> Option<(String, String, String)> {
    let eq = text.find('=')?;
    if text[eq + 1..].starts_with('=') || eq == 0 || matches!(text.as_bytes()[eq - 1], b'!' | b'<' | b'>' | b'+' | b'-' | b'*' | b'/' | b'&' | b'|' | b'^' | b'%') {
        return None;
    }
    let (lhs, value) = (text[..eq].trim(), text[eq + 1..].trim());
    let (base, member) = lhs.split_once('.')?;
    let (base, member) = (base.trim(), member.trim());
    (is_ident(base) && is_ident(member) && !value.is_empty()).then(|| (base.into(), member.into(), value.into()))
}

/// `d = t` -> (d, t).
fn copy(text: &str) -> Option<(String, String)> {
    let (d, t) = text.split_once('=')?;
    let (d, t) = (d.trim(), t.trim());
    (is_ident(d) && is_ident(t)).then(|| (d.into(), t.into()))
}

/// One run: the statements' span in the source, the destination, the scratch record and the literal statement.
#[derive(Clone)]
struct Run {
    start: usize,
    end: usize,
    dest: String,
    scratch: String,
    literal: String,
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let types = {
        let mut t = records(&st(header));
        t.extend(records(&st(clean)));
        t
    };
    if types.is_empty() {
        return vec![];
    }
    let (from, to) = (part.opening + 1, part.end.saturating_sub(1));
    let stmts = statements(clean, from, to);
    // Locals declared `T name;` at the top of the body, with T a flat record.
    let mut locals: Vec<(String, String, usize, usize)> = vec![];
    for s in &stmts {
        let words: Vec<&str> = s.text.split_whitespace().collect();
        if words.len() == 2 && is_ident(words[1]) {
            if let Some((_, _)) = types.iter().find(|(t, _)| t == words[0]) {
                locals.push((words[1].into(), words[0].into(), s.start, s.end));
            }
        }
    }
    let type_of = |v: &str| locals.iter().find(|l| l.0 == v).map(|l| l.1.clone());
    let mut runs: Vec<Run> = vec![];
    let mut i = 0;
    while i < stmts.len() {
        let Some((scratch, _, _)) = member_store(&stmts[i].text) else {
            i += 1;
            continue;
        };
        let Some(ty) = type_of(&scratch) else {
            i += 1;
            continue;
        };
        let members = &types.iter().find(|(t, _)| *t == ty).unwrap().1;
        let n = members.len();
        if i + n >= stmts.len() {
            i += 1;
            continue;
        }
        let mut values: Vec<Option<String>> = vec![None; n];
        let mut ok = true;
        for s in &stmts[i..i + n] {
            match member_store(&s.text) {
                Some((b, m, v)) if b == scratch && !mentions(&v, &scratch) => match members.iter().position(|x| *x == m) {
                    Some(k) if values[k].is_none() => {
                        let (a, e) = (s.start, s.end);
                        let raw = st(&source[a..e - 1]);
                        values[k] = Some(raw.split_once('=').unwrap().1.trim().to_string());
                    }
                    _ => ok = false,
                },
                _ => ok = false,
            }
        }
        let tail = copy(&stmts[i + n].text);
        match tail {
            Some((dest, src)) if ok && src == scratch && dest != scratch && type_of(&dest).as_deref() == Some(ty.as_str())
                && !values.iter().flatten().any(|v| mentions(v, &dest)) =>
            {
                let vals: Vec<String> = values.into_iter().map(|v| v.unwrap()).collect();
                runs.push(Run {
                    start: stmts[i].start,
                    end: stmts[i + n].end,
                    literal: format!("{dest} = ({ty}){{{}}};", vals.join(", ")),
                    dest,
                    scratch,
                });
                i += n + 1;
            }
            _ => i += 1,
        }
    }
    if runs.is_empty() {
        return vec![];
    }
    let src_str: Vec<char> = source.to_vec();
    // Build the text for a chosen set of runs, then drop declarations nothing names any more, then scope `scoped`.
    let build = |chosen: &[usize], scoped: &[String]| -> Option<Text> {
        let mut edits: Vec<(usize, usize, String)> =
            chosen.iter().map(|&k| (runs[k].start, runs[k].end, runs[k].literal.clone())).collect();
        // The body as it reads after the literals, to see what still names each local.
        let mut probe = st(&clean[from..to]);
        let mut sorted = edits.clone();
        sorted.sort_by(|a, b| b.0.cmp(&a.0));
        for (a, e, r) in &sorted {
            let (a, e) = (*a - from, *e - from);
            let pre: String = probe.chars().take(a).collect();
            let post: String = probe.chars().skip(e).collect();
            probe = format!("{pre}{r}{post}");
        }
        for (local, _, a, e) in &locals {
            let decl_text = st(&clean[*a..*e]);
            let named = mentions(&probe.replacen(&decl_text, "", 1), local);
            if !named && chosen.iter().any(|&k| runs[k].scratch == *local) {
                edits.push((*a, *e, String::new()));
            }
        }
        for d in scoped {
            let run = chosen.iter().map(|&k| &runs[k]).find(|r| r.dest == *d)?;
            let (_, ty, a, e) = locals.iter().find(|l| l.0 == *d)?;
            // The literal must be the first statement naming `d` after its declaration.
            let replaced = |p: usize| chosen.iter().any(|&k| runs[k].start <= p && p < runs[k].end);
            if stmts.iter().any(|s| s.start >= *e && s.start < run.start && !replaced(s.start) && mentions(&st(&clean[s.start..s.end]), d)) {
                return None;
            }
            edits.push((*a, *e, String::new()));
            let pos = edits.iter().position(|x| x.0 == run.start)?;
            let lit = edits[pos].2.clone();
            edits[pos].2 = format!("{{\n    {ty} {d};\n    {lit}");
            let close = (0..part.end.min(clean.len())).rev().find(|&i| clean[i] == '}')?;
            edits.push((close, close, "    }\n".into()));
        }
        edits.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)));
        let mut text = src_str.clone();
        for (a, e, r) in edits {
            let mut a = a;
            let mut e = e;
            if r.is_empty() {
                // A removed declaration takes its line with it.
                while a > 0 && (text[a - 1] == ' ' || text[a - 1] == '\t') {
                    a -= 1;
                }
                if e < text.len() && text[e] == '\n' {
                    e += 1;
                }
            }
            text.splice(a..e, r.chars());
        }
        Some(text)
    };
    let mut sets: Vec<(Vec<usize>, Vec<String>)> = vec![];
    let all: Vec<usize> = (0..runs.len()).collect();
    sets.push((all.clone(), vec![]));
    for k in 0..runs.len() {
        sets.push((vec![k], vec![]));
    }
    let dests: Vec<String> = runs.iter().map(|r| r.dest.clone()).collect();
    for d in &dests {
        sets.push((all.clone(), vec![d.clone()]));
    }
    if dests.len() > 1 {
        sets.push((all.clone(), dests.clone()));
    }
    let mut out: Vec<(Text, Text)> = vec![];
    for (chosen, scoped) in sets {
        // Nested blocks would close out of order: scope at most the destinations in source order, last first.
        let mut scoped = scoped;
        scoped.sort_by_key(|d| std::cmp::Reverse(runs.iter().find(|r| r.dest == *d).map_or(0, |r| r.start)));
        let Some(text) = build(&chosen, &scoped) else { continue };
        if text != source && !out.iter().any(|(_, t)| *t == text) {
            out.push((cs(FAMILY), text));
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stack_record_literal.variants" => {
            let header = a.get(2).map_or(vec![], |h| if *h == "none" { vec![] } else { text(h) });
            let v = variants(&text(a[0]), &text(a[1]), &header);
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "typedef struct { s16 x, y, w, h; } Rect;
extern u16 W;
extern u16 H;
void f(s32 a) {
    Rect sp10;
    Rect sp18;
    Rect sp20;
    s32 t;

    t = a + 1;
    sp18.w = W;
    sp18.h = H;
    sp18.x = 0;
    sp18.y = 0;
    sp10 = sp18;
    sp20.x = 0;
    sp20.y = H - 0x50;
    sp20.w = W;
    sp20.h = 0x50;
    sp18 = sp20;
    g(t);
    h(&sp10, 1);
    k(&sp18);
}
";

    fn run(src: &str, header: &str) -> Vec<String> {
        variants(&cs(src), &cs("f"), &cs(header)).into_iter().map(|(_, t)| st(&t)).collect()
    }

    #[test]
    fn member_stores_and_copy_become_the_constructor_with_the_scoped_destination() {
        let out = run(SRC, "");
        // The child that matched the SN 2.8.1 function: both literals, the scratch record gone, the second
        // destination declared in a block opened at its literal.
        let want = "void f(s32 a) {
    Rect sp10;
    s32 t;

    t = a + 1;
    sp10 = (Rect){0, 0, W, H};
    {
    Rect sp18;
    sp18 = (Rect){0, H - 0x50, W, 0x50};
    g(t);
    h(&sp10, 1);
    k(&sp18);
    }
}
";
        assert!(out.iter().any(|t| t.ends_with(want)), "{}", out.join("\n-----\n"));
        // Both literals without the scope are a child of their own (8 of the 60 rows' score on that function).
        assert!(out.iter().any(|t| t.contains("sp10 = (Rect){0, 0, W, H};\n    sp18 = (Rect){0, H - 0x50, W, 0x50};")
            && !t.contains("Rect sp20;") && t.contains("    Rect sp18;\n")));
        // Each run alone keeps the other's stores.
        assert!(out.iter().any(|t| t.contains("sp10 = (Rect){0, 0, W, H};") && t.contains("sp20.h = 0x50;")));
        assert!(out.len() <= LIMIT);
    }

    #[test]
    fn the_type_may_come_from_the_header() {
        let src = SRC.replacen("typedef struct { s16 x, y, w, h; } Rect;\n", "", 1);
        let out = run(&src, "typedef struct {\n    s16 x;\n    s16 y;\n    s16 w;\n    s16 h;\n} Rect;\n");
        assert!(out.iter().any(|t| t.contains("sp10 = (Rect){0, 0, W, H};")), "{out:?}");
    }

    #[test]
    fn partial_runs_nested_types_and_self_reads_are_left_alone() {
        // One member never assigned: the copy keeps the scratch's old value there.
        let src = SRC.replace("    sp18.y = 0;\n", "");
        assert!(!run(&src, "").iter().any(|t| t.contains("sp10 = (Rect)")));
        // A member assigned twice.
        let src = SRC.replace("    sp18.y = 0;\n", "    sp18.x = 1;\n");
        assert!(!run(&src, "").iter().any(|t| t.contains("sp10 = (Rect)")));
        // A value that reads the scratch itself.
        let src = SRC.replace("    sp18.y = 0;\n", "    sp18.y = sp18.x;\n");
        assert!(!run(&src, "").iter().any(|t| t.contains("sp10 = (Rect)")));
        // Not a flat record: an array member.
        let src = SRC.replace("typedef struct { s16 x, y, w, h; } Rect;", "typedef struct { s16 x, y, w, h[1]; } Rect;");
        assert!(run(&src, "").is_empty());
        // No copy after the stores.
        let src = SRC.replace("    sp10 = sp18;\n", "").replace("    sp18 = sp20;\n", "");
        assert!(run(&src, "").is_empty());
    }

    #[test]
    fn dispatch_answers() {
        let a = [SRC, "f", "none"];
        assert!(dispatch("stack_record_literal.variants", &a).is_some());
        assert!(dispatch("other", &a).is_none());
    }
}
