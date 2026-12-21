//! Rust-only repair: a display-list command written through its pointer's own offsets, then the pointer passed on past
//! it, written as the game's cursor step: the command through a copy, the pointer advanced first.
//!
//! ```text
//! *(s32 *)((s8 *)arg0 + 0) = 0xDA380003;          cmd = (s8 *)arg0;
//! *(s32 **)((s8 *)arg0 + 4) = m;              ->  arg0 = (s8 *)arg0 + 8;
//! next((s32 *)((s8 *)arg0 + 8), arg1);            *(s32 *)((s8 *)cmd + 0) = 0xDA380003;
//!                                                 *(s32 **)((s8 *)cmd + 4) = m;
//!                                                 next((s32 *)((s8 *)arg0), arg1);
//! ```
//!
//! m2c folds `Gfx *g = gfx++; g->w0 = ..; g->w1 = ..; next(gfx, ..)` (a gSPMatrix on a parameter cursor) into offsets
//! from the parameter, so the copy is gone. The compiler keeps it: IDO 5.3 -O2 copies the reloaded parameter into a
//! second register for the stores (`lw $a0, 0x20($sp); move $v0, $a0; sw .., 4($v0); sw .., 0($v0)`) and steps the
//! parameter itself (`addiu $a0, $a0, 8` in the call's delay slot), which also moves every other value of the block
//! one register over. A 34-instruction IDO 5.3 -O2 -mips3 matrix loader (N64) was 150 after 67 attempts by eight
//! agents with every spelling of the stores and the flag; this family's child is byte-identical.
//!
//! A run of consecutive top-level stores through a pointer `P` at constant byte offsets (`*(T *)((s8 *)P + K) = ..` or
//! `M2C_FIELD(P, T, K) = ..`) qualifies when every later mention of `P` is an offset at least as large as the run's
//! (the smallest of them is the command's size), so advancing `P` and subtracting that size keeps the program the same.
//! A run inside a block, under an unbraced `if`/loop, or that a later `goto` can reach again is left alone, as is a
//! pointer whose address is taken. Proposals; the byte judge decides.
use super::csource::{blank, find, find_char};
use super::pattern_repairs::{finditer, group, re, re_m, span};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "command_cursor_post_step",
    families: &["command_cursor_post_step"],
    needs: &["source", "name"],
    order: 94,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;
const FAMILY: &str = "command_cursor_post_step";
const LIMIT: usize = 8;
const BYTE: &str = r"\(\s*(?:s8|u8|char|signed\s+char|unsigned\s+char)\s*\*\s*\)\s*";
const NUM: &str = r"(0[xX][0-9a-fA-F]+|\d+)";

fn number(t: &[char]) -> Option<i64> {
    let s: String = t.iter().collect();
    if let Some(h) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        i64::from_str_radix(h, 16).ok()
    } else {
        s.parse().ok()
    }
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Positions of `word` as a whole identifier in `t[a..b]`.
fn mentions(t: &[char], word: &[char], a: usize, b: usize) -> Vec<usize> {
    let mut out = vec![];
    let n = word.len();
    let mut i = a;
    while i + n <= b {
        if &t[i..i + n] == word && (i == 0 || !is_word(t[i - 1])) && (i + n >= t.len() || !is_word(t[i + n])) {
            out.push(i);
            i += n;
        } else {
            i += 1;
        }
    }
    out
}

/// The matching close for the open bracket at `at` in blanked text.
fn closing(t: &[char], at: usize, open: char, close: char) -> Option<usize> {
    let mut depth = 0i32;
    for (i, &c) in t.iter().enumerate().skip(at) {
        if c == open {
            depth += 1;
        } else if c == close {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

#[derive(Clone, Copy)]
enum Item {
    Stmt(usize, usize),
    Break,
}

/// The function body's items at its own level: statements (first non-space char, end after `;`) and block edges.
fn items(clean: &[char], open: usize, close: usize) -> Vec<Item> {
    let mut out = vec![];
    let (mut braces, mut parens) = (0i32, 0i32);
    let mut start: Option<usize> = None;
    for i in open + 1..close {
        let c = clean[i];
        match c {
            '(' => parens += 1,
            ')' => parens -= 1,
            '{' | '}' => {
                braces += if c == '{' { 1 } else { -1 };
                out.push(Item::Break);
                start = None;
                continue;
            }
            _ => {}
        }
        if braces == 0 && parens == 0 && c == ':' && clean.get(i + 1) != Some(&':') && i > 0 && clean[i - 1] != ':' {
            // A label or a case ends here: the statement starts after it.
            if let Some(s) = start {
                let head: String = clean[s..i].iter().collect();
                let head = head.trim();
                if head.starts_with("case") || head == "default" || (!head.is_empty() && head.chars().all(is_word)) {
                    start = None;
                    continue;
                }
            }
        }
        if braces == 0 && parens == 0 && c == ';' {
            if let Some(s) = start {
                out.push(Item::Stmt(s, i + 1));
            }
            start = None;
            continue;
        }
        if start.is_none() && !c.is_whitespace() {
            start = Some(i);
        }
        if braces != 0 {
            start = None;
        }
    }
    out
}

/// Pointer parameters and locals: (name, declared as a byte or void pointer).
fn pointers(clean: &[char], name_end: usize, open: usize, close: usize) -> Vec<(Text, bool)> {
    let mut out: Vec<(Text, bool)> = vec![];
    let byte_like = |ty: &[char]| {
        let s: String = ty.iter().filter(|c| !c.is_whitespace() && **c != '*').collect();
        matches!(s.as_str(), "void" | "s8" | "u8" | "char" | "signedchar" | "unsignedchar")
    };
    let lp = find_char(&clean[..open], '(', name_end);
    if lp >= 0 {
        if let Some(rp) = closing(clean, lp as usize, '(', ')') {
            let params = &clean[lp as usize + 1..rp];
            for p in params.split(|c| *c == ',') {
                let p: Text = p.iter().copied().collect();
                let trimmed: String = p.iter().collect::<String>().trim().to_string();
                if !trimmed.contains('*') || trimmed.contains('(') || trimmed.contains('[') {
                    continue;
                }
                let t: Text = trimmed.chars().collect();
                let mut e = t.len();
                while e > 0 && is_word(t[e - 1]) {
                    e -= 1;
                }
                if e == t.len() {
                    continue;
                }
                let star = t[..e].iter().filter(|c| **c == '*').count();
                out.push((t[e..].to_vec(), star == 1 && byte_like(&t[..e])));
            }
        }
    }
    let decl = re_m(r"^[ \t]*((?:[A-Za-z_]\w*[ \t]+)*[A-Za-z_]\w*)[ \t]*(\*+)[ \t]*([A-Za-z_]\w*)[ \t]*;");
    for m in finditer(&decl, clean, open + 1, close) {
        let ty = group(clean, &m, 1);
        let s: String = ty.iter().collect();
        if s.split_whitespace().any(|w| w == "return" || w == "goto") {
            continue;
        }
        let one = group(clean, &m, 2).len() == 1;
        out.push((group(clean, &m, 3).to_vec(), one && byte_like(ty)));
    }
    out
}

/// A store through `p` at a constant byte offset as the whole of a statement's left side: (offset, span of `p`).
fn store(clean: &[char], s: usize, e: usize, p: &[char]) -> Option<(i64, usize)> {
    let pn: String = p.iter().collect();
    let a = re(&format!(r"\*\s*\([^()=;]*\*\s*\)\s*\(\s*{BYTE}({pn})\s*(?:\+\s*{NUM}\s*)?\)\s*=(?!=)"));
    let b = re(&format!(r"M2C_FIELD\(\s*({pn})\s*,\s*[^,()]+?\s*,\s*{NUM}\s*\)\s*=(?!=)"));
    for pat in [&a, &b] {
        if let Some(m) = pat.search(&clean[..e], s) {
            if m[0] != Some(s) {
                continue;
            }
            let k = if m[4].is_some() { number(group(clean, &m, 2))? } else { 0 };
            let (ps, _) = span(&m, 1);
            let rhs_start = m[1].unwrap();
            if !mentions(clean, p, rhs_start, e).is_empty() {
                return None;
            }
            return Some((k, ps));
        }
    }
    None
}

/// Every mention of `p` in `clean[a..b]` as an offset: (start of the number or None for a bare cast, its end, value,
/// whether it is an `M2C_FIELD`). None when any mention is something else.
/// Every later mention of `p`, as (start, end, offset, is a field's number, the number's start), or None when one is
/// not a constant byte offset. With `bare` (a byte pointer) a plain `p + K` is a byte offset too: m2c writes the call
/// after a `u8 *` parameter's command as `next(arg0 + 8)`.
fn offsets(clean: &[char], p: &[char], a: usize, b: usize, bare: bool) -> Option<Vec<(usize, usize, i64, bool, usize)>> {
    let pn: String = p.iter().collect();
    let a_pat = re(&format!(r"{BYTE}({pn})\b(\s*\+\s*{NUM})?"));
    let b_pat = re(&format!(r"M2C_FIELD\(\s*({pn})\s*,\s*[^,()]+?\s*,\s*{NUM}\s*\)"));
    let mut covered = vec![];
    let mut out = vec![];
    for m in finditer(&a_pat, clean, a, b) {
        let (ms, me) = span(&m, 0);
        // The cast must start an operand, and the number must be the whole addend.
        let mut j = ms;
        while j > 0 && clean[j - 1].is_whitespace() {
            j -= 1;
        }
        if j > 0 && !matches!(clean[j - 1], '(' | ',' | '=') {
            return None;
        }
        let mut k = me;
        while k < clean.len() && clean[k].is_whitespace() {
            k += 1;
        }
        if k < clean.len() && (matches!(clean[k], '*' | '/' | '%' | '[' | '(' | '.') || is_word(clean[k])) {
            return None;
        }
        let (ps, _) = span(&m, 1);
        covered.push(ps);
        if m[4].is_some() {
            let (ns, ne) = span(&m, 3);
            let (as_, _) = span(&m, 2);
            out.push((as_, ne, number(&clean[ns..ne])?, false, ns));
        } else {
            out.push((me, me, 0, false, me));
        }
    }
    for m in finditer(&b_pat, clean, a, b) {
        let (ps, _) = span(&m, 1);
        covered.push(ps);
        let (ns, ne) = span(&m, 2);
        out.push((ns, ne, number(&clean[ns..ne])?, true, ns));
    }
    let num = re(&format!(r"\s*\+\s*{NUM}"));
    for at in mentions(clean, p, a, b) {
        if covered.contains(&at) {
            continue;
        }
        if !bare {
            return None;
        }
        let mut j = at;
        while j > 0 && clean[j - 1].is_whitespace() {
            j -= 1;
        }
        if j > 0 && !matches!(clean[j - 1], '(' | ',' | '=') {
            return None;
        }
        let e = at + p.len();
        let m = num.match_at(clean, e)?;
        let (ns, ne) = span(&m, 1);
        let mut k = ne;
        while k < clean.len() && clean[k].is_whitespace() {
            k += 1;
        }
        if k < clean.len() && (matches!(clean[k], '*' | '/' | '%' | '[' | '(' | '.') || is_word(clean[k])) {
            return None;
        }
        out.push((e, ne, number(&clean[ns..ne])?, false, ns));
    }
    Some(out)
}

/// Whether `pn` is declared `void *` in the function's text: `p + K` on it is not byte arithmetic in C.
fn void_pointer(t: &[char], pn: &str) -> bool {
    re(&format!(r"\bvoid\s*\*\s*{pn}\b")).search(t, 0).is_some()
}

/// The end of the body's last leading declaration (after its `;`), None when it opens with a statement.
fn last_declaration(clean: &[char], list: &[Item]) -> Option<usize> {
    let decl = re(r"(?:(?:register|static|volatile|const|unsigned|signed|struct|union|enum)\s+)*[A-Za-z_]\w*(?:\s+|\s*\*+\s*)\**\s*[A-Za-z_]\w*\s*(?:\[[^\]]*\]\s*)*(?:=[^;]*)?;");
    let mut end = None;
    for item in list {
        let Item::Stmt(s, e) = *item else { break };
        let head: String = clean[s..e].iter().take_while(|c| is_word(**c)).collect();
        if matches!(head.as_str(), "return" | "goto" | "break" | "continue" | "case" | "default" | "if" | "while" | "for" | "do" | "switch") {
            break;
        }
        match decl.search(&clean[..e], s) {
            Some(m) if m[0] == Some(s) && m[1] == Some(e) => end = Some(e),
            _ => break,
        }
    }
    end
}

fn fresh(clean: &[char]) -> Text {
    for k in 0.. {
        let name = if k == 0 { cs("cmd") } else { cs(&format!("cmd{k}")) };
        if mentions(clean, &name, 0, clean.len()).is_empty() {
            return name;
        }
    }
    unreachable!()
}

fn spell(value: i64, like: &[char]) -> Text {
    if like.len() > 1 && (like[1] == 'x' || like[1] == 'X') {
        cs(&format!("0x{value:X}"))
    } else {
        cs(&value.to_string())
    }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    children(source, name, false)
}

/// The children, with `joined` the step written on the command's line and the run's stores on that one line
/// (`command_cursor_store_line`): IDO's as1 schedules by source line, so the step's line decides whether its `addiu`
/// fills the call's delay slot or goes ahead of the stores.
pub(crate) fn children(source: &[char], name: &[char], joined: bool) -> Vec<(Text, Text)> {
    let family = if joined { "command_cursor_store_line" } else { FAMILY };
    let Some((start, end)) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let end = end.min(clean.len());
    let o = find_char(&clean[..end], '{', start);
    if o < 0 {
        return vec![];
    }
    let open = o as usize;
    let Some(close) = closing(&clean, open, '{', '}') else { return vec![] };
    let name_end = start + mentions(&clean, name, start, open).first().map(|i| i - start + name.len()).unwrap_or(0);
    let body = &clean[open..close];
    let labels = finditer(&re_m(r"^[ \t]*([A-Za-z_]\w*)[ \t]*:(?!:)"), &clean, open, close);
    let gotos = finditer(&re(r"\bgoto\s+([A-Za-z_]\w*)"), &clean, open, close);
    let list = items(&clean, open, close);
    let cmd = fresh(&clean);
    let mut out = vec![];
    let mut seen: Vec<Text> = vec![];
    for (p, byte_like) in pointers(&clean, name_end, open, close) {
        if seen.contains(&p) {
            continue;
        }
        seen.push(p.clone());
        let pn: String = p.iter().collect();
        if re(&format!(r"(?&)\s*{pn}\b")).search(body, 0).is_some() {
            continue;
        }
        let mut i = 0;
        while i < list.len() {
            let mut run: Vec<(usize, usize, i64, usize)> = vec![];
            let mut j = i;
            while j < list.len() {
                match list[j] {
                    Item::Stmt(s, e) => match store(&clean, s, e, &p) {
                        Some((k, ps)) => run.push((s, e, k, ps)),
                        None => break,
                    },
                    Item::Break => break,
                }
                j += 1;
            }
            if run.is_empty() {
                i += 1;
                continue;
            }
            i = j;
            let (first, last) = (run[0].0, run[run.len() - 1].1);
            // Only a statement of the body itself: not the arm of an unbraced if/else or loop.
            let mut b = first;
            while b > open && clean[b - 1].is_whitespace() {
                b -= 1;
            }
            if !matches!(clean[b - 1], ';' | '{' | '}' | ':') {
                continue;
            }
            if gotos.iter().any(|g| {
                let (gs, _) = span(g, 0);
                gs > first && labels.iter().any(|l| group(&clean, l, 1) == group(&clean, g, 1) && span(l, 0).0 < last)
            }) {
                continue;
            }
            let bare = byte_like && !void_pointer(&clean[start..close], &pn);
            let Some(later) = offsets(&clean, &p, last, close, bare) else { continue };
            let Some(step) = later.iter().map(|x| x.2).min() else { continue };
            let top = run.iter().map(|x| x.2).max().unwrap();
            if step <= 0 || step % 4 != 0 || top >= step || run.iter().any(|x| x.2 < 0) {
                continue;
            }
            // Edits, applied last first.
            let mut edits: Vec<(usize, usize, Text)> = vec![];
            for &(ns, ne, value, field, num_start) in &later {
                let rest = value - step;
                if field {
                    edits.push((ns, ne, spell(rest, &source[num_start..ne])));
                } else if ns == ne {
                    continue;
                } else if rest == 0 {
                    edits.push((ns, ne, vec![]));
                } else {
                    let mut t = cs(" + ");
                    t.extend(spell(rest, &source[num_start..ne]));
                    edits.push((ns, ne, t));
                }
            }
            for &(_, _, _, ps) in &run {
                edits.push((ps, ps + p.len(), cmd.clone()));
            }
            let mut ls = first;
            while ls > 0 && source[ls - 1] != '\n' {
                ls -= 1;
            }
            let indent: Text = source[ls..first].iter().take_while(|c| **c == ' ' || **c == '\t').copied().collect();
            let indent = if indent.len() == first - ls { indent } else { cs("    ") };
            let mut head = cmd.clone();
            head.extend(cs(" = (s8 *)"));
            head.extend(&p);
            head.extend(cs(";\n"));
            head.extend(&indent);
            head.extend(&p);
            if byte_like {
                head.extend(cs(&format!(" = (s8 *){pn} + {step};\n")));
            } else {
                head.extend(cs(&format!(" = (void *)((s8 *){pn} + {step});\n")));
            }
            if joined {
                head.pop();
                head.push(' ');
                // The run's statements on one line, where only whitespace parts them.
                for w in run.windows(2) {
                    let (gs, ge) = (w[0].1, w[1].0);
                    if gs < ge && source[gs..ge].iter().all(|c| c.is_whitespace()) && source[gs..ge].contains(&'\n') {
                        edits.push((gs, ge, cs(" ")));
                    }
                }
            } else {
                head.extend(&indent);
            }
            edits.push((first, first, head));
            // The copy's declaration: after the body's own locals first (IDO gives frame homes in declaration
            // order even at -O2: declared first, the spilled index moved from 0x1C to 0x18), then before them.
            let mut decl = cs("\n    s8 *");
            decl.extend(&cmd);
            decl.push(';');
            let after = last_declaration(&clean, &list).unwrap_or(open + 1);
            let places = if after == open + 1 { vec![after] } else { vec![after, open + 1] };
            for at in places {
                let mut all = edits.clone();
                all.push((at, at, decl.clone()));
                all.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)));
                let mut child = source.to_vec();
                for (s, e, r) in all {
                    child.splice(s..e, r);
                }
                out.push((cs(family), child));
            }
            if out.len() >= LIMIT {
                return out;
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "command_cursor_post_step.variants" || a.len() < 2 {
        return None;
    }
    let v = variants(&text(a[0]), &text(a[1]));
    Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MATRIX: &str = "s32 func_800AD2FC(s32 *, void *, s32 *);\ns32 guMtxF2L(f32 *, s32);\n\nvoid func_800AD9AC(void *arg0, void *arg1, s32 *arg2, void *arg3) {\n    s32 var_v1;\n    var_v1 = 0;\n    if (*(s32 *)((s8 *)arg1 + 0x118) & 4) {\n        var_v1 = 1;\n    } else {\n        var_v1 = 0;\n    }\n    guMtxF2L(arg3, (s32)((s8 *)arg1 + (var_v1 << 6)));\n    *(s32 *)((s8 *)arg0 + 0) = 0xDA380003; *(s32 **)((s8 *)arg0 + 4) = (s8 *)arg1 + (var_v1 * 0x40);\n    func_800AD2FC((s32 *)((s8 *)arg0 + 8), arg1, arg2);\n}\n";

    fn children(src: &str, name: &str) -> Vec<String> {
        variants(&cs(src), &cs(name)).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn steps_the_parameter_past_the_command() {
        let found = children(MATRIX, "func_800AD9AC");
        assert_eq!(found.len(), 2, "{found:?}");
        let c = &found[0];
        assert!(c.contains("{\n    s32 var_v1;\n    s8 *cmd;\n    var_v1 = 0;"), "{c}");
        assert!(found[1].contains("{\n    s8 *cmd;\n    s32 var_v1;"), "{}", found[1]);
        assert!(c.contains("    cmd = (s8 *)arg0;\n    arg0 = (s8 *)arg0 + 8;\n    *(s32 *)((s8 *)cmd + 0) = 0xDA380003; *(s32 **)((s8 *)cmd + 4) = (s8 *)arg1 + (var_v1 * 0x40);\n"), "{c}");
        assert!(c.contains("func_800AD2FC((s32 *)((s8 *)arg0), arg1, arg2);"), "{c}");
        // arg1's offsets are reads, not a command run.
        assert!(c.contains("((s8 *)arg1 + 0x118)"));
    }

    #[test]
    fn typed_pointer_and_field_spelling() {
        let src = "void f(s32 *gfx, s32 n) {\n    M2C_FIELD(gfx, s32 *, 0) = 0xE7000000;\n    M2C_FIELD(gfx, s32 *, 4) = 0;\n    M2C_FIELD(gfx, s32 *, 8) = n;\n    g((s8 *)gfx + 0x10);\n}\n";
        let found = children(src, "f");
        assert_eq!(found.len(), 1, "{found:?}");
        let c = &found[0];
        assert!(c.contains("    cmd = (s8 *)gfx;\n    gfx = (void *)((s8 *)gfx + 16);\n    M2C_FIELD(cmd, s32 *, 0) = 0xE7000000;"), "{c}");
        assert!(c.contains("M2C_FIELD(cmd, s32 *, 8) = n;"), "{c}");
        assert!(c.contains("g((s8 *)gfx + 0x0);") || c.contains("g((s8 *)gfx);"), "{c}");
    }

    #[test]
    fn a_byte_pointer_passed_on_as_a_plain_sum() {
        // m2c's `u8 *` parameter: the call's argument is `arg0 + 8`, no cast.
        let src = "void next(void *);\nextern s32 D;\n\nvoid f(u8 *arg0) {\n    *(s32 *)((s8 *)arg0 + 0) = 0xDA380003;\n    *(s32 **)((s8 *)arg0 + 4) = &D;\n    next(arg0 + 8);\n}\n";
        let found = children(src, "f");
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].contains("    cmd = (s8 *)arg0;\n    arg0 = (s8 *)arg0 + 8;\n    *(s32 *)((s8 *)cmd + 0) = 0xDA380003;"), "{}", found[0]);
        assert!(found[0].contains("next(arg0);"), "{}", found[0]);
        // A `void *` is not byte arithmetic, and a plain sum that is scaled or read through is no offset.
        assert!(children(&src.replace("u8 *arg0", "void *arg0"), "f").is_empty());
        assert!(children(&src.replace("next(arg0 + 8)", "next(arg0 + 8 * n)"), "f").is_empty());
        assert!(children(&src.replace("next(arg0 + 8)", "next(arg0[8])"), "f").is_empty());
    }

    #[test]
    fn later_offsets_keep_their_distance() {
        let src = "void f(void *p) {\n    *(s32 *)((s8 *)p + 0) = 1;\n    *(s32 *)((s8 *)p + 4) = 2;\n    *(s32 *)((s8 *)p + 8) = 3;\n    *(s32 *)((s8 *)p + 0xC) = 4;\n}\n";
        // Four stores in one run with nothing after them: no step to take.
        assert!(children(src, "f").is_empty());
        let src2 = "void f(void *p) {\n    *(s32 *)((s8 *)p + 0) = 1;\n    *(s32 *)((s8 *)p + 4) = 2;\n    h();\n    *(s32 *)((s8 *)p + 8) = 3;\n    *(s32 *)((s8 *)p + 0xC) = 4;\n    k((s8 *)p + 0x10);\n}\n";
        let found = children(src2, "f");
        assert_eq!(found.len(), 2, "{found:?}");
        assert!(found[0].contains("p = (s8 *)p + 8;\n    *(s32 *)((s8 *)cmd + 0) = 1;"), "{}", found[0]);
        assert!(found[0].contains("*(s32 *)((s8 *)p) = 3;\n    *(s32 *)((s8 *)p + 0x4) = 4;\n    k((s8 *)p + 0x8);"), "{}", found[0]);
    }

    #[test]
    fn not_when_the_pointer_is_used_whole_or_the_run_is_nested() {
        let bare = MATRIX.replace("func_800AD2FC((s32 *)((s8 *)arg0 + 8), arg1, arg2);", "func_800AD2FC((s32 *)((s8 *)arg0 + 8), arg0, arg2);");
        assert!(children(&bare, "func_800AD9AC").is_empty());
        let nested = "void f(void *p, s32 c) {\n    if (c) {\n        *(s32 *)((s8 *)p + 0) = 1;\n        *(s32 *)((s8 *)p + 4) = 2;\n    }\n    k((s8 *)p + 8);\n}\n";
        assert!(children(nested, "f").is_empty());
        let unbraced = "void f(void *p, s32 c) {\n    if (c) *(s32 *)((s8 *)p + 0) = 1;\n    k((s8 *)p + 8);\n}\n";
        assert!(children(unbraced, "f").is_empty());
        let looped = "void f(void *p, s32 c) {\nloop:\n    *(s32 *)((s8 *)p + 0) = 1;\n    *(s32 *)((s8 *)p + 4) = 2;\n    k((s8 *)p + 8);\n    if (c) goto loop;\n}\n";
        assert!(children(looped, "f").is_empty());
        let scaled = "void f(void *p, s32 i) {\n    *(s32 *)((s8 *)p + 0) = 1;\n    k((s8 *)p + 8 * i);\n}\n";
        assert!(children(scaled, "f").is_empty());
        let addressed = "void f(void *p) {\n    *(s32 *)((s8 *)p + 0) = 1;\n    k((s8 *)p + 8);\n    m(&p);\n}\n";
        assert!(children(addressed, "f").is_empty());
    }

    #[test]
    fn dispatch_decodes_its_arguments() {
        use super::super::fmt::{list, s, tuple};
        // Arguments arrive as `text` decodes them: hex code points without the `s:` tag.
        let (src, name) = (s(&cs(MATRIX))[2..].to_string(), s(&cs("func_800AD9AC"))[2..].to_string());
        let got = dispatch("command_cursor_post_step.variants", &[&src, &name]).unwrap();
        let expect = variants(&cs(MATRIX), &cs("func_800AD9AC"));
        assert_eq!(expect.len(), 2);
        assert_eq!(got, list(&expect, |(f, t)| tuple(&[s(f), s(t)])));
        assert!(dispatch("other.variants", &[MATRIX, "func_800AD9AC"]).is_none());
    }
}
