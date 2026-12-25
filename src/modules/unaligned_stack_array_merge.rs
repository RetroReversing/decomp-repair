//! Rust-only repair: two of m2c's stack arrays that are one array, because the second starts where no array can.
//!
//! GCC 2.7.2 on MIPS puts every local array on an 8-byte boundary, so in `f32 sp10[3]; f32 sp1C[6];` the second is
//! not a local of its own: they are `f32 sp10[9]`, and `sp1C[2]` is `sp10[5]`. The first child merges exactly those.
//! The second also takes what m2c split off at the end of an array (`f32 sp78[2]; f32 sp80;` is `sp78[3]`) and sizes
//! a scalar that is only ever passed by address up to the next local (`f32 sp38;` below `sp68`: `sp38[12]`).
//! An N64 transform updater on KMC GCC 2.7.2: 4618 -> 4598 (first child), 4294 (second).
use super::integer_repair_support::view;
use super::pattern_repairs::{re, re_m};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "unaligned_stack_array_merge",
    families: &["unaligned_stack_array_merge"],
    needs: &["source", "name"],
    order: 200,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "unaligned_stack_array_merge";

struct Local {
    offset: u64,
    kind: String,
    size: u64,
    count: Option<u64>,
    decl: (usize, usize),
}

impl Local {
    fn end(&self) -> u64 {
        self.offset + self.size * self.count.unwrap_or(1)
    }
}

fn locals(body: &[char]) -> Vec<Local> {
    let mut out: Vec<Local> = re_m(r"^[ \t]+(f32|s32|u32|s16|u16|s8|u8) sp([0-9A-F]+)(?:\[([0-9]+)\])?;[^\n]*\n")
        .find_all(body)
        .into_iter()
        .filter_map(|m| {
            let part = |k: usize| Some(body[m[k]?..m[k + 1]?].iter().collect::<String>());
            let kind = part(2)?;
            let size = match &kind[1..] {
                "32" => 4,
                "16" => 2,
                _ => 1,
            };
            let count = match part(6) {
                Some(n) => Some(n.parse().ok().filter(|n| (1..=1024).contains(n))?),
                None => None,
            };
            Some(Local { offset: u64::from_str_radix(&part(4)?, 16).ok().filter(|o| *o < 0x10000)?, kind, size, count, decl: (m[0]?, m[1]?) })
        })
        .collect();
    out.sort_by_key(|l| l.offset);
    out
}

/// The function with the merges written, or `None` when it has no array split at an unaligned offset.
fn child(source: &[char], body: &[char], opening: usize, all: &[Local], tails: bool) -> Option<Text> {
    let past = all.iter().map(|l| l.decl.1).max()?;
    let mut edits: Vec<(usize, usize, String)> = vec![];
    let mut taken = vec![false; all.len()];
    let mut split = false;
    for i in 0..all.len() {
        let first = &all[i];
        if taken[i] || first.count.is_none() || first.offset % 8 != 0 {
            continue;
        }
        let base = format!("sp{:X}", first.offset);
        let mut end = first.end();
        for (j, next) in all.iter().enumerate().skip(i + 1) {
            let unaligned = end % 8 != 0 && next.count.is_some();
            let tail = tails && next.count.is_none();
            if next.offset != end || next.kind != first.kind || !(unaligned || tail) {
                break;
            }
            split |= unaligned;
            taken[j] = true;
            let at = (next.offset - first.offset) / first.size;
            let old = format!("sp{:X}", next.offset);
            for u in re(&format!(r"(?<![\w.>]){old}\b(\s*\[\s*([^\[\]]+?)\s*\])?")).find_all(body).iter().filter(|u| u[0].unwrap() >= past) {
                let new = match u[4].map(|a| body[a..u[5].unwrap()].iter().collect::<String>()) {
                    Some(k) => match k.parse::<u64>() {
                        Ok(k) if k < 0x10000 => format!("{base}[{}]", at + k),
                        _ => format!("{base}[{at} + ({k})]"),
                    },
                    None => {
                        let addressed = body[..u[0].unwrap()].iter().rev().find(|c| !c.is_whitespace()) == Some(&'&');
                        if next.count.is_some() && !addressed {
                            format!("(&{base}[{at}])")
                        } else {
                            format!("{base}[{at}]")
                        }
                    }
                };
                edits.push((u[0].unwrap(), u[1].unwrap(), new));
            }
            edits.push((next.decl.0, next.decl.1, String::new()));
            end = next.end();
        }
        if end != first.end() {
            let length = (end - first.offset) / first.size;
            edits.push((first.decl.0, first.decl.1, format!("    {} {base}[{length}];\n", first.kind)));
        }
    }
    if !split {
        return None;
    }
    if tails {
        for (i, scalar) in all.iter().enumerate() {
            let Some(next) = all.get(i + 1) else { continue };
            let length = (next.offset - scalar.offset) / scalar.size;
            if taken[i] || scalar.count.is_some() || scalar.offset % 8 != 0 || !(2..=64).contains(&length) {
                continue;
            }
            let name = format!("sp{:X}", scalar.offset);
            let uses: Vec<_> = re(&format!(r"(?<![\w.>]){name}\b")).find_all(body).into_iter().filter(|u| u[0].unwrap() >= past).collect();
            let addresses: Vec<_> = re(&format!(r"(?&)\s*{name}\b(?!\s*[\[.])")).find_all(body);
            if uses.is_empty() || uses.len() != addresses.len() {
                continue;
            }
            for a in addresses {
                edits.push((a[0].unwrap(), a[1].unwrap(), name.clone()));
            }
            edits.push((scalar.decl.0, scalar.decl.1, format!("    {} {name}[{length}];\n", scalar.kind)));
        }
    }
    edits.sort_by_key(|e| std::cmp::Reverse(e.0));
    let mut out = source.to_vec();
    for (a, b, new) in edits {
        out.splice(opening + a..opening + b, new.chars());
    }
    Some(out)
}

/// At most two children: the unaligned splits merged, then those with the tails and address-only scalars too.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let end = part.end.min(part.clean.len());
    let body = &part.clean[part.opening..end];
    let all = locals(body);
    let mut out: Vec<(Text, Text)> = vec![];
    for tails in [false, true] {
        if let Some(text) = child(source, body, part.opening, &all, tails) {
            if !out.iter().any(|o| o.1 == text) {
                out.push((cs(FAMILY), text));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "unaligned_stack_array_merge.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_split_array_is_one_array() {
        let source = "void f(void) {\n    f32 sp10[3];\n    f32 sp1C[2];\n    f32 sp24;\n    f32 sp38;\n    f32 sp50[2];\n\n    g(sp1C, &sp38);\n    sp1C[1] = sp24;\n    h(&sp24, sp50);\n}\n";
        let out = variants(&cs(source), &cs("f"));
        let text = |k: usize| out[k].1.iter().collect::<String>();
        assert_eq!(out.len(), 2);
        assert_eq!(text(0), "void f(void) {\n    f32 sp10[5];\n    f32 sp24;\n    f32 sp38;\n    f32 sp50[2];\n\n    g((&sp10[3]), &sp38);\n    sp10[4] = sp24;\n    h(&sp24, sp50);\n}\n");
        assert_eq!(text(1), "void f(void) {\n    f32 sp10[6];\n    f32 sp38[6];\n    f32 sp50[2];\n\n    g((&sp10[3]), sp38);\n    sp10[4] = sp10[5];\n    h(&sp10[5], sp50);\n}\n");
    }

    #[test]
    fn aligned_arrays_stay_apart() {
        assert!(variants(&cs("void f(void) {\n    f32 sp10[2];\n    f32 sp18[2];\n\n    g(sp10, sp18);\n}\n"), &cs("f")).is_empty());
    }
}
