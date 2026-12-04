//! Four rewrites from an asset loader (SN64 GCC 2.8.1, a 1006-instruction function that loads a named texture, its
//! palette and its mask by DMA; 2835 -> 1770 with these four, each measured alone on the saved best):
//!
//! - `global_rmw_fence`: `G += x;` (a global read-modify-write) in `do { } while (0);`. The one-shot loop's notes end
//!   the first cse pass's path there and keep the first scheduler from hoisting the next statement's stack load above
//!   the store (2835 -> 2545: `lw 0x142c($sp)` stayed after `sw D_8006DFFC`).
//! - `do_while_pre_increment`: `.. ++i; p += k; } while (i < n);` as `.. p += k; } while (++i < n);`: the counter's
//!   add is then emitted with the compare, after the bound's reload, as the target schedules it (2545 -> 2485).
//! - `arm_scratch_split`: a pointer local set to `A` before an `if` whose arm reuses it as an integer (a DMA size,
//!   `p = (u8 *) (size); f((s32) p)`) and sets it back to `A` at the arm's end. The arm's value is written in a local
//!   of its own and the pointer set once, after the `if`: two pseudos, each short-lived, take the saved registers in the
//!   target's order (2485 -> 2050).
//! - `dead_local_call_result`: `t = f(..);` stored in a local of the same type as one whose last use is above the
//!   call (`void *e = find(..); .. e->x ..; .. t = find(..)`): the later result written in the earlier local, so one
//!   pseudo (one saved register) carries both, as the target's (2050 -> 1770).
use super::RustRepairMeta;

const FENCE: &str = "global_rmw_fence";
const PREINC: &str = "do_while_pre_increment";
const SPLIT: &str = "arm_scratch_split";
const REUSE: &str = "dead_local_call_result";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "arm_scratch_repairs",
    families: &[FENCE, PREINC, SPLIT, REUSE],
    needs: &["source", "name"],
    order: 173,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn ident_at(s: &str) -> Option<&str> {
    let first = s.chars().next()?;
    if !(first.is_ascii_alphabetic() || first == '_') {
        return None;
    }
    let end = s.char_indices().find(|(_, c)| !is_ident(*c)).map(|(i, _)| i).unwrap_or(s.len());
    Some(&s[..end])
}

fn word_hits(s: &str, word: &str) -> Vec<usize> {
    let bytes = s.as_bytes();
    let mut out = vec![];
    let mut from = 0;
    while let Some(i) = s[from..].find(word) {
        let at = from + i;
        let before = at == 0 || !is_ident(bytes[at - 1] as char);
        let after = at + word.len() >= s.len() || !is_ident(bytes[at + word.len()] as char);
        if before && after {
            out.push(at);
        }
        from = at + word.len();
    }
    out
}

fn has_word(s: &str, word: &str) -> bool {
    !word_hits(s, word).is_empty()
}

fn replace_word(s: &str, word: &str, with: &str) -> String {
    let mut out = s.to_string();
    for at in word_hits(s, word).into_iter().rev() {
        out.replace_range(at..at + word.len(), with);
    }
    out
}

fn indent_of(line: &str) -> String {
    line.chars().take_while(|c| c.is_whitespace()).collect()
}

fn join(lines: &[String], trailing: bool) -> Text {
    let mut out = lines.join("\n");
    if trailing {
        out.push('\n');
    }
    out.chars().collect()
}

/// The function's body as line indices: the line after its opening `{` and the line of its closing `}`.
fn body(lines: &[String], name: &str) -> Option<(usize, usize)> {
    for (i, line) in lines.iter().enumerate() {
        if line.starts_with(' ') || line.starts_with('\t') || line.starts_with('#') || line.trim_end().ends_with(';') {
            continue;
        }
        let Some(at) = word_hits(line, name).into_iter().next() else { continue };
        if !line[at + name.len()..].trim_start().starts_with('(') {
            continue;
        }
        let open = (i..lines.len().min(i + 4)).find(|&j| lines[j].trim_end().ends_with('{'))?;
        let close = (open + 1..lines.len()).find(|&j| lines[j].starts_with('}'))?;
        return Some((open + 1, close));
    }
    None
}

/// The lines `start..` up to the `}` that closes a block opened on line `start - 1` (by indentation).
fn block_end(lines: &[String], open_line: usize) -> Option<usize> {
    let indent = indent_of(&lines[open_line]);
    (open_line + 1..lines.len()).find(|&j| lines[j].trim_end() == format!("{indent}}}") || (lines[j].starts_with(&format!("{indent}}}")) && indent_of(&lines[j]) == indent))
}

/// `NAME` of every file-scope `extern` object.
fn externs(lines: &[String]) -> Vec<String> {
    let mut out = vec![];
    for line in lines {
        let t = line.trim();
        if !line.starts_with("extern") || t.contains('(') || !t.ends_with(';') {
            continue;
        }
        for part in t.trim_end_matches(';').split(',') {
            let part = part.split('[').next().unwrap().trim();
            let name: String = part.chars().rev().take_while(|c| is_ident(*c)).collect::<Vec<_>>().into_iter().rev().collect();
            if !name.is_empty() {
                out.push(name);
            }
        }
    }
    out
}

fn fence_variants(lines: &[String], range: (usize, usize), trailing: bool) -> Vec<(Text, Text)> {
    let globals = externs(lines);
    let mut out = vec![];
    for k in range.0..range.1 {
        let t = lines[k].trim();
        let Some(g) = ident_at(t) else { continue };
        let rest = t[g.len()..].trim_start();
        let op = ["+=", "-=", "|=", "&=", "^=", "<<=", ">>="].iter().find(|o| rest.starts_with(**o));
        if op.is_none() || !t.ends_with(';') || !globals.iter().any(|x| x == g) {
            continue;
        }
        if k > 0 && lines[k - 1].trim_end().ends_with("do {") {
            continue;
        }
        let mut child = lines.to_vec();
        child[k] = format!("{}do {{ {} }} while (0);", indent_of(&lines[k]), t);
        out.push((FENCE.chars().collect(), join(&child, trailing)));
        if out.len() >= 12 {
            break;
        }
    }
    out
}

fn preinc_variants(lines: &[String], range: (usize, usize), trailing: bool) -> Vec<(Text, Text)> {
    let mut out = vec![];
    for k in range.0..range.1 {
        let t = lines[k].trim();
        let Some(rest) = t.strip_prefix("} while (") else { continue };
        let Some(cond) = rest.strip_suffix(");") else { continue };
        let Some(i) = ident_at(cond) else { continue };
        let tail = cond[i.len()..].trim_start();
        if !(tail.starts_with('<') || tail.starts_with('>') || tail.starts_with("!=")) {
            continue;
        }
        // the increment, then statements that don't name the counter, then this line
        let mut j = k;
        let mut found = None;
        while j > range.0 {
            j -= 1;
            let s = lines[j].trim();
            if s == format!("++{i};") || s == format!("{i}++;") {
                found = Some(j);
                break;
            }
            if has_word(s, i) || s.contains('{') || s.contains('}') || !s.ends_with(';') {
                break;
            }
        }
        let Some(inc) = found else { continue };
        let mut child = lines.to_vec();
        child[k] = format!("{}}} while (++{});", indent_of(&lines[k]), cond);
        child.remove(inc);
        out.push((PREINC.chars().collect(), join(&child, trailing)));
    }
    out
}

/// `P = EXPR;`: `(P, EXPR)`.
fn assignment(line: &str) -> Option<(String, String)> {
    let t = line.trim().strip_suffix(';')?;
    let p = ident_at(t)?;
    let rest = t[p.len()..].trim_start().strip_prefix('=')?;
    if rest.starts_with('=') {
        return None;
    }
    Some((p.to_string(), rest.trim().to_string()))
}

/// `(T *) (E)` or `(T *) E`: `E` without the pointer cast.
fn uncast(expr: &str) -> String {
    let e = expr.trim();
    if e.starts_with('(') {
        if let Some(close) = e.find(')') {
            let cast = &e[1..close];
            if cast.contains('*') && cast.chars().all(|c| is_ident(c) || c == '*' || c == ' ') {
                return e[close + 1..].trim().to_string();
            }
        }
    }
    e.to_string()
}

fn fresh_name(source: &str) -> String {
    for n in ["size", "count", "scratch", "value"] {
        if !has_word(source, n) {
            return n.to_string();
        }
    }
    "arm_scratch".to_string()
}

fn split_variants(lines: &[String], range: (usize, usize), source: &str, trailing: bool) -> Vec<(Text, Text)> {
    let mut out = vec![];
    for k in range.0..range.1 {
        let Some((p, addr)) = assignment(&lines[k]) else { continue };
        let next = (k + 1..range.1).find(|&j| !lines[j].trim().is_empty() && !lines[j].trim_start().starts_with('#'));
        let Some(head) = next else { continue };
        if !(lines[head].trim_start().starts_with("if (") && lines[head].trim_end().ends_with('{')) {
            continue;
        }
        let Some(end) = block_end(lines, head) else { continue };
        if lines[end].trim() != "}" {
            continue; // an else follows
        }
        // the arm's last statement sets the pointer back
        let last = (head + 1..end).rev().find(|&j| !lines[j].trim().is_empty())
            .filter(|&j| assignment(&lines[j]).map(|(q, e)| q == p && e == addr).unwrap_or(false));
        let Some(reset) = last else { continue };
        let name = fresh_name(source);
        let mut child = lines.to_vec();
        let mut ok = true;
        let mut set = false;
        for j in head + 1..reset {
            let line = &lines[j];
            if !has_word(line, &p) {
                continue;
            }
            if let Some((q, e)) = assignment(line) {
                if q == p {
                    child[j] = format!("{}{} = {};", indent_of(line), name, uncast(&e));
                    set = true;
                    continue;
                }
            }
            let mut replaced = line.clone();
            for cast in ["(s32) ", "(u32) ", "(s32)", "(u32)"] {
                replaced = replaced.replace(&format!("{cast}{p}"), &name);
            }
            if has_word(&replaced, &p) {
                ok = false;
                break;
            }
            child[j] = replaced;
        }
        if !ok || !set {
            continue;
        }
        let indent = indent_of(&lines[k]);
        child[end] = format!("{}\n{indent}{p} = {addr};", lines[end]);
        child.remove(reset);
        child.remove(k);
        // the scratch local first, or just after the pointer's declaration (the pseudos' order)
        let after_pointer = (range.0..k).find(|&j| {
            let t = lines[j].trim();
            t.ends_with(';') && !t.contains('=') && !t.contains('(') && t.trim_end_matches(';').trim_end().ends_with(&p)
                && has_word(t, &p)
        });
        for at in [Some(range.0), after_pointer.map(|j| j + 1)].into_iter().flatten() {
            let mut placed = child.clone();
            placed.insert(at, format!("    u32 {name};"));
            let text: Vec<String> = placed.join("\n").split('\n').map(str::to_string).collect();
            let text = join(&text, trailing);
            if !out.iter().any(|(_, t): &(Text, Text)| *t == text) {
                out.push((SPLIT.chars().collect(), text));
            }
        }
    }
    out
}

/// `T NAME;` declarations at the top of the body: `(line, type, name)`.
fn declarations(lines: &[String], range: (usize, usize)) -> Vec<(usize, String, String)> {
    let mut out = vec![];
    for k in range.0..range.1 {
        let t = lines[k].trim();
        if !t.ends_with(';') || t.contains('=') || t.contains('(') || t.contains(',') || t.contains('[') {
            continue;
        }
        let t = t.trim_end_matches(';').trim();
        let name: String = t.chars().rev().take_while(|c| is_ident(*c)).collect::<Vec<_>>().into_iter().rev().collect();
        let ty = t[..t.len() - name.len()].trim().to_string();
        if name.is_empty() || ty.is_empty() || ty.starts_with("return") || ty.starts_with("goto") {
            continue;
        }
        out.push((k, ty, name));
    }
    out
}

fn reuse_variants(lines: &[String], range: (usize, usize), trailing: bool) -> Vec<(Text, Text)> {
    let decls = declarations(lines, range);
    let mut out = vec![];
    for k in range.0..range.1 {
        let Some((t, e)) = assignment(&lines[k]) else { continue };
        let Some(call) = ident_at(&e) else { continue };
        if !e[call.len()..].trim_start().starts_with('(') {
            continue;
        }
        let Some((_, ty, _)) = decls.iter().find(|(_, _, n)| *n == t) else { continue };
        // `t` is not used above this line
        if (range.0..k).any(|j| decls.iter().all(|(d, _, _)| *d != j) && has_word(&lines[j], &t)) {
            continue;
        }
        // locals of the same type whose every use is above the call; those set from the same callee first
        let mut candidates: Vec<(bool, &String)> = vec![];
        for (_, ty2, v) in &decls {
            if v == &t || ty2 != ty {
                continue;
            }
            let uses: Vec<usize> = (range.0..range.1).filter(|&j| decls.iter().all(|(d, _, _)| *d != j) && has_word(&lines[j], v)).collect();
            if uses.is_empty() || uses.iter().any(|&j| j >= k) {
                continue;
            }
            let same = uses.iter().any(|&j| assignment(&lines[j]).map(|(q, e2)| q == *v && ident_at(&e2) == Some(call)).unwrap_or(false));
            candidates.push((same, v));
        }
        candidates.sort_by_key(|(same, _)| !*same);
        for (_, v) in candidates.into_iter().take(3) {
            let mut child = lines.to_vec();
            for j in k..range.1 {
                child[j] = replace_word(&child[j], &t, v);
            }
            out.push((REUSE.chars().collect(), join(&child, trailing)));
            if out.len() >= 24 {
                return out;
            }
        }
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let source: String = source.iter().collect();
    let name: String = name.iter().collect();
    let lines: Vec<String> = source.lines().map(str::to_string).collect();
    let trailing = source.ends_with('\n');
    let Some(range) = body(&lines, &name) else { return vec![] };
    let mut output = fence_variants(&lines, range, trailing);
    output.extend(preinc_variants(&lines, range, trailing));
    output.extend(split_variants(&lines, range, &source, trailing));
    output.extend(reuse_variants(&lines, range, trailing));
    output
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "arm_scratch_repairs.variants" if args.len() == 2 => {
            let children = variants(&text(args[0]), &text(args[1]));
            Some(list(&children, |(family, child)| tuple(&[s(family), s(child)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(source: &str, family: &str) -> Vec<String> {
        let chars: Vec<char> = source.chars().collect();
        let name: Vec<char> = "f".chars().collect();
        variants(&chars, &name).into_iter().filter(|(f, _)| f.iter().collect::<String>() == family).map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn fence_global_rmw() {
        let src = "extern s32 D_1;\nvoid f(s32 a) {\n    s32 x;\n    g(a);\n    D_1 += a;\n    x += a;\n    if (y) {\n    }\n}\n";
        let out = run(src, FENCE);
        assert_eq!(out, vec!["extern s32 D_1;\nvoid f(s32 a) {\n    s32 x;\n    g(a);\n    do { D_1 += a; } while (0);\n    x += a;\n    if (y) {\n    }\n}\n"]);
    }

    #[test]
    fn pre_increment_into_condition() {
        let src = "void f(void) {\n    s32 i;\n    do {\n        if (g(p) == 0) {\n            break;\n        }\n        ++i;\n        p += 0x18;\n    } while (i < n);\n}\n";
        let out = run(src, PREINC);
        assert_eq!(out, vec!["void f(void) {\n    s32 i;\n    do {\n        if (g(p) == 0) {\n            break;\n        }\n        p += 0x18;\n    } while (++i < n);\n}\n"]);
    }

    #[test]
    fn pre_increment_keeps_counter_uses() {
        let src = "void f(void) {\n    s32 i;\n    do {\n        ++i;\n        p[i] = 0;\n    } while (i < n);\n}\n";
        assert!(run(src, PREINC).is_empty());
    }

    #[test]
    fn split_arm_scratch() {
        let src = "void f(void) {\n    u8 *p;\n    p = &buf;\n    if (D_1 == 0) {\n        g(4);\n        p = (u8 *) ((n * 0x28) >> 4);\n        h(t, (s32) p);\n        p = &buf;\n    }\n    strcpy(p, a);\n}\n";
        let out = run(src, SPLIT);
        assert_eq!(out.len(), 2);
        assert!(out[1].starts_with("void f(void) {\n    u8 *p;\n    u32 size;\n    if"));
        assert_eq!(out[..1], vec!["void f(void) {\n    u32 size;\n    u8 *p;\n    if (D_1 == 0) {\n        g(4);\n        size = ((n * 0x28) >> 4);\n        h(t, size);\n    }\n    p = &buf;\n    strcpy(p, a);\n}\n".to_string()]);
    }

    #[test]
    fn reuse_dead_local_for_call_result() {
        let src = "void f(void) {\n    void *e;\n    void *t;\n    e = find(a);\n    g(e);\n    t = find(b);\n    if (t == NULL) {\n        h(t);\n    }\n}\n";
        let out = run(src, REUSE);
        assert_eq!(out, vec!["void f(void) {\n    void *e;\n    void *t;\n    e = find(a);\n    g(e);\n    e = find(b);\n    if (e == NULL) {\n        h(e);\n    }\n}\n"]);
    }
}
