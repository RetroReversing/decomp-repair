//! global_address_form: a global the C reads as a pointer value where the target takes its address, or the reverse.
//!
//! In an N64 game built with SN64 GCC 2.8.1 -O2 about seventy open functions differed only here: the target builds the
//! address of a global (`lui/addiu %hi/%lo(D_x)`) and stores at an offset from it (`sw v0, 0x220c(at)`), while the C
//! wrote `*(s32 *)((s8 *)D_x + 0x220c)`, which loads the word held in `D_x` (`lw at, %lo(D_x)(at)`) and offsets that.
//! The fix is one `&`: `(s8 *)&D_x + 0x220c`. The reverse mistake (an `&` where the target loads the global) is as
//! common in m2c output, so both directions are proposed. With the target's assembly the direction is read from it: an
//! `addiu ..., %lo(D_x)` means the address is taken, a load `l? ..., %lo(D_x)` means the value is read. Without it both
//! are offered and the caller's judge picks.
//!
//! Only a cast global followed by an offset or index is touched (`(T *)D_x + k`, `(T *)D_x[k]` is not: the cast binds to
//! the subscript): that is the shape where the two meanings compile to different code but the same byte offset, so the
//! rewrite never moves the access. Locals and parameters are left alone: the name must be declared outside the function.
use super::csource::{blank, find};
use super::pattern_repairs::{finditer, group, re, span};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "global_address_form",
    families: &["global_address_form"],
    needs: &["source", "name", "header", "asm"],
    order: 177,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;
const FAMILY: &str = "global_address_form";
const LIMIT: usize = 8;

/// A cast to a pointer type, then the global (with or without `&`), then `+`/`-`: group 1 is the `&` (maybe empty),
/// group 2 the global.
const SITE: &str = r"\(\s*(?:const\s+|volatile\s+)*(?:unsigned\s+|signed\s+)?[A-Za-z_]\w*\s*\*+\s*\)\s*(&?)\s*([A-Za-z_]\w*)(?=\s*[-+](?![-+=]))";

fn declared_outside(name: &[char], outside: &[char]) -> bool {
    let n: String = name.iter().collect();
    let decl = re(&format!(r"(?<![\w.>])\*?\s*{n}\s*(?:\[[^\]]*\]\s*)*[;=,)]"));
    !finditer(&decl, outside, 0, outside.len()).is_empty()
}

/// Whether the base register `(reg)` had an index added to `%hi(name)`.
fn indexed(before: &[&str], base: &str, name: &str) -> bool {
    let Some(register) = base.strip_prefix('(').and_then(|r| r.split(')').next()) else { return false };
    let high = format!("%hi({name})");
    for line in before.iter().rev() {
        let code = line.rsplit("*/").next().unwrap_or("").trim();
        let mut words = code.split([' ', ',', '\t']).filter(|w| !w.is_empty());
        let (op, to) = (words.next().unwrap_or(""), words.next().unwrap_or(""));
        if to == register && (op == "lui" || code.contains(&high)) {
            return false;
        }
        if to == register && (op == "addu" || op == "daddu") {
            return true;
        }
    }
    false
}

/// How the target reaches `name`: (takes its address, loads its value).
fn asm_forms(asm: &[char], name: &[char]) -> (bool, bool) {
    let n: String = name.iter().collect();
    let lo = format!("%lo({n})");
    let (mut addr, mut load) = (false, false);
    let listing: String = asm.iter().collect();
    let lines: Vec<&str> = listing.lines().collect();
    for (at, line) in lines.iter().enumerate() {
        if !line.contains(&lo) {
            continue;
        }
        let op = line.split_whitespace().find(|w| w.chars().all(|c| c.is_ascii_lowercase() || c == '.'));
        match op {
            Some(o) if o.starts_with("addiu") || o == "addi" || o == "ori" => addr = true,
            Some(o) if o.starts_with('l') && !o.starts_with("lui") => {
                if indexed(&lines[..at], line.split(&lo).nth(1).unwrap_or(""), &n) {
                    addr = true;
                } else if o == "lw" {
                    load = true;
                }
            }
            _ => {}
        }
    }
    (addr, load)
}

pub fn variants(source: &[char], name: &[char], header: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let Some((start, end)) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(open) = clean[start..end].iter().position(|&c| c == '{').map(|p| p + start) else { return vec![] };
    let mut outside = blank(header);
    outside.push('\n');
    outside.extend_from_slice(&clean[..start]);
    outside.push('\n');
    outside.extend_from_slice(&clean[end..]);
    let body = &clean[open..end];
    // (global, insert `&`?, position of the `&` or of the name in source)
    let mut sites: Vec<(Text, bool, usize)> = vec![];
    for m in finditer(&re(SITE), body, 0, body.len()) {
        let amp = !group(body, &m, 1).is_empty();
        let g = group(body, &m, 2).to_vec();
        if !declared_outside(&g, &outside) {
            continue;
        }
        let at = open + if amp { span(&m, 1).0 } else { span(&m, 2).0 };
        sites.push((g, !amp, at));
    }
    let mut names: Vec<Text> = vec![];
    for (g, _, _) in &sites {
        if !names.contains(g) {
            names.push(g.clone());
        }
    }
    let have_asm = asm.iter().any(|c| !c.is_whitespace());
    let mut out: Vec<(Text, Text)> = vec![];
    let push = |picked: Vec<&(Text, bool, usize)>, out: &mut Vec<(Text, Text)>| {
        if picked.is_empty() {
            return;
        }
        let mut text = source.to_vec();
        let mut edits: Vec<_> = picked.into_iter().collect();
        edits.sort_by_key(|s| std::cmp::Reverse(s.2));
        for (_, add, at) in edits {
            if *add {
                text.insert(*at, '&');
            } else {
                text.remove(*at);
            }
        }
        if text != source && !out.iter().any(|(_, t)| *t == text) && out.len() < LIMIT {
            out.push((cs(FAMILY), text));
        }
    };
    let mut all: Vec<&(Text, bool, usize)> = vec![];
    for g in &names {
        let (addr, load) = if have_asm { asm_forms(asm, g) } else { (true, true) };
        let wanted: Vec<&(Text, bool, usize)> =
            sites.iter().filter(|s| &s.0 == g && ((s.1 && addr && !(have_asm && load)) || (!s.1 && load && !(have_asm && addr)))).collect();
        all.extend(wanted.iter().copied());
        push(wanted, &mut out);
    }
    if names.len() > 1 {
        push(all, &mut out);
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "global_address_form.variants" => {
            let h = a.get(2).map_or(vec![], |x| text(x));
            let asm = a.get(3).map_or(vec![], |x| text(x));
            let v = variants(&text(a[0]), &text(a[1]), &h, &asm);
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str, asm: &str) -> Vec<String> {
        variants(&cs(src), &cs("func_80001000"), &[], &cs(asm)).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    const VALUE: &str = "extern s32 *D_80120000;\n\
void func_80001000(s32 v) {\n    *(s32 *)((s8 *)D_80120000 + 0x220C) = v;\n}\n";

    #[test]
    fn takes_the_address_the_target_builds() {
        let asm = "lui $at, %hi(D_80120000)\naddiu $at, $at, %lo(D_80120000)\njr $ra\nsw $a0, 0x220c($at)\n";
        let out = run(VALUE, asm);
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("(s8 *)&D_80120000 + 0x220C"));
    }

    #[test]
    fn keeps_the_value_when_the_target_loads_it() {
        let asm = "lui $at, %hi(D_80120000)\nlw $at, %lo(D_80120000)($at)\njr $ra\nsw $a0, 0x220c($at)\n";
        assert!(run(VALUE, asm).is_empty());
    }

    #[test]
    fn drops_the_address_when_the_target_loads_the_value() {
        let src = "extern s32 *D_80120000;\nvoid func_80001000(s32 v) {\n    *(s32 *)((u8 *)&D_80120000 + 8) = v;\n}\n";
        let asm = "lui $at, %hi(D_80120000)\nlw $at, %lo(D_80120000)($at)\nsw $a0, 8($at)\n";
        let out = run(src, asm);
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("((u8 *)D_80120000 + 8)"));
    }

    #[test]
    fn offers_both_directions_without_assembly_and_leaves_locals() {
        let src = "extern s32 *D_80120000;\nextern s32 D_80130000;\n\
void func_80001000(s32 *p) {\n    s8 *q = (s8 *)p + 4;\n    *(s32 *)((s8 *)D_80120000 + 4) = *(s32 *)((u8 *)&D_80130000 + 8);\n}\n";
        let out = run(src, "");
        assert_eq!(out.len(), 3);
        assert!(out[0].contains("(s8 *)&D_80120000 + 4"));
        assert!(out[1].contains("(u8 *)D_80130000 + 8"));
        assert!(out[2].contains("(s8 *)&D_80120000 + 4") && out[2].contains("(u8 *)D_80130000 + 8"));
        assert!(out.iter().all(|t| t.contains("(s8 *)p + 4")));
    }

    #[test]
    fn dispatch_answers() {
        assert!(dispatch("global_address_form.variants", &[&format!("u:{VALUE}"), "u:func_80001000", "", ""]).unwrap() != "[]");
        assert!(dispatch("other.variants", &[]).is_none());
    }
    #[test]
    fn an_indexed_load_reads_through_the_address_and_a_halfword_is_no_pointer() {
        let src = VALUE.replace("(s8 *)D_80120000 + 0x220C", "(s8 *)&D_80120000 + 0x220C");
        let asm = "lui $v1, %hi(D_80120000)\naddu $v1, $v1, $s0\nlhu $v1, %lo(D_80120000)($v1)\n";
        assert!(run(&src, asm).is_empty());
        assert!(run(&src, "lui $v1, %hi(D_80120000)\nlhu $v1, %lo(D_80120000)($v1)\n").is_empty());
    }
}
