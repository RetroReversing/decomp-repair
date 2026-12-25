//! stack_buffer_frame_fit.py: the stack buffer a call fills, sized to the frame the target reserves (`room(asm)`,
//! `variants(source, name, asm)`). Complete; `ni` where Python's `int(x, 0)` raises (a decimal with a leading zero).
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re, re_m, span};
use super::stack_gap_padding::{argument_area, prologue};
use super::wave21a_util::*;
use super::wave3_m_util::int0;
use super::cs;

const FAMILY: &str = "stack_buffer_frame_fit";
const NUMBER: &str = r"(0x[0-9a-fA-F]+|\d+)";

fn num(t: &[char]) -> Option<i128> {
    int0(t).ok()?.map(|v| v as i128)
}

fn unit_of(t: &[char]) -> i128 {
    let s: String = t.iter().collect();
    match s.as_str() {
        "char" | "u8" | "s8" | "unsigned char" => 1,
        "s16" | "u16" => 2,
        _ => 4,
    }
}

/// `room(asm)`: `Ok(Some((lowest saved offset, argument area)))`, `Ok(None)` for Python's `None`, `Err` where Python raises.
pub fn room(asm: &[char]) -> Result<Option<(i128, i128)>, ()> {
    let save = re(&format!(r"\b(?:sw|sd|swc1|sdc1)\s+\$(?:s[0-8]|ra|fp|f2[0-9]|f3[01])\s*,\s*{NUMBER}\(\$sp\)"));
    let pro = prologue(asm);
    let mut saves = vec![];
    for m in finditer(&save, &pro, 0, pro.len()) {
        saves.push(num(group(&pro, &m, 1)).ok_or(())?);
    }
    let Some(&low) = saves.iter().min() else { return Ok(None) };
    let taken = re(&format!(r"\baddiu\s+\$(?!sp\b)\w+\s*,\s*\$sp\s*,\s*{NUMBER}"));
    let mut objects = vec![];
    for m in finditer(&taken, asm, 0, asm.len()) {
        let at = num(group(asm, &m, 1)).ok_or(())?;
        if 16 <= at && at < low {
            objects.push(at);
        }
    }
    let floor = objects.into_iter().min().unwrap_or(low);
    Ok(Some((low, argument_area(asm, floor).ok_or(())?)))
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Result<Vec<(&'static str, Text)>, Bail> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    if asm.is_empty() {
        return Ok(vec![]);
    }
    let Some((low, area)) = room(asm).map_err(|_| Bail)? else { return Ok(vec![]) };
    let body = &part.clean[part.opening..part.end];
    let array = re_m(r"^([ \t]*)((?:unsigned\s+)?(?:char|u8|s8|s16|u16|s32|u32|f32|int))\s+([A-Za-z_]\w*)\[(0x[0-9A-Fa-f]+|\d+)\]\s*;");
    let arrays = finditer(&array, &part.clean, part.opening, part.end);
    let mut passed = vec![];
    for a in &arrays {
        let n = esc(group(&part.clean, a, 3));
        if re(&format!(r"[(,]\s*{n}\s*[,)]")).search(body, 0).is_some() {
            passed.push(a);
        }
    }
    if passed.len() != 1 || arrays.len() != 1 {
        return Ok(vec![]);
    }
    let buf = passed[0];
    let scalar = re_m(r"^[ \t]*(?:volatile\s+)?(s32|u32|int|f32|s16|u16|s8|u8|char)\s+sp[0-9A-Fa-f]+\s*;");
    let scalars: i128 = finditer(&scalar, &part.clean, part.opening, part.end).len() as i128 * 4;
    let unit = unit_of(group(&part.clean, buf, 2));
    let n_text = group(&part.clean, buf, 4);
    let n_value = num(n_text).ok_or(Bail)?;
    let (ns, ne) = span(buf, 4);
    let mut out: Vec<(&'static str, Text)> = vec![];
    // A buffer a rewrite has named (`char buf[16]`) stands among named scalars, and a name does not say which of them
    // has a home on the stack as `spXX` does: also try one and two words of them above the buffer.
    let drafted = re(r"^sp[0-9A-Fa-f]+$").search(group(&part.clean, buf, 3), 0).is_some();
    let room_taken: Vec<i128> = if drafted { vec![scalars, 0] } else { vec![scalars, 0, 4, 8] };
    // The target reads the buffer's bytes unsigned where the draft's element is signed: the same sizes as `unsigned`.
    let kind: String = group(&part.clean, buf, 2).iter().collect();
    let unsigned = match kind.as_str() {
        "char" => Some("unsigned char"),
        "s8" => Some("u8"),
        _ => None,
    }
    .filter(|_| !drafted && byte_loads(asm, low, "lbu").is_some_and(|n| n > 0) && byte_loads(asm, low, "lb") == Some(0));
    let (ks, ke) = span(buf, 2);
    for taken in room_taken {
        let bytes = (low - area - taken).div_euclid(8) * 8;
        let count = bytes.div_euclid(unit);
        if bytes <= 0 || count == n_value {
            continue;
        }
        let hex = n_text.len() >= 2 && n_text[0] == '0' && (n_text[1] == 'x' || n_text[1] == 'X');
        let spelling = if hex { format!("0x{count:X}") } else { count.to_string() };
        let text = edit(source, &[(ns, ne, cs(&spelling))]);
        if !out.iter().any(|(_, t)| *t == text) {
            out.push((FAMILY, text));
        }
        if let Some(word) = unsigned {
            let text = edit(source, &[(ks, ke, cs(word)), (ns, ne, cs(&spelling))]);
            if !out.iter().any(|(_, t)| *t == text) {
                out.push((FAMILY, text));
            }
        }
    }
    Ok(out)
}

/// How many `op` byte loads (`lbu`, `lb`) the target makes from its own frame below the saved registers.
fn byte_loads(asm: &[char], low: i128, op: &str) -> Option<usize> {
    let load = re(&format!(r"\b{op}\s+\$\w+\s*,\s*{NUMBER}\(\$sp\)"));
    let mut count = 0;
    for m in finditer(&load, asm, 0, asm.len()) {
        let at = num(group(asm, &m, 1))?;
        if 16 <= at && at < low {
            count += 1;
        }
    }
    Some(count)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stack_buffer_frame_fit.room" => Some(match room(&text(a[0])) {
            Err(()) => "ni".to_string(),
            Ok(r) => opt(r, |(l, ar)| tuple(&[l.to_string(), ar.to_string()])),
        }),
        "stack_buffer_frame_fit.variants" => Some(variants(&text(a[0]), &text(a[1]), &text(a[2])).map_or("ni".to_string(), |r| encode(&r))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ASM: &str = "addiu $sp, $sp, -0x40\nsw $ra, 0x3C($sp)\nsw $s0, 0x38($sp)\njal status\nnop\nsw $v0, 0x34($sp)\naddiu $a0, $sp, 0x10\njal fill\nmove $a1, $s0\nlbu $v1, 0x10($sp)\nlw $v0, 0x34($sp)\nlw $ra, 0x3C($sp)\nlw $s0, 0x38($sp)\njr $ra\naddiu $sp, $sp, 0x40\n";

    fn kids(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f"), &cs(ASM)).ok().unwrap().into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn a_named_buffer_is_sized_to_the_frame_too() {
        let src = "s32 f(u8 *p) {\n    char buf[16];\n    s32 status;\n\n    status = status_of();\n    fill(buf, p);\n    if (buf[0] != 0x20) {\n        g(p);\n    }\n    return status;\n}\n";
        let out = kids(src);
        // 0x38 - 0x10 is 40 bytes; with the word the target keeps at 0x34 above it, 32
        assert!(out.iter().any(|c| c.contains("    char buf[40];\n")), "{out:#?}");
        assert!(out.iter().any(|c| c.contains("    char buf[32];\n")), "{out:#?}");
        // the target loads its byte with lbu: the same sizes with an unsigned element
        assert!(out.iter().any(|c| c.contains("    unsigned char buf[32];\n")), "{out:#?}");
        assert_eq!(out.len(), 4, "{out:#?}");
        // already unsigned: sizes only
        let unsigned = kids(&src.replace("char buf[16]", "u8 buf[16]"));
        assert_eq!(unsigned.len(), 2, "{unsigned:#?}");
        assert!(unsigned.iter().any(|c| c.contains("    u8 buf[32];\n")), "{unsigned:#?}");
        // the size the frame has: nothing to say
        assert!(kids(&src.replace("char buf[16]", "u8 buf[32]")).iter().all(|c| c.contains("u8 buf[40]")));
    }

    #[test]
    fn a_draft_buffer_keeps_its_two_sizes_and_its_element() {
        let src = "s32 f(u8 *p) {\n    char sp10[16];\n    s32 sp34;\n\n    sp34 = status_of();\n    fill(sp10, p);\n    return sp34;\n}\n";
        let out = kids(src);
        assert_eq!(out.len(), 2, "{out:#?}");
        assert!(out[0].contains("    char sp10[32];\n") && out[1].contains("    char sp10[40];\n"), "{out:#?}");
        // a buffer no call is handed is left alone, named or not
        assert!(kids("s32 f(u8 *p) {\n    char buf[16];\n\n    buf[0] = *p;\n    return buf[0];\n}\n").is_empty());
    }
}
