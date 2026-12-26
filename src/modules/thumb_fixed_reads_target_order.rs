//! Rust-only repair: a read of a fixed address, which m2c writes where its value is used, moved to where the target makes it.
//!
//! m2c folds a load into the expression that uses it, past every store between the two. For memory it is a guess that holds;
//! for a device's registers or a flash chip in its command mode it is another program: `return *(u16 *)0x08000000;` at the
//! end reads the ROM, where the target read the chip's ID between two runs of command stores. The draft can't say so, the
//! listing does: it is read here for its stores to fixed addresses, its loops' ends and its loads from fixed addresses.
//! When the draft has the same stores and loops in the same order, each of its fixed reads that stands behind more of them
//! than the target's load does gets a local, set through a `volatile` pointer behind the store or the loop the load follows.
//!
//! Not a JSON rule: `asm_matches` can ask that a load comes before a store, but not how many stores and loops come before
//! it, which is what says where in the C the read goes.
//!
//! Measured on a 100-instruction GBA flash ID read (gcc-3.0-gba -Os): 3075 -> 1395 once its stores are volatile.
use super::csource::{blank, find};
use super::entry_parameter_copy_repairs::after_declarations;
use super::pattern_repairs::{close, finditer, group, re, slice};
use super::statement_scope_weight::statement_end;
use super::{cs, RustRepairMeta};
use std::collections::{HashMap, HashSet};

type Text = Vec<char>;

const FAMILY: &str = "thumb_fixed_reads_target_order";
const LIMIT: usize = 8;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "thumb_fixed_reads_target_order",
    families: &[FAMILY],
    needs: &["source", "name", "asm"],
    order: 97,
    lanes: &["draft", "beam", "local"],
    archs: &["arm"],
    directives: false,
    sdk: false,
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Event {
    Store(u32),
    LoopEnd,
}

enum Line {
    Label(String),
    Instruction(String, Vec<String>),
}

struct Listing {
    lines: Vec<Line>,
    pools: HashMap<String, String>,
}

/// The labels and instructions of a Thumb listing, comments and directives left out, and its literal words by label.
fn listing(asm: &str) -> Listing {
    let (mut lines, mut pools) = (vec![], HashMap::new());
    for raw in asm.lines() {
        let mut line = raw.split('@').next().unwrap_or("").trim();
        if let Some((label, rest)) = line.split_once(':').filter(|(l, _)| !l.is_empty() && l.chars().all(|c| c.is_alphanumeric() || "_.$".contains(c))) {
            let rest = rest.trim();
            if let Some(value) = rest.strip_prefix(".4byte").or_else(|| rest.strip_prefix(".word")) {
                pools.insert(label.to_string(), value.trim().to_string());
                continue;
            }
            lines.push(Line::Label(label.to_string()));
            line = rest;
        }
        let (op, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        if op.is_empty() || op.starts_with('.') || op.contains("func") {
            continue;
        }
        // operands: commas inside `[r3, #2]` or `{r4, lr}` part nothing
        let (mut operands, mut depth) = (vec![String::new()], 0);
        for c in rest.chars() {
            depth += i32::from("[{".contains(c)) - i32::from("]}".contains(c));
            if c == ',' && depth == 0 {
                operands.push(String::new());
            } else {
                operands.last_mut().unwrap().push(c);
            }
        }
        lines.push(Line::Instruction(op.to_string(), operands.iter().map(|o| o.trim().to_string()).collect()));
    }
    Listing { lines, pools }
}

/// The target's stores to fixed addresses and loops' ends in order, and its loads from fixed addresses, each with how many
/// of those come before it.
fn target(asm: &str) -> (Vec<Event>, Vec<(u32, usize)>) {
    let listing = listing(asm);
    let mut labels: HashMap<&str, usize> = HashMap::new();
    for (k, line) in listing.lines.iter().enumerate() {
        if let Line::Label(name) = line {
            labels.insert(name, k);
        }
    }
    let branch = |op: &str| op.starts_with('b') && !matches!(op, "bl" | "blx" | "bx" | "bic" | "bics");
    let jumps: Vec<(usize, usize)> = listing
        .lines
        .iter()
        .enumerate()
        .filter_map(|(k, line)| match line {
            Line::Instruction(op, args) if branch(op) => Some((k, *labels.get(args.first()?.as_str())?)),
            _ => None,
        })
        .collect();
    let written = |line: &Line| match line {
        Line::Instruction(op, args) if !op.starts_with("str") && !op.starts_with("cmp") && !branch(op) => args.first().cloned(),
        _ => None,
    };
    let number = |text: &str| -> Option<u32> {
        let text = text.trim().trim_start_matches('#');
        match text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
            Some(hex) => u32::from_str_radix(hex, 16).ok(),
            None => text.parse().ok(),
        }
    };
    let (mut events, mut loads) = (vec![], vec![]);
    let mut held: HashMap<String, u32> = HashMap::new();
    for (k, line) in listing.lines.iter().enumerate() {
        let (op, args) = match line {
            Line::Label(_) => {
                // what any way round to this label sets on the way is not known here
                for &(from, _) in jumps.iter().filter(|j| j.1 == k) {
                    for between in &listing.lines[from.min(k)..from.max(k)] {
                        if let Some(register) = written(between) {
                            held.remove(&register);
                        }
                    }
                }
                continue;
            }
            Line::Instruction(op, args) => (op.as_str(), args),
        };
        if jumps.iter().any(|&(from, to)| from == k && to < k) {
            events.push(Event::LoopEnd);
            continue;
        }
        if matches!(op, "bl" | "blx") {
            for register in ["r0", "r1", "r2", "r3", "ip", "r12"] {
                held.remove(register);
            }
            continue;
        }
        // `[r3]`, `[r3, #2]`
        let address = args.get(1).and_then(|a| a.strip_prefix('[')?.strip_suffix(']')).and_then(|inside| {
            let mut parts = inside.split(',').map(str::trim);
            let base = *held.get(parts.next()?)?;
            let offset = match parts.next() {
                Some(text) => if text.starts_with('#') { number(text)? } else { *held.get(text)? },
                None => 0,
            };
            Some(base.wrapping_add(offset))
        });
        if op.starts_with("str") {
            events.extend(address.map(Event::Store));
            continue;
        }
        let of = |k: usize| args.get(k).and_then(|a| if a.starts_with('#') { number(a) } else { held.get(a).copied() });
        let value = match op {
            _ if op.starts_with("ldr") => {
                loads.extend(address.map(|a| (a, events.len())));
                args.get(1).and_then(|a| listing.pools.get(a)).and_then(|v| number(v))
            }
            "mov" | "movs" => of(1),
            "add" | "adds" if args.len() == 2 => of(0).zip(of(1)).map(|(a, b)| a.wrapping_add(b)),
            "add" | "adds" => of(1).zip(of(2)).map(|(a, b)| a.wrapping_add(b)),
            "sub" | "subs" if args.len() == 2 => of(0).zip(of(1)).map(|(a, b)| a.wrapping_sub(b)),
            "sub" | "subs" => of(1).zip(of(2)).map(|(a, b)| a.wrapping_sub(b)),
            "lsl" | "lsls" if args.len() == 2 => of(0).zip(of(1)).and_then(|(a, b)| a.checked_shl(b)),
            "lsl" | "lsls" => of(1).zip(of(2)).and_then(|(a, b)| a.checked_shl(b)),
            _ => None,
        };
        if let Some(register) = written(line) {
            match value {
                Some(v) => held.insert(register, v),
                None => held.remove(&register),
            };
        }
    }
    (events, loads)
}

/// `*(u16 *)0x08000000` and m2c's `M2C_FIELD((void *)0x08000000, u16 *, 2)`: (start, end, type, address).
fn accesses(clean: &[char], from: usize, to: usize) -> Vec<(usize, usize, String, u32)> {
    let mut found = vec![];
    let plain = re(r"\*\(((?:volatile[ \t]+)?)([su](?:8|16|32))[ \t]*\*\)[ \t]*0[xX]([0-9A-Fa-f]+)\b");
    let field = re(r"\bM2C_FIELD\(\(void[ \t]*\*\)[ \t]*0[xX]([0-9A-Fa-f]+),[ \t]*([su](?:8|16|32))[ \t]*\*,[ \t]*(0[xX][0-9A-Fa-f]+|\d+)\)");
    let text = |g: &[char]| g.iter().collect::<String>();
    for m in finditer(&plain, clean, from, to) {
        if let Ok(address) = u32::from_str_radix(&text(group(clean, &m, 3)), 16) {
            found.push((m[0].unwrap(), m[1].unwrap(), text(group(clean, &m, 2)), address));
        }
    }
    for m in finditer(&field, clean, from, to) {
        let offset = text(group(clean, &m, 3));
        let offset = match offset.strip_prefix("0x").or_else(|| offset.strip_prefix("0X")) {
            Some(hex) => u32::from_str_radix(hex, 16).ok(),
            None => offset.parse().ok(),
        };
        if let (Ok(address), Some(offset)) = (u32::from_str_radix(&text(group(clean, &m, 1)), 16), offset) {
            found.push((m[0].unwrap(), m[1].unwrap(), text(group(clean, &m, 2)), address.wrapping_add(offset)));
        }
    }
    found.sort();
    found
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    moved(source, name, asm).map(|t| (cs(FAMILY), t)).into_iter().collect()
}

fn moved(source: &[char], name: &[char], asm: &[char]) -> Option<Text> {
    let sp = find(source, name)?;
    let clean = blank(source);
    let opening = sp.0 + clean[sp.0..sp.1.min(clean.len())].iter().position(|&c| c == '{')?;
    let end = close(&clean, opening, '{', '}')? - 1;
    let assigned = |at: usize| re(r"\s*=(?!=)").match_at(slice(&clean, at, end), 0).is_some();
    let all = accesses(&clean, opening + 1, end);
    if all.is_empty() || all.iter().all(|a| assigned(a.1)) {
        return None;
    }
    let (wanted, loads) = target(&asm.iter().collect::<String>());
    let declared = after_declarations(&clean, opening + 1, end);
    // The statements of the function's own level that are an event, and where each ends.
    let mut events: Vec<(Event, usize)> = vec![];
    let mut labels: HashSet<Text> = HashSet::new();
    let label = re(r"\s*([A-Za-z_]\w*)[ \t]*:(?!:)");
    let mut at = declared;
    loop {
        while let Some(m) = label.match_at(slice(&clean, at, end), 0) {
            labels.insert(group(slice(&clean, at, end), &m, 1).to_vec());
            at += m[1].unwrap();
        }
        while at < end && clean[at].is_whitespace() {
            at += 1;
        }
        if at >= end {
            break;
        }
        let stop = statement_end(&clean, at, end).ok().flatten().filter(|&s| s > at && s <= end)?;
        let text = slice(&clean, at, stop);
        let stores: Vec<&(usize, usize, String, u32)> = all.iter().filter(|a| at <= a.0 && a.1 <= stop && assigned(a.1)).collect();
        let jumps = re(r"\bgoto\s+([A-Za-z_]\w*)\s*;").find_all(text);
        let back = jumps.iter().any(|m| labels.contains(group(text, m, 1)));
        let compound = re(r"(?:if|for|while|do|switch)\b|\{").match_at(text, 0).is_some();
        if compound && !stores.is_empty() {
            return None; // a store some path skips has no place in the one order both sides have
        }
        if let [store] = stores[..] {
            if store.0 != at {
                return None;
            }
            events.push((Event::Store(store.3), stop));
        } else if !stores.is_empty() {
            return None;
        } else if back || re(r"(?:for|while|do)\b").match_at(text, 0).is_some() {
            events.push((Event::LoopEnd, stop));
        }
        at = stop;
    }
    if events.iter().map(|e| e.0).ne(wanted.iter().copied()) {
        return None;
    }
    let mut edits: Vec<(usize, usize, Text)> = vec![];
    let mut reads: Vec<(usize, usize, String)> = vec![]; // the load's rank, where its local is set, the statement
    let mut locals = String::new();
    for (start, stop, kind, address) in all.iter().filter(|a| !assigned(a.1)) {
        let mut ours = loads.iter().enumerate().filter(|(_, l)| l.0 == *address);
        let (Some((rank, &(_, before))), None) = (ours.next(), ours.next()) else { continue };
        if all.iter().filter(|a| a.3 == *address && !assigned(a.1)).count() != 1 || before == 0 || reads.len() == LIMIT {
            continue;
        }
        if before >= events.iter().filter(|e| e.1 <= *start).count() {
            continue; // already no later than the target has it
        }
        // a cast of the same width right before it is the value's own type
        let cast = re(r"\(([su](?:8|16|32))\)[ \t]*\Z").search(&clean[opening..*start], 0);
        let cast = cast.map(|m| (opening + m[0].unwrap(), group(&clean[opening..*start], &m, 1).iter().collect::<String>())).filter(|c| c.1[1..] == kind[1..]);
        let (from, own) = cast.unwrap_or((*start, kind.clone()));
        let mut fresh = format!("early_{}", rank + 1);
        while re(&format!(r"\b{fresh}\b")).search(&clean, 0).is_some() {
            fresh.push('_');
        }
        locals.push_str(&format!("\n    {own} {fresh};"));
        reads.push((rank, events[before - 1].1, format!("\n    {fresh} = *(volatile {kind} *)0x{address:08X};")));
        edits.push((from, *stop, cs(&fresh)));
    }
    if reads.is_empty() {
        return None;
    }
    reads.sort();
    edits.push((declared, declared, cs(&locals)));
    edits.extend(reads.into_iter().map(|(_, at, text)| (at, at, cs(&text))));
    // stable: the reads behind one store keep the target's order
    edits.sort_by_key(|e| e.0);
    let (mut out, mut at): (Text, usize) = (vec![], 0);
    for (start, stop, text) in edits {
        out.extend_from_slice(&source[at..start]);
        out.extend(text);
        at = stop;
    }
    out.extend_from_slice(&source[at..]);
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    match name {
        "thumb_fixed_reads_target_order.variants" => {
            let get = |i: usize| text(a.get(i).copied().unwrap_or("\"\""));
            Some(list(&variants(&get(0), &get(1), &get(2)), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ASM: &str = "f:\n\tpush {r4, lr}\n\tldr r2, _P @ =0x0A000AAA\n\tmovs r3, #0x90\n\tstrh r3, [r2]\n\tsub sp, #4\n\tmovs r3, #0\n\tb _T\n_P: .4byte 0x0A000AAA\n_L:\n\tldr r3, [sp]\n\tadds r3, #1\n_T:\n\tstr r3, [sp]\n\tldr r3, [sp]\n\tcmp r3, #0x9\n\tble _L\n\tmovs r3, #0xA0\n\tlsls r3, r3, #0x14\n\tldrh r3, [r3]\n\tlsls r3, r3, #0x10\n\tasrs r0, r3, #0x10\n\tldr r3, _Q @ =0x0A000002\n\tldrh r1, [r3, #0]\n\tmovs r3, #0xF0\n\tstrh r3, [r2]\n\torrs r0, r1\n\tadd sp, #4\n\tpop {r4}\n\tpop {r1}\n\tbx r1\n_Q: .4byte 0x0A000002\n";
    const SOURCE: &str = "s32 f(void) {\n    volatile s32 sp0;\n\n    *(volatile u16 *)0x0A000AAA = 0x90;\n    for (sp0 = 0; sp0 <= 9; sp0++) {\n    }\n    M2C_FIELD((void *)0x0A000AA8, s16 *, 2) = 0xF0;\n    return (s16) *(u16 *)0x0A000000 | *(u16 *)0x0A000002;\n}\n";

    fn run(source: &str, asm: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"), &cs(asm)).iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn reads_go_behind_the_loop_the_target_makes_them_after() {
        let got = run(SOURCE, ASM);
        assert_eq!(got.len(), 1, "{got:#?}");
        let c = &got[0];
        assert!(c.contains("sp0++) {\n    }\n    early_1 = *(volatile u16 *)0x0A000000;\n    early_2 = *(volatile u16 *)0x0A000002;\n    M2C_FIELD("), "{c}");
        assert!(c.contains("volatile s32 sp0;\n    s16 early_1;\n    u16 early_2;\n") && c.contains("return early_1 | early_2;"), "{c}");
        // the same with m2c's goto loop
        let gotos = SOURCE.replace("    for (sp0 = 0; sp0 <= 9; sp0++) {\n    }\n", "    i = 0;\nloop_2:\n    sp0 = i;\n    if (i <= 9) {\n        i = sp0 + 1;\n        goto loop_2;\n    }\n");
        assert!(run(&gotos, ASM)[0].contains("goto loop_2;\n    }\n    early_1 = "));
    }

    #[test]
    fn nothing_where_the_orders_cannot_be_compared_or_agree() {
        // another store in the target
        assert!(run(SOURCE, &ASM.replace("\torrs r0, r1\n", "\tstrh r3, [r2, #2]\n\torrs r0, r1\n")).is_empty());
        // a store only one path makes
        assert!(run(&SOURCE.replace("    M2C_FIELD((void *)0x0A000AA8, s16 *, 2) = 0xF0;", "    if (sp0) {\n        *(s16 *)0x0A000AAA = 0xF0;\n    }"), ASM).is_empty());
        // read where the target reads
        let late = ASM.replace("\tldrh r3, [r3]\n", "").replace("\tldrh r1, [r3, #0]\n", "").replace("\torrs r0, r1\n", "\tldr r3, _Q\n\tldrh r1, [r3]\n\torrs r0, r1\n");
        assert!(run(SOURCE, &late).is_empty());
        // a register set differently on the way round a loop is no known address
        assert!(run(SOURCE, &ASM.replace("\tadds r3, #1\n", "\tadds r3, #1\n\tadds r2, #2\n")).is_empty());
    }
}
