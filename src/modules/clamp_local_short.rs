//! Locals that are only ever clamped (`v = E; if (v > K) v = K;`), declared `s16` (or `u16`)
//! instead of `s32`.
//!
//! With an `s32` local GCC 2.7.2 compares the value it stores (`sll $v1, $v0, 1; slti $v0, $v1,
//! 0x100`). With a halfword local the store goes through a truncation and the compare through the
//! sign extension of it; combine folds both away (E is known to fit), but leaves two copies of E:
//! one for the local and one for the compare (`sll $v1, $v0, 1; sll $v0, $v0, 1; slti $v0, $v0,
//! 0x100`), and a product that is clamped keeps its own register and a `move` into the local. A
//! 740-instruction texture-rectangle builder (KMC GCC 2.7.2 -O2) clamped three colour channels
//! this way before `gDPSetPrimColor`: 410 -> 30 with the three locals `s16`.

use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "clamp_local_short",
    families: &["clamp_local_short"],
    needs: &["source", "name", "asm"],
    order: 180,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "clamp_local_short";
const WIDE: [&str; 3] = ["s32", "int", "u32"];
const NARROW: [&str; 2] = ["s16", "u16"];

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn number(s: &str) -> Option<i64> {
    let s = s.trim();
    let v = if let Some(h) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        i64::from_str_radix(h, 16).ok()?
    } else {
        s.parse().ok()?
    };
    Some(v)
}

/// `if (v > K) v = K;` (also `>=`, braces, a block on the next lines) where both constants fit in
/// 15 bits: the clamped name.
fn clamp_name(lines: &[&str], i: usize) -> Option<String> {
    let line = lines[i].trim();
    let rest = line.strip_prefix("if (")?;
    let (cond, tail) = rest.split_once(')')?;
    let (v, k) = cond.split_once(" >= ").or_else(|| cond.split_once(" > "))?;
    let v = v.trim();
    if v.is_empty() || !v.chars().all(is_ident) || number(k).is_none_or(|k| !(0..0x8000).contains(&k)) {
        return None;
    }
    let body = match tail.trim() {
        "{" => {
            let b = lines.get(i + 1)?.trim();
            (lines.get(i + 2)?.trim() == "}").then_some(b)?
        }
        "" => lines.get(i + 1)?.trim(),
        t => t.trim_start_matches('{').trim_end_matches('}').trim(),
    };
    let (lhs, rhs) = body.strip_suffix(';')?.split_once('=')?;
    (lhs.trim() == v && number(rhs).is_some_and(|k| (0..0x8000).contains(&k))).then(|| v.to_string())
}

/// The declaration line of `name` as a plain wide scalar (`s32 name;`): its index and type.
fn declaration(lines: &[&str], name: &str) -> Option<(usize, &'static str)> {
    for (k, line) in lines.iter().enumerate() {
        let t = line.trim();
        for w in WIDE {
            if t == format!("{w} {name};") {
                return Some((k, w));
            }
        }
    }
    None
}

/// Every write of `name` is the clamp's or `name = ...;` at a statement start: no `+=`, `++`, `&name`.
fn only_assigned(text: &str, name: &str) -> bool {
    let b: Vec<char> = text.chars().collect();
    let n: Vec<char> = name.chars().collect();
    let mut i = 0;
    while i + n.len() <= b.len() {
        if b[i..i + n.len()] == n[..] && (i == 0 || !is_ident(b[i - 1])) && b.get(i + n.len()).is_none_or(|c| !is_ident(*c)) {
            let before: String = b[..i].iter().rev().take_while(|c| **c == ' ').collect();
            let prev = b.get(i.wrapping_sub(before.len() + 1)).copied();
            let after: String = b[i + n.len()..].iter().take(3).collect();
            let after = after.trim_start();
            if prev == Some('&') || prev == Some('.') || prev == Some('>') {
                return false;
            }
            if after.starts_with("++") || after.starts_with("--") || after.starts_with("+=") || after.starts_with("-=")
                || after.starts_with("*=") || after.starts_with("|=") || after.starts_with("&=") || after.starts_with("<<=")
                || after.starts_with(">>=")
            {
                return false;
            }
            if prev == Some('+') && b.get(i.wrapping_sub(before.len() + 2)) == Some(&'+') {
                return false;
            }
            i += n.len();
        } else {
            i += 1;
        }
    }
    true
}

/// Whether the listing shows what a halfword local leaves behind at a compare with one of `bounds`: the compared value
/// computed twice by the same instruction, copied to another register beside the compare, or cut to sixteen bits just
/// before it (`andi 0xffff`, or `sll` and `sra 16`: a short function that clamps one `u16` local keeps only that). A
/// word local that is compared does none of these unless the C casts it.
fn kept_twice(asm: &[char], bounds: &[i64]) -> bool {
    let listing: String = asm.iter().collect();
    let lines: Vec<Vec<String>> = listing
        .lines()
        .filter_map(super::call_arity_from_registers::instruction)
        .map(|l| l.split([' ', ',', '\t']).filter(|w| !w.is_empty()).map(str::to_string).collect())
        .collect();
    lines.iter().enumerate().any(|(k, words)| {
        let [op, _, value, bound] = &words[..] else { return false };
        if !op.starts_with("slti") || !number(bound).is_some_and(|b| bounds.iter().any(|&v| b == v || b == v + 1)) {
            return false;
        }
        let near = &lines[k.saturating_sub(4)..lines.len().min(k + 3)];
        let copied = near.iter().any(|w| match &w[..] {
            [m, _, from] => m == "move" && from == value,
            [m, _, from, zero] => (m == "addu" || m == "or") && from == value && zero == "$zero",
            _ => false,
        });
        let made = (k.saturating_sub(6)..k).rev().find(|&d| lines[d].get(1) == Some(value));
        copied || made.is_some_and(|d| cut_to_halfword(&lines[k.saturating_sub(6)..k], d - k.saturating_sub(6))) || made.is_some_and(|d| {
            lines[d.saturating_sub(4)..lines.len().min(d + 5)]
                .iter()
                .any(|w| w.len() > 2 && w[0] == lines[d][0] && w[1] != lines[d][1] && w[2..] == lines[d][2..])
        })
    })
}

/// Whether line `at` keeps only the low sixteen bits of its operand.
fn cut_to_halfword(lines: &[Vec<String>], at: usize) -> bool {
    match &lines[at][..] {
        [op, _, _, mask] if op == "andi" => number(mask) == Some(0xffff),
        [op, _, from, by] if op == "sra" && number(by) == Some(16) => lines[..at].iter().rev().find(|w| w.get(1) == Some(from))
            .is_some_and(|w| matches!(&w[..], [m, _, _, up] if m == "sll" && number(up).is_some_and(|up| up >= 16))),
        _ => false,
    }
}

/// One child per narrow type: every clamped wide local retyped at once (the channels of one colour
/// are clamped alike, and only all of them together give the target's allocation).
pub fn variants(source: &[char], _name: &[char], asm: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let text: String = source.iter().collect();
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let mut names: Vec<String> = Vec::new();
    for i in 0..lines.len() {
        if let Some(v) = clamp_name(&lines, i) {
            if !names.contains(&v) {
                names.push(v);
            }
        }
    }
    let decls: Vec<(usize, &str, String)> = names
        .iter()
        .filter(|n| only_assigned(&text, n))
        .filter_map(|n| declaration(&lines, n).map(|(k, w)| (k, w, n.clone())))
        .collect();
    let bounds: Vec<i64> = (0..lines.len())
        .filter(|&i| clamp_name(&lines, i).is_some_and(|v| decls.iter().any(|d| d.2 == v)))
        .filter_map(|i| lines[i].trim().strip_prefix("if (")?.split_once(')')?.0.rsplit(' ').next().and_then(number))
        .collect();
    if decls.is_empty() || !kept_twice(asm, &bounds) {
        return Vec::new();
    }
    let mut out = Vec::new();
    for narrow in NARROW {
        let mut next: Vec<String> = lines.iter().map(|l| l.to_string()).collect();
        for (k, wide, name) in &decls {
            next[*k] = lines[*k].replacen(&format!("{wide} {name};"), &format!("{narrow} {name};"), 1);
        }
        out.push((cs(FAMILY), next.concat().chars().collect()));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "clamp_local_short.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &if a.len() > 2 { text(a[2]) } else { vec![] });
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TWICE: &str = "sll $v1, $v0, 1\nsll $v0, $v0, 1\nslti $v0, $v0, 0x100\n";

    fn variants_of(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
        let listing: String = [0x100, 0xFF, 0x1F, 0x20, 10, 100, 255].iter().map(|k| format!("sll $v1, $v0, 1\nsll $v0, $v0, 1\nslti $v0, $v0, {k}\n")).collect();
        variants(source, name, &listing.chars().collect::<Vec<_>>())
    }

    #[test]
    fn a_listing_with_one_copy_of_the_value_keeps_the_word_local() {
        let src: Vec<char> = "void f(s32 a) {\n    s32 v;\n    v = a * 2;\n    if (v > 0xFF) v = 0xFF;\n    g(v);\n}\n".chars().collect();
        let made = |asm: &str| variants(&src, &['f'], &asm.chars().collect::<Vec<_>>()).len();
        assert_eq!(made(TWICE), 2);
        assert_eq!(made("sll $v1, $v0, 1\nslti $v0, $v1, 0x100\n"), 0);
        assert_eq!(made(""), 0);
        assert_eq!(made("sll $v1, $v0, 1\nslti $v0, $v1, 0x100\nmove $a0, $v1\n"), 2);
    }

    #[test]
    fn a_value_cut_to_a_halfword_before_the_compare_shows_the_local() {
        let src = cs("void f(s32 a) {\n    s32 v;\n    v = a * 2;\n    if (v > 0xFF) v = 0xFF;\n    g(v);\n}\n");
        let made = |asm: &str| variants(&src, &['f'], &cs(asm)).len();
        assert_eq!(made("andi $v0, $a0, 0xffff\nsltiu $v0, $v0, 0x100\n"), 2);
        assert_eq!(made("sll $a0, $a0, 0x11\nsra $a0, $a0, 0x10\nslti $a0, $a0, 0x100\n"), 2);
        // a shift down that was never shifted up, another mask, and a value cut after the compare
        assert_eq!(made("sra $a0, $a1, 0x10\nslti $v0, $a0, 0x100\n"), 0);
        assert_eq!(made("andi $v0, $a0, 0xff\nslti $v0, $v0, 0x100\n"), 0);
        assert_eq!(made("slti $v0, $a0, 0x100\nandi $v0, $a0, 0xffff\n"), 0);
    }

    fn run(src: &str) -> Vec<String> {
        variants_of(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn retypes_every_clamped_local() {
        let src = "void f(u8 *c, u32 *p) {\n    s32 r;\n    s32 g;\n    s32 n;\n\n    r = c[0] * 2;\n    if (r > 0xFF) r = 0xFF;\n    g = (c[1] * c[3]) >> 6;\n    if (g > 0xFF) {\n        g = 0xFF;\n    }\n    n = 3;\n    *p = (r << 24) | (g << 16) | n;\n}\n";
        let out = run(src);
        assert_eq!(out.len(), 2);
        assert!(out[0].contains("    s16 r;\n    s16 g;\n    s32 n;\n"));
        assert!(out[1].contains("    u16 r;\n    u16 g;\n    s32 n;\n"));
    }

    #[test]
    fn leaves_other_locals_alone() {
        // stepped, address taken, a wide bound, or already narrow
        assert!(run("void f(s32 a) {\n    s32 r;\n\n    r = a;\n    if (r > 0xFF) r = 0xFF;\n    r += 2;\n    g(r);\n}\n").is_empty());
        assert!(run("void f(s32 a) {\n    s32 r;\n\n    r = a;\n    if (r > 0xFF) r = 0xFF;\n    g(&r);\n}\n").is_empty());
        assert!(run("void f(s32 a) {\n    s32 r;\n\n    r = a;\n    if (r > 0x10000) r = 0x10000;\n    g(r);\n}\n").is_empty());
        assert!(run("void f(s32 a) {\n    s16 r;\n\n    r = a;\n    if (r > 0xFF) r = 0xFF;\n    g(r);\n}\n").is_empty());
    }

    #[test]
    fn dispatch_answers_its_name() {
        assert!(dispatch("clamp_local_short.variants", &["void f(s32 a) {\n    s32 r;\n\n    r = a;\n    if (r > 9) r = 9;\n}\n", "f"]).is_some());
        assert!(dispatch("other.variants", &["", ""]).is_none());
    }
}
