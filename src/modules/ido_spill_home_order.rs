//! ido_spill_home_order: the locals declared so that each spilled one gets the home the target's code gives it, read
//! from the judge's stack rows.
//!
//! ```text
//! rows: addiu $sp, $sp, -0x38 | -0x48           u8 *base;
//!       sw $t5, 0x24($sp)     | 0x44($sp)       u8 *p;        <- 0x30, the second word
//!       sw $a1, 0x30($sp)     | 0x24($sp)       s32 rows;
//! s32 cols; s32 rows; s32 y; ...; u8 *p;   ->   s32 y;
//!                                               s32 cols;     <- 0x24, the fifth word
//! ```
//!
//! Why (N64 IDO 5.3 `-O2`, a buffer's constructor, `-mips3`, 11 -> 0, and a matrix builder of 13 `f32` locals, `-mips2`,
//! 12 -> 0; only stack rows were left on both): every declared scalar takes a home from the top of the frame down, in
//! declaration order, also when it lives in a register and its home is never touched, and the frame ends at the lowest
//! home the code uses. So the candidate's own rows say which local each home is (its place in the declarations), and
//! the target's offset says which place it belongs at; the locals that are never spilled fill the places between, and
//! which of them fills which makes no difference. A partial order leaves the score where it was, so the whole order is
//! one child. The rewrites that read `spXX` names (`ido_sp_frame_gaps`, `ido_sp_declaration_order`) can't do this: the
//! locals have no such names, or an earlier edit made them stale.
use std::collections::{BTreeMap, HashSet};

use super::csource::find;
use super::declaration_front::declaration_block;
use super::ido_sp_frame_gaps::{filled, is_ident, parse_local, place, typedefs, Local, Pads};
use super::pattern_repairs::{group, re};
use super::wave6m_util::decode_rows;
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
type Row = (Text, Text, Text);
const FAMILY: &str = "ido_spill_home_order";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "rows", "header"],
    order: 162,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn number(text: &[char]) -> Option<usize> {
    let s: String = text.iter().collect();
    match s.strip_prefix("0x") {
        Some(hex) => usize::from_str_radix(hex, 16).ok(),
        None => s.parse().ok(),
    }
}

/// The frame sizes and the aligned stack offsets of the rows: `(target frame, candidate frame, [(target, candidate)])`.
fn measure(rows: &[Row]) -> Option<(usize, usize, Vec<(usize, usize)>)> {
    let frame = re(r"^\s*addiu \$sp, \$sp, -(0x[0-9a-fA-F]+|\d+)\s*$");
    let access = re(r"^\s*([a-z][a-z0-9]*) \$\w+, (0x[0-9a-fA-F]+|\d+)\(\$sp\)\s*$");
    let address = re(r"^\s*(addiu) \$\w+, \$sp, (0x[0-9a-fA-F]+|\d+)\s*$");
    let (mut frames, mut homes) = (None, vec![]);
    for (_, target, candidate) in rows {
        if let (Some(t), Some(c)) = (frame.search(target, 0), frame.search(candidate, 0)) {
            frames.get_or_insert((number(group(target, &t, 1))?, number(group(candidate, &c, 1))?));
        }
        for shape in [&access, &address] {
            if let (Some(t), Some(c)) = (shape.search(target, 0), shape.search(candidate, 0)) {
                if group(target, &t, 1) == group(candidate, &c, 1) {
                    homes.push((number(group(target, &t, 2))?, number(group(candidate, &c, 2))?));
                }
            }
        }
    }
    let (target, candidate) = frames?;
    Some((target, candidate, homes))
}

/// `f32 a, *b;` as one line per declarator.
fn single(line: &str) -> Vec<String> {
    let trimmed = line.trim();
    let Some(body) = trimmed.strip_suffix(';').filter(|b| b.contains(',') && !b.contains(['(', '{', '='])) else {
        return vec![line.to_string()];
    };
    let indent = &line[..line.len() - line.trim_start().len()];
    let mut parts = body.split(',').map(str::trim);
    let first = parts.next().unwrap_or("");
    let name = first.find('[').map_or(first, |at| &first[..at]);
    let base = name.trim_end_matches(is_ident).trim_end_matches(|c: char| c == '*' || c.is_whitespace());
    std::iter::once(first.to_string())
        .chain(parts.map(|part| format!("{base} {part}")))
        .map(|declaration| format!("{indent}{declaration};\n"))
        .collect()
}

pub fn variants(source: &[char], name: &[char], rows: &[Row], header: &[char]) -> Vec<(Text, Text)> {
    child(source, name, rows, header).map(|text| (cs(FAMILY), text)).into_iter().collect()
}

fn child(source: &[char], name: &[char], rows: &[Row], header: &[char]) -> Option<Text> {
    let (target_top, top, homes) = measure(rows)?;
    let (start, end) = find(source, name)?;
    let body: String = source[start..end].iter().collect();
    let (lines, from, to) = declaration_block(&body)?;
    let types = typedefs(&header.iter().chain(&source[..start]).collect::<String>());
    let mut locals: Vec<Local> = vec![];
    for line in lines[from..to].iter().filter(|l| !l.trim().is_empty()).flat_map(|l| single(l)) {
        let mut local = parse_local(&line, &types)?;
        local.offset = None;
        locals.push(local);
    }
    // Where the candidate's own locals are, and which of them its rows touch.
    let mut spilled: BTreeMap<usize, usize> = BTreeMap::new();
    let mut spans = vec![];
    let mut cursor = top;
    for local in &locals {
        let size = local.size()?;
        cursor = place(cursor, size, local.align()?)?;
        spans.push((cursor, cursor + size));
    }
    for (want, have) in homes {
        let Some(k) = spans.iter().position(|&(low, high)| (low..high).contains(&have)) else { continue };
        let home = want.checked_sub(have - spans[k].0)?;
        if *spilled.entry(k).or_insert(home) != home {
            return None;
        }
    }
    // Already the places the target's homes are; the same offset under a frame of another size is another place.
    if spilled.is_empty() || target_top == top && spilled.iter().all(|(&k, &home)| spans[k].0 == home) {
        return None;
    }
    let (mut named, mut fillers) = (vec![], vec![]);
    for (k, mut local) in locals.into_iter().enumerate() {
        local.offset = spilled.get(&k).copied();
        if local.offset.is_some() { &mut named } else { &mut fillers }.push(local);
    }
    named.sort_by(|a, b| b.offset.cmp(&a.offset));
    let mut above = target_top;
    for local in &named {
        if place(above, local.size()?, local.align()?)? < local.offset? {
            return None;
        }
        above = local.offset?;
    }
    let text: String = source.iter().collect();
    let taken: HashSet<String> = text.split(|c: char| !is_ident(c)).map(String::from).collect();
    let (block, _) = filled(&named, &fillers, Some(target_top), &Pads { taken: &taken })?;
    let text = format!("{}{block}{}", lines[..from].concat(), lines[to..].concat());
    let child: Text = source[..start].iter().copied().chain(text.chars()).chain(source[end..].iter().copied()).collect();
    (child != source).then_some(child)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "ido_spill_home_order.variants" {
        return None;
    }
    if a.len() < 3 {
        return Some("ni".into());
    }
    let v = variants(&text(a[0]), &text(a[1]), &decode_rows(a[2]), &text(a.get(3).copied().unwrap_or("")));
    Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(t: &str, c: &str) -> Row {
        (cs("s"), cs(t), cs(c))
    }

    fn one(src: &str, rows: &[Row]) -> Option<String> {
        let out = variants(&cs(src), &cs("f"), rows, &[]);
        assert!(out.len() < 2);
        out.first().map(|(_, t)| t.iter().collect())
    }

    const SOURCE: &str = "void f(s32 a) {\n    s32 cols;\n    s32 rows, y;\n    u8 *base;\n    u8 *p;\n\n    g(cols, rows, y, base, p);\n}\n";

    #[test]
    fn declares_each_spilled_local_at_the_target_home() {
        // Ours (frame 0x48): cols 0x44, rows 0x40, y 0x3C, base 0x38, p 0x34.
        let rows = [
            row("addiu $sp, $sp, -0x38", "addiu $sp, $sp, -0x48"),
            row("sw $ra, 0x1c($sp)", "sw $ra, 0x1c($sp)"),
            row("sw $a1, 0x3c($sp)", "sw $a1, 0x4c($sp)"),
            row("sw $t5, 0x28($sp)", "sw $t5, 0x44($sp)"),
            row("sw $a1, 0x30($sp)", "sw $a1, 0x34($sp)"),
            row("lw $v1, 0x30($sp)", "lw $v1, 0x34($sp)"),
        ];
        let text = one(SOURCE, &rows).unwrap();
        assert!(text.contains("{\n    s32 rows;\n    u8 *p;\n    s32 y;\n    s32 cols;\n    u8 *base;\n"), "{text}");
        // One local at two homes, or two at one: the rows are not about the declarations.
        let mut twice = rows.to_vec();
        twice.push(row("lw $v1, 0x2c($sp)", "lw $v1, 0x34($sp)"));
        assert!(one(SOURCE, &twice).is_none());
        let mut shared = rows.to_vec();
        shared[3] = row("sw $t5, 0x30($sp)", "sw $t5, 0x44($sp)");
        assert!(one(SOURCE, &shared).is_none());
    }

    #[test]
    fn pads_a_place_no_local_is_left_for() {
        let src = "void f(void) {\n    f32 x;\n    g(&x);\n}\n";
        let rows = [row("addiu $sp, $sp, -0x28", "addiu $sp, $sp, -0x20"), row("addiu $a0, $sp, 0x1c", "addiu $a0, $sp, 0x1c")];
        assert!(one(src, &rows).unwrap().contains("    s32 pad20[2];\n    f32 x;\n"));
    }

    #[test]
    fn leaves_homes_that_fit_and_unknown_types() {
        let fits = [row("addiu $sp, $sp, -0x48", "addiu $sp, $sp, -0x48"), row("sw $t5, 0x44($sp)", "sw $t5, 0x44($sp)")];
        assert!(one(SOURCE, &fits).is_none());
        let moved = [fits[0].clone(), row("sw $t5, 0x40($sp)", "sw $t5, 0x44($sp)")];
        assert!(one(SOURCE, &moved).is_some());
        assert!(one(&SOURCE.replace("u8 *base", "Unknown base"), &moved).is_none());
        assert!(one(SOURCE, &moved[1..]).is_none());
    }
}
