//! Rust-only repair: values the target stores into stack slots it never reads back, written as the members of a
//! local record the function fills as it goes.
//!
//! A function that copies a loaded pointer into a local record (`loc.sel = table[i]; *out = loc.sel;`) keeps the
//! store into the record's slot even at `-O2` (the record lives in memory, and GCC 2.x does not delete a dead store
//! to an addressable local), while cse forwards the stored register to the later read, so the target shows a
//! `sw $v0, 0x10($sp)` that no `lw` ever reads. m2c drops those stores (it sees no use) and a search then pads the
//! frame with a phantom `long long` to get the frame size back, which still leaves the stores missing. On an SN 2.8.1
//! N64 function (`-G0 -mips3 -O2 -mgas -meb -mcpu=VR4300 -mhard-float -mfp64`, 169 instructions) the saved best
//! scored 270 with two `sw` rows missing; the two loads written through a two-member record scored 10, and with the
//! reused switch temporary split by phase (`normalized_phase_split`'s chain) 0.
//!
//! The family reads the target's write-only slots (a `sw` of a non-callee-saved register to `N($sp)` with no load
//! from `N($sp)`), takes that many candidate statements from the source (`x = *(T *)(...);` or `*p = *(T *)(...);`,
//! in source order) and routes each through one member: `__slot.fK = *(T *)(...); x = __slot.fK;`. Children: each
//! choice alone; with phantom `{ long long v = ...; }` frame pads removed (the record now sizes the frame); and that
//! child with `normalized_phase_split`'s chain applied, since the record's frame change moves which reused temporaries
//! collide (the steps only pay off together on the function above). Hypothesis, not read from the compiler's source:
//! the store survives because the record is a BLKmode local that flow.c does not track for dead-store deletion.
use super::integer_repair_support::view;
use super::normalized_phase_split;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "write_only_stack_record",
    families: &["write_only_stack_record"],
    needs: &["source", "name", "asm", "header"],
    order: 98,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "write_only_stack_record";
const LIMIT: usize = 12;
const MAX_SLOTS: usize = 4;

fn parse_offset(t: &str) -> Option<i64> {
    let t = t.trim();
    let (neg, t) = match t.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, t),
    };
    let v = if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        i64::from_str_radix(h, 16).ok()?
    } else if t.is_empty() {
        0
    } else {
        t.parse().ok()?
    };
    Some(if neg { -v } else { v })
}

/// Distinct `$sp` offsets the target stores a scratch register into and never loads from, lowest first.
pub fn write_only_slots(asm: &str) -> Vec<i64> {
    let mut stores = vec![];
    let mut loads = std::collections::HashSet::new();
    for line in asm.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        let mut parts = line.splitn(2, char::is_whitespace);
        let op = parts.next().unwrap_or("");
        let rest = parts.next().unwrap_or("").trim();
        let Some(open) = rest.rfind('(') else { continue };
        if !rest[open..].starts_with("($sp)") && !rest[open..].starts_with("($29)") {
            continue;
        }
        let Some(comma) = rest[..open].rfind(',') else { continue };
        let Some(off) = parse_offset(&rest[comma + 1..open]) else { continue };
        let reg = rest[..comma].trim();
        match op {
            "sw" | "sh" | "sb" | "sd" => {
                let saved = reg.starts_with("$s") || reg == "$ra" || reg == "$fp" || reg == "$31" || reg == "$30";
                if !saved {
                    stores.push(off);
                }
            }
            "lw" | "lh" | "lhu" | "lb" | "lbu" | "ld" | "lwl" | "lwr" | "lwc1" | "ldc1" => {
                loads.insert(off);
            }
            _ => {}
        }
    }
    let mut out: Vec<i64> = stores.into_iter().filter(|o| !loads.contains(o)).collect();
    out.sort();
    out.dedup();
    out
}

fn is_ident(t: &str) -> bool {
    let mut c = t.chars();
    matches!(c.next(), Some(f) if f == '_' || f.is_ascii_alphabetic()) && c.all(|x| x == '_' || x.is_ascii_alphanumeric())
}

/// A statement line `LHS = *(T *)REST;` (LHS a name or `*name`): (member type, lhs, rhs).
fn candidate(line: &str) -> Option<(String, String, String)> {
    let t = line.trim();
    if t.contains('{') || t.contains('}') || !t.ends_with(';') || t.matches(';').count() != 1 {
        return None;
    }
    let (lhs, rhs) = t[..t.len() - 1].split_once(" = ")?;
    let lhs = lhs.trim();
    let bare = lhs.strip_prefix('*').unwrap_or(lhs).trim();
    if !is_ident(bare) {
        return None;
    }
    let rhs = rhs.trim();
    let cast = rhs.strip_prefix("*(")?;
    let close = cast.find(')')?;
    let ty = cast[..close].trim();
    let ty = ty.strip_suffix('*')?.trim_end();
    if ty.is_empty() || ty.contains('(') {
        return None;
    }
    Some((ty.to_string(), lhs.to_string(), rhs.to_string()))
}

fn combos(n: usize, k: usize) -> Vec<Vec<usize>> {
    let mut out = vec![];
    let mut cur = vec![];
    fn go(start: usize, n: usize, k: usize, cur: &mut Vec<usize>, out: &mut Vec<Vec<usize>>) {
        if out.len() >= LIMIT {
            return;
        }
        if cur.len() == k {
            out.push(cur.clone());
            return;
        }
        for i in start..n {
            cur.push(i);
            go(i + 1, n, k, cur, out);
            cur.pop();
        }
    }
    go(0, n, k, &mut cur, &mut out);
    out
}

fn is_phantom(line: &str) -> bool {
    let t = line.trim();
    t.starts_with("{ long long ") && t.ends_with("; }") && t.matches(';').count() == 1
}


/// `char NAME[SIZE];` declared in the body with NAME `spHEX`: (line, name, frame offset, size).
fn stack_buffers(lines: &[&str]) -> Vec<(usize, String, i64, i64)> {
    let mut out = vec![];
    for (i, l) in lines.iter().enumerate() {
        let t: String = l.split_whitespace().collect::<Vec<_>>().join("");
        let Some(rest) = t.strip_prefix("char").or_else(|| t.strip_prefix("u8")).or_else(|| t.strip_prefix("s8")) else { continue };
        let Some(rest) = rest.strip_suffix("];") else { continue };
        let Some((nm, size)) = rest.split_once('[') else { continue };
        let Some(hex) = nm.strip_prefix("sp") else { continue };
        let (Ok(base), Some(size)) = (i64::from_str_radix(hex, 16), parse_offset(size)) else { continue };
        out.push((i, nm.to_string(), base, size));
    }
    out
}

/// A plain scalar or pointer local declaration `T NAME;`: (type, name).
fn scalar_decl(line: &str) -> Option<(String, String)> {
    let t = line.trim();
    let t = t.strip_suffix(';')?.trim_end();
    if t.contains('=') || t.contains('(') || t.contains('[') || t.contains('{') || t.contains(',') {
        return None;
    }
    let cut = t.rfind(|c: char| c.is_whitespace() || c == '*')?;
    let (ty, nm) = (t[..cut + 1].trim(), t[cut + 1..].trim());
    if ty.is_empty() || !is_ident(nm) || ty == "return" || ty.starts_with("struct") && !ty.ends_with('*') {
        return None;
    }
    if !ty.ends_with('*') && !matches!(ty, "s32" | "u32" | "int" | "f32") {
        return None;
    }
    Some((ty.to_string(), nm.to_string()))
}

fn replace_word(text: &str, word: &str, with: &str) -> String {
    let mut out = String::new();
    let b = text.as_bytes();
    let mut i = 0;
    while i < text.len() {
        if text[i..].starts_with(word) {
            let before = i == 0 || !(b[i - 1] == b'_' || b[i - 1].is_ascii_alphanumeric());
            let j = i + word.len();
            let after = j >= b.len() || !(b[j] == b'_' || b[j].is_ascii_alphanumeric());
            if before && after {
                out.push_str(with);
                i = j;
                continue;
            }
        }
        let ch = text[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// A write-only slot inside a local `spNN[]` buffer: the value a word local held was stored through the buffer
/// (`*(T *)(spNN + off) = v;` and every read of the local read from there). The record route above would add a new
/// stack object and grow the frame; this keeps the frame.
fn buffer_slot_children(lines: &[&str], slots: &[i64]) -> Vec<Vec<String>> {
    let mut out = vec![];
    for (_, buf, base, size) in stack_buffers(lines) {
        for &slot in slots {
            let off = slot - base;
            if off < 0 || off + 4 > size || off % 4 != 0 {
                continue;
            }
            for (di, l) in lines.iter().enumerate() {
                let Some((ty, var)) = scalar_decl(l) else { continue };
                let assigns: Vec<usize> = lines
                    .iter()
                    .enumerate()
                    .filter(|(_, x)| {
                        let t = x.trim_start();
                        t.starts_with(&format!("{var} = ")) && t.ends_with(';')
                    })
                    .map(|(i, _)| i)
                    .collect();
                if assigns.len() != 1 {
                    continue;
                }
                let place = format!("*({ty} *)({buf} + 0x{off:X})");
                let mut new_lines = vec![];
                for (i, x) in lines.iter().enumerate() {
                    if i == di {
                        continue;
                    }
                    new_lines.push(replace_word(x, &var, &place));
                }
                out.push(new_lines);
                if out.len() >= LIMIT {
                    return out;
                }
            }
        }
    }
    out
}

pub fn variants(source: &[char], name: &[char], asm: &[char], header: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let text: String = source.iter().collect();
    if text.contains("__slot") {
        return vec![];
    }
    let slots = write_only_slots(&asm.iter().collect::<String>());
    if slots.is_empty() || slots.len() > MAX_SLOTS {
        return vec![];
    }
    let open_b: usize = source[..part.opening + 1].iter().map(|c| c.len_utf8()).sum();
    let end_b: usize = source[..part.end].iter().map(|c| c.len_utf8()).sum();
    let (head, body, tail) = (&text[..open_b], &text[open_b..end_b], &text[end_b..]);
    let lines: Vec<&str> = body.split('\n').collect();
    let cands: Vec<(usize, (String, String, String))> =
        lines.iter().enumerate().filter_map(|(i, l)| candidate(l).map(|c| (i, c))).collect();
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    let mut push = |t: String| {
        let t = cs(&t);
        if t != source && !out.iter().any(|(_, x)| *x == t) {
            out.push((cs(FAMILY), t));
        }
    };
    for new_lines in buffer_slot_children(&lines, &slots) {
        push(format!("{head}{}{tail}", new_lines.join("\n")));
    }
    let k = slots.len().min(cands.len());
    if k == 0 {
        drop(push);
        return out;
    }
    for pick in combos(cands.len(), k) {
        let mut new_lines: Vec<String> = lines.iter().map(|l| l.to_string()).collect();
        for (m, &ci) in pick.iter().enumerate() {
            let (li, (_, lhs, rhs)) = &cands[ci];
            let indent: String = lines[*li].chars().take_while(|c| c.is_whitespace()).collect();
            new_lines[*li] = format!("{indent}__slot.f{m} = {rhs};\n{indent}{lhs} = __slot.f{m};");
        }
        // the member type is the pointee of the cast: `*(T *)x` reads a T
        let decl = format!(
            "\n    struct {{ {} }} __slot;",
            pick.iter().enumerate().map(|(m, &ci)| format!("{} f{m};", cands[ci].1 .0)).collect::<Vec<_>>().join(" ")
        );
        let plain = format!("{head}{decl}{}{tail}", new_lines.join("\n"));
        push(plain.clone());
        let stripped_lines: Vec<&String> = new_lines.iter().filter(|l| !is_phantom(l)).collect();
        let stripped = if stripped_lines.len() != new_lines.len() {
            let s = format!("{head}{decl}{}{tail}", stripped_lines.iter().map(|s| s.as_str()).collect::<Vec<_>>().join("\n"));
            push(s.clone());
            s
        } else {
            plain
        };
        if let Ok(v) = normalized_phase_split::variants(&cs(&stripped), name, header) {
            for (fam, t) in v {
                if fam == normalized_phase_split::CHAIN_FAMILY {
                    push(t.iter().collect());
                }
            }
        }
    }
    out.truncate(LIMIT * 3);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "write_only_stack_record.variants" => {
            let asm = if a.len() > 2 { text(a[2]) } else { vec![] };
            let header = if a.len() > 3 { text(a[3]) } else { vec![] };
            let v = variants(&text(a[0]), &text(a[1]), &asm, &header);
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "void f(void *a, s32 **out, char *dst) {\n    { long long phantom_wide = 0; }\n    if (k) {\n        *out = *(s32 **)((g * 4) + t);\n    } else {\n        name = *(const char **)((h * 4) + u);\n        strcpy(dst, name);\n    }\n}\n";
    const ASM: &str = "addiu $sp, $sp, -0x28\nsw $s0, 0x18($sp)\nsw $ra, 0x20($sp)\nlw $v0, 0x0($v0)\nsw $v0, 0x10($sp)\nsw $v0, 0x0($a1)\njal strcpy\nsw $a1, 0x14($sp)\nlw $ra, 0x20($sp)\nlw $s0, 0x18($sp)\n";

    #[test]
    fn finds_write_only_slots() {
        assert_eq!(write_only_slots(ASM), vec![0x10, 0x14]);
    }

    #[test]
    fn routes_loads_through_a_record_and_drops_the_phantom() {
        let v = variants(&cs(SRC), &cs("f"), &cs(ASM), &[]);
        let texts: Vec<String> = v.iter().map(|(_, t)| t.iter().collect()).collect();
        assert!(texts.iter().any(|t| t.contains("struct { s32 * f0; const char * f1; } __slot;")
            && t.contains("__slot.f0 = *(s32 **)((g * 4) + t);\n        *out = __slot.f0;")
            && t.contains("__slot.f1 = *(const char **)((h * 4) + u);\n        name = __slot.f1;")
            && !t.contains("phantom_wide")));
    }

    #[test]
    fn stores_through_the_buffer_that_holds_the_slot() {
        let src = "void f(void *a) {\n    char sp18 [ 0x48 ] ;\n    s32 * sp58 ;\n    sp58 = * ( s32 * * ) ( t + i * 4 ) ;\n    g ( 5 , sp58 ) ;\n    sprintfToBuffer ( sp18 , fmt ) ;\n}\n";
        let asm = "addiu $sp, $sp, -0x70\nsw $ra, 0x60($sp)\nlw $v1, 0x0($v0)\nsw $v1, 0x58($sp)\njal g\nsw $v1, 0x14($sp)\nlw $ra, 0x60($sp)\n";
        let v = variants(&cs(src), &cs("f"), &cs(asm), &[]);
        let texts: Vec<String> = v.iter().map(|(_, t)| t.iter().collect()).collect();
        assert!(texts.iter().any(|t| t.contains("*(s32 * *)(sp18 + 0x40) = * ( s32 * * ) ( t + i * 4 ) ;")
            && t.contains("g ( 5 , *(s32 * *)(sp18 + 0x40) ) ;")
            && !t.contains("s32 * sp58 ;")), "{texts:?}");
    }

    #[test]
    fn declines_without_write_only_slots() {
        let asm = "sw $v0, 0x10($sp)\nlw $v0, 0x10($sp)\n";
        assert!(variants(&cs(SRC), &cs("f"), &cs(asm), &[]).is_empty());
    }
}
