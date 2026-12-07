//! cursor_call_result_local: a display-list command written on a post-incremented cursor whose word is read from a
//! call (`gSPDisplayList(gDlWritePtr++, ((Tex *) lookup(0x1E000130))->dl - 0x80000000);`), rewritten with the call
//! first, into a local (`entry = (Tex *) lookup(0x1E000130);`), and the command after it reading the local.
//!
//! In the macro form the cursor is loaded and advanced before the call (C evaluates the macro's `Gfx *_g = pkt;`
//! first), so the cursor lives across the call in a saved register and its store is scheduled with the previous
//! command's words. The game wrote the call first: the cursor is read after the call returns and the advance joins
//! the next commands' run. Found on a 697-instruction N64 iris/fade display-list builder (KMC GCC 2.7.2
//! `-G0 -mips3 -mgp32 -mfp32 -O2 -g`, four `getPendingFreeEntry` texture lists each followed by a
//! `gSPScisTextureRectangle`): 21965 -> 0 with all four calls hoisted at once. Children: every such call hoisted
//! (one local per pointer type, reused), then each one alone.

use super::csource::find;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "cursor_call_result_local",
    families: &["cursor_call_result_local"],
    needs: &["source", "name"],
    order: 158,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "cursor_call_result_local";
const LIMIT: usize = 6;
type S = Vec<char>;

fn ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// The index just past the `)` that closes the `(` at `open`, `None` when unbalanced.
fn close(t: &[char], open: usize) -> Option<usize> {
    let mut depth = 0i32;
    for (i, &c) in t.iter().enumerate().skip(open) {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i + 1);
                }
            }
            ';' | '{' | '}' => return None,
            _ => {}
        }
    }
    None
}

/// A hoistable call inside one command line: (start, end) of the `((T *) f(...))` group, the pointer type `T`, the
/// cast call text `(T *) f(...)`.
struct Hit {
    line: usize,
    start: usize,
    end: usize,
    ty: String,
    call: String,
}

/// `NAME(CURSOR++, ...)`: the offset just after `CURSOR++, ` when the line is a command on a post-incremented cursor.
fn command_args(line: &[char]) -> Option<usize> {
    let mut i = line.iter().take_while(|c| c.is_whitespace()).count();
    let n0 = i;
    while i < line.len() && ident(line[i]) {
        i += 1;
    }
    if i == n0 || line.get(i) != Some(&'(') {
        return None;
    }
    i += 1;
    let c0 = i;
    while i < line.len() && (ident(line[i]) || line[i] == '.' || line[i] == '>' || line[i] == '-') {
        i += 1;
    }
    if i == c0 || line.get(i..i + 3)? != ['+', '+', ','] {
        return None;
    }
    let s: String = line.iter().collect();
    if !s.trim_end().ends_with(");") {
        return None;
    }
    Some(i + 3)
}

fn hits(lines: &[S]) -> Vec<Hit> {
    let mut out = vec![];
    for (n, line) in lines.iter().enumerate() {
        let Some(args) = command_args(line) else { continue };
        let mut i = args;
        while i + 2 < line.len() {
            // `((T *) f(`
            if line[i] == '(' && line[i + 1] == '(' {
                let mut j = i + 2;
                let t0 = j;
                while j < line.len() && (ident(line[j]) || line[j] == ' ') {
                    j += 1;
                }
                let ty: String = line[t0..j].iter().collect::<String>().trim().to_string();
                if !ty.is_empty() && line.get(j..j + 2) == Some(&['*', ')']) {
                    let mut k = j + 2;
                    while line.get(k) == Some(&' ') {
                        k += 1;
                    }
                    let f0 = k;
                    while k < line.len() && ident(line[k]) {
                        k += 1;
                    }
                    if k > f0 && line.get(k) == Some(&'(') && !line[f0].is_ascii_digit() {
                        if let (Some(inner), Some(outer)) = (close(line, k), close(line, i)) {
                            if inner + 1 == outer {
                                let call: String = line[i + 1..outer - 1].iter().collect();
                                out.push(Hit { line: n, start: i, end: outer, ty, call });
                                i = outer;
                                continue;
                            }
                        }
                    }
                }
            }
            i += 1;
        }
    }
    out
}

fn split_lines(t: &[char]) -> Vec<S> {
    let mut out = vec![vec![]];
    for &c in t {
        out.last_mut().unwrap().push(c);
        if c == '\n' {
            out.push(vec![]);
        }
    }
    out
}

fn words(t: &[char]) -> std::collections::HashSet<String> {
    let mut out = std::collections::HashSet::new();
    let mut cur = String::new();
    for &c in t {
        if ident(c) {
            cur.push(c);
        } else if !cur.is_empty() {
            out.insert(std::mem::take(&mut cur));
        }
    }
    out.insert(cur);
    out
}

/// The source with `chosen` hits hoisted.
fn apply(source: &[char], open_line: usize, lines: &[S], chosen: &[&Hit]) -> S {
    let used = words(source);
    let mut names: Vec<(String, String)> = vec![];
    let mut name_for = |ty: &str| -> String {
        if let Some((_, n)) = names.iter().find(|(t, _)| t == ty) {
            return n.clone();
        }
        let mut name = "entry".to_string();
        let mut k = 2;
        while used.contains(&name) || names.iter().any(|(_, n)| *n == name) {
            name = format!("entry{k}");
            k += 1;
        }
        names.push((ty.to_string(), name.clone()));
        name
    };
    let mut new_lines: Vec<S> = lines.to_vec();
    let mut prefix: Vec<Vec<S>> = vec![vec![]; lines.len()];
    let mut by_line: Vec<&&Hit> = chosen.iter().collect();
    by_line.sort_by_key(|h| (h.line, std::cmp::Reverse(h.start)));
    for h in by_line {
        let name = name_for(&h.ty);
        let line = &new_lines[h.line];
        let indent: S = line.iter().take_while(|c| **c == ' ' || **c == '\t').copied().collect();
        let mut changed: S = line[..h.start].to_vec();
        changed.extend(cs(&name));
        changed.extend_from_slice(&line[h.end..]);
        new_lines[h.line] = changed;
        let mut pre = indent.clone();
        pre.extend(cs(&format!("{name} = {};\n", h.call)));
        prefix[h.line].insert(0, pre);
    }
    let first = &lines[open_line + 1];
    let indent: S = first.iter().take_while(|c| **c == ' ' || **c == '\t').copied().collect();
    let indent = if indent.is_empty() { cs("    ") } else { indent };
    let mut out: S = vec![];
    for (n, line) in new_lines.iter().enumerate() {
        for p in &prefix[n] {
            out.extend_from_slice(p);
        }
        out.extend_from_slice(line);
        if n == open_line {
            for (ty, name) in &names {
                out.extend_from_slice(&indent);
                out.extend(cs(&format!("{ty} *{name};\n")));
            }
        }
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(S, S)> {
    let Some((start, end)) = find(source, name) else { return vec![] };
    let Some(open) = (start..end.min(source.len())).find(|&i| source[i] == '{') else { return vec![] };
    let lines = split_lines(source);
    // Line numbers of the opening brace and the function's end.
    let mut pos = 0usize;
    let (mut open_line, mut end_line) = (None, lines.len());
    for (n, l) in lines.iter().enumerate() {
        if open_line.is_none() && pos + l.len() > open {
            open_line = Some(n);
        }
        if pos >= end {
            end_line = n;
            break;
        }
        pos += l.len();
    }
    let Some(open_line) = open_line else { return vec![] };
    if open_line + 1 >= lines.len() {
        return vec![];
    }
    let found: Vec<Hit> = hits(&lines).into_iter().filter(|h| h.line > open_line && h.line < end_line).collect();
    if found.is_empty() {
        return vec![];
    }
    let mut out: Vec<(S, S)> = vec![];
    let all: Vec<&Hit> = found.iter().collect();
    out.push((cs(FAMILY), apply(source, open_line, &lines, &all)));
    if found.len() > 1 {
        for h in &found {
            out.push((cs(FAMILY), apply(source, open_line, &lines, &[h])));
        }
    }
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "cursor_call_result_local.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "s32 f(void) {\n    s32 x;\n\n    x = 1;\n    gSPDisplayList(gDlWritePtr++, ((TexEntry *) getEntry(0x30))->dl - 0x80000000);\n    gDPPipeSync(gDlWritePtr++);\n    gSPDisplayList(gDlWritePtr++, ((TexEntry *) getEntry(0x31))->dl - 0x80000000);\n    return x;\n}\n";

    #[test]
    fn hoists_every_call_out_of_the_cursor_commands() {
        let res = variants(&cs(SRC), &cs("f"));
        assert_eq!(res.len(), 3);
        let t: String = res[0].1.iter().collect();
        assert!(t.contains("s32 f(void) {\n    TexEntry *entry;\n    s32 x;"), "{t}");
        assert!(t.contains("    entry = (TexEntry *) getEntry(0x30);\n    gSPDisplayList(gDlWritePtr++, entry->dl - 0x80000000);\n"), "{t}");
        assert!(t.contains("    entry = (TexEntry *) getEntry(0x31);\n    gSPDisplayList(gDlWritePtr++, entry->dl - 0x80000000);\n"), "{t}");
        let one: String = res[2].1.iter().collect();
        assert!(one.contains("gSPDisplayList(gDlWritePtr++, ((TexEntry *) getEntry(0x30))->dl - 0x80000000);"), "{one}");
        assert!(one.contains("entry = (TexEntry *) getEntry(0x31);"), "{one}");
    }

    #[test]
    fn avoids_a_name_in_use_and_leaves_plain_commands() {
        let src = "s32 f(void) {\n    s32 entry;\n    gRaw(p++, 1, ((T *) g(2))->w);\n    return entry;\n}\n";
        let res = variants(&cs(src), &cs("f"));
        assert_eq!(res.len(), 1);
        let t: String = res[0].1.iter().collect();
        assert!(t.contains("    T *entry2;\n    s32 entry;\n    entry2 = (T *) g(2);\n    gRaw(p++, 1, entry2->w);"), "{t}");
        let plain = "s32 f(void) {\n    gDPPipeSync(gDlWritePtr++);\n    gRaw(p++, g(1), 2);\n    return 0;\n}\n";
        assert!(variants(&cs(plain), &cs("f")).is_empty());
    }
}
