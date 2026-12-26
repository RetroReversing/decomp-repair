//! Rust-only repair: a run of local assignments that is several results, each with terms only it reads, written one
//! result after its own terms and the groups in another order, when the target keeps a float constant two of the
//! groups share in a saved integer register.
//!
//! ```c
//! lowA = ease * 0.5f + 0.02f;             lowA = ease * 0.5f + 0.02f;
//! lowB = ease * 0.25f + 0.02f;            outA = 1.0f - frac * lowA;
//! lowC = ease * 0.75f + 0.1f;      ->     lowC = ease * 0.75f + 0.1f;
//! outA = 1.0f - frac * lowA;              outC = 0.9f - frac * lowC;
//! outB = 2.0f - frac * lowB;              lowB = ease * 0.25f + 0.02f;
//! outC = 0.9f - frac * lowC;              outB = 2.0f - frac * lowB;
//! ```
//!
//! GCC 2.7.2's loop.c moves a constant out of a loop when what it saves times the constant's lifetime passes a
//! threshold. With the two uses of `0.02f` next to each other the lifetime is short and the constant is loaded where it
//! is used (`lui $at; ori $at; mtc1 $at`); with another group between them it is hoisted, and with every callee-saved
//! float register taken it goes to a saved integer register (`lui $sN; ori $sN` before the loop, `mtc1 $sN, $fM` in
//! it, one more saved register and 8 bytes of frame). A 1374-line N64 update loop (KMC GCC 2.7.2 `-O2`) had six terms
//! then four results: 3785 as written, 1770 with the groups as (max limit), (base limit), (min scale), (base scale).
//! Moving one statement at a time never gets there (each single move is worse), and `statement_group_orders` looks
//! at four neighbouring statements, not at ten.
//!
//! Gate: the target moves a constant from a saved integer register to a float register, and that constant is a float
//! literal two groups of the run write. Children: every order of the groups (three or four of them, terms kept before
//! their result in source order) in which the groups writing that literal are not neighbours: 2 children for three
//! groups, 12 for four. On the loop above one of the 12 scored 1770 and the other 11 between 3495 and 5645; the
//! judge decides. Only locals are assigned and nothing is called, so every order computes the same values.
//!
//! No JSON rule: the groups are found from which statement reads which local (a dependency graph over a run of any
//! length), and the gate compares a word of the target's code with the bits of a C float literal.

use super::integer_repair_support::{edit, view};
use super::{cs, RustRepairMeta};
use std::collections::{HashMap, HashSet};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "term_result_group_orders",
    families: &["term_result_group_order"],
    needs: &["source", "name", "asm"],
    order: 305,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "term_result_group_order";
const MIN_GROUPS: usize = 3;
const MAX_GROUPS: usize = 4;
const LIMIT: usize = 24;

type Text = Vec<char>;

fn number(text: &str) -> Option<u32> {
    let t = text.trim();
    if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        return u32::from_str_radix(h, 16).ok();
    }
    t.parse::<u32>().ok()
}

/// The first `0x...` number written in `text` (`(0x3CA3D70A >> 16)`).
fn first_hex(text: &str) -> Option<u32> {
    let at = text.find("0x").or_else(|| text.find("0X"))?;
    let digits: String = text[at + 2..].chars().take_while(|c| c.is_ascii_hexdigit()).collect();
    u32::from_str_radix(&digits, 16).ok()
}

fn saved(r: &str) -> bool {
    r.len() == 3 && r.starts_with("$s") && matches!(r.as_bytes()[2], b'0'..=b'7')
}

/// The words the target builds in a saved integer register (`lui $sN` then `ori $sN, $sN`) and moves to a float
/// register (`mtc1 $sN, $fM`).
fn hoisted_words(asm: &str) -> Vec<u32> {
    let mut held: HashMap<String, u32> = HashMap::new();
    let mut out = vec![];
    for line in asm.lines() {
        let line = match (line.find("/*"), line.find("*/")) {
            (Some(a), Some(b)) if a < b => format!("{}{}", &line[..a], &line[b + 2..]),
            _ => line.to_string(),
        };
        let line = line.split('#').next().unwrap_or("").trim();
        let Some((op, rest)) = line.split_once(char::is_whitespace) else { continue };
        let args: Vec<&str> = rest.split(',').map(str::trim).collect();
        match (op, args.as_slice()) {
            ("lui", [r, v]) if saved(r) => {
                let word = if v.contains(">>") { first_hex(v) } else { number(v).map(|h| h << 16) };
                match word {
                    Some(w) => held.insert(r.to_string(), w),
                    None => held.remove(*r),
                };
            }
            ("ori", [r, r2, v]) if saved(r) && r == r2 => {
                if let Some(w) = held.get_mut(*r) {
                    if !v.contains('&') {
                        match number(v) {
                            Some(low) => *w |= low & 0xFFFF,
                            None => {
                                held.remove(*r);
                            }
                        }
                    }
                }
            }
            ("mtc1", [r, _]) if saved(r) => {
                if let Some(&w) = held.get(*r) {
                    if !out.contains(&w) {
                        out.push(w);
                    }
                }
            }
            (_, [r, ..]) if saved(r) && !matches!(op, "sw" | "sh" | "sb" | "mtc1" | "beq" | "bne" | "beqz" | "bnez" | "beql" | "bnel" | "jr" | "jalr") => {
                held.remove(*r);
            }
            _ => {}
        }
    }
    out
}

fn word_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn identifier(t: &str) -> bool {
    !t.is_empty() && t.chars().all(word_char) && !t.chars().next().unwrap().is_ascii_digit()
}

/// The identifiers of `text`.
fn words(text: &str) -> Vec<String> {
    let mut out = vec![];
    let mut cur = String::new();
    for c in text.chars().chain(std::iter::once(' ')) {
        if word_char(c) || (c == '.' && cur.chars().next().is_some_and(|d| d.is_ascii_digit())) {
            cur.push(c);
        } else {
            if identifier(&cur) && !out.contains(&cur) {
                out.push(cur.clone());
            }
            cur.clear();
        }
    }
    out
}

/// The bits of the `f`-suffixed float literals of `text`.
fn literal_bits(text: &str) -> Vec<u32> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = vec![];
    let mut k = 0;
    while k < chars.len() {
        let starts = (chars[k].is_ascii_digit() || chars[k] == '.') && (k == 0 || !(word_char(chars[k - 1]) || chars[k - 1] == '.'));
        if !starts {
            k += 1;
            continue;
        }
        let mut e = k;
        while e < chars.len() && (chars[e].is_ascii_digit() || chars[e] == '.') {
            e += 1;
        }
        let body: String = chars[k..e].iter().collect();
        if e < chars.len() && matches!(chars[e], 'f' | 'F') && !chars.get(e + 1).is_some_and(|c| word_char(*c)) && body.contains('.') {
            if let Ok(v) = body.parse::<f32>() {
                out.push(v.to_bits());
            }
        }
        k = e.max(k + 1);
        while k < chars.len() && word_char(chars[k]) {
            k += 1;
        }
    }
    out
}

struct Line {
    start: usize,
    end: usize,
    indent: usize,
    /// `lhs = rhs;` with a plain name on the left and nothing called, assigned or stepped on the right.
    assign: Option<(String, String)>,
    text: String,
}

fn assignment(text: &str) -> Option<(String, String)> {
    let t = text.trim();
    let t = t.strip_suffix(';')?;
    if t.contains(';') || t.contains('{') || t.contains('}') || t.contains("++") || t.contains("--") || t.contains('"') || t.contains('\'') {
        return None;
    }
    let (lhs, rhs) = t.split_once('=')?;
    let (lhs, rhs) = (lhs.trim(), rhs.trim());
    if !identifier(lhs) || rhs.is_empty() || rhs.contains('=') {
        return None;
    }
    // a call: a name just before `(` (a cast's type stands after it)
    let chars: Vec<char> = rhs.chars().collect();
    for (k, &c) in chars.iter().enumerate() {
        if c == '(' && chars[..k].iter().rev().find(|d| !d.is_whitespace()).is_some_and(|d| word_char(*d)) {
            return None;
        }
    }
    Some((lhs.to_string(), rhs.to_string()))
}

/// The names the body's declaration lines declare (`f32 a, b;`, `s32 *p = q;`).
fn declared(lines: &[Line]) -> HashSet<String> {
    let mut out = HashSet::new();
    for line in lines {
        let t = line.text.trim();
        let Some(t) = t.strip_suffix(';') else { continue };
        let head = t.split('=').next().unwrap_or("");
        if head.contains('(') || head.contains(')') {
            continue;
        }
        let pieces: Vec<&str> = head.split(',').collect();
        let first: Vec<&str> = pieces[0].split(|c: char| c.is_whitespace() || c == '*').filter(|w| !w.is_empty()).collect();
        if first.len() < 2 || !first.iter().all(|w| identifier(w.split('[').next().unwrap_or(""))) || matches!(first[0], "return" | "goto" | "case") {
            continue;
        }
        for piece in &pieces {
            if let Some(last) = piece.split(|c: char| c.is_whitespace() || c == '*').filter(|w| !w.is_empty()).last() {
                let name = last.split('[').next().unwrap_or("");
                if identifier(name) {
                    out.insert(name.to_string());
                }
            }
        }
    }
    out
}

/// The groups of a run: each a result's line with, before it, the lines of the terms only it reads. `None` when some
/// line is neither.
fn groups(run: &[(String, Vec<String>)]) -> Option<Vec<Vec<usize>>> {
    let n = run.len();
    let mut readers: Vec<Vec<usize>> = vec![vec![]; n];
    for j in 0..n {
        for k in 0..n {
            if k != j && run[k].1.contains(&run[j].0) {
                if k < j {
                    return None;
                }
                readers[j].push(k);
            }
        }
        if run[j].1.contains(&run[j].0) || run.iter().enumerate().any(|(k, s)| k != j && s.0 == run[j].0) {
            return None;
        }
    }
    let result: Vec<bool> = (0..n).map(|k| readers.iter().any(|r| r.contains(&k))).collect();
    let mut out: Vec<Vec<usize>> = vec![];
    for k in 0..n {
        if result[k] {
            if !readers[k].is_empty() {
                return None;
            }
            let mut group: Vec<usize> = (0..k).filter(|&j| readers[j].contains(&k)).collect();
            group.push(k);
            out.push(group);
        } else if readers[k].len() != 1 {
            return None;
        }
    }
    Some(out)
}

/// The longest stretches of `run` that `groups` takes, each with its first line's index.
fn stretches(run: &[(String, Vec<String>)]) -> Vec<(usize, Vec<Vec<usize>>)> {
    let mut out = vec![];
    let mut from = 0;
    while from < run.len() {
        let mut taken = None;
        for to in (from + 2..=run.len()).rev() {
            if let Some(g) = groups(&run[from..to]) {
                taken = Some((to, g));
                break;
            }
        }
        match taken {
            Some((to, g)) => {
                out.push((from, g));
                from = to;
            }
            None => from += 1,
        }
    }
    out
}

fn permutations(n: usize) -> Vec<Vec<usize>> {
    fn go(n: usize, cur: &mut Vec<usize>, out: &mut Vec<Vec<usize>>) {
        if cur.len() == n {
            out.push(cur.clone());
            return;
        }
        for k in 0..n {
            if !cur.contains(&k) {
                cur.push(k);
                go(n, cur, out);
                cur.pop();
            }
        }
    }
    let mut out = vec![];
    go(n, &mut vec![], &mut out);
    out
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let asm: String = asm.iter().collect();
    let hoisted = hoisted_words(&asm);
    if hoisted.is_empty() {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let (lo, hi) = (part.opening + 1, part.end.saturating_sub(1));
    let mut lines: Vec<Line> = vec![];
    let mut at = lo;
    while at < hi {
        let end = part.clean[at..hi].iter().position(|&c| c == '\n').map_or(hi, |p| at + p + 1);
        let text: String = part.clean[at..end].iter().collect();
        let indent = text.chars().take_while(|c| *c == ' ' || *c == '\t').count();
        lines.push(Line { start: at, end, indent, assign: assignment(&text), text });
        at = end;
    }
    let local = declared(&lines);
    let mut out: Vec<(Text, Text)> = vec![];
    let mut k = 0;
    while k < lines.len() {
        let usable = |l: &Line, indent: usize| l.indent == indent && l.assign.as_ref().is_some_and(|(lhs, _)| local.contains(lhs));
        if !usable(&lines[k], lines[k].indent) {
            k += 1;
            continue;
        }
        let mut end = k;
        while end < lines.len() && usable(&lines[end], lines[k].indent) {
            end += 1;
        }
        let run: Vec<(String, Vec<String>)> = lines[k..end].iter().map(|l| l.assign.as_ref().map(|(lhs, rhs)| (lhs.clone(), words(rhs))).unwrap()).collect();
        for (first, found) in stretches(&run) {
            if found.len() < MIN_GROUPS || found.len() > MAX_GROUPS {
                continue;
            }
            let line = |j: usize| &lines[k + first + j];
            let bits: Vec<Vec<u32>> = found.iter().map(|g| g.iter().flat_map(|&j| literal_bits(&line(j).assign.as_ref().unwrap().1)).collect()).collect();
            let Some(word) = hoisted.iter().find(|w| bits.iter().filter(|b| b.contains(w)).count() >= 2) else { continue };
            let carries: Vec<bool> = bits.iter().map(|b| b.contains(word)).collect();
            let count: usize = found.iter().map(Vec::len).sum();
            let (from, to) = (line(0).start, line(count - 1).end);
            for order in permutations(found.len()) {
                if order.windows(2).any(|w| carries[w[0]] && carries[w[1]]) {
                    continue;
                }
                let mut text: Text = vec![];
                for &g in &order {
                    for &j in &found[g] {
                        let l = line(j);
                        text.extend_from_slice(&source[l.start..l.end]);
                        if text.last() != Some(&'\n') {
                            text.push('\n');
                        }
                    }
                }
                let child = edit(source, &[(from, to, text)]);
                if child != source && !out.iter().any(|(_, c)| *c == child) {
                    out.push((cs(FAMILY), child));
                }
                if out.len() >= LIMIT {
                    return out;
                }
            }
        }
        k = end;
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "term_result_group_orders.variants" => {
            let asm = if a.len() > 2 { text(a[2]) } else { vec![] };
            Some(list(&variants(&text(a[0]), &text(a[1]), &asm), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ASM: &str = "lui $s5, 0x3ca3\nori $s5, $s5, 0xd70a\nlui $at, 0x3f80\nmtc1 $at, $f2\nmtc1 $s5, $f4\njr $ra\n";
    const BODY: &str = "    lowA = ease * 0.5f + 0.02f;\n    lowB = ease * 0.25f + 0.02f;\n    lowC = ease * 0.75f + 0.1f;\n    outA = 1.0f - frac * lowA;\n    outB = 2.0f - frac * lowB;\n    outC = 0.9f - frac * lowC;\n";

    fn src(body: &str) -> String {
        format!("f32 f(f32 ease, f32 frac) {{\n    f32 lowA, lowB, lowC;\n    f32 outA;\n    f32 outB;\n    f32 outC;\n\n{body}    return outA + outB + outC;\n}}\n")
    }

    fn kids(source: &str, asm: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"), &cs(asm)).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn groups_with_the_shared_constant_are_written_apart() {
        let k = kids(&src(BODY), ASM);
        assert_eq!(k.len(), 2, "{k:?}");
        assert!(
            k[0].contains("    lowA = ease * 0.5f + 0.02f;\n    outA = 1.0f - frac * lowA;\n    lowC = ease * 0.75f + 0.1f;\n    outC = 0.9f - frac * lowC;\n    lowB = ease * 0.25f + 0.02f;\n    outB = 2.0f - frac * lowB;\n    return"),
            "{}",
            k[0]
        );
        assert!(k[1].contains("    lowB = ease * 0.25f + 0.02f;\n    outB = 2.0f - frac * lowB;\n    lowC = ease * 0.75f + 0.1f;\n    outC = 0.9f - frac * lowC;\n    lowA = ease * 0.5f + 0.02f;\n    outA = 1.0f - frac * lowA;\n    return"), "{}", k[1]);
        // the listing's spelling of the same constant
        let listing = "/* 5B01C 800919CC 3C153CA3 */  lui        $s5, (0x3CA3D70A >> 16)\n/* 5B020 800919D0 36B5D70A */  ori        $s5, $s5, (0x3CA3D70A & 0xFFFF)\n/* 0 0 0 */  mtc1       $s5, $ft0\n";
        assert_eq!(kids(&src(BODY), listing).len(), 2);
    }

    #[test]
    fn four_groups_give_the_twelve_orders() {
        let body = "    lowA = ease * 0.5f + 0.02f;\n    lowB = ease * 0.25f + 0.02f;\n    lowC = ease * 0.75f + 0.1f;\n    lowD = ease * 0.125f + 0.3f;\n    outA = 1.0f - frac * lowA;\n    outB = 2.0f - frac * lowB;\n    outC = 0.9f - frac * lowC;\n    outD = 0.8f - frac * lowD;\n";
        let source = format!("f32 f(f32 ease, f32 frac) {{\n    f32 lowA, lowB, lowC, lowD;\n    f32 outA, outB, outC, outD;\n\n{body}    return outA + outB + outC + outD;\n}}\n");
        assert_eq!(kids(&source, ASM).len(), 12);
    }

    #[test]
    fn left_alone() {
        // the constant is not in a saved integer register; another constant is
        assert!(kids(&src(BODY), "lui $at, 0x3ca3\nori $at, $at, 0xd70a\nmtc1 $at, $f4\n").is_empty());
        assert!(kids(&src(BODY), "lui $s5, 0x3f00\nmtc1 $s5, $f4\n").is_empty());
        // the register is never moved to a float register
        assert!(kids(&src(BODY), "lui $s5, 0x3ca3\nori $s5, $s5, 0xd70a\n").is_empty());
        // only one group writes the constant
        assert!(kids(&src(&BODY.replace("0.25f + 0.02f", "0.25f + 0.03f")), ASM).is_empty());
        // a call among the statements, a result another statement reads, a global on the left
        assert!(kids(&src(&BODY.replace("ease * 0.75f + 0.1f", "g(ease) + 0.1f")), ASM).is_empty());
        assert!(kids(&src(&BODY.replace("0.9f - frac * lowC", "outA - frac * lowC")), ASM).is_empty());
        assert!(kids(&src(BODY).replace("    f32 outB;\n", ""), ASM).is_empty());
        // two groups only
        let two = "    lowA = ease * 0.5f + 0.02f;\n    lowB = ease * 0.25f + 0.02f;\n    outA = 1.0f - frac * lowA;\n    outB = 2.0f - frac * lowB;\n";
        assert!(kids(&src(two), ASM).is_empty());
    }
}
