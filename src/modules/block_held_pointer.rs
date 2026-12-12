//! block_held_pointer.py: a scalar global the target reaches twice through one temporary register, written through a
//! pointer local in that block.
use super::csource::{blank, find};
use super::{cs, escape, rx};
use crate::pyre::{Regex, MULTILINE};
use crate::scan::py_isspace;

type Text = Vec<char>;
const LIMIT: usize = 8;
const WINDOW: usize = 12;
const ID: &str = r"[A-Za-z_]\w*";

fn re(p: &str, f: u32) -> Regex {
    rx(&[&cs(p)], f)
}
fn g(m: &[Option<usize>], k: usize) -> (usize, usize) {
    (m[2 * k].unwrap(), m[2 * k + 1].unwrap())
}
fn gt<'a>(t: &'a [char], m: &[Option<usize>], k: usize) -> &'a [char] {
    let (a, b) = g(m, k);
    &t[a..b]
}
fn sl(t: &[char], a: usize, b: usize) -> &[char] {
    let (a, b) = (a.min(t.len()), b.min(t.len()));
    if a >= b { &[] } else { &t[a..b] }
}
fn strip(t: &[char]) -> &[char] {
    let a = t.iter().position(|&c| !py_isspace(c)).unwrap_or(t.len());
    let b = t.iter().rposition(|&c| !py_isspace(c)).map_or(a, |i| i + 1);
    &t[a..b]
}
fn lstrip(t: &[char]) -> &[char] {
    &t[t.iter().position(|&c| !py_isspace(c)).unwrap_or(t.len())..]
}
fn s(t: &[char]) -> String {
    t.iter().collect()
}
fn starts(t: &[char], p: &str) -> bool {
    t.starts_with(&cs(p))
}

/// `_held_symbols(asm)`: symbols whose address goes into a temporary register used at offset 0 at least twice.
pub fn held_symbols(asm: &[char]) -> Vec<Text> {
    let address = re(&format!(r"lui\s+\$(\w+),\s*%hi\(({ID})\)\s*\n(?:[^\n]*?\*/)?\s*addiu\s+\$\1,\s*\$\1,\s*%lo\(\2\)"), 0);
    let mut found: Vec<Text> = vec![];
    for hit in address.find_all(asm) {
        let (register, symbol) = (gt(asm, &hit, 1), gt(asm, &hit, 2));
        if register[0] == 's' && register != &cs("sp")[..] {
            continue;
        }
        let r = s(register);
        let user = re(&format!(r"\b[ls][bhw]u?\s+\$\w+,\s*(?:0x0|0)?\(\${r}\)"), 0);
        let stop = re(&format!(r"\bjal\b|^\.|\b(?!s[bhw]\b)[a-z][\w.]*\s+\${r}\s*,"), 0);
        let mut uses = 0;
        let rest = &asm[hit[1].unwrap()..];
        for line in rest.split(|&c| c == '\n').skip(1).take(WINDOW) {
            if user.search(line, 0).is_some() {
                uses += 1;
            }
            let after = line.windows(2).rposition(|w| w == ['*', '/']).map_or(line, |i| &line[i + 2..]);
            if stop.search(strip(after), 0).is_some() {
                break;
            }
        }
        if uses >= 2 && !found.iter().any(|f| f == symbol) {
            found.push(symbol.to_vec());
        }
    }
    found
}

/// `_statements(clean, opening, closing)`: the `(start, end)` of each statement directly inside the block.
pub(super) fn statements(clean: &[char], opening: usize, closing: usize) -> Vec<(usize, usize)> {
    let (mut out, mut depth, mut parens, mut start) = (vec![], 0i64, 0i64, opening + 1);
    for position in opening + 1..closing {
        let c = clean[position];
        let rest = lstrip(sl(clean, position + 1, closing));
        if c == '(' || c == '[' {
            parens += 1;
        } else if c == ')' || c == ']' {
            parens -= 1;
        } else if c == '{' {
            depth += 1;
        } else if c == '}' {
            depth -= 1;
            if depth == 0 && !(starts(rest, "else") || starts(rest, "while") || starts(rest, ";")) {
                out.push((start, position + 1));
                start = position + 1;
            }
        } else if c == ';' && depth == 0 && parens == 0 && !starts(rest, "else") {
            out.push((start, position + 1));
            start = position + 1;
        }
    }
    out
}

pub(super) fn after_labels(clean: &[char], start: usize) -> usize {
    let tail = &clean[start.min(clean.len())..];
    let m = re(&format!(r"(?:\s*(?:case\b[^:;]*|default\s*|{ID}\s*):)*"), 0).match_at(tail, 0).unwrap();
    start + m[1].unwrap()
}

pub(super) fn innermost(clean: &[char], opening: usize, position: usize) -> Option<usize> {
    let mut stack = vec![];
    for index in opening..position {
        if clean[index] == '{' {
            stack.push(index);
        } else if clean[index] == '}' && !stack.is_empty() {
            stack.pop();
        }
    }
    stack.last().copied()
}

pub(super) fn closing_of(clean: &[char], opening: usize) -> Option<usize> {
    let mut depth = 0i64;
    for index in opening..clean.len() {
        depth += match clean[index] { '{' => 1, '}' => -1, _ => 0 };
        if depth == 0 {
            return Some(index);
        }
    }
    None
}

/// `runs(...)`: per block, the span from the first statement that names the symbol to the last; with `prefixes`,
/// also each shorter span that stops at an earlier such statement and still names the symbol twice (longest
/// first). The target may keep the address in its register for the first few statements only, then read the global
/// directly again (a countdown timer's updates held, the later `&& timer == 0` test read by name): the whole run
/// then overshoots, and only a prefix is the target's block.
fn runs(clean: &[char], opening: usize, symbol: &[char], prefixes: bool) -> Vec<(usize, usize)> {
    let sym = s(symbol);
    let mut blocks: Vec<(usize, Vec<usize>)> = vec![];
    for hit in re(&format!(r"(?<![\w.>]){sym}\b"), 0).find_all(&clean[opening..]) {
        let position = opening + hit[0].unwrap();
        if let Some(block) = innermost(clean, opening, position) {
            match blocks.iter_mut().find(|b| b.0 == block) {
                Some(b) => b.1.push(position),
                None => blocks.push((block, vec![position])),
            }
        }
    }
    let mut out = vec![];
    let bad = re(&format!(r"^\s*(?:{ID}\s+\**{ID}\s*(?:=|;|\[)|case\b|default\s*:|{ID}\s*:)"), MULTILINE);
    for (block, positions) in blocks {
        let Some(closing) = closing_of(clean, block) else { continue };
        let hit: Vec<(usize, usize)> = statements(clean, block, closing)
            .into_iter()
            .filter(|&(a, b)| positions.iter().any(|&p| a <= p && p < b))
            .map(|(a, b)| (after_labels(clean, a), b))
            .collect();
        if hit.is_empty() {
            continue;
        }
        let (start, end) = (hit[0].0, hit[hit.len() - 1].1);
        if bad.search(sl(clean, start, end), 0).is_some() {
            continue;
        }
        if !prefixes {
            out.push((start, end));
            continue;
        }
        for last in (0..hit.len() - 1).rev() {
            let stop = hit[last].1;
            let named = positions.iter().filter(|&&p| start <= p && p < stop).count();
            if named >= 2 {
                out.push((start, stop));
            }
        }
    }
    out
}

/// `address_taken(mid, symbol)`: whether the function takes the symbol's address (`&sym`), telling the unary `&`
/// from the second half of `&&` and from a bitwise and (`x & sym`): the character before a unary `&` is never an
/// operand's end or another `&`.
fn address_taken(mid: &[char], symbol: &[char]) -> bool {
    let sym = s(symbol);
    for hit in re(&format!(r"&\s*{sym}\b"), 0).find_all(mid) {
        let at = hit[0].unwrap();
        let before = mid[..at].iter().rev().find(|&&c| !py_isspace(c));
        match before {
            Some(&c) if c == '&' || c == ')' || c == ']' || c == '_' || c.is_alphanumeric() => continue,
            _ => return true,
        }
    }
    false
}

pub(super) type Pick = (usize, usize, Text, Text);

pub(super) fn build(source: &[char], picked: &[&Pick]) -> Text {
    let mut sorted: Vec<&Pick> = picked.to_vec();
    sorted.sort();
    let mut source = source.to_vec();
    for (start, end, symbol, kind) in sorted.into_iter().rev() {
        let sym = s(symbol);
        let pat = re(&format!(r"(?<![\w.>]){sym}\b"), 0);
        let seg = sl(&source, *start, *end).to_vec();
        let mut body: Text = vec![];
        let mut at = 0;
        for m in pat.find_all(&seg) {
            body.extend(&seg[at..m[0].unwrap()]);
            body.extend(cs(&format!("(*held_{sym})")));
            at = m[1].unwrap();
        }
        body.extend(&seg[at..]);
        let mut wrapped: Text = cs("\n{\n");
        wrapped.extend(kind);
        wrapped.extend(cs(&format!(" *held_{sym} = &{sym};\n")));
        wrapped.extend(strip(&body));
        wrapped.extend(cs("\n}"));
        let mut n = source[..(*start).min(source.len())].to_vec();
        n.extend(wrapped);
        n.extend(&source[(*end).min(source.len())..]);
        source = n;
    }
    source
}

/// `variants(source, name, asm='')`: `[(family, source)]`.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let Some((s0, s1)) = find(source, name) else { return vec![] };
    if asm.is_empty() {
        return vec![];
    }
    let clean = blank(source);
    let Some(o) = clean[s0.min(clean.len())..s1.min(clean.len())].iter().position(|&c| c == '{') else { return vec![] };
    let opening = s0 + o;
    let mut picked: Vec<Pick> = vec![];
    let mut shorter: Vec<Pick> = vec![];
    for symbol in held_symbols(asm) {
        let sym = s(&symbol);
        let esc = s(&escape(&symbol));
        let Some(declared) =
            re(&format!(r"\bextern\s+((?:unsigned\s+|signed\s+)?{ID})\s+{esc}\s*;"), 0).search(&clean, 0)
        else {
            continue;
        };
        let kind = gt(&clean, &declared, 1);
        if kind == &cs("volatile")[..] || s(&clean).contains(&format!("held_{sym}")) {
            continue;
        }
        let mid = sl(&clean, opening, s1);
        if address_taken(mid, &symbol)
            || re(&format!(r"(?<![\w.>]){sym}\s*(?:\.|\[|->)"), 0).search(mid, 0).is_some()
        {
            continue;
        }
        for (start, end) in runs(&clean, opening, &symbol, false) {
            picked.push((start, end, symbol.clone(), kind.to_vec()));
        }
        for (start, end) in runs(&clean, opening, &symbol, true) {
            shorter.push((start, end, symbol.clone(), kind.to_vec()));
        }
    }
    let mut sorted: Vec<&Pick> = picked.iter().collect();
    sorted.sort();
    let mut apart: Vec<&Pick> = vec![];
    for item in sorted {
        if apart.last().map_or(true, |l| item.0 >= l.1) {
            apart.push(item);
        }
    }
    let mut out: Vec<(Text, Text)> =
        picked.iter().take(LIMIT).map(|it| (cs("block_held_pointer"), build(source, &[it]))).collect();
    if apart.len() > 1 {
        out.insert(0, (cs("block_held_pointer"), build(source, &apart)));
    }
    out.extend(shorter.iter().take(LIMIT).map(|it| (cs("block_held_pointer"), build(source, &[it]))));
    out.into_iter().filter(|it| it.1 != source).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, text, tuple};
    match name {
        "block_held_pointer.variants" => {
            let asm = a.get(2).map(|x| text(x)).unwrap_or_default();
            Some(list(&variants(&text(a[0]), &text(a[1]), &asm), |(f, t)| tuple(&[super::fmt::s(f), super::fmt::s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ASM: &str = "  .L1:\n    /* 0 */  lui        $a0, %hi(D_timer)\n    /* 4 */  addiu      $a0, $a0, %lo(D_timer)\n    /* 8 */  lh         $v0, 0x0($a0)\n    /* C */  bgez       $v0, .L2\n    /* 10 */   addu     $v1, $v0, $zero\n    /* 14 */  addiu      $v0, $v1, 0x1\n    /* 18 */  sh         $v0, 0x0($a0)\n    /* 1C */  lh         $v0, 0x0($a0)\n  .L2:\n";

    fn source(test: &str) -> String {
        format!(
            "extern s16 D_timer;\nextern s32 D_flags;\nvoid f(s32 a) {{\n    if (D_timer < 0) {{\n        D_timer++;\n    }}\n    if (D_timer > 0) {{\n        D_timer--;\n    }}\n    if ((D_flags & 0x8000) {test} D_timer == 0) {{\n        g(a);\n    }}\n}}\n"
        )
    }

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f"), &cs(ASM)).into_iter().map(|(_, t)| s(&t)).collect()
    }

    #[test]
    fn logical_and_is_not_an_address() {
        let out = run(&source("&&"));
        assert!(!out.is_empty(), "`&& D_timer` read as `&D_timer` blocked every child");
        // the whole run, and the prefix that leaves the later test reading the global by name
        assert!(out.iter().any(|t| t.contains("(*held_D_timer) == 0")));
        let prefix = out
            .iter()
            .find(|t| t.contains("&& D_timer == 0") && t.contains("(*held_D_timer)--"))
            .expect("a prefix child that stops before the last statement");
        assert!(prefix.contains("s16 *held_D_timer = &D_timer;"));
    }

    #[test]
    fn taken_address_still_blocks() {
        let src = source("&&").replace("g(a);", "g(&D_timer);");
        assert!(run(&src).is_empty());
        let and = source("&&").replace("(D_flags & 0x8000)", "(a & D_timer)");
        assert!(!run(&and).is_empty(), "a bitwise and with the global is not its address");
    }
}
