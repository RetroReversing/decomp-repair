//! Rust-only repair: call arguments the target loads from a stack array, where m2c substituted an unrelated name.
//!
//! m2c reads a call's arguments from the registers it can trace; where the target fills `$fa0`, `$fa1` and `$a2`
//! with `lwc1`/`lw` from a matrix on the stack (the translation row of an `s32 spC0[15]` handed to a getter), it
//! passed a parameter three times over. The load's offset is an element of the array: `spC0[12], spC0[13], spC0[14]`,
//! the array is `f32` when any of them is loaded with `lwc1` (grown to a multiple of four, as a 4x4 matrix is), and
//! the callee's integer parameter in that place takes an `f32`. All in one child: the array's type alone or the call
//! alone is worse. No JSON rule can turn a `$sp` offset into an index of an array the source declares.
use super::csource::{blank, splitlines, strip};
use super::integer_repair_support::{calls, edit, split_args, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, slice, Edit};
use super::{cs, escape, RustRepairMeta};

type Text = Vec<char>;

const FAMILY: &str = "stack_loaded_call_arguments";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "asm"],
    order: 90,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// The code of each assembly line, a label kept as `label:` so a window stops at it.
fn lines(asm: &[char]) -> Vec<String> {
    let comment = re(r"/\*.*?\*/");
    splitlines(asm)
        .into_iter()
        .map(|l| {
            let mut out = l.to_vec();
            while let Some(m) = comment.search(&out, 0) {
                out.drain(m[0].unwrap()..m[1].unwrap());
            }
            st(strip(&out))
        })
        .filter(|l| !l.is_empty() && !l.starts_with("glabel") && !l.starts_with("nonmatching"))
        .collect()
}

/// The argument position a register carries, when the first two arguments are floats or integers.
fn position(register: &str) -> Option<usize> {
    match register {
        "a0" | "fa0" | "f12" => Some(0),
        "a1" | "fa1" | "f14" => Some(1),
        "a2" => Some(2),
        "a3" => Some(3),
        _ => None,
    }
}

/// Per `jal callee`, in order: `(position, stack offset, float load)` for each argument register loaded from `$sp`
/// in the straight run before the call or its delay slot.
fn loads(asm: &[String], callee: &str) -> Vec<Vec<(usize, usize, bool)>> {
    let load = regex(r"^(lw|lwc1)\s+\$(\w+)\s*,\s*(0x[0-9a-fA-F]+|\d+)\(\$sp\)");
    let write = regex(r"^(?:[a-z][\w.]*)\s+\$(\w+)\s*,");
    let mut out = vec![];
    for (index, line) in asm.iter().enumerate() {
        if !jal(line, callee) {
            continue;
        }
        let mut window: Vec<&String> = vec![];
        for before in asm[..index].iter().rev() {
            if before.ends_with(':') || before.starts_with('j') || before.starts_with('b') {
                break;
            }
            window.push(before);
        }
        window.reverse();
        window.extend(asm.get(index + 1));
        let mut found: Vec<(usize, usize, bool)> = vec![];
        let mut set: Vec<usize> = vec![];
        for code in window.iter().rev() {
            let chars = cs(code);
            if code.starts_with("sw") || code.starts_with("sb") || code.starts_with("sh") || code.starts_with("sdc1") {
                continue;
            }
            // `mtc1 $v0, $f12` writes its second operand.
            let written = if code.starts_with("mtc1") {
                code.rsplit('$').next().map(|r| r.trim().to_string())
            } else {
                write.search(&chars, 0).map(|m| st(group(&chars, &m, 1)))
            };
            let Some(at) = written.as_deref().and_then(position) else { continue };
            if set.contains(&at) {
                continue;
            }
            set.push(at);
            if let Some(m) = load.search(&chars, 0) {
                let offset = st(group(&chars, &m, 3));
                let offset = match offset.strip_prefix("0x") {
                    Some(hex) => usize::from_str_radix(hex, 16).ok(),
                    None => offset.parse().ok(),
                };
                if let Some(offset) = offset {
                    found.push((at, offset, st(group(&chars, &m, 1)) == "lwc1"));
                }
            }
        }
        out.push(found);
    }
    out
}

fn regex(p: &str) -> crate::pyre::Regex {
    re(p)
}

fn jal(line: &str, callee: &str) -> bool {
    line.strip_prefix("jal").is_some_and(|rest| rest.trim() == callee)
}

struct Array {
    span: (usize, usize),
    name: String,
    base: usize,
    count: usize,
    float: bool,
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if asm.is_empty() {
        return vec![];
    }
    let asm = lines(asm);
    let declaration = re_m(r"^([ \t]*)(s32|u32|f32|M2C_UNK)[ \t]+(sp([0-9A-F]+))[ \t]*\[[ \t]*(0x[0-9A-Fa-f]+|\d+)[ \t]*\][ \t]*;");
    let arrays: Vec<Array> = finditer(&declaration, &part.clean, part.opening, part.end)
        .into_iter()
        .filter_map(|m| {
            let count = st(group(&part.clean, &m, 5));
            let count = match count.strip_prefix("0x") {
                Some(hex) => usize::from_str_radix(hex, 16).ok()?,
                None => count.parse().ok()?,
            };
            Some(Array {
                span: (m[4]?, m[1]?),
                name: st(group(&part.clean, &m, 3)),
                base: usize::from_str_radix(&st(group(&part.clean, &m, 4)), 16).ok()?,
                count,
                float: st(group(&part.clean, &m, 2)) == "f32",
            })
        })
        .collect();
    if arrays.is_empty() {
        return vec![];
    }
    let called = re(&format!(r"(?<![\w.>])({IDENT})\s*\("));
    let mut callees: Vec<String> = vec![];
    for m in finditer(&called, &part.clean, part.opening, part.end) {
        let callee = st(group(&part.clean, &m, 1));
        if !callees.contains(&callee) && asm.iter().any(|l| jal(l, &callee)) {
            callees.push(callee);
        }
    }
    let identifier = re(&format!(r"\A{IDENT}\Z"));
    let mut call_edits: Vec<Edit> = vec![];
    // per array: the last element used and whether any load is a float's
    let mut used: Vec<(usize, usize, bool)> = vec![];
    // (callee, positions filled from an array)
    let mut filled: Vec<(String, usize, usize)> = vec![];
    for callee in &callees {
        let spans = calls(&part, &cs(callee));
        let sites = loads(&asm, callee);
        if spans.len() != sites.len() {
            continue;
        }
        for (&(start, end), site) in spans.iter().zip(&sites) {
            let inner = slice(&part.clean, start, end);
            let arguments = split_args(inner);
            for &(at, offset, float) in site {
                let Some(&(a, b)) = arguments.get(at) else { continue };
                let written = strip(&inner[a..b]);
                if identifier.match_at(written, 0).is_none() {
                    continue;
                }
                let found = arrays.iter().enumerate().find(|(_, array)| {
                    offset >= array.base
                        && (offset - array.base) % 4 == 0
                        && (offset - array.base) / 4 < array.count.div_ceil(4) * 4
                });
                let Some((which, array)) = found else { continue };
                if st(written) == array.name {
                    continue;
                }
                let index = (offset - array.base) / 4;
                let lead = inner[a..b].iter().take_while(|c| c.is_whitespace()).count();
                call_edits.push((start + a + lead, start + b, cs(&format!("{}[{index}]", array.name))));
                match used.iter_mut().find(|u| u.0 == which) {
                    Some(u) => {
                        u.1 = u.1.max(index);
                        u.2 |= float;
                    }
                    None => used.push((which, index, float)),
                }
                filled.push((callee.clone(), at, which));
            }
        }
    }
    if call_edits.is_empty() {
        return vec![];
    }
    let mut prototypes: Vec<Edit> = vec![];
    for (callee, at, which) in &filled {
        if !used.iter().any(|u| u.0 == *which && u.2) {
            continue;
        }
        let escaped: String = escape(&cs(callee)).iter().collect();
        let prototype = re_m(&format!(r"^[^\n;{{}}=#]*?(?<![\w.>]){escaped}[ \t]*\(([^(){{}};]*)\)[ \t]*;"));
        let outside = blank(source);
        for m in finditer(&prototype, &outside, 0, part.opening) {
            let (from, to) = (m[2].unwrap(), m[3].unwrap());
            let list = &outside[from..to];
            let Some(&(a, b)) = split_args(list).get(*at) else { continue };
            let lead = list[a..b].iter().take_while(|c| c.is_whitespace()).count();
            if ["s32", "u32", "int", "M2C_UNK"].contains(&st(strip(&list[a..b])).as_str()) {
                let change = (from + a + lead, from + b, cs("f32"));
                if !prototypes.contains(&change) {
                    prototypes.push(change);
                }
            }
        }
    }
    let mut out = vec![];
    for grow in [true, false] {
        let mut edits = call_edits.clone();
        edits.extend(prototypes.iter().cloned());
        for &(which, last, float) in &used {
            let array = &arrays[which];
            let count = if grow { (last + 1).max(array.count).div_ceil(4) * 4 } else { array.count.max(last + 1) };
            if (float && !array.float) || count != array.count {
                let kind = if float || array.float { "f32" } else { "s32" };
                edits.push((array.span.0, array.span.1, cs(&format!("{kind} {}[{count}];", array.name))));
            }
        }
        edits.sort_by_key(|e| e.0);
        let child = (FAMILY.to_string(), edit(source, &edits));
        if !out.contains(&child) {
            out.push(child);
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stack_loaded_call_arguments.variants" => {
            let r = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "s32 pick(f32, f32, s32, s32 *);\n\nvoid f(s32 arg1) {\n    s32 spC0[15];\n    s32 spB0;\n\n    getMatrix(spC0);\n    pick(arg1, arg1, arg1, &spB0);\n}\n";
    const ASM: &str = "glabel f\n  jal getMatrix\n   nop\n  lwc1 $fa0, 0xF0($sp)\n  lwc1 $fa1, 0xF4($sp)\n  lw $a2, 0xF8($sp)\n  jal pick\n   addiu $a3, $sp, 0xB0\n";

    #[test]
    fn reads_the_arguments_from_the_array_and_makes_it_floats() {
        let out = variants(&cs(SOURCE), &cs("f"), &cs(ASM));
        let first = st(&out[0].1);
        assert!(first.contains("pick(spC0[12], spC0[13], spC0[14], &spB0);"), "{first}");
        assert!(first.contains("f32 spC0[16];\n    s32 spB0;"), "{first}");
        assert!(first.contains("s32 pick(f32, f32, f32, s32 *);"), "{first}");
        assert_eq!(out.len(), 2);
    }

    #[test]
    fn does_nothing_without_a_stack_load_or_with_an_uneven_count_of_calls() {
        assert!(variants(&cs(SOURCE), &cs("f"), &cs("jal pick\n nop\n")).is_empty());
        let twice = format!("{ASM}  jal pick\n   nop\n");
        assert!(variants(&cs(SOURCE), &cs("f"), &cs(&twice)).is_empty());
    }
}
