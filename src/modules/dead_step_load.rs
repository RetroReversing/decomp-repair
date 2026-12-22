//! Rust-only repair: a step by zero whose store GCC dropped, written back from the target. The target loads a halfword
//! and overwrites it at once with the next load off the same base (`lhu $v0, 0x28($v1); lhu $v0, 0xA($v1); addiu
//! $v0, $v0, 0x28; sh $v0, 0xA($v1)`): the source stepped both fields, `p->tx += 0, p->y += 0x28`, a move macro with a
//! zero component. SN GCC 2.7.2 drops the store of the unchanged value and keeps its load, and m2c drops the dead load.
//! The offset comes from the target and the field's name from the struct that holds both, so no rule can say it.
//!
//! An SN GCC 2.7.2 (`-O2`) menu function of 532 instructions with nine such sites: 2330 with none, 0 with all.
//! `halfword_pair_zero_step` is the rule for the same code over `M2C_FIELD`.
use super::field_offsets::Layouts;
use super::pattern_repairs::{finditer, group, re, re_m, Edit};
use super::integer_repair_support::{edit, view};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header", "asm"],
    order: 64,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "dead_step_load";
const MAX_SITES: usize = 8;

type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn number(t: &str) -> Option<i128> {
    let (neg, t) = t.strip_prefix('-').map_or((false, t), |r| (true, r));
    let v = match t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        Some(h) => i128::from_str_radix(h, 16).ok()?,
        None => t.parse().ok()?,
    };
    Some(if neg { -v } else { v })
}

/// The target's dead loads before a step: (the dead offset, the stepped offset, the constant).
fn dead_loads(asm: &[char]) -> Vec<(i128, i128, i128)> {
    let lines: Vec<Vec<String>> = s(asm)
        .lines()
        .map(|l| {
            let l = l.rsplit("*/").next().unwrap_or(l);
            l.split(|c: char| c.is_whitespace() || c == ',').filter(|w| !w.is_empty()).map(String::from).collect()
        })
        .filter(|w: &Vec<String>| w.first().is_some_and(|op| !op.ends_with(':') && !op.starts_with('.')))
        .collect();
    let load = |w: &[String]| -> Option<(String, i128, String)> {
        if w.len() != 3 || !matches!(w[0].as_str(), "lh" | "lhu") {
            return None;
        }
        let (off, base) = w[2].strip_suffix(')')?.split_once('(')?;
        Some((w[1].clone(), number(off)?, base.to_string()))
    };
    let mut out = vec![];
    for i in 1..lines.len() {
        let (Some((r0, dead, b0)), Some((r1, off, b1))) = (load(&lines[i - 1]), load(&lines[i])) else { continue };
        if r0 != r1 || b0 != b1 || dead == off || r0 == b0 {
            continue;
        }
        let step = lines[i + 1..lines.len().min(i + 6)]
            .iter()
            .find(|w| w.len() == 4 && w[0] == "addiu" && w[2] == r1)
            .and_then(|w| number(&w[3]));
        if let Some(step) = step {
            out.push((dead, off, step));
        }
    }
    out
}

struct Site {
    at: usize,
    indent: String,
    object: String,
    /// The offsets and constant of the statement, with the member at each dead offset the target names there.
    offset: i128,
    step: i128,
    dead: Vec<(i128, String)>,
}

pub fn variants(source: &[char], name: &[char], header: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let targets = dead_loads(asm);
    if targets.is_empty() {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let mut text: Text = header.to_vec();
    text.push('\n');
    text.extend_from_slice(source);
    // The structs, by the name their typedef gives them, with their halfword members.
    let mut layouts = Layouts::new(source, header);
    let close = re(r"\}\s*([A-Za-z_]\w*)\s*;");
    let mut structs: Vec<Vec<(String, i128, i128)>> = vec![];
    for m in finditer(&close, &text, 0, text.len()) {
        if let Some(Some(members)) = layouts.members(group(&text, &m, 1)) {
            structs.push(members.iter().filter(|x| !x.1 && x.2 == 2).map(|x| (s(&x.0), x.3, x.2)).collect());
        }
    }
    let statement = re_m(
        r"^([ \t]*)([A-Za-z_]\w*(?:(?:->|\.)[A-Za-z_]\w*|\[[^\]\[;]*\])*(?:->|\.))([A-Za-z_]\w*)[ \t]*([-+])=[ \t]*(0[xX][0-9A-Fa-f]+|\d+)[ \t]*;",
    );
    let mut sites: Vec<Site> = vec![];
    for m in finditer(&statement, &part.clean, part.opening + 1, part.end) {
        let field = s(group(&part.clean, &m, 3));
        let Some(mut step) = number(&s(group(&part.clean, &m, 5))) else { continue };
        if s(group(&part.clean, &m, 4)) == "-" {
            step = -step;
        }
        let mut dead: Vec<(i128, String)> = vec![];
        let mut offset = 0;
        for (d, off, k) in &targets {
            if *k != step || dead.iter().any(|x| x.0 == *d) {
                continue;
            }
            for members in &structs {
                if !members.iter().any(|x| x.0 == field && x.1 == *off) {
                    continue;
                }
                if let Some(other) = members.iter().find(|x| x.1 == *d) {
                    dead.push((*d, other.0.clone()));
                    offset = *off;
                    break;
                }
            }
        }
        if !dead.is_empty() {
            let at = m[0].unwrap();
            sites.push(Site { at, indent: s(group(source, &m, 1)), object: s(group(source, &m, 2)), offset, step, dead });
        }
    }
    if sites.is_empty() {
        return vec![];
    }
    let insert = |site: &Site, member: &str| -> Edit {
        (site.at, site.at, cs(&format!("{}{}{member} += 0;\n", site.indent, site.object)))
    };
    let mut out: Vec<(Text, Text)> = vec![];
    let mut push = |edits: Vec<Edit>| {
        let child = edit(source, &edits);
        let item = (cs(FAMILY), child);
        if !edits.is_empty() && !out.contains(&item) {
            out.push(item);
        }
    };
    // Every site: in order with the target's own dead loads when the counts agree, else its most frequent one.
    let mut all = vec![];
    for (i, site) in sites.iter().enumerate() {
        let same: Vec<i128> =
            targets.iter().filter(|t| t.1 == site.offset && t.2 == site.step).map(|t| t.0).collect();
        let peers: Vec<usize> =
            (0..sites.len()).filter(|&j| sites[j].offset == site.offset && sites[j].step == site.step).collect();
        let wanted = if same.len() == peers.len() {
            Some(same[peers.iter().position(|&j| j == i).unwrap()])
        } else {
            same.iter().copied().max_by_key(|d| (same.iter().filter(|x| *x == d).count(), -d))
        };
        if let Some(member) = site.dead.iter().find(|x| Some(x.0) == wanted) {
            all.push(insert(site, &member.1));
        }
    }
    push(all);
    for site in sites.iter().take(MAX_SITES) {
        for (_, member) in &site.dead {
            push(vec![insert(site, member)]);
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "dead_step_load.variants" => {
            let get = |i: usize| text(a.get(i).copied().unwrap_or("\"\""));
            let v = variants(&get(0), &get(1), &get(2), &get(3));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_the_zero_step_back_from_the_dead_load() {
        let src = "typedef struct { u8 pad0[0xA]; s16 y; u8 padC[0x1C]; s16 tx; } Spr;\n\
                   typedef struct { Spr *a; } Obj;\n\
                   void f(Obj *o) {\n    o->a->y += 0x28;\n}\n";
        let asm = "lhu $v0, 0x28($v1)\nlhu $v0, 0xA($v1)\naddiu $v0, $v0, 0x28\nsh $v0, 0xA($v1)\n";
        let out = variants(&cs(src), &cs("f"), &[], &cs(asm));
        assert_eq!(out.len(), 1);
        assert!(s(&out[0].1).contains("    o->a->tx += 0;\n    o->a->y += 0x28;\n"));
        assert!(variants(&cs(src), &cs("f"), &[], &cs("lhu $v0, 0xA($v1)\naddiu $v0, $v0, 0x28\n")).is_empty());
    }
}
