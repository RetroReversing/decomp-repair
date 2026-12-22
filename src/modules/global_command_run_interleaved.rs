//! Rust-only repair: m2c's batched writes through one or more global display-list cursors, replayed statement by
//! statement and written back as one packet block per command.
//!
//! ```text
//! temp_a0 = (frame << 14) + buffer;              CUR = (frame << 14) + buffer;
//! temp_a3 = temp_a0 + 8;                         MIRROR = CUR;
//! M2C_FIELD(temp_a0, s32 *, 0) = 0xBC000006; ->  { __repair_cmd *_g = CUR++; _g->w0 = 0xBC000006; _g->w1 = (u32) (0); }
//! MIRROR = temp_a0;                              ...
//! M2C_FIELD(temp_a0, s32 *, 4) = 0;
//! CUR = temp_a0; CUR = temp_a3; ...
//! ```
//!
//! `global_command_run` reads one `extern void *` cursor in an unbroken run. This replays the run instead, so it also
//! takes: a run that first sets the cursor from a buffer (and copies it to a second global); several cursors whose
//! writes interleave (a frame start with three lists, or one command appended to two lists); a cursor spelled
//! `M2C_FIELD(&G, T **, K)`, directly or through `base = &G;` (K != 0: the address-named scalar at G + K); record-field
//! writes; and statements of its own inside the run, kept before the first command that reads what they set.
//!
//! Two spellings: the cast `(*(__repair_cmd **) &CUR)++`, and the cursor declared `__repair_cmd *` with `CUR++`, which
//! GCC 2.7.2 needs (cse keeps the cast's address in a saved register: 4077 against 520 on a 63-instruction routine).
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, span, Edit};
use super::{cs, escape, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "global_command_run_interleaved",
    families: &["global_command_run_interleaved"],
    needs: &["source", "name"],
    order: 58,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "global_command_run_interleaved";
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|\d+)";
const RECORD: &str = "typedef struct { u32 w0; u32 w1; } __repair_cmd;";

type Text = Vec<char>;

fn esc(t: &str) -> String {
    escape(&cs(t)).iter().collect()
}

fn number(t: &str) -> Option<i64> {
    match t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        Some(h) => i64::from_str_radix(h, 16).ok(),
        None => t.parse().ok(),
    }
}

fn caught(pattern: &str, text: &str) -> Option<Vec<String>> {
    let t = cs(pattern);
    let text = cs(text);
    let p = super::rx(&[&t], 0);
    let m = p.match_at(&text, 0)?;
    (m[1] == Some(text.len())).then(|| (1..m.len() / 2).map(|g| group(&text, &m, g).iter().collect::<String>().trim().to_string()).collect())
}

fn mentions(text: &str, name: &str) -> bool {
    re(&format!(r"(?<![\w.>]){}(?!\w)", esc(name))).search(&cs(text), 0).is_some()
}

/// `(void *) (x)` and `(x)` as `x`.
fn bare(value: &str) -> &str {
    let mut v = value.trim();
    loop {
        if let Some(rest) = ["(void *)", "(void*)", "(s32 *)", "(u32 *)", "(__repair_cmd *)"].iter().find_map(|c| v.strip_prefix(c)) {
            v = rest.trim();
        } else if v.starts_with('(') && v.ends_with(')') && !v[1..v.len() - 1].contains(['(', ')']) {
            v = v[1..v.len() - 1].trim();
        } else {
            return v;
        }
    }
}

/// `x` or `x + K`.
fn stepped(value: &str) -> Option<(String, i64)> {
    let found = caught(&format!(r"({IDENT})(?:\s*\+\s*({NUMBER}))?"), bare(value))?;
    let k = if found[1].is_empty() { 0 } else { number(&found[1])? };
    Some((found[0].clone(), k))
}

/// The `(base, offset, value)` of a word write.
fn word_write(statement: &str) -> Option<(String, i64, String)> {
    let kind = r"(?:s32|u32|M2C_UNK|M2C_UNK32|void|u8)";
    if let Some(f) = caught(&format!(r"M2C_FIELD\(\s*({IDENT})\s*,\s*{kind}\s*\*+\s*,\s*({NUMBER})\s*\)\s*=(?!=)\s*(.+)"), statement) {
        return Some((f[0].clone(), number(&f[1])?, f[2].clone()));
    }
    if let Some(f) = caught(&format!(r"\(\(\s*{IDENT}\s*\*\s*\)\s*({IDENT})\s*\)\s*->\s*field_([0-9a-fA-F]+)\s*=(?!=)\s*(.+)"), statement) {
        return Some((f[0].clone(), i64::from_str_radix(&f[1], 16).ok()?, f[2].clone()));
    }
    let f = caught(&format!(r"\*\s*\(\s*(?:s32|u32)\s*\*\s*\)\s*(?:\(\s*({IDENT})\s*\+\s*({NUMBER})\s*\)|({IDENT}))\s*=(?!=)\s*(.+)"), statement)?;
    if f[2].is_empty() { Some((f[0].clone(), number(&f[1])?, f[3].clone())) } else { Some((f[2].clone(), 0, f[3].clone())) }
}

struct Line {
    start: usize,
    end: usize,
    indent: String,
    text: String,
}

/// The one-statement lines of the body, in unbroken groups (a brace, a label, control flow or a blank of code ends one).
fn regions(source: &[char], clean: &[char], low: usize, high: usize) -> Vec<Vec<Line>> {
    let control = re(r"^\s*(?:if|for|while|do|switch|return|goto|break|continue|case|default|else)\b|^\s*[A-Za-z_]\w*\s*:(?!:)");
    let declaration = re(&format!(r"^\s*(?:(?:struct|union|const|volatile|unsigned|signed|static|register|extern)\s+)*{IDENT}(?:\s+|\s*\*+\s*){IDENT}(?:\[[^\]]*\])?\s*;\s*$"));
    let mut out: Vec<Vec<Line>> = vec![vec![]];
    let mut at = low + 1;
    while at < high {
        let end = (at..high).find(|&i| clean[i] == '\n').map_or(high, |i| i + 1);
        let text: String = clean[at..end].iter().collect();
        let code = text.trim();
        if !code.is_empty() {
            let chars = cs(code);
            // one statement, which may hold braces of its own (a cast to a pointer to an unnamed struct)
            let (mut depth, mut ends) = (0i64, 0);
            for c in code.chars() {
                depth += (c == '{') as i64 - (c == '}') as i64;
                ends += (c == ';' && depth == 0) as i64;
            }
            let one = code.ends_with(';') && ends == 1 && depth == 0 && !code.starts_with(['{', '}']);
            if one && control.search(&chars, 0).is_none() && declaration.search(&chars, 0).is_none() {
                let indent: String = source[at..end].iter().take_while(|c| **c == ' ' || **c == '\t').collect();
                let written: String = source[at..end].iter().collect();
                let text = written.trim().trim_end_matches(';').to_string();
                out.last_mut().unwrap().push(Line { start: at, end, indent, text });
            } else if !out.last().unwrap().is_empty() {
                out.push(vec![]);
            }
        }
        at = end;
    }
    out.retain(|r| r.len() > 1);
    out
}

#[derive(Default)]
struct Cursor {
    /// bytes advanced since the run began
    at: i64,
    words: BTreeMap<i64, String>,
    set: bool,
}

enum Before {
    /// a statement of the source, kept as written
    Kept(String),
    /// `CUR = <expr>;`
    Set(String, String),
    /// `OTHER = CUR;`
    Mirror(String, String),
}

struct Replayed {
    /// in source order, each with the count of word writes seen before it
    other: Vec<(usize, Before)>,
    order: Vec<String>,
    cursors: BTreeMap<String, Cursor>,
    temps: BTreeSet<String>,
}

/// The globals `lines` use as cursors, and each buffer temp's cursor. A temp the statements never derive from a global
/// holds the buffer a run starts at when it, or a temp stepped from it, is stored to a global at a non-zero offset;
/// that global is its cursor, and any other it is stored to is a copy. A global only set is no cursor.
fn cursors_of(lines: &[String], pointers: &BTreeSet<String>) -> (BTreeSet<String>, BTreeMap<String, String>) {
    let assignments: Vec<(String, String)> = lines
        .iter()
        .filter_map(|t| caught(&format!(r"({IDENT})\s*=(?!=)\s*(.+)"), t).map(|f| (f[0].clone(), f[1].clone())))
        .collect();
    let mut active = BTreeSet::new();
    for text in lines {
        if let Some(f) = caught(&format!(r"({IDENT})\s*\+=\s*({NUMBER})"), text) {
            if pointers.contains(&f[0]) {
                active.insert(f[0].clone());
            }
        }
    }
    for (to, value) in &assignments {
        if let Some((of, _)) = stepped(value) {
            if pointers.contains(&of) && (!pointers.contains(to) || &of == to) {
                active.insert(of);
            }
        }
    }
    // temp -> (the temp its chain starts at, its offset from it)
    let mut chain: BTreeMap<String, (String, i64)> = BTreeMap::new();
    let mut heads = BTreeMap::new();
    for (to, value) in &assignments {
        let Some((of, k)) = stepped(value) else { continue };
        let (root, at) = chain.get(&of).cloned().unwrap_or((of.clone(), 0));
        if pointers.contains(to) {
            if at + k > 0 && !pointers.contains(&root) {
                heads.entry(root).or_insert_with(|| to.clone());
                active.insert(to.clone());
            }
        } else {
            // (a temp loaded from a global keeps that global as its root, so storing from it heads nothing)
            chain.insert(to.clone(), (root, at + k));
        }
    }
    (active, heads)
}

/// Replay `lines` (their cursor spellings already plain names) over `pointers`, or `None` where something is not read.
fn replay(lines: &[String], pointers: &BTreeSet<String>) -> Option<Replayed> {
    let (active, heads) = cursors_of(lines, pointers);
    let globals = &active;
    let mut state = Replayed { other: vec![], order: vec![], cursors: BTreeMap::new(), temps: BTreeSet::new() };
    let mut values: BTreeMap<String, (String, i64)> = BTreeMap::new();
    let mut seen = 0usize;
    for text in lines {
        if let Some((base, offset, value)) = word_write(text) {
            let (cursor, at) = values.get(&base).cloned()?;
            if !state.order.contains(&cursor) {
                state.order.push(cursor.clone());
            }
            let words = &mut state.cursors.entry(cursor).or_default().words;
            if words.insert(at + offset, value).is_some() {
                return None;
            }
            seen += 1;
            continue;
        }
        if let Some(f) = caught(&format!(r"({IDENT})\s*\+=\s*({NUMBER})"), text) {
            if globals.contains(&f[0]) {
                state.cursors.entry(f[0].clone()).or_default().at += number(&f[1])?;
                continue;
            }
        }
        let assigned = caught(&format!(r"({IDENT})\s*=(?!=)\s*(.+)"), text);
        if let Some(f) = &assigned {
            let (to, value) = (f[0].clone(), f[1].clone());
            let source = stepped(&value);
            // `head = <expr without any cursor>;`
            if let Some(cursor) = heads.get(&to).cloned() {
                if values.contains_key(&to) || has_effect(&value) || globals.iter().chain(values.keys()).any(|n| mentions(&value, n)) {
                    return None;
                }
                let entry = state.cursors.entry(cursor.clone()).or_default();
                if entry.set || entry.at != 0 || !entry.words.is_empty() {
                    return None;
                }
                entry.set = true;
                values.insert(to.clone(), (cursor.clone(), 0));
                state.temps.insert(to);
                state.other.push((seen, Before::Set(cursor, value)));
                continue;
            }
            if let Some((of, k)) = source.clone() {
                if globals.contains(&to) {
                    // a step or store of the cursor
                    let held = if of == to { Some(state.cursors.entry(to.clone()).or_default().at) } else { values.get(&of).filter(|v| v.0 == to).map(|v| v.1) };
                    if let Some(held) = held {
                        state.cursors.entry(to.clone()).or_default().at = held + k;
                        continue;
                    }
                    if let Some((_, 0)) = values.get(&of).filter(|_| k == 0 && heads.contains_key(&of)).cloned() {
                        state.other.push((seen, Before::Mirror(to.clone(), heads[&of].clone())));
                        continue;
                    }
                    return None;
                }
                if globals.contains(&of) {
                    let at = state.cursors.entry(of.clone()).or_default().at;
                    values.insert(to.clone(), (of, at + k));
                    state.temps.insert(to);
                    continue;
                }
                if let Some((cursor, at)) = values.get(&of).cloned() {
                    if heads.contains_key(&of) && k == 0 && !to.starts_with("temp_") {
                        state.other.push((seen, Before::Mirror(to, heads[&of].clone())));
                        continue;
                    }
                    values.insert(to.clone(), (cursor, at + k));
                    state.temps.insert(to);
                    continue;
                }
            }
            if globals.contains(&to) {
                return None;
            }
            // `OTHER = buffer;`: a second global holding the run's start
            if pointers.contains(&to) {
                if let Some((of, 0)) = stepped(&value) {
                    if values.contains_key(&of) && heads.contains_key(&of) {
                        state.other.push((seen, Before::Mirror(to, heads[&of].clone())));
                        continue;
                    }
                }
            }
        }
        // a statement of its own: kept, as long as it reads and writes nothing the run replaces
        if assigned.is_none() || globals.iter().chain(values.keys()).any(|n| mentions(text, n)) {
            return None;
        }
        // once words are written it may move: not one that calls, or sets what an earlier word reads
        if seen > 0 {
            let f = assigned.as_ref()?;
            if has_effect(&f[1]) || state.cursors.values().any(|c| c.words.values().any(|w| mentions(w, &f[0]))) {
                return None;
            }
        }
        state.other.push((seen, Before::Kept(text.clone())));
    }
    Some(state)
}

fn has_effect(value: &str) -> bool {
    let call = re(r"\b(?!sizeof\b)[A-Za-z_]\w*\s*\(|\+\+|--");
    call.search(&cs(value), 0).is_some()
}

/// Every cursor's words cover its advance exactly, two to a command, and read nothing the run replaces.
fn complete(run: &Replayed, globals: &BTreeSet<String>) -> bool {
    !run.order.is_empty()
        && run.cursors.iter().all(|(_, c)| {
            c.at >= 0
                && c.at % 8 == 0
                && c.words.len() as i64 == c.at / 4
                && c.words.keys().enumerate().all(|(i, &k)| k == i as i64 * 4)
                && c.words.values().all(|v| !globals.iter().chain(&run.temps).any(|n| mentions(v, n)))
        })
}

fn render(run: &Replayed, indent: &str, typed: &BTreeSet<String>) -> String {
    let step = |cursor: &str| if typed.contains(cursor) { format!("{cursor}++") } else { format!("(*(__repair_cmd **) &{cursor})++") };
    let mut out = String::new();
    let preamble = |b: &Before| match b {
        Before::Kept(text) => format!("{indent}{text};\n"),
        Before::Set(cursor, value) if typed.contains(cursor) => format!("{indent}{cursor} = (__repair_cmd *) ({value});\n"),
        Before::Set(cursor, value) => format!("{indent}{cursor} = {value};\n"),
        Before::Mirror(to, cursor) => format!("{indent}{to} = {cursor};\n"),
    };
    // what the source had before its first word stays in front; a later statement waits for the command that reads it
    let mut waiting: Vec<(&str, String)> = vec![];
    for (seen, b) in &run.other {
        match b {
            Before::Kept(text) if *seen > 0 => waiting.push((text.split('=').next().unwrap_or("").trim(), preamble(b))),
            _ => out.push_str(&preamble(b)),
        }
    }
    for cursor in &run.order {
        let words: Vec<&String> = run.cursors[cursor].words.values().collect();
        for pair in words.chunks(2) {
            waiting.retain(|(set, line)| {
                let read = mentions(pair[0], set) || mentions(pair[1], set);
                if read {
                    out.push_str(line);
                }
                !read
            });
            out.push_str(&format!("{indent}{{ __repair_cmd *_g = {}; _g->w0 = {}; _g->w1 = (u32) ({}); }}\n", step(cursor), pair[0], pair[1]));
        }
    }
    for (_, line) in waiting {
        out.push_str(&line);
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (low, high) = (part.opening, part.end);
    let whole: String = source.iter().collect();
    if !whole.contains("M2C_FIELD(") && !whole.contains("->field_") && !re(r"\*\s*\(\s*(?:s32|u32)\s*\*\s*\)").search(source, 0).is_some() {
        return vec![];
    }
    // the spellings of a cursor, each as a plain name
    let mut globals: BTreeSet<String> = BTreeSet::new();
    let pointer = re_m(&format!(r"^[ \t]*extern[ \t]+void[ \t]*\*[ \t]*({IDENT})[ \t]*;"));
    let blanked = super::csource::blank(source);
    for m in pointer.find_all(&blanked) {
        globals.insert(group(&blanked, &m, 1).iter().collect());
    }
    let body: String = clean[low..high].iter().collect();
    let body_chars = cs(&body);
    let mut bases: BTreeMap<String, String> = BTreeMap::new();
    for m in re_m(&format!(r"^[ \t]*({IDENT})[ \t]*=[ \t]*&({IDENT})[ \t]*;")).find_all(&body_chars) {
        bases.insert(group(&body_chars, &m, 1).iter().collect(), group(&body_chars, &m, 2).iter().collect());
    }
    let field = re(&format!(r"M2C_FIELD\(\s*(&?)({IDENT})\s*,\s*(?:s32|u32|M2C_UNK|M2C_UNK32|void|u8)\s*\*\*+\s*,\s*({NUMBER})\s*\)"));
    let mut spelled: Vec<(String, String)> = vec![];
    let mut created: BTreeSet<String> = BTreeSet::new();
    for m in field.find_all(&body_chars) {
        let text = |g: usize| group(&body_chars, &m, g).iter().collect::<String>();
        let (from, to) = span(&m, 0);
        let written: String = body_chars[from..to].iter().collect();
        let Some(k) = number(&text(3)) else { continue };
        let owner = if text(1) == "&" { Some(text(2)) } else { bases.get(&text(2)).cloned() };
        let Some(owner) = owner else { continue };
        let symbol = if k == 0 {
            owner
        } else {
            // the address of the block is in its own name, or in the base local's (`__base_D_80022DC4`)
            let named = [owner.as_str(), text(2).trim_start_matches("__base_")]
                .iter()
                .find_map(|n| n.strip_prefix("D_").filter(|h| h.len() == 8).and_then(|h| i64::from_str_radix(h, 16).ok()));
            let Some(address) = named else { continue };
            let symbol = format!("D_{:08X}", address + k);
            if !mentions(&whole, &symbol) {
                created.insert(symbol.clone());
            }
            symbol
        };
        globals.insert(symbol.clone());
        if !spelled.iter().any(|(w, _)| *w == written) {
            spelled.push((written, symbol));
        }
    }
    if globals.is_empty() {
        return vec![];
    }
    let mut runs: Vec<(Vec<Line>, Replayed)> = vec![];
    for region in regions(source, clean, low, high) {
        let plain: Vec<String> = region
            .iter()
            .map(|l| spelled.iter().fold(l.text.clone(), |t, (w, s)| t.replace(w.as_str(), s)))
            .collect();
        // the region may start with statements unrelated to any cursor: try from its first one that names one
        let touches = |t: &String| globals.iter().any(|g| mentions(t, g));
        let Some(first) = plain.iter().position(touches) else { continue };
        let first = (0..=first).find(|&i| replay(&plain[i..], &globals).is_some_and(|r| complete(&r, &globals))).unwrap_or(first);
        let last = plain.iter().rposition(|t| touches(t) || word_write(t).is_some()).unwrap_or(first);
        if last < first {
            continue;
        }
        let Some(run) = replay(&plain[first..=last], &globals).filter(|r| complete(r, &globals)) else { continue };
        let mut lines = region;
        lines.truncate(last + 1);
        lines.drain(..first);
        runs.push((lines, run));
    }
    if runs.is_empty() {
        return vec![];
    }
    // the temps the runs replace are named nowhere else
    let temps: BTreeSet<String> = runs.iter().flat_map(|r| r.1.temps.iter().cloned()).chain(bases.keys().cloned()).collect();
    let mut rest = String::new();
    let mut at = low;
    for (lines, _) in &runs {
        rest.extend(&clean[at..lines[0].start]);
        at = lines[lines.len() - 1].end;
    }
    rest.extend(&clean[at..high]);
    let declaration = |t: &str| re_m(&format!(r"^[ \t]*(?:(?:struct|unsigned|signed|volatile)\s+)*{IDENT}[\w \t*]*[ \t*]{}[ \t]*;[ \t]*\n", esc(t)));
    let mut dropped: Vec<String> = vec![];
    for temp in &temps {
        let remaining = declaration(temp).search(&cs(&rest), 0).map_or_else(|| rest.clone(), |m| {
            let chars = cs(&rest);
            chars[..m[0].unwrap()].iter().chain(&chars[m[1].unwrap()..]).collect()
        });
        let used_elsewhere = if let Some(base) = bases.get(temp) {
            let set = format!("{temp} = &{base};");
            mentions(&remaining.replace(&set, ""), temp)
        } else {
            mentions(&remaining, temp)
        };
        if used_elsewhere {
            if bases.contains_key(temp) {
                continue;
            }
            return vec![];
        }
        dropped.push(temp.clone());
    }
    let cursors: BTreeSet<String> = runs.iter().flat_map(|r| r.1.cursors.keys().cloned()).collect();
    let outside: String = rest.clone();
    let child = |typed: &BTreeSet<String>| -> Option<Text> {
        let edits: Vec<Edit> = runs
            .iter()
            .map(|(lines, run)| (lines[0].start, lines[lines.len() - 1].end, cs(&render(run, &lines[0].indent, typed))))
            .collect();
        let mut text: String = edit(source, &edits).iter().collect();
        for temp in &dropped {
            if let Some(after) = view(&cs(&text), name) {
                let chars = cs(&text);
                let inner: String = after.clean[after.opening..after.end].iter().collect();
                let mut cut: Vec<(usize, usize)> = vec![];
                if let Some(m) = declaration(temp).search(&cs(&inner), 0) {
                    cut.push((after.opening + m[0].unwrap(), after.opening + m[1].unwrap()));
                }
                if let Some(base) = bases.get(temp) {
                    let set = re_m(&format!(r"^[ \t]*{}[ \t]*=[ \t]*&{}[ \t]*;[ \t]*\n", esc(temp), esc(base)));
                    if let Some(m) = set.search(&cs(&inner), 0) {
                        cut.push((after.opening + m[0].unwrap(), after.opening + m[1].unwrap()));
                    }
                }
                cut.sort();
                let edits: Vec<Edit> = cut.iter().map(|&(a, b)| (a, b, vec![])).collect();
                text = edit(&chars, &edits).iter().collect();
            }
        }
        let mut declared: Vec<String> = vec![];
        for symbol in &cursors {
            let existing = re_m(&format!(r"^[ \t]*extern[ \t]+[\w \t]+?[ \t*]+{}[ \t]*;", esc(symbol)));
            let chars = cs(&text);
            match existing.search(&chars, 0) {
                Some(m) if typed.contains(symbol) => {
                    let (a, b) = span(&m, 0);
                    text = chars[..a].iter().collect::<String>() + &format!("extern __repair_cmd *{symbol};") + &chars[b..].iter().collect::<String>();
                }
                Some(_) => {}
                None if created.contains(symbol) => declared.push(format!("extern __repair_cmd *{symbol};\n")),
                None => return None,
            }
        }
        let record = if text.contains(RECORD) { String::new() } else { format!("{RECORD}\n") };
        let chars = cs(&text);
        // before the first extern: the typedefs it needs stand above those
        let at = re_m(r"^[ \t]*extern\b").search(&chars, 0).map(|m| m[0].unwrap())?;
        let mut out: Text = chars[..at].to_vec();
        out.extend(cs(&record));
        out.extend(cs(&declared.concat()));
        out.extend_from_slice(&chars[at..]);
        Some(out)
    };
    // a cursor may be retyped only when every mention of it is in a run
    let retypable: BTreeSet<String> = cursors.iter().filter(|c| !mentions(&outside, c) && !spelled.iter().any(|(w, s)| s == *c && outside.contains(w.as_str()))).cloned().collect();
    let mut out: Vec<(Text, Text)> = vec![];
    if created.is_empty() {
        if let Some(cast) = child(&BTreeSet::new()) {
            out.push((cs(FAMILY), cast));
        }
    }
    if retypable == cursors || !created.is_empty() {
        if let Some(typed) = child(&retypable) {
            out.push((cs(FAMILY), typed));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "global_command_run_interleaved.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEAD: &str = "extern void *LIST;\nextern void *MIRROR;\nextern void *OTHER;\n";

    fn children(body: &str) -> Vec<String> {
        let src = format!("{HEAD}void f(s32 a) {{\n    void *temp_a0;\n    void *temp_v0;\n    void *temp_v1;\n    s32 x;\n{body}}}\n");
        variants(&cs(&src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn a_run_that_sets_its_cursor_and_copies_it() {
        let out = children("    temp_a0 = buffer + a;\n    temp_v0 = temp_a0 + 8;\n    M2C_FIELD(temp_a0, s32 *, 0) = 1;\n    MIRROR = temp_a0;\n    M2C_FIELD(temp_a0, s32 *, 4) = 0;\n    LIST = temp_a0;\n    LIST = temp_v0;\n    M2C_FIELD(temp_v0, s32 *, 0) = 2;\n    *(u32 *)(temp_v0 + 4) = a;\n    LIST = temp_a0 + 0x10;\n");
        assert_eq!(out.len(), 2, "{out:?}");
        assert!(out[0].contains("    LIST = buffer + a;\n    MIRROR = LIST;\n    { __repair_cmd *_g = (*(__repair_cmd **) &LIST)++; _g->w0 = 1; _g->w1 = (u32) (0); }\n"), "{}", out[0]);
        assert!(out[1].contains("extern __repair_cmd *LIST;") && out[1].contains("_g = LIST++; _g->w0 = 2; _g->w1 = (u32) (a);"), "{}", out[1]);
        assert!(!out[0].contains("temp_a0") && !out[0].contains("temp_v0"), "{}", out[0]);
    }

    #[test]
    fn two_lists_interleaved_with_a_statement_of_their_own() {
        let body = "    temp_a0 = LIST;\n    temp_v1 = OTHER;\n    LIST = temp_a0 + 8;\n    OTHER = temp_v1 + 8;\n    M2C_FIELD(temp_a0, s32 *, 0) = 1;\n    x = a & 0xFF;\n    M2C_FIELD(temp_v1, s32 *, 0) = 2;\n    M2C_FIELD(temp_a0, s32 *, 4) = 0;\n    M2C_FIELD(temp_v1, s32 *, 4) = x;\n";
        let out = children(body);
        assert!(out[0].contains("&LIST)++; _g->w0 = 1; _g->w1 = (u32) (0); }\n    x = a & 0xFF;\n    { __repair_cmd *_g = (*(__repair_cmd **) &OTHER)++; _g->w0 = 2;"), "{out:?}");
        // a word already written reads what the statement sets: it cannot move
        assert!(children(&body.replace("x = a & 0xFF", "a = a & 0xFF").replace("temp_a0, s32 *, 0) = 1", "temp_a0, s32 *, 0) = a")).is_empty());
        // a command with a word missing
        assert!(children(&body.replace("    M2C_FIELD(temp_v1, s32 *, 4) = x;\n", "")).iter().all(|t| !t.contains("&OTHER)++")));
    }
}
