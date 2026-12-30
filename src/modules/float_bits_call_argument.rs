//! float_bits_call_argument: a float passed as its IEEE bits through an `int` parameter, written as a float parameter.
//!
//! Under o32 a float argument after a non-float first argument travels in an integer register, so the target's
//! `lui $a3, 0x44C0` before a call reads as the integer 0x44C00000 to a decompiler, and a draft declares the parameter
//! `int`. The bits are the same, but the order is not: an integer constant argument is one more pseudo that sched1 puts
//! with the other integer arguments, while the target's float constant is loaded first (a 421-instruction KMC GCC 2.7.2
//! actor setup, `setSlotValueAndFlag(..., 0, 0x44C00000)` -> `(..., 0, 1536.0f)` with the prototype's last parameter
//! `float`: 5065 -> 4800, the last instruction-order row). This rewrites the prototype's parameter and the literal of
//! every call of that callee together, and only when every call passes a plausible float there: an `int` caller would
//! otherwise have its value converted.
//!
//! A call may also pass the float as a word read through an integer cast (`*(s32 *)(p + 0x40)`, a record's float member a
//! draft read as an integer): that read becomes `*(float *)(p + 0x40)`, the same four bytes. And a callee with several
//! such parameters gets them all in one child first, since one left an integer keeps the integer argument order (a
//! 57-line KMC GCC 2.7.2 -O2 -g HUD drawer with three float parameters, eleven calls: 3530 -> 0 only together).
use super::integer_repair_support::view;
use super::pattern_repairs::{finditer, group, re, re_m};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "float_bits_call_argument",
    families: &["float_bits_call_argument"],
    needs: &["source", "name", "asm"],
    order: 175,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;
const FAMILY: &str = "float_bits_call_argument";
const LIMIT: usize = 6;

/// The literal a float's bits spell, when they look like a float a program would write (a normal exponent near 1).
pub fn float_literal(bits: u32) -> Option<String> {
    let value = f32::from_bits(bits);
    if !value.is_finite() || value == 0.0 {
        return None;
    }
    let exponent = ((bits >> 23) & 0xFF) as i32 - 127;
    if !(-20..=20).contains(&exponent) {
        return None;
    }
    let text = format!("{value}");
    Some(if text.contains('.') || text.contains('e') { format!("{text}f") } else { format!("{text}.0f") })
}

/// The comma positions at depth 0 between `open` (a `(`) and its closing `)`, and that `)`.
fn arguments(t: &[char], open: usize) -> Option<(Vec<(usize, usize)>, usize)> {
    let mut depth = 0i32;
    let mut start = open + 1;
    let mut spans = vec![];
    for (i, &c) in t.iter().enumerate().skip(open) {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => {
                depth -= 1;
                if depth == 0 {
                    spans.push((start, i));
                    return Some((spans, i));
                }
            }
            ',' if depth == 1 => {
                spans.push((start, i));
                start = i + 1;
            }
            ';' => return None,
            _ => {}
        }
    }
    None
}

fn trimmed(t: &[char], (s, e): (usize, usize)) -> (usize, usize) {
    let mut s = s;
    let mut e = e;
    while s < e && t[s].is_whitespace() {
        s += 1;
    }
    while e > s && t[e - 1].is_whitespace() {
        e -= 1;
    }
    (s, e)
}

fn bits_of(t: &[char]) -> Option<u32> {
    let text: String = t.iter().collect();
    let hex = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X"))?;
    if hex.len() != 8 {
        return None;
    }
    u32::from_str_radix(hex, 16).ok()
}

/// `int`, `s32`, `u32` and their spellings, with or without a parameter name.
fn integer_parameter(t: &[char]) -> Option<(usize, usize)> {
    let kind = re(r"^\s*(?:(?:signed|unsigned)\s+int|signed|unsigned|int|s32|u32|long)\b");
    let m = kind.search(t, 0)?;
    let rest: String = t[m[1].unwrap()..].iter().collect();
    if rest.contains('*') || rest.contains('[') || rest.contains('(') {
        return None;
    }
    let (s, _) = trimmed(t, (m[0].unwrap(), m[1].unwrap()));
    Some((s, m[1].unwrap()))
}

/// A 64-bit parameter, `volatile` or not: what a draft declares when it takes the register after the float's too.
fn wide_parameter(t: &[char]) -> Option<(usize, usize)> {
    let kind = re(r"^\s*(?:(?:volatile|const)\s+)*(?:(?:(?:signed|unsigned)\s+)?long\s+long(?:\s+int)?|[su]64)\b");
    let m = kind.search(t, 0)?;
    let rest: String = t[m[1].unwrap()..].iter().collect();
    if rest.contains('*') || rest.contains('[') || rest.contains('(') {
        return None;
    }
    let (s, _) = trimmed(t, (m[0].unwrap(), m[1].unwrap()));
    Some((s, m[1].unwrap()))
}

/// Whether the target loads this float's high half into argument register `index`: `lui $a2, (0x42B40000 >> 16)` or
/// `lui $a2, 0x42B4`. A 64-bit argument would put a zero there and the bits in the next register, so only this shows
/// which of the two the call passes.
fn loads_argument(asm: &[char], index: usize, bits: u32) -> bool {
    let load = re(r"\blui\s+\$a([0-3])\s*,\s*\(?\s*(0[xX][0-9a-fA-F]+|\d+)");
    finditer(&load, asm, 0, asm.len()).iter().any(|m| {
        let register: String = group(asm, m, 1).iter().collect();
        let value: String = group(asm, m, 2).iter().collect();
        let value = match value.strip_prefix("0x").or_else(|| value.strip_prefix("0X")) {
            Some(hex) => u32::from_str_radix(hex, 16).ok(),
            None => value.parse().ok(),
        };
        register == index.to_string() && value.is_some_and(|v| v == bits || v == bits >> 16)
    })
}

/// The type's span in a word read through a cast, `*(s32 *)(p + 0x40)` or `*(int *)&v`: the same four bytes read as a
/// float once the cast says so. Only when the read is the whole argument.
fn word_read(t: &[char]) -> Option<(usize, usize)> {
    let cast = re(r"^\*\s*\(\s*((?:(?:signed|unsigned)\s+int|signed|unsigned|int|s32|u32|long))\s*\*\s*\)\s*");
    let m = cast.search(t, 0)?;
    let rest = &t[m[1].unwrap()..];
    let whole = if rest.first() == Some(&'(') {
        let mut depth = 0i32;
        let mut close = None;
        for (i, &c) in rest.iter().enumerate() {
            match c {
                '(' | '[' => depth += 1,
                ')' | ']' => {
                    depth -= 1;
                    if depth == 0 {
                        close = Some(i);
                        break;
                    }
                }
                _ => {}
            }
        }
        close == Some(rest.len() - 1)
    } else {
        re(r"^&?\s*[A-Za-z_]\w*$").search(rest, 0).is_some()
    };
    whole.then(|| (m[2].unwrap(), m[3].unwrap()))
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let call = re(r"\b([A-Za-z_]\w*)\s*\(");
    // (callee, argument index) -> the literal spans of every call in the body
    let mut seen: Vec<(String, usize)> = vec![];
    let mut singles: Vec<(String, usize, Text)> = vec![];
    let calls = finditer(&call, clean, part.opening, part.end);
    for m in &calls {
        let callee: String = group(clean, m, 1).iter().collect();
        if ["if", "while", "for", "switch", "return", "sizeof"].contains(&callee.as_str()) || callee == name.iter().collect::<String>() {
            continue;
        }
        let Some((args, _)) = arguments(clean, m[1].unwrap() - 1) else { continue };
        for (index, &span) in args.iter().enumerate() {
            let (s, e) = trimmed(clean, span);
            let Some(bits) = bits_of(&clean[s..e]) else { continue };
            if float_literal(bits).is_none() || seen.contains(&(callee.clone(), index)) {
                continue;
            }
            seen.push((callee.clone(), index));
            if let Some(child) = rewrite(source, &part, &calls, asm, &callee, &[index], args.len()) {
                singles.push((callee.clone(), index, child));
            }
        }
    }
    // Every float parameter of one callee together, first: a callee drawn at a position, a size and a depth has three,
    // and with one of them still an integer the argument setup keeps its integer order.
    let mut out: Vec<(Text, Text)> = vec![];
    let mut callees: Vec<&String> = vec![];
    for (callee, _, _) in &singles {
        if callees.contains(&callee) {
            continue;
        }
        callees.push(callee);
        let mut indices: Vec<usize> = singles.iter().filter(|x| &x.0 == callee).map(|x| x.1).collect();
        indices.sort_unstable();
        if indices.len() < 2 {
            continue;
        }
        let count = calls.iter().find(|m| &group(clean, m, 1).iter().collect::<String>() == callee)
            .and_then(|m| arguments(clean, m[1].unwrap() - 1)).map(|(args, _)| args.len());
        if let Some(child) = count.and_then(|count| rewrite(source, &part, &calls, asm, callee, &indices, count)) {
            out.push((cs(FAMILY), child));
        }
    }
    for (_, _, child) in singles {
        if out.len() < LIMIT {
            out.push((cs(FAMILY), child));
        }
    }
    out
}

/// The source with `callee`'s prototype parameters `indices` made `float`, and every call's argument there a float:
/// a literal's bits as the float literal, a word read through an integer cast as the same read through `float *`.
fn rewrite(source: &[char], part: &super::integer_repair_support::View, calls: &[Vec<Option<usize>>], asm: &[char], callee: &str,
           indices: &[usize], count: usize) -> Option<Text> {
    let clean = &part.clean;
    let prototype = re_m(&format!(r"^[^;{{}}()\n]*\b{callee}\s*\(([^;{{}}()]*)\)\s*;"));
    let protos = finditer(&prototype, clean, 0, part.opening);
    if protos.len() != 1 {
        return None;
    }
    let open = protos[0][2].unwrap() - 1;
    let (params, _) = arguments(clean, open)?;
    if params.len() != count {
        return None;
    }
    // o32 passes a float in a float register only while every argument before it is a float too: the first one, or one
    // behind another float, would arrive somewhere the callee doesn't look
    let float = |p: &(usize, usize)| re(r"^\s*(?:f32|float|f64|double)\b[^*]*$").search(&clean[p.0..p.1], 0).is_some();
    if indices.contains(&0) || float(&params[0]) {
        return None;
    }
    let mut edits: Vec<(usize, usize, String)> = vec![];
    for &index in indices {
        let (ps, pe) = params[index];
        let (ks, ke) = match integer_parameter(&clean[ps..pe]) {
            Some(found) => found,
            None => {
                // a 64-bit one passes the bits elsewhere: the target has to show them in this argument's own register,
                // which takes a float there only when the first argument is not one
                let found = wide_parameter(&clean[ps..pe])?;
                let first: String = clean[params[0].0..params[0].1].iter().collect();
                if index == 0 || index > 3 || (first.contains("f32") || first.contains("float")) && !first.contains('*') {
                    return None;
                }
                for m in calls.iter().filter(|m| group(clean, m, 1).iter().collect::<String>() == callee) {
                    let (args, _) = arguments(clean, m[1].unwrap() - 1)?;
                    if args.len() != count {
                        return None;
                    }
                    let (s, e) = trimmed(clean, args[index]);
                    if !loads_argument(asm, index, bits_of(&clean[s..e])?) {
                        return None;
                    }
                }
                found
            }
        };
        edits.push((ps + ks, ps + ke, "float".to_string()));
    }
    for m in calls {
        let name: String = group(clean, m, 1).iter().collect();
        if name != callee {
            continue;
        }
        let (args, _) = arguments(clean, m[1].unwrap() - 1)?;
        if args.len() != count {
            return None;
        }
        for &index in indices {
            let (s, e) = trimmed(clean, args[index]);
            if let Some((ts, te)) = word_read(&clean[s..e]) {
                edits.push((s + ts, s + te, "float".to_string()));
            } else {
                edits.push((s, e, float_literal(bits_of(&clean[s..e])?)?));
            }
        }
    }
    edits.sort_by_key(|e| e.0);
    let mut out = Vec::with_capacity(source.len());
    let mut cursor = 0;
    for (s, e, text) in edits {
        out.extend_from_slice(&source[cursor..s]);
        out.extend(text.chars());
        cursor = e;
    }
    out.extend_from_slice(&source[cursor..]);
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_bits_call_argument.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn float_parameter_and_literal_together() {
        let src = cs("void setSlot(int, void *, int, int);\nvoid f(void *p) {\n    setSlot(1, p, 0, 0x44C00000);\n}\n");
        let v = variants(&src, &cs("f"), &cs(""));
        assert_eq!(v.len(), 1);
        let t: String = v[0].1.iter().collect();
        assert!(t.contains("void setSlot(int, void *, int, float);"), "{t}");
        assert!(t.contains("setSlot(1, p, 0, 1536.0f);"), "{t}");
    }

    #[test]
    fn every_call_or_none() {
        let src = cs("void g(int, int);\nvoid f(int x) {\n    g(0, 0x44C00000);\n    g(0, x);\n}\n");
        assert!(variants(&src, &cs("f"), &cs("")).is_empty());
        let both = cs("void g(int, int k);\nvoid f(void) {\n    g(0, 0x44C00000);\n    g(1, 0x3F800000);\n}\n");
        let v = variants(&both, &cs("f"), &cs(""));
        assert_eq!(v.len(), 1);
        let t: String = v[0].1.iter().collect();
        assert!(t.contains("void g(int, float k);"), "{t}");
        assert!(t.contains("g(0, 1536.0f);") && t.contains("g(1, 1.0f);"), "{t}");
    }

    #[test]
    fn a_wide_parameter_needs_the_targets_load_in_that_register() {
        let src = cs("int g(void *, float, volatile unsigned long long);\nvoid f(void *p, float x) {\n    g(p, x, 0x42B40000);\n    g(p, x, 0x40800000);\n}\n");
        let asm = cs("lui        $a2, (0x42B40000 >> 16)\nlui        $a2, 0x4080\n");
        let v = variants(&src, &cs("f"), &asm);
        let t: String = v[0].1.iter().collect();
        assert!(t.contains("int g(void *, float, float);") && t.contains("g(p, x, 90.0f);") && t.contains("g(p, x, 4.0f);"), "{t}");
        assert!(variants(&src, &cs("f"), &cs("lui        $a3, 0x42B4\nlui        $a3, 0x4080\n")).is_empty());
        assert!(variants(&src, &cs("f"), &cs("lui        $a2, 0x42B4\n")).is_empty());
        let after_float = cs(&src.iter().collect::<String>().replace("g(void *, float,", "g(float, float,"));
        assert!(variants(&after_float, &cs("f"), &asm).is_empty());
    }

    #[test]
    fn the_first_argument_or_one_behind_a_float_stays_a_word() {
        assert!(variants(&cs("void g(int);\nvoid f(void) {\n    g(0x44C00000);\n}\n"), &cs("f"), &cs("")).is_empty());
        assert!(variants(&cs("void g(float, int);\nvoid f(void) {\n    g(1.0f, 0x44C00000);\n}\n"), &cs("f"), &cs("")).is_empty());
    }

    #[test]
    fn no_prototype_no_change() {
        let src = cs("void f(void) {\n    g(0, 0x44C00000);\n}\n");
        assert!(variants(&src, &cs("f"), &cs("")).is_empty());
    }

    #[test]
    fn word_reads_and_every_float_parameter_together() {
        let src = cs("void draw(int, int, int, int, int);\nvoid f(char *p, int n) {\n    draw(*(int *)(p + 0x30), *(int *)(p + 0x40), *(s32 *)(p + (n * 4) + 0x44), 0x44FA0000, n);\n    draw(n, 0x42D60000, 0x431C0000, 0x44FA0000, 0);\n}\n");
        let v = variants(&src, &cs("f"), &cs(""));
        assert_eq!(v.len(), 4);
        let t: String = v[0].1.iter().collect();
        assert!(t.contains("void draw(int, float, float, float, int);"), "{t}");
        assert!(t.contains("draw(*(int *)(p + 0x30), *(float *)(p + 0x40), *(float *)(p + (n * 4) + 0x44), 2000.0f, n);"), "{t}");
        assert!(t.contains("draw(n, 107.0f, 156.0f, 2000.0f, 0);"), "{t}");
        // then each alone, in the order the literals stand: the fourth parameter, the second, the third
        let one: String = v[2].1.iter().collect();
        assert!(one.contains("void draw(int, float, int, int, int);") && one.contains("draw(*(int *)(p + 0x30), *(float *)(p + 0x40), *(s32 *)(p") && one.contains("draw(n, 107.0f, 0x431C0000, 0x44FA0000, 0);"), "{one}");
        // a word read that is only part of the argument is an integer expression: that parameter stays
        let sum = cs("void g(int, int);\nvoid f(char *p) {\n    g(0, 0x44C00000);\n    g(0, *(int *)(p + 4) + 1);\n}\n");
        assert!(variants(&sum, &cs("f"), &cs("")).is_empty());
    }

    #[test]
    fn integers_that_are_not_floats_stay() {
        let src = cs("void g(int, int);\nvoid f(void) {\n    g(0, 0x1F000009);\n}\n");
        assert!(variants(&src, &cs("f"), &cs("")).is_empty());
    }
}
