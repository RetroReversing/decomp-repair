//! leading_parameter_repairs.py: the parameters m2c left off the front of a wrapper's signature, passed through, with the stack ones typed.
//! A Python exception (`int(text, 0)` of `08`, a missing `(` or `)`, a parameter with no name) is `Err(())`: `ni`.
use super::csource::{blank, find, strip};
use super::integer_repair_support::{edit, IDENT};
use super::m2cfix::split_top_level;
use super::pattern_repairs::{close, finditer, py_int, re, re_m, Edit};
use super::target_call_arity_repairs::instructions;
use super::wave3_m_util::{fullmatch, grp, int0};
use super::{cs, escape};
use crate::scan::py_isspace;
use std::collections::HashMap;

type Text = Vec<char>;
type R<T> = Result<T, ()>;
const FAMILY: &str = "leading_parameters";

fn tx(t: &[char]) -> String {
    t.iter().collect()
}
fn esc(t: &str) -> String {
    tx(&escape(&cs(t)))
}
fn nospace(t: &[char]) -> String {
    t.iter().filter(|&&c| !py_isspace(c)).collect()
}
fn fm(p: &str, t: &[char]) -> Option<Vec<Option<usize>>> {
    fullmatch(&[&cs(p)], 0, t)
}
fn int_zero(t: &[char]) -> R<i128> {
    int0(t)?.map(|v| v as i128).ok_or(())
}

/// `stack_types(asm)`: parameter index -> C type, from the target's loads of its incoming stack arguments (first load wins).
pub fn stack_types(asm: &[char]) -> R<Vec<(i128, &'static str)>> {
    let frame_re = re(r"addiu\s+\$sp\s*,\s*\$sp\s*,\s*-(0x[0-9a-fA-F]+|\d+)");
    let size = match frame_re.search(asm, 0) {
        Some(f) => int_zero(grp(asm, &f, 1).unwrap())?,
        None => 0,
    };
    let mut types: Vec<(i128, &'static str)> = vec![];
    let hit_re = re(r"\b(lhu|lh|lbu|lb|lw)\s+\$\w+\s*,\s*(0x[0-9a-fA-F]+|\d+)\(\$sp\)");
    for hit in hit_re.find_all(asm) {
        let offset = int_zero(grp(asm, &hit, 2).unwrap())? - size;
        if offset >= 0x10 {
            let kind = match tx(grp(asm, &hit, 1).unwrap()).as_str() {
                "lhu" => "u16",
                "lh" => "s16",
                "lbu" => "u8",
                "lb" => "s8",
                _ => "s32",
            };
            if !types.iter().any(|t| t.0 == offset / 4) {
                types.push((offset / 4, kind));
            }
        }
    }
    Ok(types)
}

fn ops_of(asm: &[char]) -> Vec<(String, String)> {
    instructions(asm).into_iter().map(|(op, args)| (op, nospace(&args))).collect()
}

#[allow(clippy::too_many_arguments)]
fn indirect_zero_wrapper(source: &[char], clean: &[char], name: &[char], po: usize, pc: usize, opening: usize, end: usize, asm: &[char]) -> Option<Text> {
    let ops = ops_of(asm);
    if ops.len() != 9 {
        return None;
    }
    let (high, load, frame, save, call, delay, restore, ret, finish) = (&ops[0], &ops[1], &ops[2], &ops[3], &ops[4], &ops[5], &ops[6], &ops[7], &ops[8]);
    let hc = cs(&high.1);
    let address = fm(&format!(r"(\$[vt]\d),%hi\(({IDENT})\)"), &hc)?;
    if high.0 != "lui" {
        return None;
    }
    let reg = tx(grp(&hc, &address, 1).unwrap());
    let symbol = tx(grp(&hc, &address, 2).unwrap());
    if *load != ("lw".to_string(), format!("{reg},%lo({symbol})({reg})")) || *call != ("jalr".to_string(), reg.clone()) {
        return None;
    }
    let num = r"(?:0x[\da-fA-F]+|\d+)";
    if fm(&format!(r"\$sp,\$sp,-{num}"), &cs(&frame.1)).is_none()
        || frame.0 != "addiu"
        || *finish != ("addiu".to_string(), frame.1.replace('-', ""))
        || fm(&format!(r"\$ra,{num}\(\$sp\)"), &cs(&save.1)).is_none()
        || save.0 != "sw"
        || *restore != ("lw".to_string(), save.1.clone())
        || *ret != ("jr".to_string(), "$ra".to_string())
        || ![("addu", "$a1,$zero,$zero"), ("or", "$a1,$zero,$zero"), ("move", "$a1,$zero")].iter().any(|(o, a)| delay.0 == *o && delay.1 == *a)
    {
        return None;
    }
    let inner = &clean[opening + 1..end - 1];
    let bp = format!(r"\s*(?P<call>{IDENT})\s*\(\s*(?P<zero>0)\s*\)\s*;\s*");
    let bre = re(&bp);
    let body = fm(&bp, inner)?;
    let callname = grp(inner, &body, bre.names["call"]).unwrap();
    if callname == name {
        return None;
    }
    let callback = esc(&tx(callname));
    let dre = re_m(&format!(r"^[ \t]*extern\s+{IDENT}\s*\(\s*\*\s*{callback}\s*\)\s*\(\s*(?P<type>{IDENT})\s*\)\s*;"));
    let decls = finditer(&dre, &clean[..po], 0, po);
    let gt = dre.names["type"];
    if decls.len() != 1 || tx(grp(clean, &decls[0], gt).unwrap()) == "void" {
        return None;
    }
    if re_m(&format!(r"^\s*#\s*define\s+(?:{callback}|arg0|s32)\b")).search(clean, 0).is_some() {
        return None;
    }
    let proto = decls[0][2 * gt].unwrap();
    let literal = opening + 1 + body[2 * bre.names["zero"]].unwrap();
    let e: Vec<Edit> = vec![(po + 1, pc - 1, cs("s32 arg0")), (proto, proto, cs("s32, ")), (literal, literal, cs("arg0, "))];
    Some(edit(source, &e))
}

fn swaps_trailing_arguments(asm: &[char]) -> bool {
    let ops = ops_of(asm);
    if ops.len() != 9 || ops[4].0 != "jal" {
        return false;
    }
    let (frame, save, restore, ret, finish) = (&ops[0], &ops[1], &ops[6], &ops[7], &ops[8]);
    let num = r"(?:0x[\da-fA-F]+|\d+)";
    if frame.0 != "addiu"
        || fm(&format!(r"\$sp,\$sp,-{num}"), &cs(&frame.1)).is_none()
        || *finish != ("addiu".to_string(), frame.1.replace('-', ""))
        || save.0 != "sw"
        || fm(&format!(r"\$ra,{num}\(\$sp\)"), &cs(&save.1)).is_none()
        || *restore != ("lw".to_string(), save.1.clone())
        || *ret != ("jr".to_string(), "$ra".to_string())
    {
        return false;
    }
    let mut prov: HashMap<String, String> = HashMap::new();
    prov.insert("$a1".into(), "$a1".into());
    prov.insert("$a2".into(), "$a2".into());
    let mre = re(r"(\$(?:a[12]|v[01]|t[0-9])),(\$\w+)(,\$zero)?");
    for (op, args) in [&ops[2], &ops[3], &ops[5]] {
        let a = cs(args);
        let Some(m) = fullmatch(&[&cs(r"(\$(?:a[12]|v[01]|t[0-9])),(\$\w+)(,\$zero)?")], 0, &a) else { return false };
        let _ = &mre;
        let (d, s) = (tx(grp(&a, &m, 1).unwrap()), tx(grp(&a, &m, 2).unwrap()));
        let zero = grp(&a, &m, 3).is_some();
        let Some(origin) = prov.get(&s).cloned() else { return false };
        if !matches!((op.as_str(), zero), ("move", false) | ("addu", true) | ("or", true)) {
            return false;
        }
        prov.insert(d, origin);
    }
    prov["$a1"] == "$a2" && prov["$a2"] == "$a1"
}

#[allow(clippy::too_many_arguments)]
fn reordered_wrapper(source: &[char], clean: &[char], name: &[char], po: usize, opening: usize, end: usize, names: &[String], asm: &[char]) -> Option<Text> {
    if names != ["arg1", "arg2"] || !swaps_trailing_arguments(asm) {
        return None;
    }
    let inner = &clean[opening + 1..end - 1];
    let bp = format!(r"\s*(?:return\s+)?(?P<callee>{IDENT})\s*\(\s*(?P<arg>arg2)\s*,\s*arg1\s*\)\s*;\s*");
    let bre = re(&bp);
    let body = fm(&bp, inner)?;
    let callee_t = grp(inner, &body, bre.names["callee"]).unwrap();
    if callee_t == name {
        return None;
    }
    let callee = esc(&tx(callee_t));
    let pre = re_m(&format!(r"^[ \t]*(?:extern\s+)?{IDENT}\s+{callee}\s*\(\s*(?P<first>{IDENT})\s*,\s*{IDENT}\s*\)\s*;"));
    let protos = finditer(&pre, &clean[..po], 0, po);
    if protos.len() != 1 || re_m(&format!(r"^\s*#\s*define\s+(?:{callee}|arg[012]|s32)\b")).search(clean, 0).is_some() {
        return None;
    }
    let at = protos[0][2 * pre.names["first"]].unwrap();
    let call = opening + 1 + body[2 * bre.names["arg"]].unwrap();
    let e: Vec<Edit> = vec![(po + 1, po + 1, cs("s32 arg0, ")), (at, at, cs("s32, ")), (call, call, cs("arg0, "))];
    Some(edit(source, &e))
}

fn strip_cast(arg: &[char]) -> Text {
    let r = re(r"^\(\s*s32\s*\)\s*");
    match r.search(arg, 0) {
        Some(m) => arg[m[1].unwrap()..].to_vec(),
        None => arg.to_vec(),
    }
}

fn is_keyword(word: &[char]) -> bool {
    matches!(tx(word).as_str(), "if" | "while" | "for" | "switch" | "return" | "sizeof" | "do" | "else")
}

/// The target writes none of `$a0` .. `$a<missing - 1>` and makes one call, so what the caller put there reaches it.
fn leading_registers_reach_the_call(asm: &[char], missing: usize) -> bool {
    let ops = ops_of(asm);
    let calls = ops.iter().filter(|(op, _)| op == "jal" || op == "jalr").count();
    calls == 1
        && !ops.iter().any(|(op, args)| {
            let reads_first = matches!(op.as_str(), "sb" | "sh" | "sw" | "sd" | "swl" | "swr" | "jr" | "jalr") || op.starts_with('b');
            !reads_first && (0..missing).any(|i| args.split(',').next() == Some(format!("$a{i}").as_str()))
        })
}

/// No call mentions a parameter (`f(0x808080)` in each arm of an `if`): the missing leading ones are what every call of
/// the one callee takes first, where the target hands them over untouched.
/// Whether the target reaches its first call (or its end) without writing `$a0..$a{missing-1}`, the delay slot included.
fn leaves_registers(asm: &[char], missing: usize) -> bool {
    let ops = ops_of(asm);
    let call = ops.iter().position(|(op, _)| op == "jal" || op == "jalr");
    ops.iter().take(call.map_or(ops.len(), |at| at + 2)).all(|(op, args)| {
        let reads_first = matches!(op.as_str(), "sb" | "sh" | "sw" | "sd" | "swl" | "swr" | "jr" | "jal" | "jalr") || op.starts_with('b');
        // `andi $a2, $a2, 0xFFFF` narrows the argument it was given
        let mut parts = args.split(',');
        let (into, from) = (parts.next(), parts.next());
        reads_first || op == "andi" && into == from || (0..missing).all(|i| into != Some(format!("$a{i}").as_str()))
    })
}

#[allow(clippy::too_many_arguments)]
fn passed_through_to_every_call(source: &[char], clean: &[char], name: &[char], po: usize, pc: usize, opening: usize, end: usize, names: &[String], missing: usize, asm: &[char]) -> Option<Text> {
    if !leading_registers_reach_the_call(asm, missing) {
        return None;
    }
    let body = &clean[opening..end];
    let mut callee: Option<Text> = None;
    let mut calls: Vec<(usize, bool)> = vec![];
    let passed: Vec<String> = (0..missing).map(|i| format!("arg{i}")).collect();
    for call in re(&format!(r"\b({IDENT})\s*\(")).find_all(body) {
        let word = &body[call[2].unwrap()..call[3].unwrap()];
        if is_keyword(word) {
            continue;
        }
        if callee.as_ref().is_some_and(|c| c[..] != *word) || word == name {
            return None;
        }
        callee = Some(word.to_vec());
        let paren = opening + call[1].unwrap() - 1;
        let closing = close(clean, paren, '(', ')')?;
        let inner = &clean[paren + 1..closing - 1];
        let mentions = |n: &String| re(&format!(r"\b{n}\b")).search(inner, 0).is_some();
        if names.iter().chain(&passed).any(mentions) {
            return None;
        }
        let empty = matches!(tx(&strip(inner)).as_str(), "" | "void");
        calls.push((paren + 1, empty));
    }
    let callee = tx(&callee?);
    if passed.iter().any(|n| re(&format!(r"\b{n}\b")).search(body, 0).is_some()) {
        return None;
    }
    let mut edits: Vec<Edit> = calls.iter().map(|&(at, empty)| (at, at, cs(&format!("{}{}", passed.join(", "), if empty { "" } else { ", " })))).collect();
    let signature: String = passed.iter().map(|n| format!("s32 {n}, ")).collect();
    edits.push((po + 1, po + 1, cs(&signature)));
    let prx = re_m(&format!(r"^[^\n;{{}}]*\b{}\s*\(([^()]*)\)\s*;", esc(&callee)));
    if let Some(proto) = prx.search(&clean[..po.min(pc)], 0) {
        let inner = tx(grp(clean, &proto, 1).unwrap());
        let st = inner.trim_matches(|c: char| py_isspace(c));
        if !st.is_empty() && st != "void" {
            let at = proto[2].unwrap();
            edits.push((at, at, cs(&"s32, ".repeat(missing))));
        }
    }
    edits.sort_by_key(|e| e.0);
    Some(edit(source, &edits))
}

/// `variants(source, name, asm)`.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> R<Vec<(String, Text)>> {
    let Some(span) = find(source, name) else { return Ok(vec![]) };
    let clean = blank(source);
    let Some(opening) = clean[span.0..span.1.min(clean.len())].iter().position(|&c| c == '{').map(|i| i + span.0) else { return Ok(vec![]) };
    let Some(end) = close(&clean, opening, '{', '}') else { return Ok(vec![]) };
    if end == 0 {
        return Ok(vec![]);
    }
    let Some(po) = clean[span.0..opening].iter().rposition(|&c| c == '(').map(|i| i + span.0) else { return Err(()) };
    let Some(pc) = close(&clean, po, '(', ')') else { return Err(()) };
    let params: Vec<Text> = split_top_level(&source[po + 1..pc - 1]).iter().map(|p| strip(p).to_vec()).collect();
    if (params.len() == 1 && params[0] == cs("void")) || !params.iter().any(|p| !p.is_empty()) {
        return Ok(match indirect_zero_wrapper(source, &clean, name, po, pc, opening, end, asm) {
            Some(c) => vec![(FAMILY.to_string(), c)],
            None => vec![],
        });
    }
    let Some(first) = re(r"\barg(\d+)\s*$").search(&params[0], 0) else { return Ok(vec![]) };
    let digits = py_int(&params[0][first[2].unwrap()..first[3].unwrap()], 10).ok_or(())?;
    if !(0 < digits && digits <= 3) {
        return Ok(vec![]);
    }
    let missing = digits as usize;
    let name_re = re(&format!(r"{IDENT}\s*$"));
    let mut names: Vec<String> = vec![];
    for p in &params {
        let m = name_re.search(p, 0).ok_or(())?;
        names.push(tx(strip(&p[m[0].unwrap()..m[1].unwrap()])));
    }
    if let Some(c) = reordered_wrapper(source, &clean, name, po, opening, end, &names, asm) {
        return Ok(vec![(FAMILY.to_string(), c)]);
    }
    let body = &clean[opening..end];
    let call_re = re(&format!(r"\b({IDENT})\s*\("));
    let arg_re = re(r"\b(arg\d+)\b");
    let mut found: Option<(usize, usize, Vec<Text>, Text)> = None;
    for call in call_re.find_all(body) {
        // `if (arg1 == 2)` is no call: a parameter prepended there made a comma expression of the test.
        if is_keyword(&body[call[2].unwrap()..call[3].unwrap()]) {
            continue;
        }
        let paren = opening + call[1].unwrap() - 1;
        let closing = close(&clean, paren, '(', ')');
        let args: Vec<Text> = match closing {
            Some(c) => split_top_level(&source[paren + 1..c - 1]).iter().map(|a| strip(a).to_vec()).collect(),
            None => vec![],
        };
        let good = args.len() == names.len()
            && args.iter().zip(&names).all(|(a, n)| arg_re.search(a, 0).is_some_and(|u| tx(&a[u[2].unwrap()..u[3].unwrap()]) == *n));
        if good {
            found = Some((paren, closing.unwrap(), args, body[call[2].unwrap()..call[3].unwrap()].to_vec()));
            break;
        }
    }
    let Some((paren, closing, args, callee)) = found else {
        return Ok(match passed_through_to_every_call(source, &clean, name, po, pc, opening, end, &names, missing, asm) {
            Some(c) => vec![(FAMILY.to_string(), c)],
            None => vec![],
        });
    };
    let callee = tx(&callee);
    // the added parameters arrive in `$a0..`: a target that writes one before the call passes something else there
    if !leaves_registers(asm, missing) {
        return Ok(vec![]);
    }
    let types = stack_types(asm)?;
    let mut new_params: Vec<String> = (0..missing).map(|i| format!("s32 arg{i}")).collect();
    let mut new_args: Vec<String> = (0..missing).map(|i| format!("arg{i}")).collect();
    for (k, (param, arg)) in params.iter().zip(&args).enumerate() {
        let index = (k + missing) as i128;
        let kind = types.iter().find(|t| t.0 == index).map(|t| t.1);
        let nm = &names[k];
        let mask_of = |k: &str| match k {
            "u16" => Some("0xFFFF"),
            "u8" => Some("0xFF"),
            _ => None,
        };
        if let Some(mask) = kind.and_then(mask_of) {
            if fm(&format!(r"\(?\s*{nm}\s*&\s*{mask}\s*\)?"), arg).is_some() {
                new_params.push(format!("{} {nm}", kind.unwrap()));
                new_args.push(nm.clone());
                continue;
            }
        }
        if let Some(kd) = kind {
            new_params.push(format!("{kd} {nm}"));
            new_args.push(tx(&strip_cast(arg)));
        } else {
            let mre = re(&format!(r"\(?\s*{nm}\s*&\s*(0xFFFF|0xFF)\s*\)?"));
            // narrowing the parameter changes what every other use of it reads
            let alone = re(&format!(r"\b{nm}\b")).find_all(body).len() == 1;
            if let Some(m) = fm(&format!(r"\(?\s*{nm}\s*&\s*(0xFFFF|0xFF)\s*\)?"), arg).filter(|_| alone) {
                let _ = &mre;
                let full = tx(grp(arg, &m, 1).unwrap()) == "0xFFFF";
                new_params.push(format!("{}{nm}", if full { "u16 " } else { "u8 " }));
                new_args.push(nm.clone());
            } else {
                new_params.push(tx(param));
                new_args.push(tx(&strip_cast(arg)));
            }
        }
    }
    let mut text: Text = source[..paren + 1].to_vec();
    text.extend(new_args.join(", ").chars());
    text.extend_from_slice(&source[closing - 1..end]);
    text.extend_from_slice(&source[end..]);
    let mut t2: Text = text[..po + 1].to_vec();
    t2.extend(new_params.join(", ").chars());
    t2.extend_from_slice(&text[pc - 1..]);
    let mut text = t2;
    let cut = match text.windows(name.len().max(1)).position(|w| w == name) {
        Some(i) if !name.is_empty() => i,
        _ => text.len().saturating_sub(1),
    };
    let prx = re_m(&format!(r"^([^\n;{{}}]*\b{}\s*\()([^()]*)\)\s*;", esc(&callee)));
    if let Some(proto) = prx.search(&blank(&text[..cut]), 0) {
        let inner = tx(grp(&text, &proto, 2).unwrap());
        let st = inner.trim_matches(|c: char| py_isspace(c));
        if !st.is_empty() && st != "void" {
            let at = proto[4].unwrap();
            let mut o: Text = text[..at].to_vec();
            o.extend("s32, ".repeat(missing).chars());
            o.extend_from_slice(&text[at..]);
            text = o;
        }
    }
    Ok(vec![(FAMILY.to_string(), text)])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "leading_parameter_repairs.variants" => Some(match variants(&text(a[0]), &text(a[1]), &text(a[2])) {
            Err(()) => "ni".into(),
            Ok(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ASM: &str = "addiu $sp, $sp, -0x18\nbne $a1, $v0, .L1\nsw $ra, 0x10($sp)\nli $a1, 1\n.L1:\njal g\nnop\nlw $ra, 0x10($sp)\njr $ra\naddiu $sp, $sp, 0x18\n";

    fn run(source: &str, asm: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"), &cs(asm)).unwrap().iter().map(|v| tx(&v.1)).collect()
    }

    #[test]
    fn a_condition_is_no_call_and_every_call_takes_the_parameter() {
        let source = "void g(s32);\n\nvoid f(s32 arg1) {\n    if (arg1 == 2) {\n        g(3);\n    } else {\n        g(4);\n    }\n}\n";
        let want = "void g(s32, s32);\n\nvoid f(s32 arg0, s32 arg1) {\n    if (arg1 == 2) {\n        g(arg0, 3);\n    } else {\n        g(arg0, 4);\n    }\n}\n";
        assert_eq!(run(source, ASM), [want]);
        // the target sets $a0 itself, or calls twice: nothing says the parameter reaches the call
        assert!(run(source, &ASM.replace("li $a1, 1", "li $a0, 1")).is_empty());
        assert!(run(source, &ASM.replace("jal g", "jal h\njal g")).is_empty());
        // another callee: which one takes it is not known
        assert!(run(&source.replace("g(4)", "h(4)"), ASM).is_empty());
    }

    #[test]
    fn a_target_that_writes_a0_takes_no_leading_parameter() {
        let source = "void g(s32);\n\nvoid f(s32 arg1) {\n    g(arg1);\n}\n";
        assert_eq!(run(source, ASM).len(), 1);
        assert!(run(source, &ASM.replace("jal g\nnop", "jal g\nmove $a0, $a1")).is_empty());
    }
}
