//! sdk_io_repairs.py: proven uncached MMIO accesses (read from the target's `lui`/load words), locals and byte records.
//! `variants` returns `None` where the Python slices with a `-1` start (`clean.rfind(name, 0, opening)` finds nothing).
use super::csource::{blank, sub};
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, lstrip, re, rstrip, slice, span};
use super::{cs, escape, rx};
use crate::pyre::{Regex, IGNORECASE};
use std::collections::BTreeSet;

const IDENT: &str = r"[A-Za-z_]\w*";
type Text = Vec<char>;

fn strip(t: &[char]) -> &[char] {
    lstrip(rstrip(t))
}

fn width(op: u32) -> Option<u32> {
    match op {
        32 | 36 | 40 => Some(1),
        33 | 37 | 41 => Some(2),
        35 | 43 => Some(4),
        _ => None,
    }
}

/// `instructions(asm)`: the machine words of `/* addr word */`-style listing comments.
pub fn instructions(asm: &[char]) -> Vec<u32> {
    let rx = re(r"/\*\s*[0-9a-fA-F]+\s+[0-9a-fA-F]+\s+([0-9a-fA-F]{8})\s*\*/");
    rx.find_all(asm)
        .iter()
        .map(|m| {
            let h: String = slice(asm, m[2].unwrap(), m[3].unwrap()).iter().collect();
            u32::from_str_radix(&h, 16).unwrap()
        })
        .collect()
}

/// `accesses(asm)`: `(address, width, op, rt)` of each uncached access through a `lui` base.
pub fn accesses(asm: &[char]) -> Vec<(u32, u32, u32, u32)> {
    let words = instructions(asm);
    let mut out = vec![];
    for (i, &word) in words.iter().enumerate() {
        if word >> 26 != 15 {
            continue;
        }
        let register = (word >> 16) & 31;
        let base = (word & 65535) << 16;
        for &following in &words[i + 1..(i + 5).min(words.len())] {
            let (op, rs, rt) = (following >> 26, (following >> 21) & 31, (following >> 16) & 31);
            if let Some(w) = width(op) {
                if rs == register {
                    let mut offset = (following & 65535) as i64;
                    if offset >= 32768 {
                        offset -= 65536;
                    }
                    let address = ((base as i64 + offset) & 0xffffffff) as u32;
                    if (0xa0000000..0xc0000000).contains(&address) {
                        out.push((address, w, op, rt));
                    }
                }
            }
            if op <= 7 || (rt == register && !matches!(op, 40 | 41 | 43)) {
                break;
            }
        }
    }
    out
}

/// `io_target(asm)`.
pub fn io_target(asm: &[char]) -> bool {
    accesses(asm).len() >= 2
}

fn hex(h: &[char]) -> u32 {
    u32::from_str_radix(&h.iter().collect::<String>(), 16).unwrap()
}

pub fn variants(source: &[char], name: &[char], arch: Option<&[char]>, asm: &[char], header: &[char]) -> Option<Vec<(Text, Text)>> {
    if arch != Some(&cs("mips")[..]) {
        return Some(vec![]);
    }
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let mut result: Vec<(&str, Text)> = vec![];
    let acc = accesses(asm);
    let proof: BTreeSet<(u32, u32)> = acc.iter().map(|&(a, w, _, _)| (a, w)).collect();
    let mut ctx_src = header.to_vec();
    ctx_src.push('\n');
    ctx_src.extend_from_slice(slice(source, 0, part.opening));
    let context = blank(&ctx_src);
    let types = r"(?:volatile\s+(?:u32|s32|unsigned\s+int|int|u16|s16|unsigned\s+short|short|u8|s8|unsigned\s+char|char)|vu(?:8|16|32))";
    let ext = re(&format!(r"\bextern\s+({types})\s+(D_([ABab][0-9a-fA-F]{{7}}))\s*;"));
    let mut combined: Vec<(usize, usize, Text)> = vec![];
    let (char_rx, short_rx) = (re(r"char|[svu]8\b"), re(r"short|[svu]16\b"));
    let clean = &part.clean;
    for decl in finditer(&ext, &context, 0, context.len()) {
        let (typ0, symbol, encoded) = (group(&context, &decl, 1).to_vec(), group(&context, &decl, 2).to_vec(), group(&context, &decl, 3));
        let address = hex(encoded);
        let w = if char_rx.search(&typ0, 0).is_some() { 1 } else if short_rx.search(&typ0, 0).is_some() { 2 } else { 4 };
        if !proof.contains(&(address, w)) {
            continue;
        }
        let sym_e: String = escape(&symbol).iter().collect();
        let lo = {
            // `part.clean.rfind(name, 0, part.opening)`: the last occurrence of `name` ending at or before `opening`
            let end = part.opening.min(clean.len());
            (0..=end.saturating_sub(name.len())).rev().find(|&i| i + name.len() <= end && clean[i..i + name.len()] == *name)?
        };
        if re(&format!(r"\b(?:u32|s32|u16|s16|u8|s8|int|char|short|void)\s*\**\s*{sym_e}\b")).search(slice(clean, lo, part.end), 0).is_some() {
            continue;
        }
        let typ: Text = match typ0.iter().collect::<String>().as_str() {
            "vu8" => cs("volatile unsigned char"),
            "vu16" => cs("volatile unsigned short"),
            "vu32" => cs("volatile unsigned int"),
            _ => typ0.clone(),
        };
        let mut changes: Vec<(usize, usize, Text)> = vec![];
        let region = slice(clean, part.opening + 1, part.end.saturating_sub(1));
        let sym_rx = re(&format!(r"(?<![\w.>])\b{sym_e}\b"));
        for hit in finditer(&sym_rx, region, 0, region.len()) {
            let (mut start, end) = (part.opening + 1 + hit[0].unwrap(), part.opening + 1 + hit[1].unwrap());
            let before = rstrip(slice(clean, 0, start));
            let typs: String = typ.iter().collect();
            let replacement: Text;
            if before.last() == Some(&'&') {
                start = clean[..start].iter().rposition(|&c| c == '&').unwrap();
                replacement = cs(&format!("(({typs} *)0x{address:08X})"));
            } else {
                replacement = cs(&format!("(*({typs} *)0x{address:08X})"));
            }
            changes.push((start, end, replacement));
        }
        if !changes.is_empty() {
            result.push(("proven_mmio_forms", edit(source, &changes)));
            combined.extend(changes);
        }
        let numeric = rx(
            &[&cs(&format!(r"\*\s*\(\s*{}\s*\*\s*\)\s*0[xX]{address:08x}(?![\w])", escape(&typ).iter().collect::<String>()))],
            IGNORECASE,
        );
        for hit in finditer(&numeric, clean, part.opening, part.end).into_iter().take(2) {
            result.push(("proven_mmio_forms", edit(source, &[(hit[0].unwrap(), hit[1].unwrap(), symbol.clone())])));
        }
    }
    if !combined.is_empty() {
        result.insert(0, ("proven_mmio_forms", edit(source, &combined)));
    }
    let body = part.body().to_vec();
    if !proof.is_empty() {
        let declaration = re(&format!(r"\b(volatile\s+|register\s+)?(u32|s32|unsigned\s+int|int)\s+({IDENT})\s*;"));
        for decl in finditer(&declaration, clean, part.opening + 1, part.end) {
            let var = group(clean, &decl, 3).to_vec();
            let v: String = var.iter().collect();
            if re(&format!(r"(?&)\s*\b{v}\b")).search(&body, 0).is_some() {
                continue;
            }
            if declaration.find_all(&body).len() > 32 {
                break;
            }
            let assign = re(&format!(r"\b{v}\s*=\s*(IO_READ\s*\(|\*\s*\(\s*volatile\b|D_[ABab][0-9a-fA-F]{{7}}\b)"));
            if assign.search(&body, 0).is_none() {
                continue;
            }
            let has_saved = acc.iter().any(|&(_, _, op, rt)| (16..=23).contains(&rt) && matches!(op, 32 | 33 | 35 | 36 | 37));
            let words = instructions(asm);
            let stack = words.iter().any(|&w| w >> 26 == 43 && (w >> 21) & 31 == 29);
            let mut choices: Vec<&str> = vec![];
            if decl[2].is_some() {
                choices.push("");
            }
            if has_saved {
                choices.push("register ");
            }
            if stack {
                choices.push("volatile ");
            }
            let mut seen: Vec<&str> = vec![];
            for q in choices {
                if seen.contains(&q) {
                    continue;
                }
                seen.push(q);
                let mut replacement = cs(q);
                replacement.extend(group(clean, &decl, 2));
                replacement.push(' ');
                replacement.extend(&var);
                replacement.push(';');
                let (d0, d1) = span(&decl, 0);
                if replacement != slice(source, d0, d1) {
                    result.push(("io_local_storage", edit(source, &[(d0, d1, replacement)])));
                }
            }
            if result.len() >= 10 {
                break;
            }
        }
    }
    let word_ops: Vec<u32> = instructions(asm).iter().map(|w| w >> 26).collect();
    if word_ops.contains(&34) && word_ops.contains(&38) && re(r"\bvolatile\b").search(clean, 0).is_none() {
        let record_rx = re(&format!(r"\btypedef\s+struct\s*\{{([^{{}}]*)\}}\s*({IDENT})\s*;"));
        let field_rx = re(&format!(r"\b(?:u8|s8|unsigned\s+char|signed\s+char|char)\s+({IDENT})\s*;"));
        for record in finditer(&record_rx, &context, 0, context.len()) {
            let inner = group(&context, &record, 1).to_vec();
            let fields: Vec<Text> = field_rx.find_all(&inner).iter().map(|m| group(&inner, m, 1).to_vec()).collect();
            let rest = sub(&field_rx_whole(), &inner, &[]);
            let (n34, n38) = (word_ops.iter().filter(|&&o| o == 34).count(), word_ops.iter().filter(|&&o| o == 38).count());
            if !strip(&rest).is_empty() || !(4..=16).contains(&fields.len()) || fields.len() % 4 != 0 || n34.min(n38) * 4 < fields.len() {
                continue;
            }
            let rec_name: String = group(&context, &record, 2).iter().collect();
            let Some(local) = re(&format!(r"\b{rec_name}\s+({IDENT})\s*;")).search(&body, 0) else { continue };
            let local_name = group(&body, &local, 1).to_vec();
            let ln: String = escape(&local_name).iter().collect();
            let pattern: Vec<String> = fields
                .iter()
                .enumerate()
                .map(|(i, f)| format!(r"{ln}\s*\.\s*{}\s*=\s*({IDENT})\s*\[\s*{i}\s*\]\s*;", escape(f).iter().collect::<String>()))
                .collect();
            let whole = re(&pattern.join(r"\s*"));
            for hit in finditer(&whole, &body, 0, body.len()) {
                let groups: Vec<Text> = (1..=fields.len()).map(|k| group(&body, &hit, k).to_vec()).collect();
                let distinct: BTreeSet<&Text> = groups.iter().collect();
                if distinct.len() != 1 {
                    continue;
                }
                let pointer: String = groups[0].iter().collect();
                if re(&format!(r"\b(?:u8|s8|char|unsigned\s+char)\s*\*\s*{pointer}\b")).search(clean, 0).is_none() {
                    continue;
                }
                let mut repl = local_name.clone();
                repl.extend(cs(" = *("));
                repl.extend(cs(&rec_name));
                repl.extend(cs(" *)"));
                repl.extend(cs(&pointer));
                repl.push(';');
                result.push(("byte_record_copy", edit(source, &[(part.opening + 1 + hit[0].unwrap(), part.opening + 1 + hit[1].unwrap(), repl)])));
            }
        }
    }
    let mut unique: Vec<(Text, Text)> = vec![];
    for (family, text) in result {
        if text != source && !unique.iter().any(|(_, t)| *t == text) {
            unique.push((cs(family), text));
        }
    }
    unique.truncate(12);
    Some(unique)
}

fn field_rx_whole() -> Regex {
    re(&format!(r"\b(?:u8|s8|unsigned\s+char|signed\s+char|char)\s+{IDENT}\s*;"))
}

/// `hints(source, asm, rows=None)`: advice lines for an I/O-shaped target.
pub fn hints(_source: &[char], asm: &[char], rows: &[Vec<Text>]) -> Vec<Text> {
    let mut result: Vec<Text> = vec![];
    let ops: Vec<u32> = instructions(asm).iter().map(|w| w >> 26).collect();
    if ops.contains(&34) && ops.contains(&38) {
        result.push(cs("Target unaligned word copies warrant checking the original byte-aligned response record and aggregate-copy shape. Keep only evidenced fields and alignment; do not invent padding or packed attributes."));
    }
    if !io_target(asm) {
        return result;
    }
    result.push(cs("Target uncached I/O accesses support a bounded -O1 SDK hypothesis. Check original register locals, volatile accesses and byte-record alignment before broad permutation; identity still requires evidence."));
    let immediate = re(r"addiu\s+(\$\w+),\s*\$zero,\s*(-?(?:0x[0-9a-fA-F]+|\d+))\Z");
    for row in rows {
        if row.len() != 3 || row[0] == [' '] {
            continue;
        }
        let (a, b) = (immediate.match_at(&row[1], 0), immediate.match_at(&row[2], 0));
        if let (Some(a), Some(b)) = (a, b) {
            if group(&row[1], &a, 1) == group(&row[2], &b, 1) && group(&row[1], &a, 2) != group(&row[2], &b, 2) {
                let mut m = cs("I/O reference constant differs: target ");
                m.extend(group(&row[1], &a, 2));
                m.extend(cs(", candidate "));
                m.extend(group(&row[2], &b, 2));
                m.extend(cs(". Inspect the SDK revision, error codes and polling masks; no constant was replaced."));
                result.push(m);
            }
        }
        if result.len() >= 4 {
            break;
        }
    }
    let branch = re(r"b(?:eq|ne|gez|gtz|lez|ltz|\s)");
    if rows.iter().any(|r| r.len() == 3 && (r[0] == ['<'] || r[0] == ['>']) && branch.match_at(if r[1].is_empty() { &r[2] } else { &r[1] }, 0).is_some()) {
        result.push(cs("I/O control flow has an added/missing branch. Check reference recovery paths against retail before permutation; no path was removed automatically."));
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    // `asm or ''`: Python's `None` for the listing reads as empty
    let atext = |x: &str| if x == "none" { vec![] } else { text(x) };
    match name {
        "sdk_io_repairs.instructions" => Some(list(&instructions(&atext(a[0])), |w| w.to_string())),
        "sdk_io_repairs.accesses" => Some(list(&accesses(&atext(a[0])), |(x, y, z, w)| tuple(&[x.to_string(), y.to_string(), z.to_string(), w.to_string()]))),
        "sdk_io_repairs.io_target" => Some(b(io_target(&atext(a[0])))),
        "sdk_io_repairs.variants" => {
            let arch = if a[2] == "none" { None } else { Some(text(a[2])) };
            Some(variants(&text(a[0]), &text(a[1]), arch.as_deref(), &atext(a[3]), &text(a[4])).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(f), s(t)]))))
        }
        "sdk_io_repairs.hints" => {
            let rows: Vec<Vec<Text>> = if a[2] == "none" { vec![] } else { items(a[2]).iter().map(|r| items(r).iter().map(|x| text(x)).collect()).collect() };
            Some(list(&hints(&text(a[0]), &atext(a[1]), &rows), |t| s(t)))
        }
        _ => None,
    }
}
