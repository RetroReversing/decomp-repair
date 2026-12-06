//! Rust-only repair: keep a local copy of the last register parameter apart from the parameter itself, so the
//! parameter stays in its argument register and the copy gets a register of its own.
//!
//! The target begins `addu $t2, $a3, $zero` and then uses `$a3` itself for the early arithmetic on the parameter
//! (clobbering it) and `$t2` for a test near the end. The source wrote `copy = argN;` as its first statement and read
//! `copy` only at the end. GCC 2.7.2's cse (end of `cse_insn`, hypothesis from the dumps, not checked in its source)
//! swaps a register copy `(set copy param)` with the insn just before it when that insn sets `param`: the
//! entry copy of the last parameter (`param = $a3`) is exactly that insn when `copy = argN;` is the body's first
//! statement, so after cse the copy owns `$a3`, the parameter's pseudo is the copy, and local-alloc hands the base
//! pointer `$a3` (every later register shifts). Any real insn between the two stops the swap; a dead `local = 0;`
//! (a local assigned again before it is read) is one that flow deletes later, leaving no trace.
//!
//! Children:
//! - when the body opens with `L = P;` (P the last parameter): the same with `V = 0;` before it, for up to three
//!   locals V that are dead there;
//! - when it does not: `P_late = P;` at the top (with and without each dead `V = 0;` before it), and the parameter's
//!   reads from one of its last statements on read `P_late` instead.
//!
//! An N64 display-list emitter (SN GCC 2.7.2 -O1, 171 instructions) matched with the late copy and `var = 0;`
//! before it (60 -> 0; the copy without the barrier scored 300, the barrier alone nothing).

use super::integer_repair_support::view;
use super::pattern_repairs::re;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "entry_copy_cse_barrier",
    families: &["entry_copy_cse_barrier"],
    needs: &["source", "name"],
    order: 93,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "entry_copy_cse_barrier";
/// Dead locals tried as the barrier.
const LOCALS: usize = 3;
/// Statements (from the last) where the late copy's reads may begin.
const SPLITS: usize = 3;
const SCALARS: [&str; 14] = ["s8", "u8", "s16", "u16", "s32", "u32", "int", "short", "char", "long", "unsigned", "signed", "f32", "uint"];

type Text = Vec<char>;

fn text(t: &[char]) -> String {
    t.iter().collect()
}

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn word_at(t: &[char], at: usize, name: &[char]) -> bool {
    at + name.len() <= t.len()
        && &t[at..at + name.len()] == name
        && (at == 0 || !is_ident(t[at - 1]))
        && (at + name.len() == t.len() || !is_ident(t[at + name.len()]))
        && (at == 0 || !(t[at - 1] == '.' || (at >= 2 && t[at - 2] == '-' && t[at - 1] == '>')))
}

/// Every whole-word occurrence of `name` in `t[from..end]`.
fn occurrences(t: &[char], from: usize, end: usize, name: &[char]) -> Vec<usize> {
    (from..end).filter(|&i| word_at(t, i, name)).collect()
}

/// `name`'s next occurrence after `from` is a plain assignment `name = ...` (so a store before it is dead).
fn dead_at(t: &[char], from: usize, end: usize, name: &[char]) -> bool {
    let Some(&at) = occurrences(t, from, end, name).first() else { return false };
    let mut k = at + name.len();
    while k < end && t[k].is_whitespace() {
        k += 1;
    }
    k + 1 < end && t[k] == '=' && t[k + 1] != '='
}

/// Whether the text at `k` (after a name) assigns it: `=` (not `==`), `op=`, `++` or `--`.
fn assigned_at(t: &[char], mut k: usize, end: usize) -> bool {
    while k < end && (t[k] == ' ' || t[k] == '\t') {
        k += 1;
    }
    if k + 1 >= end {
        return false;
    }
    (t[k] == '=' && t[k + 1] != '=')
        || (t[k + 1] == '=' && "+-*/%&|^".contains(t[k]))
        || (t[k] == '+' && t[k + 1] == '+')
        || (t[k] == '-' && t[k + 1] == '-')
        || (k + 2 < end && t[k + 2] == '=' && ((t[k] == '<' && t[k + 1] == '<') || (t[k] == '>' && t[k + 1] == '>')))
}

/// The last parameter's (type, name), from the text before the body's `{`; `None` for `void`, `...` or a pointer.
fn last_param(clean: &[char], opening: usize) -> Option<(Text, Text)> {
    let close = clean[..opening].iter().rposition(|&c| c == ')')?;
    let mut depth = 0i32;
    let mut open = None;
    for i in (0..=close).rev() {
        match clean[i] {
            ')' => depth += 1,
            '(' => {
                depth -= 1;
                if depth == 0 {
                    open = Some(i);
                    break;
                }
            }
            _ => {}
        }
    }
    let params = text(&clean[open? + 1..close]);
    let last = params.split(',').last()?.trim().to_string();
    if last.contains('*') || last.contains('[') || last.contains('(') || last == "void" || last == "..." {
        return None;
    }
    let name: String = last.chars().rev().take_while(|&c| is_ident(c)).collect::<Vec<_>>().into_iter().rev().collect();
    let ty = last[..last.len() - name.len()].trim().to_string();
    if name.is_empty() || ty.is_empty() || name.chars().next()?.is_ascii_digit() {
        return None;
    }
    Some((cs(&ty), cs(&name)))
}

/// Scalar locals declared `TYPE name;` (no initialiser), in order.
fn scalar_locals(body: &[char]) -> Vec<Text> {
    let decl = re(r"\n[ \t]*((?:unsigned\s+|signed\s+)?[A-Za-z_]\w*)[ \t]+([A-Za-z_]\w*)[ \t]*;");
    let mut out: Vec<Text> = vec![];
    for m in decl.find_all(body) {
        let ty = text(&body[m[2].unwrap()..m[3].unwrap()]);
        let base = ty.split_whitespace().last().unwrap_or("").to_string();
        if !(SCALARS.contains(&base.as_str()) || ty.starts_with("unsigned") || ty.starts_with("signed")) {
            continue;
        }
        let name: Text = body[m[4].unwrap()..m[5].unwrap()].to_vec();
        if !out.contains(&name) {
            out.push(name);
        }
    }
    out
}

/// The first statement after the declarations: (its start, its indent).
fn first_statement(t: &[char], opening: usize, end: usize) -> Option<(usize, Text)> {
    let decl = re(r"(?:(?:unsigned|signed|const|static|volatile|struct|union|enum)\s+)*[A-Za-z_]\w*[\s*]+\**[A-Za-z_]\w*\s*(?:\[[^\]]*\]\s*)?(?:;|,|=[^=])");
    let mut i = opening + 1;
    while i < end {
        while i < end && t[i] == '\n' {
            i += 1;
        }
        let indent: Text = t[i..end].iter().take_while(|&&c| c == ' ' || c == '\t').cloned().collect();
        let first = i + indent.len();
        if first >= end {
            return None;
        }
        let line: Text = t[first..end].iter().take_while(|&&c| c != '\n').cloned().collect();
        if line.iter().all(|c| c.is_whitespace()) {
            i = first + line.len();
            continue;
        }
        if decl.match_at(&line, 0).is_some() && !text(&line).starts_with("return") {
            i = first + line.len();
            continue;
        }
        return Some((first, indent));
    }
    None
}

/// Starts of the lines (statements) holding an occurrence of `name` at or after `from`.
fn lines_with(t: &[char], from: usize, end: usize, name: &[char]) -> Vec<usize> {
    let mut out: Vec<usize> = vec![];
    for at in occurrences(t, from, end, name) {
        let start = t[..at].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        if out.last() != Some(&start) {
            out.push(start);
        }
    }
    out
}

fn splice(source: &[char], edits: &mut Vec<(usize, usize, Text)>) -> Text {
    edits.sort_by(|a, b| b.0.cmp(&a.0));
    let mut out = source.to_vec();
    for (s, e, r) in edits.iter() {
        out.splice(*s..*e, r.iter().cloned());
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let t = &part.clean;
    let (opening, end) = (part.opening, part.end.min(t.len()));
    let Some((ty, param)) = last_param(t, opening) else { return vec![] };
    if !SCALARS.iter().any(|s| text(&ty).split_whitespace().last() == Some(s)) {
        return vec![];
    }
    let Some((first, indent)) = first_statement(t, opening, end) else { return vec![] };
    let locals = scalar_locals(&t[opening..end]);
    let barriers: Vec<&Text> = locals.iter().filter(|v| **v != param && dead_at(t, first, end, v)).take(LOCALS).collect();
    let mut out: Vec<(Text, Text)> = vec![];
    let mut seen: Vec<Text> = vec![source.to_vec()];
    let mut push = |cand: Text, out: &mut Vec<(Text, Text)>| {
        if !seen.contains(&cand) {
            seen.push(cand.clone());
            out.push((cs(FAMILY), cand));
        }
    };
    let line: String = t[first..end].iter().take_while(|&&c| c != '\n').collect();
    let copy = re(&format!(r"^([A-Za-z_]\w*)\s*=\s*{}\s*;", text(&param)));
    if let Some(m) = copy.match_at(&cs(&line), 0) {
        // The body already opens with `L = P;`: only the barrier is missing.
        let local: Text = cs(&line)[m[2].unwrap()..m[3].unwrap()].to_vec();
        for v in &barriers {
            if **v == local {
                continue;
            }
            let mut ins = v.to_vec();
            ins.extend(cs(" = 0;\n"));
            ins.extend_from_slice(&indent);
            push(splice(source, &mut vec![(first, first, ins)]), &mut out);
        }
        return out;
    }
    let late: Text = cs(&format!("{}_late", text(&param)));
    if !occurrences(t, opening, end, &late).is_empty() {
        return out;
    }
    let lines = lines_with(t, first, end, &param);
    if lines.len() < 2 {
        return out;
    }
    // The late reads begin at one of the parameter's last statements (never its first: that would move them all).
    for &split in lines.iter().skip(1).rev().take(SPLITS) {
        let uses: Vec<usize> = occurrences(t, split, end, &param);
        if occurrences(t, first, end, &param).iter().any(|&o| assigned_at(t, o + param.len(), end)) {
            return out; // the parameter is written somewhere: a copy would not hold the same value
        }
        for barrier in std::iter::once(None).chain(barriers.iter().map(|v| Some(*v))) {
            let mut head: Text = vec![];
            if let Some(v) = barrier {
                head.extend_from_slice(v);
                head.extend(cs(" = 0;\n"));
                head.extend_from_slice(&indent);
            }
            head.extend_from_slice(&late);
            head.extend(cs(" = "));
            head.extend_from_slice(&param);
            head.extend(cs(";\n"));
            head.extend_from_slice(&indent);
            let mut decl: Text = cs("\n");
            decl.extend_from_slice(&indent);
            decl.extend_from_slice(&ty);
            decl.push(' ');
            decl.extend_from_slice(&late);
            decl.push(';');
            let mut edits: Vec<(usize, usize, Text)> = vec![(opening + 1, opening + 1, decl), (first, first, head)];
            for &u in &uses {
                edits.push((u, u + param.len(), late.clone()));
            }
            push(splice(source, &mut edits), &mut out);
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "entry_copy_cse_barrier.variants" => {
            let v = variants(&text_of(a[0]), &text_of(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

fn text_of(s: &str) -> Text {
    super::fmt::text(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SPLIT: &str = "extern void *gfxCursor;\nvoid f(s32 arg0, s32 arg3)\n{\n  s32 var_a2;\n  s32 *p;\n  p = gfxCursor;\n  p[0] = (arg3 + 0x28) * 4;\n  p[1] = arg3 * 4;\n  var_a2 = arg0;\n  if (((s16) arg3) < 0)\n  {\n    p[1] = (arg3 << 0x12) | var_a2;\n  }\n}\n";

    #[test]
    fn late_reads_take_a_copy_behind_a_dead_barrier() {
        let out = variants(&cs(SPLIT), &cs("f"));
        let texts: Vec<String> = out.iter().map(|(_, t)| text(t)).collect();
        // The whole combination as one child: the barrier, the copy, the early reads untouched, the late ones copied.
        assert!(texts.iter().any(|t| t.contains("  s32 arg3_late;")
            && t.contains("  var_a2 = 0;\n  arg3_late = arg3;\n  p = gfxCursor;")
            && t.contains("p[1] = arg3 * 4;")
            && t.contains("if (((s16) arg3_late) < 0)")
            && t.contains("p[1] = (arg3_late << 0x12) | var_a2;")));
        // And the copy alone, for a compiler without the swap.
        assert!(texts.iter().any(|t| t.contains("{\n  s32 arg3_late;") && t.contains("  s32 *p;\n  arg3_late = arg3;\n  p = gfxCursor;")));
        assert!(out.iter().all(|(f, _)| text(f) == FAMILY));
    }

    #[test]
    fn an_existing_entry_copy_gets_only_the_barrier() {
        let src = "void f(s32 arg0, s32 arg3)\n{\n  s32 var_a2;\n  s32 yCopy;\n  yCopy = arg3;\n  var_a2 = arg0 + arg3;\n  g(yCopy, var_a2);\n}\n";
        let out = variants(&cs(src), &cs("f"));
        assert_eq!(out.len(), 1);
        assert!(text(&out[0].1).contains("  var_a2 = 0;\n  yCopy = arg3;\n"));
    }

    #[test]
    fn no_barrier_from_a_live_local_and_nothing_for_pointers() {
        let src = "void f(s32 a, s32 b)\n{\n  s32 v;\n  s32 c;\n  c = b;\n  v += a;\n  g(c, v);\n}\n";
        assert!(variants(&cs(src), &cs("f")).is_empty());
        let ptr = "void f(s32 a, s32 *b)\n{\n  s32 v;\n  s32 c;\n  c = b[0];\n  v = a;\n  g(b[1], v);\n}\n";
        assert!(variants(&cs(ptr), &cs("f")).is_empty());
    }
}
