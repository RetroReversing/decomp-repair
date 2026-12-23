//! Rust-only repair: literal addresses the target never loads, written as members of the record at the pool word it
//! builds them from.
//!
//! m2c folds `ldr r3, =0x03003C90; movs r2, #0xA8; lsls r2, r2, #1; adds r0, r3, r2; strb r1, [r0]` into
//! `*(s8 *)0x03003DE0 = ..`, and a loop over `r3 + 0x153 + i` into `*(s32 *)(0x03003DE3 + (s32) i)`. Compiled, each address
//! is a pool word of its own. The game wrote members of one global: `D_03003C90.m150`, `D_03003C90.m153[i]`. The record has
//! to be a symbol: through `((struct R *)0x03003C90)` the compiler folds the sum again (1545 where the symbol is exact).
//!
//! The widths are the target's too: m2c reads and writes such a byte table as `s32` and narrows the value with a cast, so an
//! access the target makes as a byte or halfword, at a record's member or at an indexed table of its own address,
//! takes that width. A temporary read once by the next statement goes back into it, since it holds the word otherwise
//! (495 left with it).
//!
//! Why no JSON rule: the member's offset is the literal minus the address the target's registers hold there.
//! `fixed_address_record_view` views a record at a literal the source or the target names with small offsets
//! (`[rB, #K]`); this follows the constants added to the base in registers.
//!
//! Children: the record, the widths and the temporaries; then without the temporaries' fold.
//!
//! A 40-instruction GBA function (old_agbcc -mthumb-interwork -O2): 2260 -> 0 in one step.
use super::fixed_address_record_view::{number, size};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, finditer, group, re, Edit};
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "folded_address_symbol_record",
    families: &["folded_address_symbol_record"],
    needs: &["source", "name", "asm"],
    order: 94,
    lanes: &["draft", "beam", "local"],
    archs: &["arm", "thumb"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "folded_address_symbol_record";
type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn work_ram(address: i64) -> bool {
    (0x0200_0000..0x0400_0000).contains(&address)
}

/// What a register holds: a number, or a work-RAM pool word plus an offset, with an unknown index added or not.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Held {
    Number(i64),
    Address { base: i64, offset: i64, indexed: bool },
}

/// One load or store of the target through such an address.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Access {
    base: i64,
    offset: i64,
    indexed: bool,
    width: i64,
    signed: bool,
}

struct Line {
    label: Option<String>,
    op: String,
    words: Vec<String>,
    literal: Option<i64>,
}

fn register(word: &str) -> Option<usize> {
    let word = word.trim_matches(|c| matches!(c, '[' | ']' | '!' | '{' | '}'));
    match word {
        "sl" => Some(10),
        "sb" => Some(9),
        "fp" => Some(11),
        "ip" => Some(12),
        _ => word.strip_prefix('r')?.parse().ok().filter(|&n| n < 13),
    }
}

/// The code of the listing, and the words of its pool.
fn parse(asm: &str) -> (Vec<Line>, Vec<i64>) {
    let mut pool: Vec<(String, i64)> = vec![];
    for line in asm.lines() {
        if let Some((label, word)) = line.split_once(": .4byte") {
            if let Some(value) = number(word.split('@').next().unwrap_or("")) {
                pool.push((label.trim().to_string(), value));
            }
        }
    }
    let mut out = vec![];
    let mut label = None;
    for line in asm.lines() {
        let (code, comment) = line.split_once('@').unwrap_or((line, ""));
        let mut words: Vec<String> = code.replace(',', " ").split_whitespace().map(str::to_string).collect();
        if words.first().is_some_and(|w| w.ends_with(':')) {
            label = Some(words.remove(0).trim_end_matches(':').to_string());
        }
        if words.is_empty() || words[0].starts_with('.') || words[0].contains("func_start") {
            continue;
        }
        let op = words.remove(0);
        let literal = (op == "ldr" && words.len() == 2 && !words[1].starts_with('['))
            .then(|| pool.iter().find(|p| p.0 == words[1]).map(|p| p.1).or_else(|| number(comment.trim().trim_start_matches('='))))
            .flatten();
        out.push(Line { label: label.take(), op, words, literal });
    }
    (out, pool.into_iter().map(|p| p.1).collect())
}

/// The registers an instruction changes.
fn written(line: &Line) -> Vec<usize> {
    let op = line.op.as_str();
    if matches!(op, "bl" | "blx") {
        return vec![0, 1, 2, 3, 12];
    }
    if op.starts_with("str") || matches!(op, "cmp" | "cmn" | "tst" | "nop" | "push" | "pop") || op.starts_with('b') && !op.starts_with("bic") {
        return vec![];
    }
    line.words.first().and_then(|w| register(w)).into_iter().collect()
}

fn accesses(lines: &[Line]) -> Vec<Access> {
    let mut held: [Option<Held>; 13] = [None; 13];
    let mut out: Vec<Access> = vec![];
    for (at, line) in lines.iter().enumerate() {
        if let Some(label) = &line.label {
            // Around a loop a register keeps its value when the loop doesn't write it; at any other join only when
            // nothing writes it twice.
            let jumps: Vec<usize> = lines.iter().enumerate().filter(|(_, l)| l.op.starts_with('b') && l.words.first() == Some(label)).map(|(i, _)| i).collect();
            let back = jumps.iter().all(|&j| j >= at).then(|| jumps.iter().max().copied().unwrap_or(at));
            for (r, value) in held.iter_mut().enumerate() {
                let writes = |lines: &[Line]| lines.iter().filter(|l| written(l).contains(&r)).count();
                let lost = match back {
                    Some(end) => writes(&lines[at..=end]) > 0,
                    None => writes(lines) > 1,
                };
                if lost {
                    *value = None;
                }
            }
        }
        let words: Vec<&str> = line.words.iter().map(String::as_str).collect();
        let step = |w: &str| w.strip_prefix('#').and_then(number);
        let of = |w: &str| register(w).and_then(|r| held[r]);
        let sum = |a: Option<Held>, b: Option<Held>| match (a, b) {
            (Some(Held::Number(x)), Some(Held::Number(y))) => Some(Held::Number(x + y)),
            (Some(Held::Address { base, offset, indexed }), Some(Held::Number(n))) | (Some(Held::Number(n)), Some(Held::Address { base, offset, indexed })) => {
                Some(Held::Address { base, offset: offset + n, indexed })
            }
            (Some(Held::Address { base, offset, .. }), None) | (None, Some(Held::Address { base, offset, .. })) => Some(Held::Address { base, offset, indexed: true }),
            _ => None,
        };
        let width = match line.op.as_str() {
            "ldr" | "str" => Some(4),
            "ldrh" | "strh" | "ldsh" | "ldrsh" => Some(2),
            "ldrb" | "strb" | "ldsb" | "ldrsb" => Some(1),
            _ => None,
        };
        if let (Some(width), Some(true)) = (width, words.get(1).map(|w| w.starts_with('['))) {
            let shift = words.get(2).map(|w| w.trim_end_matches(']'));
            let place = match shift {
                None => of(words[1]),
                Some(k) if k.starts_with('#') => sum(of(words[1]), step(k).map(Held::Number)),
                Some(r) => sum(of(words[1]), of(r)),
            };
            if let Some(Held::Address { base, offset, indexed }) = place {
                out.push(Access { base, offset, indexed, width, signed: matches!(line.op.as_str(), "ldsh" | "ldrsh" | "ldsb" | "ldrsb") });
            }
        }
        let next = match (line.op.trim_end_matches('s'), &words[..]) {
            ("ldr", [_, _]) => line.literal.map(|v| if work_ram(v) { Held::Address { base: v, offset: 0, indexed: false } } else { Held::Number(v) }),
            ("mov", [_, from]) => step(from).map(Held::Number).or_else(|| of(from)),
            ("add", [to, by]) => sum(of(to), step(by).map(Held::Number).or_else(|| of(by))),
            ("add", [_, from, by]) => sum(of(from), step(by).map(Held::Number).or_else(|| of(by))),
            ("sub", [to, by]) => step(by).and_then(|k| sum(of(to), Some(Held::Number(-k)))),
            ("lsl", [_, from, by]) => match (of(from), step(by)) {
                (Some(Held::Number(n)), Some(k)) if (0..32).contains(&k) => Some(Held::Number(n << k)),
                _ => None,
            },
            _ => None,
        };
        // two unknowns added, or an address stepped by an unknown in place, stay unknown
        for r in written(line) {
            held[r] = None;
        }
        if let (Some(r), true) = (words.first().and_then(|w| register(w)), next.is_some()) {
            if written(line).contains(&r) {
                held[r] = next;
            }
        }
    }
    out
}

/// One access of the source at a literal address: its span, type, address and what is added to it.
struct Use {
    start: usize,
    end: usize,
    kind: String,
    address: i64,
    index: Option<String>,
}

fn uses(clean: &[char], from: usize, to: usize) -> Vec<Use> {
    let mut out = vec![];
    let head = re(r"\*\s*\(\s*((?:(?:unsigned|signed)\s+)?[A-Za-z_]\w*)\s*\*\s*\)\s*(?=\(|0[xX])");
    let literal = re(r"0[xX]([0-9A-Fa-f]{7,8})[uU]?\b");
    for m in finditer(&head, clean, from, to) {
        let (start, at) = (m[0].unwrap(), m[1].unwrap());
        let wrapped = clean[at] == '(';
        let begin = at + if wrapped { 1 + clean[at + 1..to].iter().take_while(|c| c.is_whitespace()).count() } else { 0 };
        let Some(hit) = literal.match_at(clean, begin) else { continue };
        let Ok(address) = i64::from_str_radix(&s(group(clean, &hit, 1)), 16) else { continue };
        let mut end = hit[1].unwrap();
        let mut index = None;
        if wrapped {
            let Some(shut) = close(clean, at, '(', ')') else { continue };
            let rest = s(&clean[end..shut - 1]);
            let rest = rest.trim();
            if !rest.is_empty() {
                let Some(added) = rest.strip_prefix('+') else { continue };
                index = Some(added.trim().to_string());
            }
            end = shut;
        }
        let after: String = clean[end..to].iter().skip_while(|c| c.is_whitespace()).take(2).collect();
        if after.starts_with(['[', '.', '(']) || after == "->" || !work_ram(address) {
            continue;
        }
        out.push(Use { start, end, kind: s(group(clean, &m, 1)), address, index });
    }
    out
}

/// The type for an access the target makes at this width: the source's own when it has it.
fn typed(kind: &str, access: &Access) -> Option<String> {
    if size(kind)? == access.width {
        return Some(kind.to_string());
    }
    Some(format!("{}{}", if access.signed { "s" } else if access.width == 4 { "s" } else { "u" }, access.width * 8))
}

/// `t = X; .. (cast) t ..;`: the value of a temporary set once and read once, by the statement after it.
fn folded(source: &[char], name: &[char]) -> Option<Text> {
    let part = view(source, name)?;
    let body = part.body();
    let base = part.opening + 1;
    let set = re(&format!(r"(?<=[;{{}}])\s*(?:({IDENT})\s*=\s*(\*\s*\([^;{{}}=]*|D_[0-9A-F]{{8}}\.[^;{{}}=]*?)\s*;)"));
    let mut edits: Vec<Edit> = vec![];
    for m in finditer(&set, body, 0, body.len()) {
        let local = s(&escape(group(body, &m, 1)));
        let all = finditer(&re(&format!(r"(?<![\w.])(?<!->){local}\b")), body, 0, body.len());
        let declared = finditer(&re(&format!(r"(?<=[;{{}}])[ \t]*(?:\n[ \t]*)?(?:s32|u32|int)\s+{local}\s*;")), body, 0, body.len());
        let ([d], 3) = (&declared[..], all.len()) else { continue };
        let end = m[1].unwrap();
        let Some(stop) = body[end..].iter().position(|&c| c == ';').map(|p| p + end) else { continue };
        let Some(read) = all.iter().find(|r| r[0].unwrap() > end && r[0].unwrap() < stop) else { continue };
        let read = (read[0].unwrap(), read[1].unwrap());
        // the read is the stored value of a plain assignment, behind a cast or not
        let between = s(&body[end..read.0]);
        let Some((target, cast)) = between.split_once('=') else { continue };
        if target.contains(['{', '}', '?']) || !re(r"^\s*(?:\(\s*\w+\s*\)\s*)?\Z").search(&cs(cast), 0).is_some() || !body[read.1..stop].iter().all(|c| c.is_whitespace()) {
            continue;
        }
        edits.push((base + m[2].unwrap(), base + end, vec![]));
        edits.push((base + read.0, base + read.1, group(body, &m, 2).to_vec()));
        edits.push((base + d[0].unwrap(), base + d[1].unwrap(), vec![]));
    }
    (!edits.is_empty()).then(|| edit(source, &edits))
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let (lines, pool) = parse(&s(asm));
    let seen = accesses(&lines);
    if seen.iter().all(|a| a.offset == 0) {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let Some((start, _)) = super::csource::find(source, name) else { return vec![] };
    let found = uses(&part.clean, part.opening, part.end);
    // the pool word an address the target never loads is built from
    let home = |u: &Use| seen.iter().filter(|a| a.base + a.offset == u.address && a.indexed == u.index.is_some() && a.offset > 0).max_by_key(|a| a.base).filter(|_| !pool.contains(&u.address));
    let mut bases: Vec<i64> = found.iter().filter_map(|u| home(u).map(|a| a.base)).collect();
    bases.sort();
    bases.dedup();
    if bases.is_empty() || bases.iter().any(|b| re(&format!(r"\bD_{b:08X}\b")).search(&part.clean, 0).is_some()) {
        return vec![];
    }
    let mut edits: Vec<Edit> = vec![];
    let mut layouts = String::new();
    for &base in &bases {
        // offset, type, an array
        let mut members: Vec<(i64, String, bool)> = vec![];
        for u in &found {
            let own = seen.iter().find(|a| a.base == base && a.offset == 0 && u.address == base && a.indexed == u.index.is_some());
            let Some(access) = home(u).filter(|a| a.base == base).or(own) else { continue };
            let Some(kind) = typed(&u.kind, access) else { return vec![] };
            let offset = u.address - base;
            let array = u.index.is_some();
            match members.iter().find(|m| m.0 == offset) {
                Some(m) if size(&m.1) != size(&kind) || m.2 != array => return vec![],
                Some(_) => {}
                None => members.push((offset, kind.clone(), array)),
            }
            let member = format!("D_{base:08X}.m{offset:X}");
            let text = match &u.index {
                None => member,
                Some(index) if access.width == 1 => format!("{member}[{index}]"),
                Some(index) => format!("*({kind} *)((u8 *){member} + ({index}))"),
            };
            edits.push((u.start, u.end, cs(&text)));
        }
        members.sort_by_key(|m| m.0);
        let mut end = 0;
        let mut fields = String::new();
        for (i, (offset, kind, array)) in members.iter().enumerate() {
            let one = size(kind).unwrap_or(1);
            if *offset < end || offset % one != 0 {
                return vec![];
            }
            if *offset > end {
                fields.push_str(&format!(" u8 pad{end:X}[0x{:X}];", offset - end));
            }
            // an array runs up to the next member; the last one's length is not known
            let count = if *array { members.get(i + 1).map_or(1, |n| (n.0 - offset) / one).max(1) } else { 1 };
            let suffix = if *array { format!("[{count}]") } else { String::new() };
            fields.push_str(&format!(" {kind} m{offset:X}{suffix};"));
            end = offset + one * count;
        }
        layouts.push_str(&format!("struct FoldedRec_{base:08X} {{{fields} }};\nextern struct FoldedRec_{base:08X} D_{base:08X};\n"));
    }
    // a table at an address of its own, read at the target's width
    for u in &found {
        let Some(index) = u.index.as_ref().filter(|_| !edits.iter().any(|e| e.0 == u.start)) else { continue };
        let there: Vec<&Access> = seen.iter().filter(|a| a.indexed && a.base == u.address && a.offset == 0).collect();
        if let Some(kind) = there.first().filter(|f| there.iter().all(|a| a.width == f.width)).and_then(|a| typed(&u.kind, a)) {
            if kind != u.kind {
                edits.push((u.start, u.end, cs(&format!("*({kind} *)(0x{:08X} + {index})", u.address))));
            }
        }
    }
    let line = part.clean[..start].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
    edits.push((line, line, cs(&layouts)));
    let whole = edit(source, &edits);
    folded(&whole, name).into_iter().chain([whole.clone()]).map(|t| (cs(FAMILY), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "folded_address_symbol_record.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ASM: &str = "f:\n\tpush {r4, lr}\n\tldr r3, _1 @ =0x03001000\n\tmovs r2, #0xA8\n\tlsls r2, r2, #0x01\n\tadds r0, r3, r2\n\tstrb r1, [r0, #0x00]\n\tadds r2, #0x02\n\tadds r1, r3, r2\n\tstrh r0, [r1, #0x00]\n\tmovs r2, #0x00\n\tldr r0, _2 @ =0x00000154\n\tadds r4, r3, r0\n\tldr r3, _3 @ =0x03002000\n_0:\n\tadds r1, r2, r4\n\tadds r0, r2, r3\n\tldrb r0, [r0, #0x00]\n\tstrb r0, [r1, #0x00]\n\tadds r0, r2, #0x1\n\tlsls r0, r0, #0x18\n\tlsrs r2, r0, #0x18\n\tcmp r2, #0x02\n\tbls _0\n\tpop {r4}\n\tbx r0\n_1: .4byte 0x03001000\n_2: .4byte 0x00000154\n_3: .4byte 0x03002000\n";
    const SRC: &str = "void f(void) {\n    u8 i;\n    *(s8 *)0x03001150 = x + 1;\n    *(s16 *)0x03001152 = y;\n    i = 0;\n    do {\n        s32 temp;\n        temp = *(s32 *)(0x03002000 + (s32) i);\n        *(s32 *)(0x03001154 + (s32) i) = (u8) temp;\n        i += 1;\n    } while (i <= 2U);\n}\n";

    fn run(src: &str, asm: &str) -> Vec<String> {
        variants(&cs(src), &cs("f"), &cs(asm)).iter().map(|(_, t)| s(t)).collect()
    }

    #[test]
    fn the_folded_addresses_are_members_at_the_targets_widths() {
        let out = run(SRC, ASM);
        assert_eq!(out.len(), 2, "{out:?}");
        let head = "struct FoldedRec_03001000 { u8 pad0[0x150]; s8 m150; u8 pad151[0x1]; s16 m152; u8 m154[1]; };\nextern struct FoldedRec_03001000 D_03001000;\n";
        assert!(out[1].starts_with(head), "{}", out[1]);
        assert!(out[1].contains("    D_03001000.m150 = x + 1;\n    D_03001000.m152 = y;\n"), "{}", out[1]);
        assert!(out[1].contains("temp = *(u8 *)(0x03002000 + (s32) i);\n        D_03001000.m154[(s32) i] = (u8) temp;"), "{}", out[1]);
        assert!(out[0].contains("        D_03001000.m154[(s32) i] = (u8) *(u8 *)(0x03002000 + (s32) i);") && !out[0].contains("temp"), "{}", out[0]);
    }

    #[test]
    fn an_address_the_target_loads_is_left() {
        let own = ASM.replace("_2: .4byte 0x00000154", "_2: .4byte 0x00000154\n_4: .4byte 0x03001150\n_5: .4byte 0x03001152\n_6: .4byte 0x03001154");
        assert!(run(SRC, &own).is_empty());
        assert!(run(SRC, "f:\n\tbx lr\n").is_empty());
        // the symbol has another declaration already
        assert!(run(&format!("extern s32 D_03001000;\n{SRC}"), ASM).is_empty());
    }

    #[test]
    fn a_register_the_loop_writes_is_unknown_in_it() {
        let moved = ASM.replace("\tcmp r2, #0x02\n", "\tadds r4, r4, r0\n\tcmp r2, #0x02\n");
        assert!(run(SRC, &moved)[0].contains("*(s32 *)(0x03001154 + (s32) i)"));
    }
}
