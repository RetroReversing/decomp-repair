//! Rust-only repair: a call whose arguments are fields the function has just stored, written with the arguments the
//! target sets up.
//!
//! ```text
//! s32 setRect(void *);                          s32 setRect(s32, s32, s32, s32, s32);
//! (*(s16 *)((s8 *)p + 0x2C4)) = 0;              (*(s16 *)((s8 *)p + 0x2C4)) = 0;
//! (*(s16 *)((s8 *)p + 0x2C6)) = 0x140;     ->   (*(s16 *)((s8 *)p + 0x2C6)) = 0x140;
//! ...                                           ...
//! setRect(0 & 0xFFFF);                          setRect(i, *(u16 *)((s8 *)p + 0x2C4), *(u16 *)((s8 *)p + 0x2C6), ..);
//! ```
//!
//! IDO forwards a value just stored into the narrow read that follows it, so the target passes `andi $a2, $s4, 0xFFFF`
//! (and even `andi $a1, $zero, 0xFFFF`) with no load: m2c, holding a stale prototype, keeps none of it. The stored
//! register and offset say which field each argument reads. A 132-instruction N64 pool initialiser, IDO 7.1 `-O2`:
//! 772 -> 0.
//!
//! A local passed unmasked is a full word to the target, so a narrow declaration of it becomes `s32`.
//!
//! Offered when at least two of a call's argument registers are masks of registers the same stretch of the target
//! stores, and the source stores those offsets through one pointer before its call.
use super::csource::{blank, find, strip};
use super::integer_repair_support::{split_args, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, span};
use super::RustRepairMeta;
use std::collections::BTreeMap;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "readback_call_arguments",
    families: &["readback_call_arguments"],
    needs: &["source", "asm", "name"],
    order: 63,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "readback_call_arguments";

type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn chars(t: &str) -> Text {
    t.chars().collect()
}

struct Instruction {
    op: String,
    args: Vec<String>,
}

fn instructions(asm: &str) -> Vec<Instruction> {
    let mut out = vec![];
    for line in asm.lines() {
        let mut line = line.to_string();
        while let Some(a) = line.find("/*") {
            let Some(b) = line[a..].find("*/") else { break };
            line.replace_range(a..a + b + 2, " ");
        }
        let mut rest = line.split('#').next().unwrap_or("").trim();
        while let Some((head, tail)) = rest.split_once(char::is_whitespace).or(Some((rest, ""))) {
            if !head.ends_with(':') {
                if !head.is_empty() && !head.starts_with('.') && head != "glabel" {
                    let args = tail.split(',').map(|a| a.trim().to_string()).filter(|a| !a.is_empty()).collect();
                    out.push(Instruction { op: head.to_ascii_lowercase(), args });
                }
                break;
            }
            rest = tail.trim();
        }
    }
    out
}

fn number(text: &str) -> Option<i64> {
    let (sign, body) = match text.strip_prefix('-') {
        Some(rest) => (-1, rest),
        None => (1, text),
    };
    let value = match body.strip_prefix("0x").or_else(|| body.strip_prefix("0X")) {
        Some(hex) => i64::from_str_radix(hex, 16).ok()?,
        None => body.parse().ok()?,
    };
    Some(sign * value)
}

/// `off($base)`.
fn memory(text: &str) -> Option<(i64, &str)> {
    let (off, base) = text.strip_suffix(')')?.split_once('(')?;
    Some((if off.is_empty() { 0 } else { number(off)? }, base))
}

#[derive(Clone)]
enum Passed {
    /// `andi $aN, $r, mask`: a narrow read of a value still in `$r`; the width in bytes of the mask.
    Narrow(String, i64),
    Copy(String),
    Other,
}

fn passed(i: &Instruction) -> Passed {
    match (i.op.as_str(), &i.args[..]) {
        ("andi", [_, from, mask]) => match number(mask) {
            Some(0xFFFF) => Passed::Narrow(from.clone(), 2),
            Some(0xFF) => Passed::Narrow(from.clone(), 1),
            _ => Passed::Other,
        },
        ("or" | "addu", [_, from, zero]) if zero == "$zero" => Passed::Copy(from.clone()),
        ("move", [_, from]) => Passed::Copy(from.clone()),
        _ => Passed::Other,
    }
}

/// One call of the target: what each argument position is given, and the stores (offset, register, width) before it.
struct Call {
    arguments: Vec<Passed>,
    stores: Vec<(i64, String, i64)>,
    /// Every store before the call, as (offset, register, base): a counter is often stored ahead of other calls.
    earlier: Vec<(i64, String, String)>,
}

fn calls(asm: &str, callee: &str) -> Vec<Call> {
    let code = instructions(asm);
    let jumps = |op: &str| op == "j" || op == "jr" || op == "jal" || op == "jalr" || (op.starts_with('b') && op != "break");
    let mut out = vec![];
    for at in 0..code.len() {
        if code[at].op != "jal" || code[at].args.first().map(String::as_str) != Some(callee) {
            continue;
        }
        let from = (0..at).rev().find(|&k| jumps(&code[k].op)).map_or(0, |k| k + 2);
        let mut registers: BTreeMap<String, Passed> = BTreeMap::new();
        let mut slots: BTreeMap<i64, Passed> = BTreeMap::new();
        let mut stores = vec![];
        let mut base_register = None;
        let earlier = code[..at]
            .iter()
            .filter(|i| matches!(i.op.as_str(), "sb" | "sh" | "sw"))
            .filter_map(|i| {
                let [value, to] = &i.args[..] else { return None };
                let (off, base) = memory(to)?;
                Some((off, value.clone(), base.to_string()))
            })
            .collect::<Vec<_>>();
        let window = (from.min(at)..at).chain((at + 1..code.len()).take(1));
        for k in window {
            let i = &code[k];
            let width = match i.op.as_str() {
                "sb" => 1,
                "sh" => 2,
                "sw" => 4,
                _ => 0,
            };
            if width > 0 {
                let [value, to] = &i.args[..] else { continue };
                let Some((off, base)) = memory(to) else { continue };
                if base != "$sp" {
                    base_register = Some(base.to_string());
                    stores.push((off, value.clone(), width));
                } else if width == 4 && off >= 0x10 {
                    slots.insert(off, registers.get(value).cloned().unwrap_or(Passed::Copy(value.clone())));
                }
            } else if let Some(to) = i.args.first() {
                registers.insert(to.clone(), passed(i));
            }
        }
        let mut arguments: Vec<Passed> = (0..4).map_while(|k| registers.get(&format!("$a{k}")).cloned()).collect();
        if arguments.len() == 4 {
            arguments.extend((0..).map_while(|k| slots.get(&(0x10 + 4 * k)).cloned()));
        }
        let earlier = earlier.into_iter().filter(|(_, _, b)| Some(b) == base_register.as_ref()).collect();
        out.push(Call { arguments, stores, earlier });
    }
    out
}

/// The field offset each masked argument reads: the one store of its register, or, for `$zero` (stored all over), the
/// offset its neighbours in a run of equal-width fields give.
fn offsets(call: &Call) -> BTreeMap<usize, (i64, i64)> {
    let mut found = BTreeMap::new();
    for (k, argument) in call.arguments.iter().enumerate() {
        let Passed::Narrow(register, width) = argument else { continue };
        if register == "$zero" {
            continue;
        }
        let mut hits = call.stores.iter().filter(|(_, r, w)| r == register && w == width);
        if let (Some((off, _, _)), None) = (hits.next(), hits.next()) {
            found.insert(k, (*off, *width));
        }
    }
    let known: Vec<(usize, (i64, i64))> = found.iter().map(|(&k, &v)| (k, v)).collect();
    for (k, argument) in call.arguments.iter().enumerate() {
        let Passed::Narrow(register, width) = argument else { continue };
        if register != "$zero" {
            continue;
        }
        let Some(&(j, (off, _))) = known.iter().filter(|(_, (_, w))| w == width).min_by_key(|(j, _)| j.abs_diff(k)) else {
            continue;
        };
        let want = off + (k as i64 - j as i64) * width;
        if call.stores.iter().any(|(o, r, w)| *o == want && r == "$zero" && w == width) {
            found.insert(k, (want, *width));
        }
    }
    found
}

struct Store {
    pointer: String,
    offset: i64,
    written: String,
    value: String,
    end: usize,
}

fn stores(source: &[char], clean: &[char], from: usize, to: usize) -> Vec<Store> {
    let direct = re_m(&format!(
        r"\(\s*\*\s*\(\s*{IDENT}\s*\*\s*\)\s*\(\s*\(\s*[su]8\s*\*\s*\)\s*(?P<p>{IDENT})\s*\+\s*(?P<o>\w+)\s*\)\s*\)\s*=(?!=)\s*(?P<v>[^;]*);"
    ));
    let field = re_m(&format!(
        r"M2C_FIELD\s*\(\s*(?P<p>{IDENT})\s*,\s*{IDENT}\s*\*\s*,\s*(?P<o>\w+)\s*\)\s*=(?!=)\s*(?P<v>[^;]*);"
    ));
    let mut out = vec![];
    for rx in [&direct, &field] {
        for m in finditer(rx, clean, from, to) {
            let (a, b) = span(&m, rx.names["v"]);
            let written = s(group(clean, &m, rx.names["o"]));
            let Some(offset) = number(&written) else { continue };
            out.push(Store {
                pointer: s(group(clean, &m, rx.names["p"])),
                offset,
                written,
                value: s(strip(&source[a..b])),
                end: m[1].unwrap(),
            });
        }
    }
    out
}

pub fn variants(source: &[char], asm: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some((begin, end)) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(body) = (begin..end).find(|&k| clean[k] == '{') else { return vec![] };
    let asm = s(asm);
    let statement = re_m(&format!(r"^[ \t]*(?P<f>{IDENT})\s*\((?P<a>[^;{{}}]*)\)\s*;"));
    let mut out: Vec<(Text, Text)> = vec![];
    for m in finditer(&statement, &clean, body, end) {
        let callee = s(group(&clean, &m, statement.names["f"]));
        let targets = calls(&asm, &callee);
        let [call] = &targets[..] else { continue };
        let found = offsets(call);
        if found.len() < 2 {
            continue;
        }
        let (at, stop) = (m[0].unwrap(), m[1].unwrap());
        let written = stores(source, &clean, body, at);
        let Some(pointer) = written.iter().max_by_key(|w| w.end).map(|w| w.pointer.clone()) else { continue };
        let at_offset = |off: i64| written.iter().filter(|w| w.pointer == pointer && w.offset == off).max_by_key(|w| w.end);
        let (a, b) = span(&m, statement.names["a"]);
        let given = &source[a..b];
        let old: Vec<String> = split_args(given).iter().map(|&(x, y)| s(strip(&given[x..y]))).filter(|x| !x.is_empty()).collect();
        let mut arguments = vec![];
        // Values the target passes unmasked: a local among them that the source declares narrow is a full word.
        let mut unmasked = vec![];
        // The last store through that pointer: where the moved call goes.
        let last = written.iter().filter(|w| w.pointer == pointer).map(|w| w.end).max().unwrap_or(0);
        for (k, argument) in call.arguments.iter().enumerate() {
            let text = if let Some(&(off, width)) = found.get(&k) {
                at_offset(off).map(|w| {
                    let kind = if width == 1 { "u8" } else { "u16" };
                    format!("*({kind} *)((s8 *){pointer} + {})", w.written)
                })
            } else {
                let stored = match argument {
                    Passed::Copy(register) if register != "$zero" => {
                        let mut hits = call.earlier.iter().filter(|(_, r, _)| r == register);
                        match (hits.next(), hits.next()) {
                            (Some(&(off, _, _)), None) => at_offset(off).map(|w| w.value.clone()),
                            _ => None,
                        }
                    }
                    _ => None,
                };
                unmasked.extend(stored.clone());
                stored.or_else(|| old.get(k).cloned())
            };
            let Some(text) = text else { break };
            arguments.push(text);
        }
        if arguments.len() != call.arguments.len() || arguments == old {
            continue;
        }
        let head = source[..at].len() + clean[at..stop].iter().take_while(|c| c.is_whitespace()).count();
        let line = format!("{callee}({});", arguments.join(", "));
        // The stale prototype takes the call's new arity.
        let prototype = re_m(&format!(r"^[ \t]*(?:extern\s+)?{IDENT}[\s*]+{callee}\s*\((?P<a>[^;{{}}()]*)\)\s*;"));
        let mut front = source[..begin].to_vec();
        if let Some(p) = finditer(&prototype, &clean, 0, begin).first() {
            let (x, y) = span(p, prototype.names["a"]);
            front.splice(x..y, chars(&vec!["s32"; arguments.len()].join(", ")));
        }
        let narrow: Vec<(usize, usize)> = unmasked
            .iter()
            .filter(|value| !value.is_empty() && value.chars().all(|c| c.is_alphanumeric() || c == '_'))
            .filter_map(|value| {
                let declaration = re_m(&format!(r"^[ \t]*(?P<t>[su](?:8|16))\s+{value}\s*;"));
                finditer(&declaration, &clean, body, at).first().map(|d| span(d, declaration.names["t"]))
            })
            .collect();
        // The declarations are inside the function, after any prototype the new arity has resized.
        let moved = front.len() as isize - begin as isize;
        let widened = |mut text: Text| {
            let mut spans = narrow.clone();
            spans.sort_unstable_by(|a, b| b.cmp(a));
            spans.dedup();
            for (x, y) in spans {
                text.splice((x as isize + moved) as usize..(y as isize + moved) as usize, chars("s32"));
            }
            text
        };
        let mut child = front.clone();
        child.extend_from_slice(&source[begin..head]);
        child.extend(chars(&line));
        child.extend_from_slice(&source[stop..]);
        out.push((chars(FAMILY), widened(child)));
        // The call also right after the pointer's last store, ahead of anything that moves the pointer.
        if last > 0 && !strip(&clean[last..at]).is_empty() {
            let pad = s(&source[at..head]);
            let pad = pad.rsplit('\n').next().unwrap_or("");
            let mut child = front.clone();
            child.extend_from_slice(&source[begin..last]);
            child.extend(chars(&format!("\n{pad}{line}")));
            child.extend_from_slice(&source[last..at]);
            child.extend_from_slice(&source[stop..]);
            out.push((chars(FAMILY), widened(child)));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "readback_call_arguments.variants" => {
            Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ASM: &str = "
sh         $s1, 6($s0)
jal        other
nop
sh         $zero, 0x2C4($s0)
sh         $s4, 0x2C6($s0)
sh         $zero, 0x2C8($s0)
sh         $s5, 0x2CA($s0)
andi       $t4, $s5, 0xFFFF
sw         $t4, 0x10($sp)
or         $a0, $s1, $zero
andi       $a1, $zero, 0xFFFF
andi       $a2, $s4, 0xFFFF
jal        setRect
andi       $a3, $zero, 0xFFFF
";

    const SOURCE: &str = "s32 setRect(void *);     /* extern */

void f(void) {
    u16 n;

    do {
        (*(s16 *)((s8 *)p + 6)) = n;
        (*(s16 *)((s8 *)p + 0x2C4)) = 0;
        (*(s16 *)((s8 *)p + 0x2C6)) = 0x140;
        (*(s16 *)((s8 *)p + 0x2C8)) = 0;
        (*(s16 *)((s8 *)p + 0x2CA)) = 0xF0;
        (*(s32 *)((s8 *)p + 0x2CC)) = 0;
        off += 0x2D8;
        setRect(0 & 0xFFFF);
    } while (n < 4);
}
";

    fn children(source: &str, asm: &str) -> Vec<String> {
        variants(&chars(source), &chars(asm), &chars("f")).iter().map(|(_, c)| s(c)).collect()
    }

    #[test]
    fn passes_the_stored_fields() {
        let call = "setRect(n, *(u16 *)((s8 *)p + 0x2C4), *(u16 *)((s8 *)p + 0x2C6), *(u16 *)((s8 *)p + 0x2C8), *(u16 *)((s8 *)p + 0x2CA));";
        let got = children(SOURCE, ASM);
        assert_eq!(got.len(), 2);
        assert!(got[0].starts_with("s32 setRect(s32, s32, s32, s32, s32);     /* extern */"), "{}", got[0]);
        assert!(got[0].contains("    s32 n;\n"), "{}", got[0]);
        assert!(got[0].contains(&format!("off += 0x2D8;\n        {call}\n    }}")), "{}", got[0]);
        assert!(got[1].contains(&format!("= 0;\n        {call}\n        off += 0x2D8;")), "{}", got[1]);
    }

    #[test]
    fn needs_the_target_to_pass_them() {
        let plain = ASM.replace("andi       $a2, $s4, 0xFFFF", "lhu        $a2, 0($s0)").replace("andi       $t4", "ori        $t4");
        assert!(children(SOURCE, &plain).is_empty());
        assert!(children(SOURCE, "").is_empty());
    }
}
