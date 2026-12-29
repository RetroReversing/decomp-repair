//! adjacent_globals_record: scalar globals that lie next to each other in memory, each declared as an `extern` of its
//! own, declared as the members of one record at the lowest of them.
//!
//! GCC 2.7.2 treats a load of a scalar global as unaffected by a store through a record pointer (`rec->flag = 1;`), so
//! it reuses the value it loaded before the store; a member of a record global is a `MEM_IN_STRUCT_P` reference, which
//! such a store does invalidate, and the load is made again as the target makes it. The case (KMC GCC 2.7.2 `-O2`, a
//! 530-instruction N64 function): a byte count read in a loop test and a halfword read in an `if` and then as a loop's
//! start were each loaded twice by the target and once by the C; the four globals around the count and the three around
//! the halfword as two records gave both loads back.
//!
//! `neighbour_globals_record` does this for `D_XXXXXXXX` globals the target reaches from one another's address or that
//! a run of statements loads side by side. This reads where a global lies from the words of the target's listing
//! (`rules::symbol_address`), so it takes globals under the names somebody gave them, asks only that the target loads
//! one of them twice and that the function stores through a pointer or into an element's member (m2c's `M2C_FIELD(p, T *, k) = v;`
//! too), and also takes a
//! global boxed in a one-member record (`typedef struct { T *p; } Ref;`), a spelling agents use to get the same effect
//! for one global.
//!
//! Globals that the target reaches off another one's address (`addiu $v1, $v0, %lo(gCamera)` then `ldc1 $f0, 0x10($v1)`,
//! `lw $a0, 0x90($v1)`) are that one's members whatever lies between them, and need neither the second load nor the
//! store: SN GCC 2.8.1 and GCC 2.7.2 only address a global that way when it is a member of the record at the base.
//!
//! A record global the function takes the address of, with a scalar beside it (a list head and the message queue that
//! locks it), is one too, though the target loads nothing twice: apart, the lock's address and the head's load are
//! scheduled past each other. Case: a KMC GCC 2.7.2 thread entry, 120 -> 0.
//!
//! One child per record (at most `LIMIT`), and one with all of them when there are several.
//!
//! A global whose address the target forms in a register for an access at offset 0 (`addiu $a2, $a2, %lo(G); sw $v0,
//! 0($a2)`) is a member of a record too, though nothing loads it twice: by its own name it is addressed through `$at` or
//! the register it is loaded into. Such a record holds every scalar around it, further apart than the neighbours above
//! (a record of some of them scores worse than none, so no search climbs to it), a file's helper that names one of them
//! reads the member too, and the record is offered from the lowest of them and from the formed one.
use super::csource::find;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{re, re_m, Edit};
use super::{cs, RustRepairMeta};
use std::collections::BTreeSet;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header", "asm"],
    order: 110,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "adjacent_globals_record";
/// The runs offered, each as a child of its own.
const LIMIT: usize = 3;
/// The most bytes between two neighbours that nothing of the function names (padded in the record).
const GAP: i64 = 0x10;
/// The most bytes a record spans.
const SPAN: i64 = 0x80;
/// The same two for the records around a global whose address the target forms.
const WIDE_GAP: i64 = 0x40;
const WIDE_SPAN: i64 = 0x100;
const TYPE: &str = r"((?:(?:unsigned|signed|struct)[ \t]+)?[A-Za-z_]\w*)[ \t]*(\**)[ \t]*([A-Za-z_]\w*)";

type Text = Vec<char>;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn size_of(kind: &str) -> Option<i64> {
    Some(match kind.split_whitespace().collect::<Vec<_>>().join(" ").as_str() {
        "s8" | "u8" | "char" | "signed char" | "unsigned char" => 1,
        "s16" | "u16" | "short" | "signed short" | "unsigned short" => 2,
        "s32" | "u32" | "int" | "long" | "signed int" | "unsigned int" | "unsigned long" | "f32" | "float" => 4,
        "s64" | "u64" | "f64" | "double" => 8,
        _ => return None,
    })
}

struct Global {
    name: String,
    /// the member's declaration without its name: `u16 `, `Vec3s *`
    kind: String,
    size: i64,
    align: i64,
    at: i64,
    /// a record typedef of the file or its header
    aggregate: bool,
    /// the `extern` line
    line: (usize, usize),
    /// the uses in the function, each with the text the member replaces
    uses: Vec<(usize, usize)>,
}

/// Every match of `pattern` in `text` as (start, end, groups).
fn matches(pattern: &str, text: &[char], lines: bool) -> Vec<(usize, usize, Vec<String>)> {
    let r = if lines { re_m(pattern) } else { re(pattern) };
    r.find_all(text)
        .iter()
        .map(|m| {
            let groups = (0..m.len() / 2)
                .map(|k| match (m[2 * k], m[2 * k + 1]) {
                    (Some(a), Some(b)) => st(&text[a..b]),
                    _ => String::new(),
                })
                .collect();
            (m[0].unwrap(), m[1].unwrap(), groups)
        })
        .collect()
}

/// The size and alignment of `kind`, a `typedef struct` of the file or its header with two or more scalar or pointer
/// members (one member is a box, read by that member).
fn struct_layout(kind: &str, top: &[char], header: &[char]) -> Option<(i64, i64)> {
    let pattern = format!(r"\btypedef\s+struct\s*(?:[A-Za-z_]\w*\s*)?\{{([^{{}}]*)\}}\s*{}\s*;", kind);
    let found = [top, header].iter().find_map(|text| matches(&pattern, text, false).into_iter().next())?;
    let (mut size, mut align, mut count) = (0i64, 1i64, 0);
    for line in found.2[1].split(';').map(str::trim).filter(|line| !line.is_empty()) {
        let parts = matches(&format!(r"^{TYPE}(?:\s*\[\s*(0x[0-9A-Fa-f]+|\d+)\s*\])?$"), &cs(line), false);
        let (_, _, part) = parts.first()?;
        let one = if part[2].is_empty() { size_of(&part[1])? } else { 4 };
        let many = match part.get(4).map(String::as_str) {
            None | Some("") => 1,
            Some(n) => match n.strip_prefix("0x") {
                Some(hex) => i64::from_str_radix(hex, 16).ok()?,
                None => n.parse().ok()?,
            },
        };
        size = (size + one - 1) / one * one + one * many;
        align = align.max(one);
        count += 1;
    }
    // (one array is a record's storage, not a box)
    let array = count == 1 && found.2[1].trim().trim_end_matches(';').ends_with(']');
    (count >= 2 || array).then_some(((size + align - 1) / align * align, align))
}

/// The size of a member declared `kind` with `stars`, and how the record writes it before the member's name.
fn member(kind: &str, stars: &str) -> Option<(String, i64)> {
    if stars.is_empty() {
        Some((format!("{kind} "), size_of(kind)?))
    } else {
        Some((format!("{kind} {stars}"), 4))
    }
}

/// How many times the target loads `name` by its own address.
fn loads(asm: &str, name: &str) -> usize {
    let lo = format!("%lo({name})");
    asm.lines()
        .filter(|line| line.contains(&lo))
        .filter(|line| {
            let code = line.rsplit_once("*/").map_or(*line, |(_, code)| code);
            matches!(code.split_whitespace().next(), Some("lb" | "lbu" | "lh" | "lhu" | "lw" | "lwc1"))
        })
        .count()
}

/// The globals of the file that the function uses, lie where the target says, and can be a record's member.
/// `shared`: also globals that the file's helpers above the function name, with their uses.
fn globals(clean: &[char], (from, to): (usize, usize), opening: usize, header: &[char], asm: &[char], shared: bool) -> Vec<Global> {
    let top = &clean[..from];
    let mut found: Vec<Global> = vec![];
    for (start, end, g) in matches(&format!(r"^[ \t]*extern[ \t]+{TYPE}[ \t]*;[ \t]*\n?"), top, true) {
        let name = g[3].clone();
        let word = format!(r"(?<![\w.>]){name}\b");
        // (named once outside the function, by its `extern`: another function's use would be left without it)
        if !matches(&format!(r"\b{name}\b"), header, false).is_empty()
            || !shared && matches(&format!(r"\b{name}\b"), top, false).len() != 1
            || !matches(&format!(r"\b{name}\b"), &clean[to..], false).is_empty()
        {
            continue;
        }
        // a parameter or a local of the same name hides the global
        let hidden = !matches(&format!(r"\b{name}\s*[,)\[]"), &clean[from..opening], false).is_empty()
            || !matches(
                &format!(r"[;{{}}]\s*(?:(?:const|unsigned|signed|struct|register|static)\s+)*(?!(?:return|goto|else|case|do)\b)[A-Za-z_]\w*[\s*]+(?:[\w\s*,=\[\]]*?,[\s*]*)?{name}\s*[;,=\[]"),
                &clean[opening..to],
                false,
            )
            .is_empty()
            // nor may a helper have a local or a parameter of the name
            || shared
                && !matches(
                    &format!(r"(?<!\bextern)\s(?!(?:return|goto|else|case|do|extern)\b)[A-Za-z_]\w*[\s*]+{name}\s*[;,=\[)]"),
                    &[&clean[..start], &clean[end..from]].concat(),
                    false,
                )
                .is_empty();
        if hidden {
            continue;
        }
        let all: Vec<(usize, usize)> = matches(&word, &clean[opening..to], false).iter().map(|m| (m.0 + opening, m.1 + opening)).collect();
        // (a shared one may be named by a helper only)
        if all.is_empty() && (!shared || matches(&word, &clean[end..from], false).is_empty()) {
            continue;
        }
        let aggregate = if g[2].is_empty() { struct_layout(&g[1], top, header) } else { None };
        let (kind, size, uses) = match member(&g[1], &g[2]) {
            Some((kind, size)) => (kind, size, all),
            None if aggregate.is_some() => (format!("{} ", g[1]), aggregate.map_or(0, |a| a.0), all),
            None if g[2].is_empty() => {
                // a box: `typedef struct { T *p; } Ref;`, every use of the global reading its one member
                let boxed = matches(&format!(r"\btypedef\s+struct\s*(?:[A-Za-z_]\w*\s*)?\{{\s*{TYPE}\s*;\s*\}}\s*{}\s*;", g[1]), top, false);
                let Some((_, _, inner)) = boxed.first() else { continue };
                let Some((kind, size)) = member(&inner[1], &inner[2]) else { continue };
                let reads: Vec<(usize, usize)> =
                    matches(&format!(r"{word}\s*\.\s*{}\b", inner[3]), &clean[opening..to], false).iter().map(|m| (m.0 + opening, m.1 + opening)).collect();
                if reads.len() != all.len() {
                    continue;
                }
                (kind, size, reads)
            }
            None => continue,
        };
        let mut uses = uses;
        if shared {
            let elsewhere = matches(&word, &clean[..from], false);
            let above: Vec<(usize, usize)> = elsewhere.iter().map(|m| (m.0, m.1)).filter(|m| m.0 < start || m.0 >= end).collect();
            // a boxed one is read by its member there, which is not rewritten
            if !above.is_empty() && (g[2].is_empty() && size_of(&g[1]).is_none() && aggregate.is_none()) {
                continue;
            }
            uses.splice(0..0, above);
        }
        let Some(at) = super::rules::symbol_address(asm, &name) else { continue };
        let align = aggregate.map_or(size, |a| a.1);
        if at % align != 0 {
            continue;
        }
        found.push(Global { name, kind, size, align, at, aggregate: aggregate.is_some(), line: (start, end), uses });
    }
    found.sort_by_key(|g| g.at);
    found
}

/// The `(symbol, offset)` pairs of the target: it forms the symbol's address in a register (`addiu $v1, $v0,
/// %lo(SYMBOL)`) and loads or stores `offset` bytes off that register while it holds it.
fn reached(asm: &str) -> BTreeSet<(String, i64)> {
    let mut held: Vec<(String, String)> = vec![];
    let mut found = BTreeSet::new();
    for line in asm.lines() {
        let code = line.rsplit_once("*/").map_or(line, |(_, code)| code);
        let mut words = code.split_whitespace();
        let Some(op) = words.next() else { continue };
        let rest: String = words.collect::<Vec<_>>().join("");
        let args: Vec<&str> = rest.split(',').collect();
        if op == "addiu" && args.len() == 3 {
            if let Some(symbol) = args[2].strip_prefix("%lo(").and_then(|t| t.strip_suffix(')')) {
                held.retain(|h| h.0 != args[0]);
                if symbol.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                    held.push((args[0].to_string(), symbol.to_string()));
                }
                continue;
            }
        }
        let access = matches!(op, "lb" | "lbu" | "lh" | "lhu" | "lw" | "lwc1" | "ldc1" | "sb" | "sh" | "sw" | "swc1" | "sdc1");
        if access && args.len() == 2 {
            if let Some((offset, register)) = args[1].strip_suffix(')').and_then(|t| t.split_once('(')) {
                let value = match offset.strip_prefix('-') {
                    Some(_) => None,
                    None => offset.strip_prefix("0x").map_or_else(|| offset.parse().ok(), |h| i64::from_str_radix(h, 16).ok()),
                };
                if let (Some(value), Some(h)) = (value, held.iter().find(|h| h.0 == register)) {
                    if value >= 0 {
                        found.insert((h.1.clone(), value));
                    }
                }
            }
        }
        // anything but a store, a branch or a jump writes its first register
        let writes = !matches!(op, "sb" | "sh" | "sw" | "sd" | "swc1" | "sdc1" | "j" | "jr" | "nop") && !op.starts_with('b');
        if writes && !args.is_empty() {
            held.retain(|h| h.0 != args[0]);
        }
    }
    found
}

/// The globals the target reaches off another one's address, with that one first.
fn based<'a>(found: &'a [Global], asm: &str) -> Vec<Vec<&'a Global>> {
    let links = reached(asm);
    found
        .iter()
        .filter_map(|base| {
            let mut run: Vec<&Global> = found.iter().filter(|m| m.at > base.at && links.contains(&(base.name.clone(), m.at - base.at))).collect();
            if run.is_empty() || base.at % run.iter().chain(std::iter::once(&base)).map(|m| m.align).max()? != 0 {
                return None;
            }
            run.insert(0, base);
            Some(run)
        })
        .collect()
}

/// The runs of two or more neighbours that `wanted` takes.
fn runs<'a>(found: &'a [Global], wanted: impl Fn(&[&Global]) -> bool) -> Vec<Vec<&'a Global>> {
    let mut out: Vec<Vec<&Global>> = vec![];
    let mut run: Vec<&Global> = vec![];
    for g in found.iter().map(Some).chain(std::iter::once(None)) {
        let joins = match (run.last(), g) {
            (Some(last), Some(g)) => {
                let end = last.at + last.size;
                g.at >= end && g.at - end < GAP && g.at + g.size - run[0].at <= SPAN
            }
            _ => false,
        };
        if !joins {
            // the record starts where its widest member is aligned
            while run.len() >= 2 && run[0].at % run.iter().map(|m| m.align).max().unwrap_or(1) != 0 {
                run.remove(0);
            }
            if run.len() >= 2 && wanted(&run) {
                out.push(std::mem::take(&mut run));
            }
            run.clear();
        }
        if let Some(g) = g {
            run.push(g);
        }
    }
    out
}

/// The edits that declare `run` as one record and write every use as its member.
fn record(source: &[char], clean: &[char], header: &[char], run: &[&Global]) -> Option<Vec<Edit>> {
    let base = run[0];
    let row = format!("Record_{}", base.name);
    if !matches(&format!(r"\b{row}\b"), clean, false).is_empty() || !matches(&format!(r"\b{row}\b"), header, false).is_empty() {
        return None;
    }
    let (mut lines, mut cursor): (Vec<String>, i64) = (vec![], 0);
    let mut edits: Vec<Edit> = vec![];
    for g in run {
        let offset = g.at - base.at;
        if offset < cursor {
            return None;
        }
        if offset > cursor {
            lines.push(format!("    u8 pad{cursor:X}[0x{:X}];", offset - cursor));
        }
        lines.push(format!("    {}unk{offset:X};", g.kind));
        cursor = offset + g.size;
        for &(start, end) in &g.uses {
            edits.push((start, end, cs(&format!("{}.unk{offset:X}", base.name))));
        }
    }
    // the record stands where the last of its globals was declared: every type a member names is known there
    let last = run.iter().map(|g| g.line).max()?;
    // a use above that would not know the record yet
    if run.iter().any(|g| g.uses.iter().any(|u| u.0 < last.1)) {
        return None;
    }
    for g in run {
        let text = if g.line == last {
            let tail = if source[last.0..last.1].ends_with(&['\n']) { "\n" } else { "" };
            format!("typedef struct {{\n{}\n}} {row};\nextern {row} {};{tail}", lines.join("\n"), base.name)
        } else {
            String::new()
        };
        edits.push((g.line.0, g.line.1, cs(&text)));
    }
    Some(edits)
}

/// Every scalar around a global the target forms the address of, as one record.
fn around_formed<'a>(found: &'a [Global], asm: &str) -> Vec<Vec<&'a Global>> {
    let formed: BTreeSet<String> = reached(asm).into_iter().filter(|l| l.1 == 0).map(|l| l.0).collect();
    let aligned = |run: &mut Vec<&Global>| {
        while run.len() >= 2 && run[0].at % run.iter().map(|m| m.align).max().unwrap_or(1) != 0 {
            run.remove(0);
        }
    };
    let mut out: Vec<Vec<&Global>> = vec![];
    let mut run: Vec<&Global> = vec![];
    for g in found.iter().map(Some).chain(std::iter::once(None)) {
        let joins = matches!((run.last(), g), (Some(last), Some(g)) if g.at >= last.at + last.size && g.at - (last.at + last.size) < WIDE_GAP && g.at + g.size - run[0].at <= WIDE_SPAN);
        if !joins {
            aligned(&mut run);
            if run.len() >= 2 && run.iter().any(|m| formed.contains(&m.name)) {
                out.push(run.clone());
                if let Some(k) = run.iter().position(|m| formed.contains(&m.name)).filter(|&k| k > 0) {
                    let mut from = run[k..].to_vec();
                    aligned(&mut from);
                    if from.len() >= 2 {
                        out.push(from);
                    }
                }
            }
            run.clear();
        }
        if let Some(g) = g {
            run.push(g);
        }
    }
    out
}

/// The run, then the run as far as each hole in it: where the record ends is not in the listing, and members of the
/// next object make it score worse than none.
fn cuts<'a>(run: &[&'a Global]) -> Vec<Vec<&'a Global>> {
    let mut out = vec![run.to_vec()];
    // a record of bytes and halfwords: the words among them are something else's (flags beside a float)
    if run[0].size < 4 && run.iter().any(|m| m.size >= 4) {
        let narrow: Vec<&Global> = run.iter().filter(|m| m.size < 4).copied().collect();
        if narrow.len() >= 2 {
            out.extend(ends(&narrow));
        }
    }
    out.extend(ends(run).into_iter().skip(1));
    out
}

fn ends<'a>(run: &[&'a Global]) -> Vec<Vec<&'a Global>> {
    let mut out = vec![run.to_vec()];
    for k in 2..run.len() {
        // (a hole of `GAP` or more further on than the first member's own)
        if run[k].at - (run[k - 1].at + run[k - 1].size) >= GAP && run[k - 1].at - run[0].at > GAP && out.len() < LIMIT {
            out.push(run[..k].to_vec());
        }
    }
    out
}

pub fn variants(source: &[char], name: &[char], header: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    if asm.is_empty() {
        return vec![];
    }
    let (Some(part), Some(span)) = (view(source, name), find(source, name)) else { return vec![] };
    let listing = st(asm);
    let found = globals(&part.clean, (span.0, part.end), part.opening, header, asm, false);
    // what the target reaches off one register is a record whatever lies between
    let mut groups = based(&found, &listing);
    // the stores that make the difference to neighbours: through a pointer or into an element's member
    let through = r"(?:(?:->|\]\s*\.)\s*[A-Za-z_]\w*(?:\s*\[[^\];]*\])*|\bM2C_FIELD\s*\([^;{}]*\))\s*(?:(?:[-+*/|&^%]|<<|>>)?=(?!=)|\+\+|--)";
    if !matches(through, &part.clean[part.opening..part.end], false).is_empty() {
        for run in runs(&found, |run| run.iter().any(|m| loads(&listing, &m.name) >= 2)) {
            if !groups.iter().flatten().any(|taken| run.iter().any(|m| m.name == taken.name)) {
                groups.push(run);
            }
        }
    }
    let addressed = |m: &Global| m.aggregate && m.uses.iter().any(|u| part.clean[..u.0].iter().rev().find(|c| !c.is_whitespace()) == Some(&'&'));
    for run in runs(&found, |run| run.iter().any(|m| addressed(m)) && run.iter().any(|m| !m.aggregate)) {
        if !groups.iter().flatten().any(|taken| run.iter().any(|m| m.name == taken.name)) {
            groups.push(run);
        }
    }
    let mut chosen: Vec<Vec<Edit>> = vec![];
    let mut taken: BTreeSet<&str> = BTreeSet::new();
    for run in &groups {
        if run.iter().any(|m| taken.contains(m.name.as_str())) {
            continue;
        }
        if let Some(edits) = record(source, &part.clean, header, run) {
            taken.extend(run.iter().map(|m| m.name.as_str()));
            chosen.push(edits);
        }
    }
    chosen.truncate(LIMIT);
    let mut out: Vec<(Text, Text)> = chosen.iter().map(|e| (cs(FAMILY), edit(source, e))).collect();
    if chosen.len() > 1 {
        let all: Vec<Edit> = chosen.iter().flatten().cloned().collect();
        out.push((cs(FAMILY), edit(source, &all)));
    }
    let shared = globals(&part.clean, (span.0, part.end), part.opening, header, asm, true);
    for run in around_formed(&shared, &listing).iter().flat_map(|run| cuts(run)).take(3 * LIMIT) {
        if let Some(edits) = record(source, &part.clean, header, &run) {
            let child = (cs(FAMILY), edit(source, &edits));
            if !out.contains(&child) {
                out.push(child);
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "adjacent_globals_record.variants" => {
            let get = |i: usize| text(a.get(i).copied().unwrap_or("\"\""));
            Some(list(&variants(&get(0), &get(1), &get(2), &get(3)), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // gTotal 0x80011000, gItems 0x80011004, gCount 0x80011008, gFar 0x80011040
    const ASM: &str = "    /* 100 80000100 3C028001 */  lui        $v0, %hi(gCount)\n    /* 104 80000104 90421008 */  lbu        $v0, %lo(gCount)($v0)\n    /* 108 80000108 3C038001 */  lui        $v1, %hi(gItems)\n    /* 10C 8000010C 8C631004 */  lw         $v1, %lo(gItems)($v1)\n    /* 110 80000110 3C048001 */  lui        $a0, %hi(gTotal)\n    /* 114 80000114 94841000 */  lhu        $a0, %lo(gTotal)($a0)\n    /* 118 80000118 3C028001 */  lui        $v0, %hi(gCount)\n    /* 11C 8000011C 90421008 */  lbu        $v0, %lo(gCount)($v0)\n    /* 120 80000120 3C058001 */  lui        $a1, %hi(gFar)\n    /* 124 80000124 8CA51040 */  lw         $a1, %lo(gFar)($a1)\n";
    const SOURCE: &str = "typedef struct { s32 sum; u8 flag; } Rec;\ntypedef struct { s16 *items; } ItemsRef;\nextern u16 gTotal;\nextern ItemsRef gItems; /* boxed */\nextern u8 gCount;\nextern s32 gFar;\n\nvoid f(Rec *rec) {\n    s32 i;\n\n    for (i = 0; i < gCount; i++) {\n        rec->sum += gItems.items[i];\n    }\n    if (rec->sum > gTotal) {\n        rec->flag = 1;\n    }\n    for (i = 0; i < gCount; i++) {\n        g(i, gFar);\n    }\n}\n";

    fn kids(source: &str, asm: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"), &[], &cs(asm)).into_iter().map(|(_, t)| st(&t)).collect()
    }

    #[test]
    fn neighbours_become_the_members_of_one_record() {
        let k = kids(SOURCE, ASM);
        assert_eq!(k.len(), 1, "{k:?}");
        assert!(
            k[0].contains("typedef struct { s16 *items; } ItemsRef;\ntypedef struct {\n    u16 unk0;\n    u8 pad2[0x2];\n    s16 *unk4;\n    u8 unk8;\n} Record_gTotal;\nextern Record_gTotal gTotal;\nextern s32 gFar;\n"),
            "{}",
            k[0]
        );
        assert!(k[0].contains("i < gTotal.unk8; i++) {\n        rec->sum += gTotal.unk4[i];") && k[0].contains("if (rec->sum > gTotal.unk0)") && k[0].contains("g(i, gFar);"), "{}", k[0]);
        assert!(!k[0].contains("gCount") && !k[0].contains("gItems"), "{}", k[0]);
    }

    #[test]
    fn a_struct_global_and_the_pointer_after_it_are_one_record() {
        let source = "typedef struct { s32 x; s32 y; s32 z; } Vec3i;\nextern Vec3i D_80012000;\nextern void *D_8001200C;\nextern Vec3i D_80010000;\n\nvoid f(u8 *buf) {\n    D_8001200C = buf + 0x68;\n    D_80012000 = D_80010000;\n}\n";
        let asm = "lui $v0, %hi(D_8001200C)\nsw $a1, %lo(D_8001200C)($v0)\nlui $v1, %hi(D_80012000)\naddiu $v1, $v1, %lo(D_80012000)\nsw $t0, 0x0($v1)\n";
        let k = kids(source, asm);
        assert!(k.iter().any(|c| c.contains("    Vec3i unk0;\n    void *unkC;\n} Record_D_80012000;") && c.contains("D_80012000.unkC = buf + 0x68;") && c.contains("D_80012000.unk0 = D_80010000;")), "{k:?}");
    }

    #[test]
    fn a_queue_passed_by_address_takes_the_head_beside_it() {
        // gHead 0x80012004, gLock 0x8001200C
        let asm = "/* 1 80000000 3C108001 */  lui        $s0, %hi(gHead)\n/* 2 80000004 8E102004 */  lw         $s0, %lo(gHead)($s0)\n/* 3 80000008 3C048001 */  lui        $a0, %hi(gLock)\n/* 4 8000000C 2484200C */  addiu      $a0, $a0, %lo(gLock)\n";
        let source = "typedef struct { u8 pad[0x18]; } Queue;\nextern Queue gLock;\nextern Node *gHead;\nvoid f(void) {\n    take(&gLock);\n    g(gHead);\n}\n";
        let k = kids(source, asm);
        assert_eq!(k.len(), 1, "{k:?}");
        assert!(k[0].contains("    Node *unk0;\n    u8 pad4[0x4];\n    Queue unk8;\n} Record_gHead;\nextern Record_gHead gHead;") && k[0].contains("take(&gHead.unk8);\n    g(gHead.unk0);"), "{}", k[0]);
        // the queue's address not taken
        assert!(kids(&source.replace("take(&gLock)", "take(0)"), asm).is_empty());
    }

    #[test]
    fn address_named_globals_need_no_words() {
        let source = "extern s16 D_80011002;\nextern s16 D_80011004;\nvoid f(Rec *rec) {\n    if (rec->a < D_80011004) {\n        rec->b = D_80011002;\n    }\n    g(D_80011004);\n}\n";
        let asm = "lh $v0, %lo(D_80011004)($v0)\nlh $v0, %lo(D_80011002)($v0)\nlh $v0, %lo(D_80011004)($v0)\n";
        let k = kids(source, asm);
        assert_eq!(k.len(), 1, "{k:?}");
        assert!(k[0].contains("    s16 unk0;\n    s16 unk2;\n} Record_D_80011002;\nextern Record_D_80011002 D_80011002;\nvoid f(") && k[0].contains("rec->b = D_80011002.unk0;") && k[0].contains("g(D_80011002.unk2);"), "{}", k[0]);
    }

    #[test]
    fn nothing_loaded_twice_or_no_neighbour_is_left_alone() {
        // the target loads each once
        let once: String = ASM.lines().take(6).chain(ASM.lines().skip(8)).map(|l| format!("{l}\n")).collect();
        assert!(kids(SOURCE, &once).is_empty());
        // no listing words: nothing says where the named globals lie
        assert!(kids(SOURCE, "lbu $v0, %lo(gCount)($v0)\nlbu $v0, %lo(gCount)($v0)\n").is_empty());
        // no store through a pointer
        assert!(kids(&SOURCE.replace("rec->sum += gItems.items[i];", "g(gItems.items[i]);").replace("rec->flag = 1;", "g(1);"), ASM).is_empty());
        // m2c's store through a pointer counts
        assert_eq!(kids(&SOURCE.replace("rec->sum += gItems.items[i];", "M2C_FIELD(rec, s32 *, 0) += gItems.items[i];").replace("rec->flag = 1;", "g(1);"), ASM).len(), 1);
        // one global alone
        assert!(kids(&SOURCE.replace("extern u16 gTotal;\n", "extern u16 gTotal[];\n").replace("extern ItemsRef gItems; /* boxed */\n", "extern ItemsRef gItems[];\n"), ASM).is_empty());
    }

    #[test]
    fn globals_reached_off_a_base_register_are_its_members() {
        // gCamera 0x80012000 (double), D_80012010 (double), D_80012090 (int); nothing loaded twice, no store through a pointer
        let asm = "    /* 100 80000100 3C028001 */  lui        $v0, %hi(gCamera)\n    /* 104 80000104 24432000 */  addiu      $v1, $v0, %lo(gCamera)\n    /* 108 80000108 D4620010 */  ldc1       $fv1, 0x10($v1)\n    /* 10C 8000010C 8C640090 */  lw         $a0, 0x90($v1)\n    /* 110 80000110 D4402000 */  ldc1       $fv0, %lo(gCamera)($v0)\n";
        let source = "extern double D_80012010;\nextern int D_80012090;\nextern double gCamera;\nvoid f(void) {\n    if (D_80012090 != 0 && gCamera < D_80012010) {\n        g();\n    }\n}\n";
        let k = kids(source, asm);
        assert_eq!(k.len(), 1, "{k:?}");
        assert!(k[0].contains("typedef struct {\n    double unk0;\n    u8 pad8[0x8];\n    double unk10;\n    u8 pad18[0x78];\n    int unk90;\n} Record_gCamera;\nextern Record_gCamera gCamera;\nvoid f(") && k[0].contains("if (gCamera.unk90 != 0 && gCamera.unk0 < gCamera.unk10)"), "{}", k[0]);
        // the register no longer holds the base
        assert!(kids(source, &asm.replace("ldc1       $fv1, 0x10($v1)", "addu       $v1, $v1, $a0")).is_empty());
    }

    #[test]
    fn a_formed_address_takes_every_scalar_around_it_and_the_helpers_uses() {
        // gA 0x80012000, gB 0x80012029 (byte), gC 0x8001202C
        let asm = "    /* 1 80000000 3C118001 */  lui        $s1, %hi(gA)\n    /* 2 80000004 26312000 */  addiu      $s1, $s1, %lo(gA)\n    /* 3 80000008 96220000 */  lhu        $v0, 0x0($s1)\n    /* 4 8000000C 3C038001 */  lui        $v1, %hi(gB)\n    /* 5 80000010 80632029 */  lb         $v1, %lo(gB)($v1)\n    /* 6 80000014 3C048001 */  lui        $a0, %hi(gC)\n    /* 7 80000018 9084202C */  lbu        $a0, %lo(gC)($a0)\n";
        let source = "extern u16 gA;\nextern s8 gB;\nextern u8 gC;\nstatic inline void h(void) {\n    g(gC);\n}\nvoid f(void) {\n    h();\n    g(gA);\n    g(gB);\n    g(gA);\n}\n";
        let k = kids(source, asm);
        assert_eq!(k.len(), 1, "{k:?}");
        assert!(k[0].contains("    u16 unk0;\n    u8 pad2[0x27];\n    s8 unk29;\n    u8 pad2A[0x2];\n    u8 unk2C;\n} Record_gA;\nextern Record_gA gA;\nstatic inline void h(void) {\n    g(gA.unk2C);"), "{}", k[0]);
        // no address formed: they are apart
        assert!(kids(source, &asm.replace("0x0($s1)", "%lo(gA)($s1)")).is_empty());
    }

    #[test]
    fn a_hidden_or_shared_global_is_not_a_member() {
        // a local of the name
        assert!(kids(&SOURCE.replace("    s32 i;\n", "    s32 i;\n    s32 gTotal;\n").replace("gItems.items[i]", "i"), ASM).is_empty());
        // the box used whole
        let whole = SOURCE.replace("g(i, gFar);", "g(i, gFar, &gItems);");
        let k = kids(&whole, ASM);
        assert!(k.is_empty() || !k[0].contains("unk4"), "{k:?}");
        // another function of the file reads it
        assert!(kids(&format!("{SOURCE}\ns32 h(void) {{\n    return gCount;\n}}\n").replace("gItems.items[i]", "i").replace("rec->sum > gTotal", "rec->sum > 0"), ASM).is_empty());
        // the header declares it
        let named = variants(&cs(SOURCE), &cs("f"), &cs("extern u8 gCount;\n"), &cs(ASM));
        assert!(named.is_empty() || !st(&named[0].1).contains("unk8"));
    }
}
