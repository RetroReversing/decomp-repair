//! Rust-only repair: a field copied to another field, which the target has and the candidate lost.
//!
//! ```text
//! q = p->m64;                         q = p->m64;                 lwc1 $f6, 0x64($s0)
//! identity(m);                 ->     p->m114 = p->m64;           swc1 $f6, 0x114($s0)
//! x = p->m114;                        identity(m);
//! ```
//!
//! Why: a rewrite of m2c's draft can drop `p->m114 = p->m64;` as a dead store, and no spelling of the statements that are
//! left gives its two instructions. An N64 C++ method (IDO 7.1 `-O2`): 533 -> 14 with the copy put back.
//!
//! Not a rule: no guard says that no statement assigns the member at an offset `asm_matches` captured, and the place
//! comes from counting the target's calls.
//!
//! The target must load offset A of a register and store it at offset B of the same one, the value used nowhere else, and
//! the function must read `p->mA` and never assign `p->mB` (members named by their offset in hex, or `M2C_FIELD(p, T *, 0xA)`).
//! Offered at each statement between the same two calls as in the target, or everywhere when the calls differ.

use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{group, re, re_m};
use super::{cs, escape, RustRepairMeta};

const FAMILY: &str = "lost_field_copy";
const MAX_CHILDREN: usize = 12;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "asm"],
    order: 643,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

fn string(x: &[char]) -> String {
    x.iter().collect()
}

/// The copies the target makes: (A, B, how many calls come before), and how many calls it has.
fn copies(asm: &str) -> (Vec<(usize, usize, usize)>, usize) {
    let code: Vec<Text> = asm.lines().map(|l| l.rsplit("*/").next().unwrap_or(l).trim().chars().collect()).collect();
    let moved = re(r"^(lwc1|lw|swc1|sw)\s+\$(\w+),\s*0x([0-9A-Fa-f]+)\(\$(\w+)\)");
    let read = |line: &[char]| {
        let m = moved.match_at(line, 0)?;
        let part = |k: usize| string(group(line, &m, k));
        Some((part(1), part(2), usize::from_str_radix(&part(3), 16).ok()?, part(4)))
    };
    let (mut calls, mut out) = (0, vec![]);
    for (at, line) in code.iter().enumerate() {
        if re(r"^(?:jal|jalr)\b").match_at(line, 0).is_some() {
            calls += 1;
        }
        let Some((load, value, from, base)) = read(line) else { continue };
        if !load.starts_with('l') || base == "sp" || value == base {
            continue;
        }
        let named = re(&format!(r"\$(?:{value})\b"));
        // the value's next mention is the store, two instructions on at most, and the one after that writes it anew
        let mut later = (at + 1..code.len()).filter(|&i| named.search(&code[i], 0).is_some());
        let Some(next) = later.next().filter(|&i| i <= at + 3) else { continue };
        let Some((store, stored, to, target)) = read(&code[next]) else { continue };
        if store != load.replacen('l', "s", 1) || stored != value || target != base || to == from {
            continue;
        }
        let fresh = later.next().is_none_or(|i| {
            let first = re(r"^([a-z][\w.]*)\s+\$(\w+)(.*)").match_at(&code[i], 0);
            first.is_some_and(|m| {
                let part = |k: usize| string(group(&code[i], &m, k));
                part(2) == value && !part(1).starts_with('s') && !part(1).starts_with('b') && !part(1).starts_with("c.") && named.search(&cs(&part(3)), 0).is_none()
                    || part(1).starts_with("sub") && part(2) == value && named.search(&cs(&part(3)), 0).is_none()
            })
        });
        // (between the two, nothing jumps or lands)
        if fresh && code[at + 1..next].iter().all(|l| re(r"^(?:j|b)|:\s*\Z").search(l, 0).is_none()) {
            out.push((from, to, calls));
        }
    }
    (out, calls)
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let (opening, end) = (part.opening, part.end);
    let body = &part.clean[opening..end];
    let (copies, target_calls) = copies(&string(asm));
    if copies.is_empty() {
        return vec![];
    }
    let calls: Vec<usize> = re(r"(?<![\w.>])(?!(?:if|while|for|switch|return|sizeof|M2C_\w+)\b)[A-Za-z_]\w*\s*\(").find_all(body).iter().map(|m| m[0].unwrap()).collect();
    // the last leading declaration
    let head = re(&format!(r"\{{\s*(?:(?!return\b|goto\b)(?:(?:struct|union|unsigned|signed|register|volatile|const)\s+)*{IDENT}[\s*]+{IDENT}\s*(?:[\[=,][^;{{}}]*)?;\s*)*")).match_at(body, 0);
    let declared = head.map_or(1, |m| m[1].unwrap());
    let mut out: Vec<(String, Text)> = vec![];
    for (from, to, before) in copies {
        let member = format!(r"(?<![\w.>])({IDENT})\s*->\s*m0*{from:X}\b");
        let field = format!(r"M2C_FIELD\(\s*({IDENT})\s*,\s*(\w+)\s*\*\s*,\s*0[xX]0*(?:{from:X}|{from:x})\s*\)");
        let (copy, stores) = if let Some(m) = re(&member).search(body, 0) {
            let p = string(group(body, &m, 1));
            if re(&format!(r"\bm{to:X}\s*(?:\[[^\]]*\]\s*)?;")).search(&part.clean, 0).is_none() {
                continue;
            }
            (format!("{p}->m{to:X} = {p}->m{from:X};"), format!(r"(?<![\w.>]){}\s*->\s*m0*{to:X}\b\s*(?:[-+*/|&^]|<<|>>)?=(?!=)", string(&escape(&cs(&p)))))
        } else if let Some(m) = re(&field).search(body, 0) {
            let (p, ty) = (string(group(body, &m, 1)), string(group(body, &m, 2)));
            (format!("M2C_FIELD({p}, {ty} *, 0x{to:X}) = M2C_FIELD({p}, {ty} *, 0x{from:X});"),
             format!(r"M2C_FIELD\(\s*{}\s*,\s*[\w ]+\*\s*,\s*0[xX]0*(?:{to:X}|{to:x})\s*\)\s*(?:[-+*/|&^]|<<|>>)?=(?!=)", string(&escape(&cs(&p)))))
        } else {
            continue;
        };
        if re(&stores).search(body, 0).is_some() {
            continue;
        }
        let (low, high) = if calls.len() == target_calls {
            (if before == 0 { 0 } else { calls[before - 1] }, calls.get(before).copied().unwrap_or(body.len()))
        } else {
            (0, body.len())
        };
        // the line each statement starts on; the one with the next call is the last place
        let mut places: Vec<usize> = vec![];
        for m in re_m(r"^[ \t]*(?=[A-Za-z_*(])(?!(?:else|case|default)\b|\w+[ \t]*:)").find_all(body) {
            let at = m[0].unwrap();
            let follows = body[..at].iter().rev().find(|c| !c.is_whitespace());
            if m[1].unwrap() >= declared && at > low && at < high && matches!(follows, Some(';' | '{' | '}')) {
                places.push(at);
            }
        }
        for at in places.into_iter().rev() {
            if out.len() == MAX_CHILDREN {
                return out;
            }
            let indent: String = body[at..].iter().take_while(|c| **c == ' ' || **c == '\t').collect();
            let at = opening + at;
            out.push((FAMILY.to_string(), edit(source, &[(at, at, cs(&format!("{indent}{copy}\n")))])));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "lost_field_copy.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &text(a.get(2).copied().unwrap_or("")));
            Some(list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ASM: &str = "jal first\nnop\nlwc1 $ft1, 0x64($s0)\nswc1 $ft1, 0x114($s0)\njal second\nnop\nlwc1 $ft1, 0x10($s0)\n";
    const SOURCE: &str = "typedef struct { char p[0x64]; f32 m64; char q[0xAC]; f32 m114; } R;\nvoid f(R *p) {\n    f32 x;\n    first();\n    x = p->m64;\n    x += 1.0f;\n    second(x);\n    p->m64 = p->m114;\n}\n";

    fn children(source: &str, asm: &str) -> Vec<String> {
        variants(&cs(source), &['f'], &cs(asm)).into_iter().map(|(_, x)| string(&x)).collect()
    }

    #[test]
    fn a_copy_the_target_makes_is_put_back_between_its_calls() {
        let out = children(SOURCE, ASM);
        assert_eq!(out.len(), 3, "{out:?}");
        assert!(out[0].contains("    x += 1.0f;\n    p->m114 = p->m64;\n    second(x);\n"), "{}", out[0]);
        assert!(out[2].contains("    first();\n    p->m114 = p->m64;\n    x = p->m64;\n"), "{}", out[2]);
    }

    #[test]
    fn a_member_the_function_assigns_or_a_value_used_again_is_no_lost_copy() {
        assert!(children(&SOURCE.replace("x += 1.0f;", "p->m114 = x;"), ASM).is_empty());
        assert!(children(SOURCE, &ASM.replace("jal second", "add.s $f0, $f0, $ft1")).is_empty());
        assert!(children(SOURCE, &ASM.replace("0x114($s0)", "0x114($s1)")).is_empty());
    }
}
