//! packet_member_locals: members of a global record that a run of display-list packets reads, read into locals before
//! the run.
//!
//! ```text
//!                                              bank = view.bank;  depth = view.depthBuffer;
//! gDPSetDepthImage(cursor++, view.depthBuffer);    gDPSetDepthImage(cursor++, depth);
//! ...                                          ...
//! gDPSetColorImage(cursor++, .., view.t[view.bank].fb);    gDPSetColorImage(cursor++, .., (view.t + bank)->fb);
//! ```
//!
//! A packet is a store through the cursor, so a member named inside a macro is loaded where its packet is written. The
//! original read some of them first, which gives them registers for the whole run and moves every register after them.
//! Case: a depth clear over one global record, 3023 -> 0 (SN GCC 2.8.1; each local alone 1553 and 1823).
//!
//! Only the target allows it: each member offered is loaded, by its offset in the record, before the first store that is
//! not to the stack. The locals are assigned in the order the target loads them. A member the run names twice, or that the
//! function writes, stays where it is.
use super::field_offsets::Layouts;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, span, Edit};
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "packet_member_locals",
    families: &["packet_member_locals"],
    needs: &["source", "name", "header", "asm"],
    order: 100,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

const FAMILY: &str = "packet_member_locals";
/// Members read ahead at most: more is a different function.
const MOST: usize = 4;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// The word offsets the target loads before its first call or store that is not to the stack, in order.
fn loaded_first(asm: &str) -> Vec<i128> {
    let mut out = vec![];
    for line in asm.lines() {
        let Some(rest) = line.trim_start().strip_prefix("/*").and_then(|l| l.split_once("*/")) else { continue };
        let (op, args) = rest.1.trim().split_once(char::is_whitespace).unwrap_or((rest.1.trim(), ""));
        // A call can write the record, as a store of any width can.
        if matches!(op, "jal" | "jalr") {
            return out;
        }
        let Some((_, place)) = args.split_once(',') else { continue };
        let place = place.trim();
        if place.ends_with("($sp)") {
            continue;
        }
        if matches!(op, "sb" | "sh" | "sw" | "sd" | "swl" | "swr" | "swc1" | "sdc1") {
            return out;
        }
        if let Some(number) = (op == "lw").then(|| place.split_once('(')).flatten().map(|p| p.0) {
            let value = number.strip_prefix("0x").map_or_else(|| number.parse().ok(), |h| i128::from_str_radix(h, 16).ok());
            if let Some(value) = value {
                out.push(value);
            }
        }
    }
    // No store at all: nothing to be ahead of.
    vec![]
}

struct Member {
    record: String,
    name: String,
    ty: String,
    /// Where the target loads it.
    order: usize,
}

/// `variants(source, name, header, asm)`.
pub fn variants(source: &[char], name: &[char], header: &[char], asm: &str) -> Vec<(Text, Text)> {
    let none = vec![];
    let loads = loaded_first(asm);
    if loads.is_empty() {
        return none;
    }
    let Some(part) = view(source, name) else { return none };
    let c = &part.clean;
    let body = (part.opening + 1, part.end - 1);
    // The first run of three or more packet macros, one statement each.
    let call = re(r"(?m)^[ \t]*g[DS]P\w+\s*\([^;{}]*\)\s*;");
    let mut run: Vec<(usize, usize)> = vec![];
    for found in finditer(&call, c, body.0, body.1) {
        let (from, to) = span(&found, 0);
        match run.last() {
            Some(&(_, end)) if c[end..from].iter().all(|ch| ch.is_whitespace()) => run.push((from, to)),
            _ if run.len() >= 3 => break,
            _ => run = vec![(from, to)],
        }
    }
    if run.len() < 3 {
        return none;
    }
    let (from, to) = (run[0].0, run[run.len() - 1].1);
    let everything: Text = header.iter().chain(std::iter::once(&'\n')).chain(source.iter()).copied().collect();
    let everything_clean = super::csource::blank(&everything);
    let declared = re(&format!(r"\bextern\s+(?:struct\s+)?({IDENT})\s+({IDENT})\s*;"));
    let mut layouts = Layouts::new(source, header);
    let mut members: Vec<Member> = vec![];
    for found in finditer(&declared, &everything_clean, 0, everything_clean.len()) {
        let ty = group(&everything_clean, &found, 1).to_vec();
        let record = st(group(&everything_clean, &found, 2));
        let Some(Some(fields)) = layouts.members(&ty) else { continue };
        let read = re(&format!(r"(?<![\w.>]){record}\s*\.\s*({IDENT})(?![\w\[])(?!\s*\.)"));
        let mut seen: Vec<String> = vec![];
        for m in finditer(&read, c, from, to) {
            let member = st(group(c, &m, 1));
            if seen.contains(&member) {
                continue;
            }
            seen.push(member.clone());
            if finditer(&read, c, from, to).iter().filter(|x| st(group(c, x, 1)) == member).count() != 1 {
                continue;
            }
            let written = re(&format!(r"(?<![\w.>]){record}\s*\.\s*{member}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{record}\s*\.\s*{member}\b|(?<![\w.>]){record}\s*\.\s*{member}\s*(?:\+\+|--)"));
            if written.search(&c[body.0..body.1], 0).is_some() {
                continue;
            }
            let Some(field) = fields.iter().find(|f| st(&f.0) == member && !f.1 && f.2 == 4) else { continue };
            let Some(order) = loads.iter().position(|&o| o == field.3) else { continue };
            // Its type as the record declares it.
            let line = re(&format!(r"(?:^|[{{;])\s*((?:(?:const|volatile|unsigned|signed|struct)\s+)*{IDENT}[\s*]*?)\s*\b{member}\s*;"));
            let Some(t) = line.search(&everything_clean, 0) else { continue };
            let ty = st(group(&everything_clean, &t, 1)).replace("volatile ", "").trim().to_string();
            members.push(Member { record: record.clone(), name: member, ty, order });
        }
    }
    members.sort_by_key(|m| m.order);
    if members.is_empty() || members.len() > MOST {
        return none;
    }
    let text = st(c);
    let local = |m: &Member| format!("{}Ahead", m.name);
    if members.iter().any(|m| re(&format!(r"\b{}\b", st(&escape(&cs(&local(m)))))).search(&cs(&text), 0).is_some()) {
        return none;
    }
    let indent: String = c[..from + c[from..].iter().position(|ch| !ch.is_whitespace()).unwrap_or(0)]
        .iter()
        .rev()
        .take_while(|ch| matches!(ch, ' ' | '\t'))
        .collect();
    let mut edits: Vec<Edit> = vec![];
    let declarations: String = members.iter().map(|m| format!("\n    {} {};", m.ty, local(m))).collect();
    edits.push((body.0, body.0, cs(&declarations)));
    let assignments: String = members.iter().map(|m| format!("{indent}{} = {}.{};\n", local(m), m.record, m.name)).collect();
    edits.push((from, from, cs(&assignments)));
    for m in &members {
        let read = re(&format!(r"(?<![\w.>]){}\s*\.\s*{}\b", m.record, m.name));
        for found in finditer(&read, c, from, to) {
            let (a, b) = span(&found, 0);
            edits.push((a, b, cs(&local(m))));
        }
    }
    edits.sort_by_key(|e| (e.0, e.1));
    let child = edit(source, &edits);
    let mut out = vec![(cs(FAMILY), child.clone())];
    // An element picked by a member read ahead, as a sum: `(r.t + i)->m` for `r.t[i].m`, the address's terms the other way round.
    let mut summed = st(&child);
    for m in &members {
        let element = re(&format!(r"(?<![\w.>])({IDENT}\.{IDENT})\[\s*({})\s*\]\.", local(m)));
        let chars = cs(&summed);
        let mut changes: Vec<Edit> = vec![];
        for found in finditer(&element, &chars, 0, chars.len()) {
            let (a, b) = span(&found, 0);
            changes.push((a, b, cs(&format!("({} + {})->", st(group(&chars, &found, 1)), local(m)))));
        }
        summed = st(&edit(&chars, &changes));
    }
    if cs(&summed) != child {
        out.push((cs(FAMILY), cs(&summed)));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "packet_member_locals.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2]), &st(&text(a[3]))), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "typedef struct { u32 fb; } Page;\ntypedef struct {\n    s32 width;\n    char pad4[0x14];\n    u32 depth;\n    s32 bank;\n    Page t[2];\n} View;\nextern View view;\nextern Gfx *cursor;\n\nvoid draw(void) {\n    gDPSetDepthImage(cursor++, view.depth);\n    gDPSetColorImage(cursor++, 0, 2, view.width, view.t[view.bank].fb);\n    gDPFillRectangle(cursor++, 0, 0, view.width, 1);\n}\n";

    fn asm(early: bool) -> String {
        let mut rows = vec!["lw $t6, 0x1C($s3)", "lw $t0, 0x18($s3)", "lw $a0, 0x0($s3)", "sw $t4, 0x0($v0)"];
        if !early {
            rows.rotate_right(1);
        }
        rows.iter().map(|r| format!("/* 0 80000000 0 */  {r}\n")).collect()
    }

    fn kids(src: &str, asm: &str) -> Vec<String> {
        variants(&cs(src), &cs("draw"), &[], asm).into_iter().map(|(_, t)| st(&t)).collect()
    }

    #[test]
    fn members_the_target_loads_ahead_become_locals_in_its_order() {
        let k = kids(SRC, &asm(true));
        assert_eq!(k.len(), 2, "{k:?}");
        assert!(k[0].contains("    bankAhead = view.bank;\n    depthAhead = view.depth;\n    gDPSetDepthImage(cursor++, depthAhead);"), "{}", k[0]);
        assert!(k[0].contains("view.width, view.t[bankAhead].fb") && k[0].contains("s32 bankAhead;") && k[0].contains("u32 depthAhead;"), "{}", k[0]);
        assert!(k[1].contains("(view.t + bankAhead)->fb"), "{}", k[1]);
    }

    #[test]
    fn a_narrow_store_or_a_call_ends_the_early_loads() {
        for first in ["sh $t4, 0x0($v0)", "sb $t4, 0x0($v0)", "swc1 $f4, 0x0($v0)", "jal func"] {
            let text = format!("/* 0 80000000 0 */  {first}\n{}", asm(true));
            assert!(kids(SRC, &text).is_empty(), "{first}");
        }
    }

    #[test]
    fn without_the_early_loads_nothing() {
        assert!(kids(SRC, &asm(false)).is_empty());
        assert!(kids(SRC, "").is_empty());
        // A member the function writes stays.
        let written = SRC.replace("void draw(void) {\n", "void draw(void) {\n    view.depth = 1;\n    view.bank ^= 1;\n");
        assert!(kids(&written, &asm(true)).is_empty());
    }
}
