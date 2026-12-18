//! diff_guided_store_slide: slide a straight-line store statement whose byte offset appears in the
//! measured diff rows past independent neighbours (up to ±8 statements).
//!
//! `statement_slide` slides every statement in a straight-line run with a global cap of 120
//! variants across the whole function. On long straight-line initializer/setup functions (such as
//! `func_802C8628` in AeroFighters Assault, 96 float stores under IDO 7.1 `-O2`), that cap is
//! exhausted on the first ~50 statements before reaching a late out-of-place store at distance 3
//! (`0x10FC = 0.0f`, score 220 -> 0).
//!
//! Reading the diff rows identifies the exact store offset(s) that are missing, extra, or
//! misaligned (`swc1`/`sw`/`sh`/`sb`/`sdc1`/`sd`, excluding `$sp` spills), so only the
//! corresponding source statement(s) are slid and the cap is never wasted on already-matching
//! regions.
use std::collections::BTreeSet;

use super::field_offsets::Layouts;
use super::integer_repair_support::{integer, view};
use super::statement_slide::{commutes, effects, record_cells, runs, Key};
use super::wave6m_util::decode_rows;
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
type Row = (Text, Text, Text);

const FAMILY: &str = "diff_guided_store_slide";
const REACH: usize = 8;
const LIMIT: usize = 64;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "rows", "header"],
    order: 175,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn sl(t: &[char], a: usize, b: usize) -> &[char] {
    let (a, b) = (a.min(t.len()), b.min(t.len()));
    if a >= b { &t[0..0] } else { &t[a..b] }
}

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn store_offset(insn: &[char]) -> Option<i128> {
    let line = st(insn);
    let parts: Vec<&str> = line
        .split(|c: char| c == ',' || c.is_ascii_whitespace())
        .filter(|w| !w.is_empty())
        .collect();
    if parts.len() < 3 {
        return None;
    }
    if !matches!(parts[0], "sb" | "sh" | "sw" | "sd" | "swc1" | "sdc1" | "swl" | "swr") {
        return None;
    }
    let addr = parts[parts.len() - 1];
    let open = addr.find('(')?;
    let close = addr.rfind(')')?;
    if close <= open + 1 {
        return None;
    }
    let base = addr[open + 1..close].trim();
    if base == "$sp" || base == "sp" {
        return None;
    }
    let off_str = addr[..open].trim();
    if off_str.is_empty() {
        Some(0)
    } else {
        integer(&cs(off_str))
    }
}

fn differing_store_offsets(rows: &[Row]) -> (BTreeSet<i128>, BTreeSet<i128>) {
    let mut priority = BTreeSet::new();
    let mut other = BTreeSet::new();
    for (marker, target, candidate) in rows {
        let m = st(marker);
        let m = m.trim();
        if m.is_empty() {
            continue;
        }
        let is_moved = matches!(m, "<" | ">" | "o");
        for side in [target, candidate] {
            if let Some(off) = store_offset(side) {
                if is_moved {
                    priority.insert(off);
                } else {
                    other.insert(off);
                }
            }
        }
    }
    for off in &priority {
        other.remove(off);
    }
    (priority, other)
}

fn write_offsets(stmt: &[char]) -> Vec<i128> {
    let Ok(Some((writes, _))) = effects(stmt) else {
        return vec![];
    };
    writes
        .into_iter()
        .filter_map(|k| match k {
            Key::F(_, lo, _) => Some(lo),
            Key::V(_) => None,
        })
        .collect()
}

pub fn variants(source: &[char], name: &[char], rows: &[Row], header: &[char]) -> Vec<(Text, Text)> {
    if rows.is_empty() {
        return vec![];
    }
    let (priority, other) = differing_store_offsets(rows);
    if priority.is_empty() && other.is_empty() {
        return vec![];
    }
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let Some(rel_last) = part.clean[part.opening..part.end.min(part.clean.len())]
        .iter()
        .rposition(|&c| c == '}')
    else {
        return vec![];
    };
    let last = rel_last + part.opening;
    let Ok(all_runs) = runs(&part.clean, part.opening + 1, last) else {
        return vec![];
    };
    let mut layouts = if part.clean.windows(2).any(|w| w == ['-', '>']) {
        Some(Layouts::new(source, header))
    } else {
        None
    };

    let mut found: Vec<(u8, usize, Text)> = vec![];
    for run in all_runs {
        let texts: Vec<Text> = run.iter().map(|&(s, e)| sl(source, s, e).to_vec()).collect();
        let mut read: Vec<Text> = Vec::with_capacity(texts.len());
        let mut layout_failed = false;
        for t in &texts {
            match layouts.as_mut() {
                Some(l) => match record_cells(t, l) {
                    Ok(r) => read.push(r),
                    Err(()) => {
                        layout_failed = true;
                        break;
                    }
                },
                None => read.push(t.clone()),
            }
        }
        if layout_failed {
            continue;
        }
        for index in 0..texts.len() {
            let offs = write_offsets(&read[index]);
            let prio = if offs.iter().any(|o| priority.contains(o)) {
                0u8
            } else if offs.iter().any(|o| other.contains(o)) {
                1u8
            } else {
                continue;
            };
            for step in 1..=REACH {
                for sign in [1i64, -1] {
                    let target = index as i64 + sign * step as i64;
                    if target < 0 || target >= texts.len() as i64 {
                        continue;
                    }
                    let target = target as usize;
                    let (lo, hi) = (index.min(target), index.max(target));
                    let mut ok = true;
                    for k in lo..=hi {
                        if k == index {
                            continue;
                        }
                        match commutes(&read[index], &read[k]) {
                            Ok(true) => {}
                            _ => {
                                ok = false;
                                break;
                            }
                        }
                    }
                    if ok {
                        let mut order: Vec<usize> = (0..texts.len()).collect();
                        let moved = order.remove(index);
                        order.insert(target, moved);
                        let mut child: Text = source[..run[0].0].to_vec();
                        for (k, &o) in order.iter().enumerate() {
                            if k > 0 {
                                child.extend_from_slice(sl(source, run[k - 1].1, run[k].0));
                            }
                            child.extend_from_slice(sl(source, run[o].0, run[o].1));
                        }
                        child.extend_from_slice(sl(source, run[run.len() - 1].1, source.len()));
                        found.push((prio, step, child));
                    }
                }
            }
        }
    }

    found.sort_by_key(|(prio, step, _)| (*prio, *step));
    let mut seen: Vec<Text> = vec![];
    for (_, _, child) in found {
        if child != source && !seen.contains(&child) {
            seen.push(child);
            if seen.len() >= LIMIT {
                break;
            }
        }
    }
    seen.into_iter().map(|c| (cs(FAMILY), c)).collect()
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "diff_guided_store_slide.variants" {
        return None;
    }
    if args.len() < 3 {
        return Some("ni".into());
    }
    let header = if args.len() > 3 { text(args[3]) } else { vec![] };
    let out = variants(&text(args[0]), &text(args[1]), &decode_rows(args[2]), &header);
    Some(list(&out, |(family, source)| tuple(&[s(family), s(source)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(m: &str, t: &str, c: &str) -> Row {
        (cs(m), cs(t), cs(c))
    }

    #[test]
    fn slides_late_misplaced_store_past_global_cap() {
        let mut src = String::from("void f(void *arg0) {\n");
        for i in 0..60 {
            src.push_str(&format!("    (*(f32 *)((char *)(arg0) + 0x{:X})) = 1.0f;\n", i * 4));
        }
        src.push_str("    (*(f32 *)((char *)(arg0) + 0x10F8)) = 0.0f;\n");
        src.push_str("    (*(f32 *)((char *)(arg0) + 0x10FC)) = 0.0f;\n");
        src.push_str("    (*(f32 *)((char *)(arg0) + 0x101C)) = 2.0f;\n");
        src.push_str("    (*(f32 *)((char *)(arg0) + 0x1020)) = 3.0f;\n");
        src.push_str("    (*(f32 *)((char *)(arg0) + 0x1024)) = 4.0f;\n");
        src.push_str("    (*(f32 *)((char *)(arg0) + 0x10B0)) = 5.0f;\n");
        src.push_str("}\n");

        let rows = vec![
            row("i", "swc1 $f8, 0x1018($a0)", "swc1 $f0, 0x10fc($a0)"),
            row("<", "swc1 $f0, 0x10fc($a0)", ""),
        ];

        let out = variants(&cs(&src), &cs("f"), &rows, &[]);
        assert!(!out.is_empty());
        let expected_snippet = concat!(
            "    (*(f32 *)((char *)(arg0) + 0x1024)) = 4.0f;\n",
            "    (*(f32 *)((char *)(arg0) + 0x10FC)) = 0.0f;\n",
            "    (*(f32 *)((char *)(arg0) + 0x10B0)) = 5.0f;\n",
        );
        let pos = out.iter().position(|(_, c)| st(c).contains(expected_snippet));
        assert!(pos.is_some(), "expected 0x10FC slid 3 lines down before 0x10B0");
        assert!(pos.unwrap() < 8, "priority offset should appear early, got index {}", pos.unwrap());
    }

    #[test]
    fn ignores_stack_spill_offsets() {
        let src = "void f(void *arg0) {\n    (*(f32 *)((char *)(arg0) + 0x10)) = 1.0f;\n    (*(f32 *)((char *)(arg0) + 0x14)) = 2.0f;\n    (*(f32 *)((char *)(arg0) + 0x18)) = 3.0f;\n}\n";
        let rows = vec![row("<", "swc1 $f0, 0x10($sp)", "")];
        assert!(variants(&cs(src), &cs("f"), &rows, &[]).is_empty());
    }

    #[test]
    fn respects_data_dependencies() {
        let src = concat!(
            "void f(void *arg0) {\n",
            "    (*(f32 *)((char *)(arg0) + 0x10)) = 1.0f;\n",
            "    (*(f32 *)((char *)(arg0) + 0x14)) = (*(f32 *)((char *)(arg0) + 0x10));\n",
            "    (*(f32 *)((char *)(arg0) + 0x18)) = 3.0f;\n",
            "}\n",
        );
        let rows = vec![row("<", "swc1 $f0, 0x10($a0)", "")];
        let out = variants(&cs(src), &cs("f"), &rows, &[]);
        assert!(out.is_empty(), "must not slide store past a read of the same offset");
    }

    #[test]
    fn empty_rows_produces_nothing() {
        let src = "void f(void *arg0) {\n    (*(f32 *)((char *)(arg0) + 0x10)) = 1.0f;\n    (*(f32 *)((char *)(arg0) + 0x14)) = 2.0f;\n    (*(f32 *)((char *)(arg0) + 0x18)) = 3.0f;\n}\n";
        assert!(variants(&cs(src), &cs("f"), &[], &[]).is_empty());
    }
}
