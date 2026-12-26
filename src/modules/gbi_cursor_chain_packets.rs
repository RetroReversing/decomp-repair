//! Display-list packets written through a byte cursor that steps through copies (`p1 = out + 8; out = p1 + 8;`,
//! m2c's `temp_s0_3 = var_s0 + 8;` chain), with one packet's two words written through two names and offsets spanning
//! packets: back to one `{ Gfx *_g = gfx++; .. }` a packet on one cursor. IDO -O2 folds such offsets into the older
//! register, where the target steps one register and copies it once a packet. Cases: a 138-instruction N64 text
//! drawer (ido-5.3 -O2, 1795 -> 0) and a 773-instruction display-list builder (50293 -> 44609).
//!
//! Every name of the chain gets its byte offset from the cursor the straight-line run of statements starts with; the
//! word stores are collected by offset and must fill `0 .. 8 * packets - 4` with no hole or second write. The packets
//! go after the run's last store, in address order, and a statement that changes a value a pending packet reads (the
//! loop's counter step) is left after them. A name read elsewhere must stand at the run's end. Anything else: no child.
//!
//! A word may also be written through m2c's view of the name (`(((Rec_f_p1 *) p1)->m4) = w;`): its offset is the member's place in the file's
//! record. Views name every pointer of a draft, so names only views write through count when one of them holds a command (a constant
//! with a top byte at a packet's first word). `*out = p1 + 8;` is an exit like `*out = p1;`, and the last run of the chain, outside a loop, may
//! end in no name at all. Case: a texture load inside an `if` before two packets, 199 instructions (KMC GCC 2.7.2): 4970 -> 220.
//!
//! Why not a JSON rule: which packet a store belongs to is the sum of the steps between the names, along a chain of
//! any length, and the rewrite must check that no word is left over; a rule's sites have no arithmetic or count.
use super::c_tree::Unit;
use super::integer_repair_support::view;
use super::{cs, RustRepairMeta};
use crate::pyre::Regex;
use std::collections::{BTreeMap, BTreeSet};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "gbi_cursor_chain_packets",
    families: &["gbi_cursor_chain_packets"],
    needs: &["source", "name", "header"],
    order: 63,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "gbi_cursor_chain_packets";

fn captures(pattern: &str, text: &str) -> Option<Vec<String>> {
    let chars = cs(text);
    let m = Regex::new(&cs(pattern), 0).ok()?.search(&chars, 0)?;
    Some(
        (1..m.len() / 2)
            .map(|i| match (m[2 * i], m[2 * i + 1]) {
                (Some(a), Some(b)) => chars[a..b].iter().collect(),
                _ => String::new(),
            })
            .collect(),
    )
}

fn number(text: &str) -> Option<i64> {
    let text = text.trim();
    if let Some(rest) = text.strip_prefix('-') {
        return number(rest).map(|v| -v);
    }
    match text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        Some(hex) => i64::from_str_radix(hex, 16).ok(),
        None => text.parse().ok(),
    }
}

fn words(text: &str) -> BTreeSet<&str> {
    text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .filter(|w| w.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_'))
        .collect()
}

/// A simple statement of the body: its span (from its first character to past the `;`) and its text without it.
struct Statement {
    start: usize,
    end: usize,
    text: String,
}

/// The straight-line runs of simple statements: a brace or a controlling statement ends one.
fn runs(body: &str) -> Vec<Vec<Statement>> {
    let b = body.as_bytes();
    let (mut out, mut run, mut start, mut parens) = (vec![], Vec::<Statement>::new(), 0usize, 0i32);
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'(' => parens += 1,
            b')' => parens -= 1,
            b'{' | b'}' => {
                if !run.is_empty() {
                    out.push(std::mem::take(&mut run));
                }
                start = i + 1;
            }
            b';' if parens == 0 => {
                let first = start + (body[start..i].len() - body[start..i].trim_start().len());
                let text = body[first..i].trim_end().to_string();
                let control = ["if", "for", "while", "else", "switch", "case", "default", "do", "goto"]
                    .iter()
                    .any(|k| words(text.split(['(', ' ', ':']).next().unwrap_or("")).contains(k));
                if control {
                    // what it controls is its own: the run ends here
                    if !run.is_empty() {
                        out.push(std::mem::take(&mut run));
                    }
                    out.push(vec![Statement { start: first, end: i + 1, text }]);
                } else if !text.is_empty() {
                    run.push(Statement { start: first, end: i + 1, text });
                }
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    if !run.is_empty() {
        out.push(run);
    }
    out
}

/// A word store through m2c's record of a name.
fn viewed(text: &str, unit: &Unit) -> Option<(String, i64, String)> {
    let m = captures(r"^(\()?\(\((\w+) \*\)\s*(\w+)\)->(\w+)(\))?\s*=\s*([^=][\s\S]*)$", text)?;
    let member = unit.records.get(&m[1])?.members.iter().find(|x| x.name == m[3])?;
    (m[0].is_empty() == m[4].is_empty() && member.ty.dims.is_empty() && unit.size(&member.ty) == Some(4)).then(|| (m[2].clone(), member.at, m[5].clone()))
}

/// A word store through a name: (name, offset, value).
fn store(text: &str, unit: &Unit) -> Option<(String, i64, String)> {
    if let Some(found) = viewed(text, unit) {
        return Some(found);
    }
    const NUM: &str = r"(-?(?:0[xX][0-9A-Fa-f]+|\d+))";
    const TYPE: &str = r"(?:[su]32|int|unsigned int|M2C_UNK\s*\*+|void\s*\*+)";
    let field = format!(r"^M2C_FIELD\((\w+), {TYPE}\s*\*, {NUM}\)\s*=\s*([^=][\s\S]*)$");
    if let Some(m) = captures(&field, text) {
        return Some((m[0].clone(), number(&m[1])?, m[2].clone()));
    }
    let cast = format!(r"^\*\([su]32 \*\)\s*(?:\((\w+) \+ {NUM}\)|(\w+))\s*=\s*([^=][\s\S]*)$");
    let m = captures(&cast, text)?;
    Some(if m[2].is_empty() { (m[0].clone(), number(&m[1])?, m[3].clone()) } else { (m[2].clone(), 0, m[3].clone()) })
}

enum Step {
    /// `a = b + k;`, `a = b;`, `a += k;`
    Move(String, String, i64),
}

fn step(text: &str) -> Option<Step> {
    if let Some(m) = captures(r"^(\w+) \+= (\w+)$", text) {
        return Some(Step::Move(m[0].clone(), m[0].clone(), number(&m[1])?));
    }
    if let Some(m) = captures(r"^(\w+) = (\w+) \+ (\w+)$", text) {
        return Some(Step::Move(m[0].clone(), m[1].clone(), number(&m[2])?));
    }
    let m = captures(r"^(\w+) = (\w+)$", text)?;
    Some(Step::Move(m[0].clone(), m[1].clone(), 0))
}

fn assigned(text: &str) -> Option<String> {
    captures(r"^(\w+)\s*(?:[-+*/%&|^]|<<|>>)?=[^=]", text)
        .or_else(|| captures(r"^(\w+)(?:\+\+|--)$", text))
        .or_else(|| captures(r"^(?:\+\+|--)(\w+)$", text))
        .map(|m| m[0].clone())
}

/// The cursor names: what is stored through, and what is stepped or copied to or from one.
fn cursors(all: &[Vec<Statement>], unit: &Unit) -> BTreeSet<String> {
    let every = || all.iter().flatten();
    let plain = every().filter(|s| viewed(&s.text, unit).is_none()).filter_map(|s| store(&s.text, unit).map(|t| t.0)).collect();
    let mut names = linked(all, plain);
    for s in every() {
        let Some((n, at, value)) = viewed(&s.text, unit) else { continue };
        if at % 8 == 0 && number(&value).is_some_and(|v| (0x0100_0000..=0xFFFF_FFFF).contains(&v)) {
            names.extend(linked(all, BTreeSet::from([n])));
        }
    }
    names
}

fn linked(all: &[Vec<Statement>], mut names: BTreeSet<String>) -> BTreeSet<String> {
    loop {
        let before = names.len();
        for s in all.iter().flatten() {
            if let Some(Step::Move(a, b, k)) = step(&s.text) {
                if k % 8 == 0 && (names.contains(&a) || names.contains(&b)) && number(&b).is_none() {
                    names.insert(a);
                    names.insert(b);
                }
            }
        }
        if names.len() == before {
            return names;
        }
    }
}

/// Whether the place stands in a loop: a brace open there follows `do`, or a `for`, `while` or `switch` head.
fn looped(body: &str, at: usize) -> bool {
    let mut open = vec![];
    for (i, c) in body[..at].char_indices() {
        match c {
            '{' => open.push(i),
            '}' => drop(open.pop()),
            _ => {}
        }
    }
    let line = |i: usize| body[..i].rfind([';', '{', '}']).map_or(0, |k| k + 1);
    // `for (a; b; c)` has semicolons of its own
    let head = |i: usize| body[..i].trim_end().ends_with(')') && captures(r"\b(for|while) \([^{}]*$", &body[body[..i].rfind(['{', '}']).map_or(0, |k| k + 1)..i]).is_some();
    body.contains("goto ") || open.iter().skip(1).any(|&i| words(&body[line(i)..i]).contains("do") || head(i))
}

/// What a run becomes: the statements to take out, and the text to put in place of the one at each start.
struct Edits(Vec<(usize, usize, String)>);

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let viewed = captures(r"(\w \*\)\s*\w+\)->\w+\)?\s*=)", &part.clean.iter().collect::<String>()).is_some();
    let unit = if viewed { super::c_tree::read(source, header, &name.iter().collect::<String>()).map(|r| r.0) } else { None }.unwrap_or_default();
    match rewrite(&part.clean, part.opening, part.end, &part.source, name, &unit) {
        Some(child) => vec![(cs(FAMILY), child)],
        None => vec![],
    }
}

fn rewrite(clean: &[char], opening: usize, end: usize, source: &[char], name: &[char], unit: &Unit) -> Option<Vec<char>> {
    let body: String = clean[opening..end].iter().collect();
    let written: String = source[opening..end].iter().collect();
    if !body.is_ascii() || !written.is_ascii() || written.len() != body.len() {
        return None;
    }
    let all = runs(&body[1..body.len() - 1]);
    let names = cursors(&all, unit);
    if names.is_empty() {
        return None;
    }
    // every cursor is a byte pointer: a local of the body or a parameter
    let head: String = clean[..opening].iter().collect();
    let function: String = name.iter().collect();
    let at = head.rfind(&format!("{function}("))?;
    let parameters = &head[at + function.len()..];
    let byte_pointer = r"(?:u8|s8|char|unsigned char|void) \*";
    let mut locals = vec![];
    let mut arguments = BTreeSet::new();
    for n in &names {
        if captures(&format!(r"{byte_pointer}{n}\b"), parameters).is_some() {
            arguments.insert(n.clone());
        } else if captures(&format!(r"\n[ \t]*{byte_pointer}{n};"), &body).is_some() {
            locals.push(n.clone());
        } else {
            return None;
        }
    }

    let mut edits = Edits(vec![]);
    let mut carried: Option<BTreeSet<String>> = None;
    let mut unused_load: Option<String> = None; // loaded in a run of its own, before an `if` or a loop
    let mut cursor: Option<String> = None;
    let mut packet_total = 0;
    let type_name = captures(r"typedef\s+struct(?:\s+\w+)?\s*\{\s*u32 w0(?:;\s*u32 |,\s*)w1;\s*\}\s*(\w+);", &head)
        .map(|m| m[0].clone());
    let packet = type_name.clone().unwrap_or_else(|| "GfxWords".to_string());
    let touches = |run: &Vec<Statement>| run.iter().any(|s| words(&s.text).iter().any(|w| names.contains(*w)) && captures(&format!(r"^{byte_pointer}\w+$"), &s.text).is_none());
    for (number_of_run, run) in all.iter().enumerate() {
        let mut env: BTreeMap<String, i64> = BTreeMap::new();
        let mut root: Option<(String, bool)> = None; // (name, a fresh load)
        let mut stores: BTreeMap<i64, (String, usize)> = BTreeMap::new();
        let mut taken: Vec<usize> = vec![]; // statements the packets replace
        let mut kept: Vec<usize> = vec![];
        let mut exits: Vec<(usize, String)> = vec![]; // what stands before the name
        let mut loads: Vec<(usize, String)> = vec![];
        for (index, s) in run.iter().enumerate() {
            let mentioned: Vec<String> = words(&s.text).iter().filter(|w| names.contains(**w)).map(|w| w.to_string()).collect();
            if mentioned.is_empty() || captures(&format!(r"^{byte_pointer}\w+$"), &s.text).is_some() {
                kept.push(index);
                continue;
            }
            let mut start_at = |n: &String, env: &mut BTreeMap<String, i64>| {
                if root.is_none() {
                    root = Some((n.clone(), false));
                    env.insert(n.clone(), 0);
                }
                env.get(n).copied()
            };
            if let Some((n, offset, value)) = store(&s.text, unit) {
                if !names.contains(&n) || words(&value).iter().any(|w| names.contains(*w)) {
                    return None;
                }
                let at = start_at(&n, &mut env)? + offset;
                if stores.insert(at, (value, index)).is_some() {
                    return None;
                }
                taken.push(index);
            } else if let Some(Step::Move(a, b, k)) = step(&s.text) {
                if !names.contains(&a) || !names.contains(&b) {
                    return None;
                }
                let at = start_at(&b, &mut env)? + k;
                env.insert(a, at);
                taken.push(index);
            } else if let Some(m) = captures(r"^(\w+) = (\*\w+)$", &s.text) {
                if root.is_some() || !names.contains(&m[0]) {
                    return None;
                }
                root = Some((m[0].clone(), true));
                env.insert(m[0].clone(), 0);
                loads.push((index, format!("@ = {};", m[1])));
            } else if let Some(m) = captures(r"^(return |\*\w+ = )(\w+)(?: \+ (\w+))?$", &s.text) {
                exits.push((index, m[0].clone()));
                let more = if m[2].is_empty() { 0 } else { number(&m[2])? };
                // read where it stands: at the run's end, or as the run before left it
                let fine = match env.get(&m[1]) {
                    Some(&at) => at + more == 8 * (stores.len() as i64 / 2),
                    None => more == 0 && carried.as_ref().is_some_and(|c| c.contains(&m[1])),
                };
                if !fine {
                    return None;
                }
            } else {
                return None;
            }
        }
        for (index, replaced) in &exits {
            edits.0.push((run[*index].start, run[*index].end, format!("{replaced}@;")));
        }
        if stores.is_empty() {
            if !taken.is_empty() {
                return None;
            }
            for (index, text) in loads {
                edits.0.push((run[index].start, run[index].end, text));
                if carried.is_some() {
                    return None;
                }
                (carried, cursor) = (Some(root.iter().map(|r| r.0.clone()).collect()), Some("gfx".to_string()));
                unused_load = root.as_ref().map(|r| r.0.clone());
            }
            continue;
        }
        let count = stores.len() / 2;
        if stores.len() % 2 != 0 || stores.keys().enumerate().any(|(i, at)| *at != 4 * i as i64) {
            return None;
        }
        let (root_name, loaded) = root?;
        let ends: BTreeSet<String> = env.iter().filter(|(_, at)| **at == 8 * count as i64).map(|(n, _)| n.clone()).collect();
        // nothing goes on from the last run, so it need not hand a name on
        let last_run = !all[number_of_run + 1..].iter().any(touches) && !looped(&body, run[0].start + 1);
        if ends.is_empty() && !(last_run && !exits.is_empty()) {
            return None;
        }
        match &carried {
            Some(c) => {
                // the run starts where the one before stopped, and (it may be a loop's body) hands the same name on
                let first = unused_load.take() == Some(root_name.clone());
                if !(loaded || c.contains(&root_name) && (first || last_run || ends.contains(&root_name))) {
                    return None;
                }
            }
            None => {
                if !(loaded || arguments.contains(&root_name)) {
                    return None;
                }
                cursor = Some(if loaded { "gfx".to_string() } else { root_name.clone() });
            }
        }
        carried = Some(ends);
        packet_total += count;
        for (index, text) in loads {
            edits.0.push((run[index].start, run[index].end, text));
        }

        // statements after the first store that change what a pending value reads go after the packets
        let first = stores.values().map(|(_, i)| *i).min()?;
        let last = stores.values().map(|(_, i)| *i).max()?;
        let mut read: BTreeSet<String> = BTreeSet::new();
        let mut moved: BTreeSet<String> = BTreeSet::new();
        let mut after = vec![];
        for index in first..=last {
            let text = &run[index].text;
            if let Some((value, _)) = stores.values().find(|(_, i)| *i == index) {
                if words(value).iter().any(|w| moved.contains(*w)) {
                    return None;
                }
                read.extend(words(value).iter().map(|w| w.to_string()));
            } else if kept.contains(&index) {
                let target = assigned(text);
                if target.as_ref().is_some_and(|t| read.contains(t)) || words(text).iter().any(|w| moved.contains(*w)) {
                    moved.insert(target?);
                    after.push(index);
                }
            }
        }
        let indent_at = body[..run[last].start + 1].rfind('\n').map_or(0, |i| i + 1);
        let indent: String = body[indent_at..].chars().take_while(|c| *c == ' ' || *c == '\t').collect();
        let mut block = vec![];
        for i in 0..count {
            let w0 = &stores[&(8 * i as i64)].0;
            let w1 = &stores[&(8 * i as i64 + 4)].0;
            block.push(format!("{{ {packet} *_g = @++; _g->w0 = {w0}; _g->w1 = (u32) ({w1}); }}"));
        }
        for index in &after {
            block.push(format!("{};", run[*index].text));
        }
        edits.0.push((run[last].start, run[last].end, block.join(&format!("\n{indent}"))));
        for index in taken.iter().chain(&after).filter(|i| **i != last) {
            edits.0.push((run[*index].start, run[*index].end, String::new()));
        }
    }
    let cursor = cursor?;
    if packet_total < 2 {
        return None;
    }

    // apply, last first; `+ 1`: the runs were read without the body's opening brace
    let mut child = written.clone();
    edits.0.sort_by_key(|e| std::cmp::Reverse(e.0));
    for (start, stop, text) in &edits.0 {
        let (mut start, mut stop) = (start + 1, stop + 1);
        if text.is_empty() {
            // the whole line goes when nothing else is on it
            let line = child[..start].rfind('\n').map_or(0, |i| i + 1);
            if child[line..start].trim().is_empty() && child[stop..].starts_with('\n') {
                (start, stop) = (line, stop + 1);
            }
        }
        child.replace_range(start..stop, &text.replace('@', &cursor));
    }
    for n in &locals {
        let line = captures(&format!(r"(\n[ \t]*{byte_pointer}{n};)"), &child)?;
        child = child.replacen(&line[0], "", 1);
        if words(&child).contains(n.as_str()) && *n != cursor {
            return None;
        }
    }
    let mut before: String = source[..opening].iter().collect();
    if arguments.contains(&cursor) {
        let at = before.rfind(&format!("{function}("))?;
        let declared = captures(&format!(r"({byte_pointer}){cursor}\b"), &before[at..])?;
        let retyped = before[at..].replacen(&format!("{}{cursor}", declared[0]), &format!("{packet} *{cursor}"), 1);
        before.replace_range(at.., &retyped);
    } else {
        child.replace_range(0..1, &format!("{{\n    {packet} *{cursor};"));
    }
    if type_name.is_none() {
        let line = before[..before.rfind(&format!("{function}("))?].rfind('\n').map_or(0, |i| i + 1);
        before.insert_str(line, "typedef struct { u32 w0; u32 w1; } GfxWords;\n\n");
    }
    let mut out = cs(&before);
    out.extend(child.chars());
    out.extend_from_slice(&source[end..]);
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "gbi_cursor_chain_packets.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn children(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"), &[]).iter().map(|(_, c)| c.iter().collect()).collect()
    }

    const BY_VALUE: &str = "typedef struct { u32 w0, w1; } Packet;
void *f(u8 *arg0, s32 n) {
    u8 *out;
    u8 *p1;

    *(s32 *)arg0 = 0xFA000000;
    *(s32 *)(arg0 + 4) = n;
    out = arg0 + 8;
    while (n != 0) {
        *(s32 *)out = 0xE1000000;
        p1 = out;
        out += 8;
        *(s32 *)(p1 + 4) = n;
        n--;
    }
    return out;
}
";

    #[test]
    fn a_cursor_passed_by_value_gets_one_statement_a_packet() {
        let got = children(BY_VALUE);
        let expected = "typedef struct { u32 w0, w1; } Packet;
void *f(Packet *arg0, s32 n) {

    { Packet *_g = arg0++; _g->w0 = 0xFA000000; _g->w1 = (u32) (n); }
    while (n != 0) {
        { Packet *_g = arg0++; _g->w0 = 0xE1000000; _g->w1 = (u32) (n); }
        n--;
    }
    return arg0;
}
";
        assert_eq!(got, [expected.to_string()]);
    }

    #[test]
    fn a_loaded_cursor_gets_a_local_and_a_counter_step_stays_after_the_packets() {
        let source = "void f(void **arg0, s32 n) {
    s32 i;
    u8 *temp_s0;
    u8 *temp_s0_2;
    u8 *var_s0;

    temp_s0 = *arg0;
    i = 0;
    temp_s0_2 = temp_s0 + 8;
    M2C_FIELD(temp_s0, s32 *, 0) = 1;
    M2C_FIELD(temp_s0, s32 *, 4) = 2;
    M2C_FIELD(temp_s0, s32 *, 8) = 3;
    var_s0 = temp_s0_2 + 8;
    M2C_FIELD(temp_s0_2, s32 *, 4) = 4;
    do {
        M2C_FIELD(var_s0, s32 *, 0) = 5;
        i += 1;
        M2C_FIELD(var_s0, s32 *, 4) = 6;
        M2C_FIELD(var_s0, s32 *, 8) = i;
        M2C_FIELD(var_s0, s32 *, 0xC) = 7;
        var_s0 += 0x10;
    } while (i < n);
    *arg0 = var_s0;
}
";
        // `i` is changed before the value that reads it is written, so it stays where it is
        let got = children(source);
        assert_eq!(got.len(), 1);
        assert!(got[0].contains("{\n    GfxWords *gfx;\n    s32 i;\n\n    gfx = *arg0;\n    i = 0;\n"), "{}", got[0]);
        assert!(got[0].contains("do {\n        i += 1;\n        { GfxWords *_g = gfx++; _g->w0 = 5; _g->w1 = (u32) (6); }\n        { GfxWords *_g = gfx++; _g->w0 = i; _g->w1 = (u32) (7); }\n    } while"), "{}", got[0]);
        assert!(got[0].contains("*arg0 = gfx;") && got[0].starts_with("typedef struct { u32 w0; u32 w1; } GfxWords;\n\nvoid f("), "{}", got[0]);
        // a step after the value is read goes after the packets
        let stepped = source.replace("M2C_FIELD(var_s0, s32 *, 8) = i;", "M2C_FIELD(var_s0, s32 *, 8) = n;").replace("= 6;", "= i;").replace("        i += 1;\n", "").replace("        M2C_FIELD(var_s0, s32 *, 8) = n;", "        i += 1;\n        M2C_FIELD(var_s0, s32 *, 8) = n;");
        assert!(children(&stepped)[0].contains("_g->w1 = (u32) (7); }\n        i += 1;\n    } while"), "{}", children(&stepped)[0]);
    }

    #[test]
    fn a_load_in_a_run_of_its_own_starts_the_chain() {
        let source = "void f(void **arg0, s32 n) {
    u8 *temp_s0;
    u8 *var_s0;

    temp_s0 = *arg0;
    if (n == 0) {
        n = 1;
    }
    var_s0 = temp_s0 + 0x10;
    M2C_FIELD(temp_s0, s32 *, 0) = 1;
    M2C_FIELD(temp_s0, s32 *, 4) = 2;
    M2C_FIELD(temp_s0, s32 *, 8) = 3;
    M2C_FIELD(temp_s0, s32 *, 0xC) = n;
    *arg0 = var_s0;
}
";
        let got = children(source);
        assert_eq!(got.len(), 1);
        assert!(got[0].contains("    gfx = *arg0;\n    if (n == 0) {") && got[0].contains("_g->w1 = (u32) (n); }\n    *arg0 = gfx;"), "{}", got[0]);
    }

    #[test]
    fn a_hole_or_a_name_left_behind_gives_nothing() {
        assert!(children(&BY_VALUE.replace("    *(s32 *)(arg0 + 4) = n;\n", "")).is_empty());
        assert!(children(&BY_VALUE.replace("return out;", "return p1;")).is_empty());
        assert!(children(&BY_VALUE.replace("        n--;", "        g(out);")).is_empty());
    }

    const VIEWS: &str = "typedef struct { s32 m0; s16 m4; } Rec_q;
typedef struct { s32 m0; void *m4; s32 m8; } Rec_a;
typedef struct { char pad0[4]; s32 m4; } Rec_b;
void f(void **arg0, void *q, s32 n) {
    void *a;
    void *b;
    a = *arg0;
    (((Rec_q *) q)->m0) = n;
    if (n != 0) {
        (((Rec_a *) a)->m0) = 0xE7000000;
        (((Rec_a *) a)->m4) = 0;
        a = a + 8;
    }
    b = a + 8;
    (((Rec_a *) a)->m0) = 0x0400103F;
    (((Rec_a *) a)->m4) = q;
    (((Rec_a *) a)->m8) = 0xB1000204;
    (((Rec_b *) b)->m4) = 0x406;
    *arg0 = b + 8;
}
";

    #[test]
    fn words_written_through_record_views_and_a_last_run_without_a_name() {
        let got = children(VIEWS);
        assert_eq!(got.len(), 1);
        assert!(got[0].contains("    if (n != 0) {\n        { GfxWords *_g = gfx++; _g->w0 = 0xE7000000; _g->w1 = (u32) (0); }\n    }\n"), "{}", got[0]);
        assert!(got[0].contains("_g->w1 = (u32) (q); }\n    { GfxWords *_g = gfx++; _g->w0 = 0xB1000204; _g->w1 = (u32) (0x406); }\n    *arg0 = gfx;\n"), "{}", got[0]);
        assert!(got[0].contains("(((Rec_q *) q)->m0) = n;"), "{}", got[0]);
        // not a word, a step short of the end, and the last run in a loop
        assert!(children(&VIEWS.replace("char pad0[4]; s32 m4", "char pad0[4]; s16 m4")).is_empty());
        assert!(children(&VIEWS.replace("*arg0 = b + 8;", "*arg0 = b;")).is_empty());
        assert!(children(&VIEWS.replace("    b = a + 8;", "    while (n--) {\n    b = a + 8;").replace("*arg0 = b + 8;", "*arg0 = b + 8;\n    }")).is_empty());
    }
}
