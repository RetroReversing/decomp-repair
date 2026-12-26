//! mips_handwritten.py: instruction patterns no MIPS compiler makes for C, read as proof of hand-written assembly.
use super::cs;
use super::mips::{fields, mips_branch, mips_uses, SPECIAL};

const SP: i64 = 29;
const SAVED: u64 = 0xFF << 16 | 1 << 30;

fn name(r: u32) -> String {
    if (16..=23).contains(&r) { format!("s{}", r - 16) } else if r == 30 { "s8".into() } else { format!("r{r}") }
}

fn lowest(mask: u64) -> u32 { mask.trailing_zeros() }

fn hand_registers(words: &[i64]) -> Option<String> {
    let mut first: Option<u32> = None;
    for &w in words {
        let (op, _rs, _rt, _rd, funct) = fields(w);
        if op == 0x03 || (op == SPECIAL && funct == 0x09) { return None; }
        let uses = mips_uses(w, "")?;
        let written = uses.1 & !((1u64 << 0) | (1 << 29) | (1 << 31));
        if written & 0b1100 != 0 { return None; }
        if first.is_none() && written != 0 { first = Some(lowest(written)); }
    }
    let f = first?;
    if (8..14).contains(&f) || f == 24 || f == 25 {
        let n = if f < 16 { f - 8 } else { f - 16 };
        return Some(format!("a leaf function that starts in $t{n} and never writes $v0/$v1: compilers take $v0/$v1 and the argument registers first (IDO $t6), so this is hand-written assembly"));
    }
    None
}

/// Three or more of $s0, $s1, .. saved in that order at falling addresses inside the frame the first instruction opens.
/// Measured over the 193,540 matched functions of 230 MIPS projects (GCC, IDO, SN and others): none does it, they save the
/// higher register at the higher address. The frame has to be the function's own: IDO stores `register` parameters that
/// arrive in $s registers above it (`sw $s0, 0x1C($sp); sw $s1, 0x18($sp)` with a frame of 0x18), and that is C.
fn descending_saves(words: &[i64]) -> Option<String> {
    let first = *words.first()?;
    if first >> 16 != 0x27BD || first & 0x8000 == 0 {
        return None;
    }
    let mut below = 0x10000 - (first & 0xFFFF);
    let mut saved: Vec<u32> = vec![];
    for &w in words.iter().take(40).skip(1) {
        let (op, rs, rt, _rd, _f) = fields(w);
        if (op != 0x2B && op != 0x3F) || rs != SP || !(16..=23).contains(&rt) || saved.contains(&(rt as u32)) {
            continue;
        }
        if rt as usize != 16 + saved.len() || w & 0xFFFF >= below {
            return None;
        }
        below = w & 0xFFFF;
        saved.push(rt as u32);
    }
    (saved.len() >= 3).then(|| "saves $s0, $s1, $s2 at falling addresses: compilers save the higher register at the higher address, so this is hand-written assembly".into())
}

/// Why these instruction words (a function from its entry) can't be compiled C, or None.
/// `None` is also the answer when an instruction's registers are unknown (as in Python).
pub fn reason(words: &[i64]) -> Option<String> {
    for &w in words {
        let (op, rs, rt, rd, funct) = fields(w);
        if op == 0x08 || op == 0x18 {
            let n = if op == 0x08 { "addi" } else { "daddi" };
            return Some(format!("uses {n} (integer arithmetic that traps on overflow): C's + and - don't trap, and its compilers emit addiu/addu instead"));
        }
        if op == SPECIAL && rd != 0 {
            let n = match funct { 0x20 => Some("add"), 0x22 => Some("sub"), 0x2C => Some("dadd"), 0x2E => Some("dsub"), _ => None };
            if let Some(n) = n {
                return Some(format!("uses {n} (integer arithmetic that traps on overflow): C's + and - don't trap, and its compilers emit addu/subu instead"));
            }
        }
        if op == SPECIAL && rs == rt && rt == rd && rd != 0 {
            let n = match funct { 0x26 => Some("xor"), 0x23 => Some("subu"), 0x2F => Some("dsubu"), 0x22 => Some("sub"), _ => None };
            if let Some(n) = n {
                return Some(format!("clears a register with {n} of itself: compilers load zero from $zero, so this is hand-written assembly"));
            }
        }
        if op == 0x01 && rs == 0 && rt == 0x10 {
            return Some("uses bltzal $zero to capture $ra (PC-relative addressing): compilers don't emit this, so this is hand-written assembly".into());
        }
        if op == 0x01 && rs == 0 && rt == 0x11 && (w & 0xFFFF) != 1 {
            return Some("uses PC-relative bal (bgezal $zero) calls: compiled C calls with jal/jalr, so this is hand-written assembly".into());
        }
        if (op == 0x09 || op == 0x19) && rs == SP && rt == SP && (w & 0x8000) != 0 && (w & 7) != 0 {
            let frame = 0x10000 - (w & 0xFFFF);
            return Some(format!("adjusts $sp by -0x{frame:x} (not 8-byte aligned): MIPS ABIs keep $sp 8-byte aligned, so this is hand-written assembly"));
        }
    }
    let mut saved: u64 = 0;
    for &w in words {
        let (op, rs, rt, _rd, _f) = fields(w);
        let uses = mips_uses(w, "")?;
        if (op == 0x2B || op == 0x3F || op == 0x1F) && rs == SP && (16..=23).contains(&rt) || (op == 0x2B || op == 0x3F || op == 0x1F) && rs == SP && rt == 30 {
            saved |= 1 << rt;
        }
        let written = uses.1 & SAVED;
        if written & !saved != 0 {
            let n = name(lowest(written & !saved));
            return Some(format!("writes {n} before saving it: compiled code keeps callee-saved registers for its caller and saves one before its first write"));
        }
        if mips_branch(w) { break; }
    }
    descending_saves(words).or_else(|| hand_registers(words))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "mips_handwritten.reason" => {
            let words: Vec<i64> = items(a[0]).iter().map(|x| x.parse().unwrap()).collect();
            Some(opt(reason(&words), |r| s(&cs(&r))))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RETURN: [i64; 2] = [0x03E00008, 0];

    fn function(frame: i64, saves: &[(i64, i64)]) -> Vec<i64> {
        let mut words = vec![0x27BD0000 | (0x10000 - frame)];
        words.extend(saves.iter().map(|(r, at)| 0xAFA00000 | r << 16 | at));
        words.push(0x00801025); // or $v0, $a0, $zero
        words.extend(RETURN);
        words
    }

    #[test]
    fn saves_at_falling_addresses_are_hand_written() {
        let found = reason(&function(0x18, &[(16, 0x14), (17, 0x10), (18, 0xC)]));
        assert!(found.is_some_and(|r| r.contains("falling addresses")));
    }

    #[test]
    fn a_compilers_saves_and_parameters_homed_above_the_frame_are_not() {
        assert_eq!(reason(&function(0x18, &[(16, 0xC), (17, 0x10), (18, 0x14)])), None);
        assert_eq!(reason(&function(0x18, &[(18, 0x14), (17, 0x10), (16, 0xC)])), None);
        // IDO's `register` parameters, stored in the caller's frame
        assert_eq!(reason(&function(0x18, &[(16, 0x20), (17, 0x1C), (18, 0x18)])), None);
        // two are too few to tell
        assert_eq!(reason(&function(0x18, &[(16, 0x14), (17, 0x10)])), None);
    }
}
