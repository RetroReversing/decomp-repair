//! Rust-only repair: a callee's prototype and a call's arguments rewritten together from what the target passes.
//!
//! - A narrow parameter (`s16`) passed a `u16` the target loads with `lhu` and hands over unextended: the source called
//!   it with no prototype, so it is declared `T f();` and the `(s16)` casts on those arguments go. Neither edit alone
//!   changes the code (two N64 functions on KMC GCC 2.7.2: 1140 -> 1090 and 4890 -> 4090).
//! - A `f32` parameter m2c did not see: `mtc1 $zero, $f12` before a call written `f(0)`, or a pool word loaded into
//!   `$f12` before a call written `f()`, gives `void f(f32);` and the literal (2380 -> 2186 and 650 -> 90).
//!
//! A JSON rule cannot say either: the prototype is outside the body, and the call has to be paired with the target's.
use super::integer_repair_support::{calls, edit, split_args, view};
use super::pattern_repairs::{re, re_m, slice, Edit};
use super::wave3_m_util::strip;
use super::{cs, escape, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "callee_shape_from_target",
    families: &["callee_shape_from_target"],
    needs: &["source", "name", "asm", "words"],
    order: 206,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "callee_shape_from_target";

/// What one `jal` of the target passes: for each argument register and `$f12`, the instruction that wrote it last.
struct Site {
    callee: String,
    last: Vec<(String, String, String)>, // (register, mnemonic, operands)
}

fn sites(asm: &str) -> Vec<Site> {
    // labels are dropped: the block falling into one is a path to the call (four calls cross-jumped into one `jal`
    // load their argument in the block above its label)
    let mut insns: Vec<(String, String)> = vec![];
    for line in asm.lines() {
        let mut text = line.trim();
        if let Some(at) = text.rfind("*/") {
            text = text[at + 2..].trim();
        }
        if text.is_empty() || text.starts_with("glabel") || text.starts_with("endlabel") || text.ends_with(':') {
            continue;
        }
        let (mnemonic, rest) = text.split_once(char::is_whitespace).unwrap_or((text, ""));
        insns.push((mnemonic.to_string(), rest.trim().to_string()));
    }
    let jumps = |m: &str| (m.starts_with('b') && m != "break") || m.starts_with('j');
    let mut out = vec![];
    for i in 0..insns.len() {
        if insns[i].0 != "jal" {
            continue;
        }
        let mut start = i;
        while start > 0 && !jumps(&insns[start - 1].0) && !(start > 1 && jumps(&insns[start - 2].0)) {
            start -= 1;
        }
        let mut last: Vec<(String, String, String)> = vec![];
        for (mnemonic, ops) in insns[start..i].iter().chain(insns.get(i + 1)) {
            let mut parts = ops.split(',').map(str::trim);
            let first = parts.next().unwrap_or("");
            // `mtc1 $zero, $f12` writes its second operand
            let reg = if mnemonic == "mtc1" { parts.next().unwrap_or("") } else { first };
            if mnemonic.starts_with('s') && matches!(mnemonic.as_str(), "sw" | "sh" | "sb" | "swc1" | "sdc1") {
                continue;
            }
            last.retain(|w| w.0 != reg);
            last.push((reg.to_string(), mnemonic.clone(), ops.clone()));
        }
        out.push(Site { callee: insns[i].1.clone(), last });
    }
    out
}

fn wrote<'a>(site: &'a Site, registers: &[&str]) -> Option<&'a (String, String, String)> {
    site.last.iter().find(|w| registers.contains(&w.0.as_str()))
}

fn literal(word: u32) -> Option<String> {
    let value = f32::from_bits(word);
    value.is_finite().then(|| format!("{value:?}f"))
}

/// The declaration line of `callee` before the function: its span, the return type as written and the parameters.
fn prototype(head: &[char], callee: &str) -> Option<((usize, usize), String, String)> {
    let c: String = escape(&cs(callee)).iter().collect();
    let pattern = format!(r"^([A-Za-z_][\w \t]*?[ \t\*]+){c}\s*\(([^()]*)\)\s*;[^\n]*");
    let m = re_m(&pattern).search(head, 0)?;
    let text = |k: usize| head[m[2 * k].unwrap()..m[2 * k + 1].unwrap()].iter().collect::<String>();
    Some(((m[0].unwrap(), m[1].unwrap()), text(1), text(2)))
}

pub fn variants(source: &[char], name: &[char], asm: &[char], words: &[(Text, i128)]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let asm: String = asm.iter().collect();
    let sites = sites(&asm);
    if sites.is_empty() {
        return vec![];
    }
    let clean = &part.clean;
    let head = slice(clean, 0, part.opening);
    let top = slice(source, 0, part.opening).iter().collect::<String>();
    // where a missing prototype goes: the start of the function's own definition
    let definition = re_m(r"^[A-Za-z_][^\n;{}]*\([^;{}]*\)\s*\{").find_all(slice(clean, 0, part.opening + 1)).last().and_then(|m| m[0]);
    let mut names: Vec<&str> = sites.iter().map(|s| s.callee.as_str()).collect();
    names.sort();
    names.dedup();
    let mut out: Vec<(Text, Text)> = vec![];
    for callee in names {
        let target: Vec<&Site> = sites.iter().filter(|s| s.callee == callee).collect();
        let found = calls(&part, &cs(callee));
        if found.is_empty() {
            continue;
        }
        // one argument span list per call, paired with the target's in order when the counts agree
        let args: Vec<Vec<(usize, usize)>> = found
            .iter()
            .map(|&(start, end)| {
                split_args(slice(clean, start, end))
                    .into_iter()
                    .map(|(a, b)| (start + a, start + b))
                    .filter(|&(a, b)| !strip(slice(clean, a, b)).is_empty())
                    .collect()
            })
            .collect();
        let paired = args.len() == target.len();
        let declared = prototype(head, callee);

        // the float nobody passed
        let mut calls_edits: Vec<Edit> = vec![];
        for (index, call) in args.iter().enumerate() {
            let site = if paired { target[index] } else { target[0] };
            let Some((_, mnemonic, ops)) = wrote(site, &["$f12", "$fa0"]) else { break };
            if wrote(site, &["$a0"]).is_some() {
                break;
            }
            if call.len() == 1 && mnemonic == "mtc1" && ops.starts_with("$zero") && strip(slice(clean, call[0].0, call[0].1)) == ['0'] {
                calls_edits.push((call[0].0, call[0].1, cs("0.0f")));
            } else if call.is_empty() && mnemonic == "lwc1" {
                let Some(symbol) = ops.split("%lo(").nth(1).and_then(|t| t.split(')').next()) else { break };
                let Some(value) = words.iter().find(|w| w.0 == cs(symbol)).and_then(|w| literal(w.1 as u32)) else { break };
                let close = found[index].1;
                calls_edits.push((close, close, cs(&value)));
            } else {
                break;
            }
        }
        if calls_edits.len() == args.len() {
            let mut edits = calls_edits;
            match &declared {
                Some((span, returns, parameters)) if matches!(parameters.trim(), "" | "void") => {
                    edits.push((span.0, span.1, cs(&format!("{returns}{callee}(f32);"))));
                }
                None => {
                    if let Some(at) = definition {
                        edits.push((at, at, cs(&format!("void {callee}(f32);\n"))));
                    }
                }
                _ => continue,
            }
            out.push((cs(FAMILY), edit(source, &edits)));
            continue;
        }

        // the narrow prototype the target ignores
        let Some((span, returns, parameters)) = declared else { continue };
        let narrow: Vec<bool> = parameters.split(',').map(|p| re(r"^\s*(?:const\s+)?[su](?:8|16)(?:\s+[A-Za-z_]\w*)?\s*$").search(&cs(p), 0).is_some()).collect();
        if !narrow.contains(&true) {
            continue;
        }
        let mut edits: Vec<Edit> = vec![];
        for (index, call) in args.iter().enumerate() {
            let site = if paired { target[index] } else { target[0] };
            for (place, &(a, b)) in call.iter().enumerate().take(4) {
                let unextended = wrote(site, &[&format!("$a{place}")]).is_some_and(|w| w.1 == "lhu" || w.1 == "lbu");
                if !unextended || !narrow.get(place).copied().unwrap_or(false) {
                    continue;
                }
                let text = slice(clean, a, b);
                if let Some(m) = re(r"^\s*(\(\s*[su](?:8|16)\s*\)\s*)").match_at(text, 0) {
                    edits.push((a + m[2].unwrap(), a + m[3].unwrap(), vec![]));
                }
            }
        }
        if edits.is_empty() || top.is_empty() {
            continue;
        }
        edits.push((span.0, span.1, cs(&format!("{returns}{callee}();"))));
        out.push((cs(FAMILY), edit(source, &edits)));
    }
    out.truncate(4);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "callee_shape_from_target.variants" => {
            let words: Vec<(Text, i128)> = items(a.get(3).copied().unwrap_or("[]"))
                .iter()
                .filter_map(|p| {
                    let kv = items(p);
                    (kv.len() == 2).then(|| kv[1].parse::<i128>().ok().map(|v| (text(kv[0]), v))).flatten()
                })
                .collect();
            Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2]), &words), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(source: &str, asm: &str, words: &[(Text, i128)]) -> Vec<String> {
        variants(&cs(source), &cs("f"), &cs(asm), words).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn an_unextended_halfword_drops_the_prototype_and_its_cast() {
        let source = "void g(s16, s16);\nextern u16 D;\n\nvoid f(s32 a) {\n    g((s16) a, (s16) D);\n}\n";
        let asm = "/* 0 */ sll $a0, $a0, 16\n/* 4 */ lui $a1, %hi(D)\n/* 8 */ sra $a0, $a0, 16\n/* C */ jal g\n/* 10 */ lhu $a1, %lo(D)($a1)\n";
        assert_eq!(run(source, asm, &[]), ["void g();\nextern u16 D;\n\nvoid f(s32 a) {\n    g((s16) a, D);\n}\n"]);
        assert!(run(source, &asm.replace("lhu", "lh"), &[]).is_empty());
    }

    #[test]
    fn a_load_above_the_calls_label_is_read() {
        let source = "void g(s16);\nextern u16 D;\n\nvoid f(void) {\n    g((s16) D);\n}\n";
        let asm = "lui $a0, %hi(D)\nlhu $a0, %lo(D)($a0)\n.L1:\njal g\nnop\n";
        assert_eq!(run(source, asm, &[]).len(), 1);
    }

    #[test]
    fn a_zero_in_f12_is_a_float_argument() {
        let source = "s32 g();\n\nvoid f(void) {\n    g(0);\n}\n";
        let got = run(source, "mtc1 $zero, $f12\njal g\nnop\n", &[]);
        assert_eq!(got, ["s32 g(f32);\n\nvoid f(void) {\n    g(0.0f);\n}\n"]);
        assert!(run(source, "move $a0, $zero\njal g\nnop\n", &[]).is_empty());
    }

    #[test]
    fn a_pool_word_in_f12_is_the_missing_literal() {
        let source = "void g(void);\n\nvoid f(void) {\n    g();\n}\n";
        let asm = "lui $at, %hi(D_1)\nlwc1 $f12, %lo(D_1)($at)\njal g\nnop\n";
        let got = run(source, asm, &[(cs("D_1"), 0x3F666666)]);
        assert_eq!(got, ["void g(f32);\n\nvoid f(void) {\n    g(0.9f);\n}\n"]);
        assert!(run(source, asm, &[]).is_empty());
    }
}
