//! dropped_address_argument.py: a trailing argument m2c dropped that the target sets to a symbol's address.
//! A leading one too: m2c writes `f(fmt, x)` where the target has `$a0` = `buf`, `$a1` = `fmt`, `$a2` = x. The shift shows when
//! the call's first argument is the symbol the target holds in `$a1`; `buf` goes in front, and a local that only holds
//! `buf` (`base = buf;` at the head of the function) is written as `buf`, so that every use shares the arm's own address.
//! Public: `variants(source, name, asm, arch, header)` (`asm` and `arch` are `None` for Python's `None`). `None` (`ni`) only where
//! the Python raises (the rewritten function not found again).
use super::csource::blank;
use super::integer_repair_support::{calls, edit, split_args, view, View, IDENT};
use super::pattern_repairs::{group, re, re_m, slice, span};
use super::target_call_arity_repairs::instructions;
use super::{cs, escape};
use std::collections::HashMap;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;

const FAMILY: &str = "dropped_address_argument";
const LIMIT: usize = 4;
const ARGUMENTS: [&str; 4] = ["a0", "a1", "a2", "a3"];
const NO_WRITE: [&str; 28] = [
    "sb", "sh", "sw", "sd", "swc1", "sdc1", "swl", "swr", "j", "jr", "b", "beq", "bne", "beqz", "bnez", "beql", "bnel", "beqzl", "bnezl",
    "blez", "bgtz", "bltz", "bgez", "mult", "multu", "div", "divu", "nop",
];

fn txt(t: &[char]) -> String { t.iter().collect() }

fn full(p: &str, t: &[char]) -> Option<Caps> {
    re(&format!(r"(?:{p})\Z")).match_at(t, 0)
}

#[derive(Clone, PartialEq)]
enum Held { Hi(Text), Address(Text) }

/// `_sites(asm)`: `[(callee, [{argument register: symbol}])]` in first-`jal` order, one entry per `jal`.
fn sites(asm: &[char]) -> Vec<(Text, Vec<Vec<(String, Text)>>)> {
    let mut found: Vec<(Text, Vec<Vec<(String, Text)>>)> = vec![];
    let mut held: HashMap<Text, Option<Held>> = HashMap::new();
    let mut fresh: Vec<(String, Option<Held>)> = vec![];
    let mut pending: Option<Text> = None;
    let target_re = re(r"\$(\w+)");
    let hi_re = r"\$(\w+)\s*,\s*%hi\(\s*(\w+)\s*\)";
    let lo_re = r"\$(\w+)\s*,\s*\$(\w+)\s*,\s*%lo\(\s*(\w+)\s*\)";
    let copy_re = r"\$(\w+)\s*,\s*\$(\w+)(?:\s*,\s*\$zero)?";

    let apply = |op: &str, operands: &[char], held: &mut HashMap<Text, Option<Held>>, fresh: &mut Vec<(String, Option<Held>)>| {
        let Some(t) = target_re.match_at(operands, 0) else { return };
        if NO_WRITE.contains(&op) { return; }
        let register = group(operands, &t, 1).to_vec();
        let mut value: Option<Held> = None;
        let mut taken = false;
        if op == "lui" {
            if let Some(m) = full(hi_re, operands) {
                value = Some(Held::Hi(group(operands, &m, 2).to_vec()));
                taken = true;
            }
        }
        if !taken && op == "addiu" {
            if let Some(m) = full(lo_re, operands) {
                let sym = group(operands, &m, 3).to_vec();
                if held.get(group(operands, &m, 2)).cloned().flatten() == Some(Held::Hi(sym.clone())) {
                    value = Some(Held::Address(sym));
                }
                taken = true;
            }
        }
        if !taken && ["move", "addu", "or", "daddu"].contains(&op) {
            if let Some(m) = full(copy_re, operands) {
                let dollars = operands.iter().filter(|c| **c == '$').count();
                if (op == "move") == (dollars == 2) {
                    value = held.get(group(operands, &m, 2)).cloned().flatten();
                }
            }
        }
        held.insert(register.clone(), value.clone());
        let rname = txt(&register);
        if ARGUMENTS.contains(&rname.as_str()) {
            fresh.retain(|(r, _)| *r != rname);
            fresh.push((rname, value));
        }
    };

    for (op, operands) in instructions(asm) {
        if let Some(callee) = pending.take() {
            apply(&op, &operands, &mut held, &mut fresh);
            let entry: Vec<(String, Text)> = fresh
                .iter()
                .filter_map(|(r, v)| match v { Some(Held::Address(s)) => Some((r.clone(), s.clone())), _ => None })
                .collect();
            match found.iter_mut().find(|(c, _)| *c == callee) {
                Some((_, list)) => list.push(entry),
                None => found.push((callee, vec![entry])),
            }
            fresh.clear();
            let keep = re(r"(?:s[0-8]|fp)\Z");
            held.retain(|r, _| keep.match_at(r, 0).is_some());
        } else if op == "jal" {
            pending = Some(super::csource::strip(&operands).to_vec());
        } else {
            apply(&op, &operands, &mut held, &mut fresh);
        }
    }
    found
}

/// `_declare(text, name, symbols)`: `extern u8 SYM[];` before the function for each symbol the source never names.
fn declare(text: Text, name: &[char], symbols: &[Text]) -> Option<Text> {
    let opening = view(&text, name)?.opening;
    let prefix = blank(&text[..opening.min(text.len())]);
    let missing: Vec<&Text> = symbols.iter().filter(|s| re(&format!(r"\b{}\b", txt(s))).search(&prefix, 0).is_none()).collect();
    if missing.is_empty() { return Some(text); }
    let clean = blank(&text);
    let head = re_m(&format!(r"^[^\n;]*\b{}\s*\([^;{{}}]*\)\s*\{{", txt(&escape(name))));
    let Some(h) = head.search(&clean, 0) else { return Some(text) };
    let at = h[0].unwrap();
    let mut out = text[..at].to_vec();
    for s in missing {
        out.extend(cs(&format!("extern u8 {}[];\n", txt(s))));
    }
    out.extend_from_slice(&text[at..]);
    Some(out)
}

type Added = Vec<((usize, usize), Vec<Text>)>;

/// `_apply(source, name, header, part, choice)`.
fn apply_choice(source: &[char], name: &[char], header: &[char], part: &View, choice: &[(Text, Added)]) -> Option<Text> {
    let mut edits = vec![];
    let mut symbols: Vec<Text> = vec![];
    let mut joined = header.to_vec();
    joined.push('\n');
    joined.extend_from_slice(&source[..part.opening.min(source.len())]);
    let declared = blank(&joined);
    let proto_src = blank(&source[..part.opening.min(source.len())]);
    for (callee, added) in choice {
        for ((_, end), extra) in added {
            if extra.is_empty() { continue; }
            let mut passed: Vec<Text> = vec![];
            for symbol in extra {
                let sy = txt(symbol);
                let scalar = re_m(&format!(r"^[ \t]*extern\b[^;\[(\n]*\b{sy}[ \t]*;")).search(&declared, 0).is_some();
                let mut p = if scalar { cs("&") } else { vec![] };
                p.extend_from_slice(symbol);
                passed.push(p);
                if !symbols.contains(symbol) && re(&format!(r"\b{sy}\b")).search(&declared, 0).is_none() {
                    symbols.push(symbol.clone());
                }
            }
            let mut r: Text = vec![];
            for p in passed { r.extend(cs(", ")); r.extend(p); }
            edits.push((*end, *end, r));
        }
        let proto = re_m(&format!(r"^[ \t]*[A-Za-z_][\w \t]*?[ \t*]{}[ \t]*(\([^;{{}}]*\))[ \t]*;", txt(&escape(callee))));
        if let Some(m) = proto.search(&proto_src, 0) {
            let (a, b) = span(&m, 1);
            if slice(&proto_src, a, b) != cs("()").as_slice() {
                edits.push((a, b, cs("()")));
            }
        }
    }
    declare(edit(source, &edits), name, &symbols)
}

/// The address in `$a0` that a call lost in front, where the C's first argument is the symbol in `$a1`: one child with every such
/// call, the locals that only hold an added symbol written as it.
fn leading(source: &[char], name: &[char], part: &View, asm: &[char]) -> Option<Text> {
    let mut edits = vec![];
    let mut symbols: Vec<Text> = vec![];
    for (callee, registers) in sites(asm) {
        if full(IDENT, &callee).is_none() { continue; }
        // by the symbol, not by place: GCC joins equal calls, so there are often fewer than in the C
        let of = |values: &[(String, Text)], register: &str| values.iter().find(|(r, _)| r == register).map(|(_, v)| v.clone());
        let pairs: Vec<(Option<Text>, Option<Text>)> = registers.iter().map(|v| (of(v, "a0"), of(v, "a1"))).collect();
        for (start, end) in calls(part, &callee) {
            let arguments = split_args(slice(&part.clean, start, end));
            let Some(&(a, b)) = arguments.first() else { continue };
            let argument = &slice(&part.clean, start, end)[a..b];
            let Some((Some(first), Some(second))) = pairs.iter().find(|p| p.1.as_ref().is_some_and(|x| re(&format!(r"\b{}\b", txt(x))).search(argument, 0).is_some())) else { continue };
            if pairs.iter().any(|p| p.0.as_ref() == Some(second) || (p.1.as_ref() == Some(second) && p.0.as_ref() != Some(first))) { continue; }
            // the symbol itself, `&` and casts allowed: anything added to it is another address
            let own = format!(r"\s*(?:\([\w ]+\**\)\s*)*&?{}\s*", txt(second));
            if first == second || arguments.len() > 3 || full(&own, argument).is_none() {
                continue;
            }
            let mut passed = first.clone();
            passed.extend(cs(", "));
            edits.push((start, start, passed));
            if !symbols.contains(first) { symbols.push(first.clone()); }
        }
    }
    if edits.is_empty() { return None; }
    let body = slice(&part.clean, part.opening, part.end);
    for symbol in &symbols {
        let set = re_m(&format!(r"^[ \t]*({IDENT})[ \t]*=[ \t]*{}[ \t]*;[ \t]*\n", txt(symbol)));
        for m in super::pattern_repairs::finditer(&set, body, 0, body.len()) {
            let local = txt(group(body, &m, 1));
            let sets = re(&format!(r"(?<![\w.>]){local}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?&)\s*{local}\b|\+\+\s*{local}\b|--\s*{local}\b|(?<![\w.>]){local}\s*(?:\+\+|--)"));
            let decl = re_m(&format!(r"^[ \t]*(?:[su](?:8|16|32)|char|void|M2C_UNK)[ \t]*\*[ \t]*{local}[ \t]*;[ \t]*\n"));
            let Some(d) = decl.search(body, 0) else { continue };
            if super::pattern_repairs::finditer(&sets, body, 0, body.len()).len() != 1 { continue; }
            for u in super::pattern_repairs::finditer(&re(&format!(r"(?<![\w.>]){local}\b")), body, 0, body.len()) {
                let (x, y) = span(&u, 0);
                if [&d, &m].iter().all(|s| x < span(s, 0).0 || y > span(s, 0).1) {
                    edits.push((part.opening + x, part.opening + y, symbol.clone()));
                }
            }
            for s in [&d, &m] {
                let (x, y) = span(s, 0);
                edits.push((part.opening + x, part.opening + y, vec![]));
            }
        }
    }
    edits.sort_by_key(|e| e.0);
    declare(edit(source, &edits), name, &symbols)
}

/// `variants(source, name, asm=None, arch=None, header='')`; `None` is `ni`.
pub fn variants(source: &[char], name: &[char], asm: Option<&[char]>, arch: Option<&[char]>, header: &[char]) -> Option<Vec<(String, Text)>> {
    if let Some(a) = arch {
        if a != cs("mips").as_slice() { return Some(vec![]); }
    }
    let asm = match asm { Some(a) if !a.is_empty() => a, _ => return Some(vec![]) };
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let mut usable: Vec<(Text, Added)> = vec![];
    for (callee, registers) in sites(asm) {
        if full(IDENT, &callee).is_none() { continue; }
        let found = calls(&part, &callee);
        if found.len() != registers.len() { continue; }
        let mut added: Added = vec![];
        for ((start, end), values) in found.iter().zip(registers.iter()) {
            let inner = slice(&part.clean, *start, *end);
            let arguments = if inner.iter().any(|c| !crate::scan::py_isspace(*c)) { split_args(slice(&part.source, *start, *end)).len() } else { 0 };
            let mut extra: Vec<Text> = vec![];
            for register in ARGUMENTS.iter().skip(arguments) {
                match values.iter().find(|(r, _)| r == register) {
                    Some((_, v)) => extra.push(v.clone()),
                    None => break,
                }
            }
            added.push(((*start, *end), if arguments > 0 { extra } else { vec![] }));
        }
        if added.iter().any(|(_, e)| !e.is_empty()) {
            usable.retain(|(c, _)| *c != callee);
            usable.push((callee, added));
        }
    }
    let mut sorted = usable.clone();
    sorted.sort_by(|a, b| a.0.cmp(&b.0));
    let mut choices: Vec<Vec<(Text, Added)>> = sorted.into_iter().map(|c| vec![c]).collect();
    if usable.len() > 1 { choices.insert(0, usable.clone()); }
    let mut out = vec![];
    for choice in choices.iter().take(LIMIT) {
        out.push((FAMILY.to_string(), apply_choice(source, name, header, &part, choice)?));
    }
    if let Some(t) = leading(source, name, &part, asm) {
        out.insert(0, (FAMILY.to_string(), t));
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "dropped_address_argument.variants" => {
            let o = |x: &str| if x == "none" { None } else { Some(text(x)) };
            let (asm, arch) = (o(a[2]), o(a[3]));
            let header = if a.len() > 4 { text(a[4]) } else { vec![] };
            variants(&text(a[0]), &text(a[1]), asm.as_deref(), arch.as_deref(), &header).map(|v| list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "s32 print();\nextern char gRows[];\nextern char kName[];\nextern char kText[];\nvoid f(s32 arg0) {\n    char *base;\n\n    base = gRows;\n    if (arg0) {\n        print(kName, arg0 ? 1 : 2);\n        print(base + 0x20, kText);\n    }\n}\n";
    const ASM: &str = "glabel f\n    lui $s0, %hi(gRows)\n    addiu $s0, $s0, %lo(gRows)\n    addu $a0, $s0, $zero\n    lui $a1, %hi(kName)\n    jal print\n     addiu $a1, $a1, %lo(kName)\n    addiu $a0, $s0, 0x20\n    lui $a1, %hi(kText)\n    jal print\n     addiu $a1, $a1, %lo(kText)\n    jr $ra\n     nop\n";

    fn run(source: &str, asm: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"), Some(&cs(asm)), Some(&cs("mips")), &[]).unwrap().iter().map(|v| txt(&v.1)).collect()
    }

    #[test]
    fn an_address_lost_in_front_is_written_and_its_base_local_goes() {
        let out = run(SOURCE, ASM);
        assert!(out[0].contains("print(gRows, kName, arg0 ? 1 : 2);\n        print(gRows + 0x20, kText);") && !out[0].contains("base"), "{}", out[0]);
        // a local that moves on is left alone
        let moved = run(&SOURCE.replace("print(base + 0x20, kText);", "base += 0x20; print(base, kText);"), ASM);
        assert!(moved[0].contains("print(gRows, kName") && moved[0].contains("base = gRows;"), "{}", moved[0]);
    }

    #[test]
    fn a_call_that_has_its_first_argument_is_left_alone() {
        assert!(run(&SOURCE.replace("print(kName", "print(gRows, kName"), ASM).is_empty());
        assert!(run(SOURCE, &ASM.replace("addu $a0, $s0, $zero", "addiu $a0, $sp, 0x10")).is_empty());
    }
}
