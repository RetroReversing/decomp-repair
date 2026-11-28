//! mips_tail_dispatch.py: a complete, frameless conditional tail transfer, read without guessing the C ABI.

pub struct Evidence {
    pub condition_register: String,
    pub zero_target: i128,
    pub nonzero_target: i128,
    pub advice: String,
}

/// `read(code, big_endian, vram=vram)`: `None` is the Python's `None`.
pub fn read(code: &[u8], big_endian: bool, vram: i128) -> Option<Evidence> {
    if code.len() != 24 || vram.rem_euclid(4) != 0 {
        return None;
    }
    let words: Vec<i128> = code
        .chunks(4)
        .map(|c| {
            let a = [c[0], c[1], c[2], c[3]];
            (if big_endian { u32::from_be_bytes(a) } else { u32::from_le_bytes(a) }) as i128
        })
        .collect();
    let branch = words[0];
    let register = (branch >> 21) & 31;
    if branch >> 26 != 5 || (branch >> 16) & 31 != 0 || branch & 0xffff != 3 || !(4..8).contains(&register) {
        return None;
    }
    if [1, 3, 5].iter().any(|&i| words[i] != 0) || [2, 4].iter().any(|&i| words[i] >> 26 != 2) {
        return None;
    }
    let targets: Vec<i128> = [8i128, 16].iter().map(|&o| ((vram + o + 4) & 0xf0000000) | ((words[(o / 4) as usize] & 0x3ffffff) << 2)).collect();
    if targets[0] == targets[1] || targets.iter().any(|&t| vram <= t && t < vram + 24) {
        return None;
    }
    let reg = format!("a{}", register - 4);
    Some(Evidence { advice: message(&reg), condition_register: reg, zero_target: targets[0], nonzero_target: targets[1] })
}

/// `message(evidence)` from the evidence's `condition_register`.
pub fn message(condition_register: &str) -> String {
    format!(
        "Conditional tail-dispatch review (advisory): {condition_register} selects between two direct jumps, with no link-register write or argument/result conversion. \
Incoming arguments and the downstream result pass through. Recover their types from callers and \
both callees before drafting; testing one argument register does not imply a one-argument function \
(a word can belong to a 64-bit pair). If a candidate adds jal and saves ra, check sibling-tail-call \
support before spending variants on register allocation. KMC GCC 2.7.2 only optimizes self tail \
recursion in this path. A registered newer compiler can be an explicit comparison, but is not \
evidence of the original retail compiler. No signature or profile was changed."
    )
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        // code arrives as a list of byte values; the answer is None or (register, zero_target, nonzero_target, advice).
        "mips_tail_dispatch.read" => {
            let code: Vec<u8> = items(a[0]).iter().map(|x| int(x) as u8).collect();
            Some(match read(&code, boolean(a[1]), int(a[2]) as i128) {
                None => "none".into(),
                Some(e) => tuple(&[s(&e.condition_register.chars().collect::<Vec<_>>()), e.zero_target.to_string(), e.nonzero_target.to_string(), s(&e.advice.chars().collect::<Vec<_>>())]),
            })
        }
        "mips_tail_dispatch.message" => Some(s(&message(&String::from_utf8(text(a[0]).iter().map(|&c| c as u8).collect()).unwrap()).chars().collect::<Vec<_>>())),
        _ => None,
    }
}
