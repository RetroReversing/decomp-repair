//! Rust-only repair: leading parameters the body never reads, taken out when the target only ever reads the first
//! argument registers, and the body's one offset retargeted to the target's.
//!
//! A saved source adapted from a look-alike keeps the look-alike's signature, `(Instance *instance, void *signal)`,
//! and reads its field through the second parameter. The target of a 9-instruction MIPS countdown (KMC GCC 2.7.2,
//! `-O2`) loads and stores `0xc($a0)` and never touches `$a1`: the first argument is the object, not an instance
//! that the function ignores. Two edits at once close it (300 -> 0), and each alone does not: with the parameter
//! dropped the body still reads `[1]` (offset 4), and a retargeted index through `$a1` is still the wrong register.
//! `skipped_register_parameter` only adds parameters, `unused_parameter_drop` only drops the search's own
//! `unused_parameter` names, and no family read the target's argument registers to say which parameters exist.
//!
//! The target's assembly decides: scan it in order (a leaf: any call declines), and the argument registers read
//! before the function writes them are its arguments. When they are exactly `$a0..$a(m-1)`, and the source declares
//! one or more parameters before its first read one, the children are: those leading parameters dropped; and, when
//! one parameter is left and the body reads it only as `((T *) p)[k]` for one `k` while the assembly addresses `$a0`
//! at one offset, the same drop with every `[k]` written at that offset's index.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re, slice, Edit};
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "unread_leading_parameter_shift",
    families: &["unread_leading_parameter_drop", "unread_leading_parameter_retarget"],
    needs: &["source", "name", "asm"],
    order: 90,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

const STORES: [&str; 14] = ["sb", "sh", "sw", "sd", "swl", "swr", "sdl", "sdr", "swc1", "swc2", "sdc1", "sdc2", "sc", "scd"];
const READS_FIRST: [&str; 10] = ["mtc1", "mtc0", "ctc1", "mult", "multu", "div", "divu", "mthi", "mtlo", "dmtc1"];
const TYPES: [(&str, i64); 9] =
    [("int", 4), ("s32", 4), ("u32", 4), ("unsigned int", 4), ("s16", 2), ("u16", 2), ("short", 2), ("u8", 1), ("s8", 1)];

fn text(s: &[char]) -> String {
    s.iter().collect()
}

fn mentions(body: &[char], name: &str) -> bool {
    !finditer(&re(&format!(r"(?<![\w.])(?<!->){name}\b")), body, 0, body.len()).is_empty()
}

fn number(t: &str) -> Option<i64> {
    let (neg, t) = match t.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, t),
    };
    let v = match t.strip_prefix("0x") {
        Some(h) => i64::from_str_radix(h, 16).ok()?,
        None => t.parse().ok()?,
    };
    Some(if neg { -v } else { v })
}

/// The argument registers (`$a0`..`$a3`) the function reads before it writes them, and the offsets it addresses
/// `$a0` with. `None` for anything with a call, which would pass the caller's arguments on.
fn arguments(asm: &str) -> Option<(Vec<usize>, Vec<i64>)> {
    let mut written = [false; 4];
    let mut live = vec![];
    let mut offsets = vec![];
    let comment = re(r"/\*.*?\*/|#.*");
    for line in asm.lines() {
        let line: Text = line.chars().collect();
        let mut stripped = line.clone();
        for m in comment.find_all(&line).iter().rev() {
            stripped.drain(m[0].unwrap()..m[1].unwrap());
        }
        let mut line = text(&stripped).trim().to_string();
        if let Some(i) = line.find(':') {
            if !line[..i].contains(char::is_whitespace) {
                line = line[i + 1..].trim().to_string();
            }
        }
        if line.is_empty() || line.starts_with('.') {
            continue;
        }
        let (mnemonic, rest) = line.split_once(char::is_whitespace).unwrap_or((&line, ""));
        if mnemonic == "jal" || mnemonic == "jalr" {
            return None;
        }
        let operands: Vec<&str> = rest.split(',').map(str::trim).collect();
        let writes_first = !STORES.contains(&mnemonic)
            && !READS_FIRST.contains(&mnemonic)
            && !mnemonic.starts_with('b')
            && !mnemonic.starts_with('j');
        for (i, operand) in operands.iter().enumerate() {
            for k in 0..4 {
                let reg = format!("$a{k}");
                if !operand.contains(&reg) {
                    continue;
                }
                let plain = *operand == reg;
                if i == 0 && writes_first && plain {
                    written[k] = true;
                } else if !written[k] && !live.contains(&k) {
                    live.push(k);
                }
            }
            if let Some(open) = operand.find("($a0)") {
                offsets.push(number(&operand[..open])?);
            }
        }
    }
    live.sort();
    offsets.sort();
    offsets.dedup();
    Some((live, offsets))
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let Some((live, offsets)) = arguments(&text(asm)) else { return vec![] };
    let n: String = escape(name).iter().collect();
    let Some(found) = finditer(&re(&format!(r"\b{n}\s*\(")), &part.clean, 0, part.opening).pop() else { return vec![] };
    let start = found[1].unwrap();
    let Some(close) = slice(&part.clean, start, part.opening).iter().rposition(|&c| c == ')') else { return vec![] };
    let list = text(slice(&part.clean, start, start + close));
    if list.contains('(') || list.contains('[') || list.contains("...") || !list.is_ascii() {
        return vec![];
    }
    let body = slice(&part.clean, part.opening, part.end);
    let declaration = re(r"^\s*(.*?[\s*])([A-Za-z_]\w*)\s*$");
    let mut parameters: Vec<(String, String)> = vec![];
    for written in list.split(',') {
        let chars: Text = written.chars().collect();
        let Some(m) = declaration.search(&chars, 0) else { return vec![] };
        parameters.push((written.trim().to_string(), text(&chars[m[4].unwrap()..m[5].unwrap()])));
    }
    let read: Vec<usize> = (0..parameters.len()).filter(|&i| mentions(body, &parameters[i].1)).collect();
    let (Some(&first), true) = (read.first(), parameters.len() <= 4) else { return vec![] };
    if first == 0 || live != (0..read.len()).collect::<Vec<_>>() {
        return vec![];
    }
    let kept: Vec<&str> = read.iter().map(|&i| parameters[i].0.as_str()).collect();
    let signature: Edit = (start, start + close, cs(&kept.join(", ")));
    let mut out = vec![("unread_leading_parameter_drop".to_string(), edit(source, std::slice::from_ref(&signature)))];
    if read.len() == 1 && offsets.len() == 1 {
        let p = &parameters[read[0]].1;
        // (index digits' span, index text, element width) of every `((T *) p)[k]`
        let mut seen: Vec<(usize, usize, String, i64)> = vec![];
        for (kind, width) in TYPES {
            let pattern = format!(r"\(\(\s*{}\s*\*\s*\)\s*{p}\)\s*\[\s*(\d+)\s*\]", kind.replace(' ', r"\s+"));
            for m in finditer(&re(&pattern), &part.clean, part.opening, part.end) {
                let (a, b) = (m[2].unwrap(), m[3].unwrap());
                seen.push((a, b, text(&part.clean[a..b]), width));
            }
        }
        let same = seen.iter().all(|s| s.2 == seen[0].2 && s.3 == seen[0].3);
        if !seen.is_empty() && same && offsets[0] >= 0 && offsets[0] % seen[0].3 == 0 {
            let index = (offsets[0] / seen[0].3).to_string();
            if index != seen[0].2 {
                let mut edits = vec![signature];
                edits.extend(seen.iter().map(|s| (s.0, s.1, cs(&index))));
                out.push(("unread_leading_parameter_retarget".to_string(), edit(source, &edits)));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "unread_leading_parameter_shift.variants" => {
            let asm = if a.len() > 2 { text_of(a[2]) } else { vec![] };
            let v = variants(&text_of(a[0]), &text_of(a[1]), &asm);
            Some(list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

fn text_of(s: &str) -> Text {
    super::fmt::text(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ASM: &str = "/* 0 */ lw $v0, 0xc($a0)\nbgtz $v0, .L1\naddiu $v0, $v0, -1\nj .L2\nmove $v0, $zero\n.L1:\nsw $v0, 0xc($a0)\naddiu $v0, $zero, 1\njr $ra\nnop\n";

    fn children(source: &str, asm: &str) -> Vec<(String, String)> {
        variants(&cs(source), &cs("f"), &cs(asm)).iter().map(|(f, t)| (f.clone(), text(t))).collect()
    }

    #[test]
    fn drops_the_unread_leading_parameter_and_retargets_the_offset() {
        let source = "s32 f(Instance* instance, void* signal) {\n    if (((int*)signal)[1] > 0) {\n        --((int*)signal)[1];\n        return 1;\n    }\n    return 0;\n}\n";
        let out = children(source, ASM);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].0, "unread_leading_parameter_drop");
        assert!(out[0].1.starts_with("s32 f(void* signal) {") && out[0].1.contains("[1] > 0"));
        assert_eq!(out[1].0, "unread_leading_parameter_retarget");
        assert_eq!(out[1].1, "s32 f(void* signal) {\n    if (((int*)signal)[3] > 0) {\n        --((int*)signal)[3];\n        return 1;\n    }\n    return 0;\n}\n");
    }

    #[test]
    fn declines_when_the_target_reads_the_second_argument_or_calls() {
        let source = "s32 f(Instance* instance, void* signal) {\n    return ((int*)signal)[1];\n}\n";
        assert!(children(source, "lw $v0, 4($a1)\njr $ra\nnop\n").is_empty());
        assert!(children(source, "jal g\nnop\nlw $v0, 0xc($a0)\njr $ra\nnop\n").is_empty());
        assert!(children("s32 f(void* signal) {\n    return ((int*)signal)[1];\n}\n", ASM).is_empty());
    }
}
