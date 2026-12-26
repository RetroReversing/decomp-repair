//! Colour bytes a loop steps by steps that are zero, where the draft explains what they leave behind with `volatile` or
//! with copies there and back.
//!
//! ```c
//! volatile u8 red, green;                        u8 red_step, green_step, blue_step;
//! u8 blue, alpha, alphaStep;                     u8 red, green;
//!                                                u8 blue, alpha, alphaStep;
//! red = 0xA0; green = 0x13; blue = 0xFF;   ->    red = 0xA0; green = 0x13; blue = 0xFF;
//!                                                red_step = 0; green_step = 0; blue_step = 0;
//! for (..) {                                     for (..) {
//!     alpha -= alphaStep;                            alpha -= alphaStep;
//! }                                                  red -= red_step; green -= green_step; blue -= blue_step;
//!                                                }
//! ```
//!
//! An effect that fades several channels steps each of them in its loop, and the steps of some are 0. GCC folds
//! `red -= 0` away after it has given `red` a home in the frame, so the target has byte slots for values that never
//! change and loads of them nothing uses. Drafts reach the slots by `volatile`, or the loads by `d0 = r; r = d0;`.
//!
//! The channels are the `u8` locals set to one constant and only read otherwise, with one of those two marks on at
//! least one of them, and set in the same run of statements as a marked one. A loop is one that steps another `u8`
//! local by a `u8` local (`alpha -= alphaStep;`) and holds no other loop. In it the steps go beside that statement;
//! where the loop reads a channel first, one child has them at the head of the loop instead.
//!
//! A JSON rule can't say it: how many channels there are, which loops step, and the constant run each channel stands in
//! are read from the whole body. Measured on two N64 ribbon drawers (SN GCC 2.8.1 -O2): 5648 -> 4747 and 2615 -> 2360.

use super::integer_repair_support::{edit, view, View};
use super::pattern_repairs::{re, re_m, slice, Edit};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "zero_channel_steps",
    families: &["zero_channel_steps"],
    needs: &["source", "name"],
    order: 184,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

/// The loop keyword's test or header in front of the brace at `open`: whether that block is a loop's body.
fn is_loop(clean: &[char], open: usize) -> bool {
    let mut at = open;
    let back = |mut i: usize| {
        while i > 0 && clean[i - 1].is_whitespace() {
            i -= 1;
        }
        i
    };
    at = back(at);
    if at > 0 && clean[at - 1] == ')' {
        let mut depth = 0;
        while at > 0 {
            at -= 1;
            depth += i32::from(clean[at] == ')') - i32::from(clean[at] == '(');
            if depth == 0 {
                break;
            }
        }
        at = back(at);
    }
    let from = (0..at).rev().find(|&i| !(clean[i].is_alphanumeric() || clean[i] == '_')).map_or(0, |i| i + 1);
    matches!(clean[from..at].iter().collect::<String>().as_str(), "for" | "while" | "do")
}

/// The innermost block around `at` that is a loop's body: its `{` and `}`.
fn loop_around(part: &View, at: usize) -> Option<(usize, usize)> {
    let clean = &part.clean;
    let (mut depth, mut open) = (0, at);
    while open > part.opening + 1 {
        open -= 1;
        match clean[open] {
            '}' => depth += 1,
            '{' if depth > 0 => depth -= 1,
            '{' if is_loop(clean, open) => {
                let mut depth = 0;
                let close = (open..part.end).find(|&i| {
                    depth += i32::from(clean[i] == '{') - i32::from(clean[i] == '}');
                    depth == 0
                })?;
                return Some((open, close));
            }
            _ => {}
        }
    }
    None
}

fn text(chars: &[char]) -> String {
    chars.iter().collect()
}

/// The whole-line span a statement stands on, when nothing else does.
fn line_of(clean: &[char], from: usize, to: usize) -> Option<(usize, usize)> {
    let start = clean[..from].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
    let end = clean[to..].iter().position(|&c| c == '\n').map_or(clean.len(), |i| to + i + 1);
    (clean[start..from].iter().all(|c| c.is_whitespace()) && clean[to..end].iter().all(|c| c.is_whitespace())).then_some((start, end))
}

struct Channel {
    name: String,
    /// Where its constant assignment ends.
    set: usize,
    /// `c = d;` of a copy there and back, to drop.
    back: Option<(usize, usize)>,
    marked: bool,
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let (from, to) = (part.opening + 1, part.end.saturating_sub(1));
    let clean = &part.clean;
    let body = slice(clean, from, to);
    // The byte locals: (name, volatile, the declaration's line).
    let mut bytes: Vec<(String, bool, (usize, usize))> = vec![];
    for m in re_m(r"^[ \t]*(volatile\s+)?u8\s+([A-Za-z_]\w*(?:\s*,\s*[A-Za-z_]\w*)*)\s*;").find_all(body) {
        let line = (from + m[0].unwrap(), from + m[1].unwrap());
        for n in text(&body[m[4].unwrap()..m[5].unwrap()]).split(',') {
            bytes.push((n.trim().to_string(), m[2].is_some(), line));
        }
    }
    let is_byte = |n: &str| bytes.iter().any(|b| b.0 == n);
    // The loops that step one byte by another.
    let mut loops: Vec<((usize, usize), usize, String)> = vec![];
    for m in re(r"(?<![\w.>])([A-Za-z_]\w*)\s*[-+]=\s*([A-Za-z_]\w*)\s*;").find_all(body) {
        let (a, s) = (text(&body[m[2].unwrap()..m[3].unwrap()]), text(&body[m[4].unwrap()..m[5].unwrap()]));
        let at = from + m[0].unwrap();
        if !is_byte(&a) || !is_byte(&s) {
            continue;
        }
        let Some(around) = loop_around(&part, at) else { continue };
        let inner = (around.0 + 1..around.1).any(|i| clean[i] == '{' && is_loop(clean, i));
        if !inner && loops.iter().all(|l| l.0 != around) && line_of(clean, at, from + m[1].unwrap()).is_some() {
            loops.push((around, from + m[1].unwrap(), s));
        }
    }
    if loops.is_empty() {
        return vec![];
    }
    let mut channels: Vec<Channel> = vec![];
    for (n, volatile, _) in &bytes {
        let writes = re(&format!(r"(?<![\w.>]){n}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?<![\w.>]){n}\s*(?:\+\+|--)|(?:\+\+|--|(?&))\s*{n}(?!\w)")).find_all(body);
        let set = re(&format!(r"(?<![\w.>]){n}\s*=\s*(?:0[xX][0-9a-fA-F]+|\d+)\s*;")).find_all(body);
        let [set] = &set[..] else { continue };
        // `d = c; .. c = d;`, `d` set nowhere else: the only other write allowed.
        let mut back = None;
        for m in re(&format!(r"(?<![\w.>]){n}\s*=\s*([A-Za-z_]\w*)\s*;")).find_all(body) {
            let d = text(&body[m[2].unwrap()..m[3].unwrap()]);
            let there = re(&format!(r"(?<![\w.>]){d}\s*=(?!=)")).find_all(body);
            let whole = re(&format!(r"(?<![\w.>]){d}\s*=\s*{n}\s*;")).find_all(body);
            if is_byte(&d) && there.len() == 1 && whole.len() == 1 && whole[0][0] < m[0] {
                back = line_of(clean, from + m[0].unwrap(), from + m[1].unwrap());
            }
        }
        if writes.len() == 1 + usize::from(back.is_some()) {
            channels.push(Channel { name: n.clone(), set: from + set[1].unwrap(), back, marked: *volatile || back.is_some() });
        }
    }
    // Set in one run with a marked one: no brace between.
    let near = |a: usize, b: usize| !clean[a.min(b)..a.max(b)].iter().any(|c| matches!(c, '{' | '}'));
    let marked: Vec<usize> = channels.iter().filter(|c| c.marked).map(|c| c.set).collect();
    channels.retain(|c| marked.iter().any(|&m| near(m, c.set)));
    channels.sort_by_key(|c| c.set);
    let first_loop = loops.iter().map(|l| l.0 .0).min().unwrap();
    if channels.len() < 2 || channels.last().unwrap().set > first_loop {
        return vec![];
    }
    let step = |c: &Channel| format!("{}_step", c.name);
    if channels.iter().any(|c| re(&format!(r"\b{}\b", step(c))).search(clean, 0).is_some()) {
        return vec![];
    }
    let indent = |at: usize| -> String {
        let start = clean[..at].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
        clean[start..].iter().take_while(|c| matches!(c, ' ' | '\t')).collect()
    };
    let past_line = |at: usize| clean[at..].iter().position(|&c| c == '\n').map_or(at, |i| at + i + 1);
    let last = channels.last().unwrap().set;
    let mut shared: Vec<Edit> = vec![];
    let pad = indent(last);
    shared.push((past_line(last), past_line(last), cs(&channels.iter().map(|c| format!("{pad}{} = 0;\n", step(c))).collect::<String>())));
    // The steps are declared in front of the step the draft has, and nothing stays volatile.
    let Some(home) = bytes.iter().find(|b| b.0 == loops[0].2).map(|b| b.2) else { return vec![] };
    let start = clean[..home.0].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
    let names = channels.iter().map(step).collect::<Vec<_>>().join(", ");
    shared.push((start, start, cs(&format!("{}u8 {names};\n", indent(home.1 - 1)))));
    let mut lines: Vec<(usize, usize)> = bytes.iter().filter(|b| b.1 && channels.iter().any(|c| c.name == b.0)).map(|b| b.2).collect();
    lines.dedup();
    for line in lines {
        let of_line = |b: &&(String, bool, (usize, usize))| b.2 == line;
        if bytes.iter().filter(of_line).any(|b| channels.iter().all(|c| c.name != b.0)) {
            return vec![];
        }
        let m = re(r"volatile\s+").search(slice(clean, line.0, line.1), 0).unwrap();
        shared.push((line.0 + m[0].unwrap(), line.0 + m[1].unwrap(), vec![]));
    }
    shared.extend(channels.iter().filter_map(|c| c.back).map(|(a, b)| (a, b, vec![])));
    let dropped = |at: usize| channels.iter().filter_map(|c| c.back).any(|(a, b)| at >= a && at < b);
    let any = channels.iter().map(|c| c.name.clone()).collect::<Vec<_>>().join("|");
    let read = re(&format!(r"(?<![\w.>])(?:{any})(?!\w)"));
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    for heads in [true, false] {
        let mut edits = shared.clone();
        for (around, stepped, _) in &loops {
            let first = around.0 + 1;
            let early = heads && read.find_all(slice(clean, first, *stepped)).iter().any(|m| !dropped(first + m[0].unwrap()));
            let mut at = past_line(*stepped);
            if early {
                // past the block's own declarations
                at = past_line(first);
                while re(r"[ \t]*(?:(?:[A-Za-z_]\w*\s+)+\**\s*[A-Za-z_]\w*[^;=()]*;)?[ \t]*\n").match_at(clean, at).is_some_and(|m| m[1].unwrap() < *stepped) {
                    at = past_line(at);
                }
            }
            let pad = indent(*stepped);
            edits.push((at, at, cs(&channels.iter().map(|c| format!("{pad}{} -= {};\n", c.name, step(c))).collect::<String>())));
        }
        let child = (cs("zero_channel_steps"), edit(source, &edits));
        if !out.contains(&child) {
            out.push(child);
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "zero_channel_steps.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MARKED: &str = "\
void f(P *p, s32 n) {
    volatile u8 red, green;
    u8 blue, alpha, alphaStep;
    s32 i;

    red = 0xA0;
    green = 0x13;
    alphaStep = p->alpha / n;
    blue = 0xFF;
    alpha = p->alpha;
    for (i = 0; i < n; i++) {
        p->v[i].x = i;
        alpha -= alphaStep;
    }
    for (i = 0; i < n; i++) {
        u32 c;
        c = (red << 24) + (green << 16) + (blue << 8) + alpha;
        p->v[i].c = c;
        alpha -= alphaStep;
    }
}
";

    fn made(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn volatile_channels_get_zero_steps_in_each_loop() {
        let out = made(MARKED);
        assert_eq!(out.len(), 2);
        let three = "        red -= red_step;\n        green -= green_step;\n        blue -= blue_step;\n";
        assert!(out[0].contains("    u8 red, green;\n    u8 red_step, green_step, blue_step;\n    u8 blue, alpha, alphaStep;\n"), "{}", out[0]);
        assert!(out[0].contains("    blue = 0xFF;\n    red_step = 0;\n    green_step = 0;\n    blue_step = 0;\n"));
        // the first loop reads no channel, the second reads them before the step
        assert!(out[0].contains(&format!("alpha -= alphaStep;\n{three}    }}\n    for")));
        assert!(out[0].contains(&format!("        u32 c;\n{three}        c = (red")), "{}", out[0]);
        assert!(out[1].contains(&format!("p->v[i].c = c;\n        alpha -= alphaStep;\n{three}    }}\n}}")));
    }

    #[test]
    fn copies_there_and_back_are_dropped() {
        let copied = MARKED.replace("volatile u8 red, green;", "u8 red, green;\n    u8 d0, d1;")
            .replace("        p->v[i].x = i;\n", "        d0 = red;\n        d1 = green;\n        red = d0;\n        green = d1;\n        g(d0, d1);\n");
        let out = made(&copied);
        assert!(out[0].contains("        d0 = red;\n        d1 = green;\n        g(d0, d1);\n"), "{}", out[0]);
    }

    #[test]
    fn nothing_without_a_mark_or_with_a_channel_that_changes() {
        assert!(made(&MARKED.replace("volatile ", "")).is_empty());
        assert!(made(&MARKED.replace("p->v[i].x = i;", "green = i;")).is_empty());
        assert!(made(&MARKED.replace("alpha -= alphaStep;", "alpha--;")).is_empty());
    }
}
