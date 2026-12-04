//! large_stack_drafts.py: stack arrays rebuilt after m2c loses the base of an evidenced local object.
//! Public: [`applies`]`(asm)` and [`rewrite`]`(source, name, asm, context)`. `Err(())` (answered `ni`) only where the Python
//! raises (a non-ASCII digit after `$` in `abi_register_names`, or a number `integer` rejects).
use super::integer_repair_support::{integer, view, View, IDENT, NUMBER};
use super::measured_stack_drafts::lines_of;
use super::pattern_repairs::{re, re_m, rstrip, slice};
use super::wave3_m_util::fullmatch;
use super::{cs, escape, rx};
use crate::pyre::Regex;
use crate::scan::py_isspace;

type Text = Vec<char>;
type R<T> = Result<T, ()>;

const PREFIX: &str = "__m2c_large_stack_";

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn e(t: &[char]) -> String {
    escape(t).iter().collect()
}
fn full(p: &str, t: &[char]) -> bool {
    fullmatch(&[&cs(p)], 0, t).is_some()
}
fn contains(t: &[char], s: &str) -> bool {
    super::pattern_repairs::contains(t, s)
}

/// `_shape(template, numbers=())`: each `@role` is captured once and tied to the same token later.
/// The pattern text of `shape` before it is anchored (for `match`/`search`/`finditer` uses of the compiled shape).
pub fn shape_pattern(template: &str, numbers: &[&str]) -> String {
    let text: String = template.split(|c: char| py_isspace(c)).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ");
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut seen: Vec<String> = vec![];
    let (mut i, mut lit): (usize, Vec<char>) = (0, vec![]);
    while i < chars.len() {
        if chars[i] == '@' && i + 1 < chars.len() && chars[i + 1].is_ascii_lowercase() {
            let mut j = i + 1;
            while j < chars.len() && chars[j].is_ascii_lowercase() {
                j += 1;
            }
            out.push_str(&st(&escape(&lit)));
            lit.clear();
            let key: String = chars[i + 1..j].iter().collect();
            let token = if numbers.contains(&key.as_str()) { NUMBER } else { IDENT };
            if seen.contains(&key) {
                out.push_str(&format!("(?P={key})"));
            } else {
                out.push_str(&format!("(?P<{key}>{token})"));
                seen.push(key);
            }
            i = j;
        } else {
            lit.push(chars[i]);
            i += 1;
        }
    }
    out.push_str(&st(&escape(&lit)));
    out
}

/// `_shape(template, numbers=())`: the compiled shape, anchored at the end (use with `fullmatch`).
pub fn shape(template: &str, numbers: &[&str]) -> Regex {
    rx(&[&cs("(?:"), &cs(&shape_pattern(template, numbers)), &cs(r")\Z")], 0)
}

fn copy_fields(offsets: &[i32], kinds: &[&str]) -> String {
    let mut fields = vec![];
    for (offset, field) in offsets.iter().zip(kinds) {
        let n = if *offset < 10 { offset.to_string() } else { format!("0x{:X}", offset) };
        let fetch = format!("M2C_FIELD(@src, {field} *, {n})");
        let rhs = if *field == "M2C_UNK" { format!("M2C_UNALIGNED32({fetch})") } else { format!("({field}) {fetch}") };
        fields.push(format!("M2C_FIELD(@dst, {field} *, {n}) = {rhs};"));
    }
    fields.join(" ")
}

fn blob_re() -> Regex {
    let t = format!(
        "@src = &@base; @dst = sp; if (((s32) sp | (s32) &@base) & 3) {{ do {{ {} @src += 0x10; @dst += 0x10; }} while (@src != (&@base + 0x20)); }} else {{ do {{ {} @src += 0x10; @dst += 0x10; }} while (@src != (&@base + 0x20)); }} {} if (*@flag != 3) {{ return M2C_FIELD((sp + @index), u8 *, -0x2E); }} return *(sp + @index);",
        copy_fields(&[0, 4, 8, 12], &["M2C_UNK"; 4]),
        copy_fields(&[0, 4, 8, 12], &["s32"; 4]),
        copy_fields(&[0, 4, 8, 9], &["M2C_UNK", "M2C_UNK", "s8", "s8"]),
    );
    shape(&t, &[])
}

fn matrix_re() -> Regex {
    shape(
        "@leftrow = @left; @outrow = @out; @row = 0; @localrow = sp; do { @column = 0; @cell = @localrow; @columnbytes = 0; @columns: *@cell = 0.0f; @inner = 0; @leftcell = @leftrow; @rightrow = @right; @innerloop: @product = *@leftcell * *(@columnbytes + @rightrow); @leftcell += 4; @rightrow += 0x10; @inner += 1; *@cell += @product; if (@inner < 4) { goto @innerloop; } @cell += 4; @column += 1; @columnbytes += 4; if (@column < 4) { goto @columns; } @leftrow += 0x10; @row += 1; @localrow += 0x10; } while (@row < 4); @copyrow = 0; @copybase = sp; do { @copycol = 0; @write = @outrow; @read = @copybase; @copycolumns: @value = *@read; @read += 4; @copycol += 1; *@write = @value; @write += 4; if (@copycol < 4) { goto @copycolumns; } @copybase += 0x10; @copyrow += 1; @outrow += 0x10; } while (@copyrow < 4);",
        &[],
    )
}

fn grp(re: &Regex, t: &[char], m: &[Option<usize>], name: &str) -> Text {
    let k = *re.names.get(name).unwrap();
    t[m[2 * k].unwrap()..m[2 * k + 1].unwrap()].to_vec()
}

type Memory = (Text, Text, Option<Text>, Text);

/// `MEMORY.fullmatch(line)`.
fn memory(line: &[char]) -> Option<Memory> {
    let m = fullmatch(&[&cs(&format!(r"(\w+)\s+(\$\w+),\s*({NUMBER})?\((\$\w+)\)"))], 0, line)?;
    let g = |k: usize| match (m[2 * k], m[2 * k + 1]) {
        (Some(a), Some(b)) => Some(line[a..b].to_vec()),
        _ => None,
    };
    Some((g(1).unwrap(), g(2).unwrap(), g(3), g(4).unwrap()))
}

fn int(t: &[char]) -> R<i128> {
    integer(t).ok_or(())
}

fn frame(lines: &[Text], size: i128) -> R<bool> {
    let pattern = format!(r"addiu\s+\$sp,\s*\$sp,\s*(-?{NUMBER})");
    let mut moves: Vec<Text> = vec![];
    for op in lines {
        if let Some(m) = fullmatch(&[&cs(&pattern)], 0, op) {
            moves.push(op[m[2].unwrap()..m[3].unwrap()].to_vec());
        }
    }
    if moves.len() != 2 || moves[0].first() != Some(&'-') || moves[1].first() == Some(&'-') {
        return Ok(false);
    }
    let a = int(&moves[0][1..])?;
    let b = int(&moves[1])?;
    Ok(a == b && b == size)
}

fn starts(l: &[char], p: &str) -> bool {
    l.starts_with(&cs(p))
}

/// `_transfers(lines, loads, stores, offsets)`: `(source base, destination base)`.
fn transfers(lines: &[Text], loads: &[&str], stores: &[&str], offsets: &[i128]) -> R<Option<(Text, Text)>> {
    let ops: Vec<&str> = loads.iter().chain(stores).copied().collect();
    let size = ops.len();
    for pos in 0..lines.len() {
        if !starts(&lines[pos], loads[0]) || pos + size > lines.len() {
            continue;
        }
        let insns: Vec<Option<Memory>> = lines[pos..pos + size].iter().map(|l| memory(l)).collect();
        if insns.iter().any(|i| i.is_none()) {
            continue;
        }
        let insns: Vec<Memory> = insns.into_iter().map(|i| i.unwrap()).collect();
        let n = loads.len();
        if insns.iter().map(|i| st(&i.0)).collect::<Vec<_>>() != ops {
            continue;
        }
        let regs: Vec<&Text> = insns.iter().map(|i| &i.1).collect();
        let bases: Vec<&Text> = insns.iter().map(|i| &i.3).collect();
        let uniq = |s: &[&Text]| {
            let mut v: Vec<&Text> = vec![];
            for x in s {
                if !v.contains(x) {
                    v.push(x);
                }
            }
            v.len()
        };
        if regs[..n] != regs[n..] || uniq(&bases[..n]) != 1 || uniq(&bases[n..]) != 1 {
            continue;
        }
        if !loads.iter().enumerate().all(|(i, k)| *k != "lwr" || regs[i - 1] == regs[i]) {
            continue;
        }
        if bases[0] == bases[n] || regs.iter().any(|r| bases.contains(r)) {
            continue;
        }
        let mut disps = vec![];
        for i in &insns {
            disps.push(match &i.2 {
                Some(d) => int(d)?,
                None => 0,
            });
        }
        let want: Vec<i128> = offsets.iter().chain(offsets).copied().collect();
        if disps == want {
            return Ok(Some((bases[0].clone(), bases[n].clone())));
        }
    }
    Ok(None)
}

fn blob_copy(lines: &[Text]) -> R<bool> {
    if !frame(lines, 48)? {
        return Ok(false);
    }
    let lanes = transfers(lines, &["lwl", "lwr", "lwl", "lwr", "lwl", "lwr", "lwl", "lwr"], &["swl", "swr", "swl", "swr", "swl", "swr", "swl", "swr"], &[0, 3, 4, 7, 8, 11, 12, 15])?;
    let Some(lanes) = lanes else { return Ok(false) };
    if Some(&lanes) != transfers(lines, &["lw"; 4], &["sw"; 4], &[0, 4, 8, 12])?.as_ref() {
        return Ok(false);
    }
    if Some(&lanes) != transfers(lines, &["lwl", "lwr", "lwl", "lwr", "lb", "lb"], &["swl", "swr", "swl", "swr", "sb", "sb"], &[0, 3, 4, 7, 8, 9])?.as_ref() {
        return Ok(false);
    }
    let (src, dst) = (e(&lanes.0), e(&lanes.1));
    let a = lines.iter().any(|op| full(&format!(r"(?:addu|or)\s+{dst},\s*\$sp,\s*\$zero"), op));
    let b = lines.iter().filter(|op| full(&format!(r"addiu\s+\$\w+,\s*{src},\s*(?:0x20|32)"), op)).count() == 2;
    let c = lines.iter().any(|op| full(r"lbu\s+\$\w+,\s*-(?:0x2[Ee]|46)\(\$\w+\)", op));
    Ok(a && b && c)
}

fn matrix_copy(lines: &[Text]) -> R<bool> {
    if !frame(lines, 64)? {
        return Ok(false);
    }
    let opcodes: Vec<Text> = lines.iter().map(|l| l.split(|&c| py_isspace(c)).find(|w| !w.is_empty()).unwrap().to_vec()).collect();
    let count = |o: &str| opcodes.iter().filter(|x| **x == cs(o)).count();
    let sp = lines.iter().filter(|op| full(r"(?:addu|or)\s+\$\w+,\s*\$sp,\s*\$zero", op)).count();
    let sl = lines.iter().filter(|op| full(r"slti\s+\$\w+,\s*\$\w+,\s*(?:0x)?4", op)).count();
    Ok(count("lwc1") == 4 && count("swc1") == 2 && count("mul.s") == 1 && count("add.s") == 1 && sp == 2 && sl == 5)
}

/// `applies(asm)`: invalidate old drafts only for witnessed bulk copies or matrix frames.
pub fn applies(asm: &[char]) -> R<bool> {
    if contains(asm, "lwr") && contains(asm, "swr") && blob_copy(&lines_of(asm).ok_or(())?)? {
        return Ok(true);
    }
    Ok(contains(asm, "mul.s") && contains(asm, "swc1") && matrix_copy(&lines_of(asm).ok_or(())?)?)
}

/// `_body(part)`: `(locals as ordered pairs, flattened body, end)`; duplicate locals give `({}, '', end)`.
fn body_of(part: &View) -> (Vec<(Text, Text)>, Text, usize) {
    let end = rstrip(slice(&part.clean, 0, part.end)).len() as isize - 1;
    let region = if end < 0 { &part.clean[0..0] } else { slice(&part.clean, part.opening + 1, end as usize) };
    let mut body: Text = region.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(&' ');
    let decl = re(&format!(r"(s8|u8|s16|u16|s32|u32|f32|void|M2C_UNK) (\*)?({IDENT}); "));
    let mut locals: Vec<(Text, Text)> = vec![];
    while let Some(hit) = decl.match_at(&body, 0) {
        let name = body[hit[6].unwrap()..hit[7].unwrap()].to_vec();
        if locals.iter().any(|(k, _)| *k == name) {
            return (vec![], vec![], end.max(0) as usize);
        }
        let mut ty = body[hit[2].unwrap()..hit[3].unwrap()].to_vec();
        if hit[4].is_some() {
            ty.push('*');
        }
        locals.push((name, ty));
        body = body[hit[1].unwrap()..].to_vec();
    }
    (locals, body, end.max(0) as usize)
}

fn same_map(locals: &[(Text, Text)], want: &[(Text, Text)]) -> bool {
    let mut w: Vec<(Text, Text)> = vec![];
    for (k, v) in want {
        match w.iter_mut().find(|(a, _)| a == k) {
            Some(x) => x.1 = v.clone(),
            None => w.push((k.clone(), v.clone())),
        }
    }
    w.len() == locals.len() && w.iter().all(|(k, v)| locals.iter().any(|(a, b)| a == k && b == v))
}

fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

fn blob(part: &View, name: &[char], context: &[char], locals: &[(Text, Text)], body: &[char], end: usize, lines: &[Text]) -> R<Option<Text>> {
    let rb = blob_re();
    let Some(hit) = rb.match_at(body, 0) else { return Ok(None) };
    let g = |n: &str| grp(&rb, body, &hit, n);
    let head = slice(&part.clean, 0, part.opening);
    let sig_re = re(&format!(r"\bu8\s+{}\(s8 ({IDENT})\)\s*$", e(name)));
    let Some(sig) = sig_re.search(head, 0) else { return Ok(None) };
    let index = g("index");
    let want = vec![(g("src"), cs("M2C_UNK*")), (g("dst"), cs("void*"))];
    if head[sig[2].unwrap()..sig[3].unwrap()] != index[..] || !same_map(locals, &want) || !blob_copy(lines)? {
        return Ok(None);
    }
    let (base, flag) = (g("base"), g("flag"));
    let (b, f) = (e(&base), e(&flag));
    let before = slice(&part.clean, 0, sig[0].unwrap());
    let Some(decl) = re(&format!(r"\bextern M2C_UNK {b};")).search(before, 0) else { return Ok(None) };
    let word = re(&format!(r"\b{b}\b"));
    if word.search(context, 0).is_some() || word.find_all(&part.clean).len() != 5 || re(&format!(r"\bextern u8 \*{f};")).search(before, 0).is_none() {
        return Ok(None);
    }
    let p = PREFIX;
    let sigtext = st(super::wave3_m_util::strip(&head[sig[0].unwrap()..sig[1].unwrap()]));
    let (bs, fs, is) = (st(&base), st(&flag), st(&index));
    let mid = format!(
        "extern u8 {bs}[];"
    );
    let tail = format!(
        "typedef struct {{ u8 bytes[42]; }} {p}block_t;\n{sigtext} {{\n    u8 {p}buffer[48];\n\n    *({p}block_t *){p}buffer = *({p}block_t *){bs};\n    if (*{fs} == 3) {{\n        return {p}buffer[{is}];\n    }}\n    return {p}buffer[{is} - 46];\n}}"
    );
    Ok(Some(cat(&[&part.source[..decl[0].unwrap()], &cs(&mid), &part.source[decl[1].unwrap()..sig[0].unwrap()], &cs(&tail), slice(&part.source, end + 1, part.source.len())])))
}

fn matrix(part: &View, name: &[char], locals: &[(Text, Text)], body: &[char], end: usize, lines: &[Text]) -> R<Option<Text>> {
    let rm = matrix_re();
    let Some(hit) = rm.match_at(body, 0) else { return Ok(None) };
    let g = |n: &str| grp(&rm, body, &hit, n);
    let head = slice(&part.clean, 0, part.opening);
    let sig_re = re(&format!(r"\bvoid\s+{}\(f32 \*({IDENT}), s32 ({IDENT}), f32 \*({IDENT})\)\s*$", e(name)));
    let Some(sig) = sig_re.search(head, 0) else { return Ok(None) };
    let sg = |k: usize| head[sig[2 * k].unwrap()..sig[2 * k + 1].unwrap()].to_vec();
    let (left, right, out) = (g("left"), g("right"), g("out"));
    if (sg(1), sg(2), sg(3)) != (left.clone(), right.clone(), out.clone()) || !matrix_copy(lines)? {
        return Ok(None);
    }
    let widths: [(&str, &[&str]); 3] = [
        ("f32*", &["leftrow", "outrow", "localrow", "cell", "leftcell", "copybase", "write", "read"]),
        ("f32", &["product", "value"]),
        ("s32", &["row", "column", "columnbytes", "inner", "rightrow", "copyrow", "copycol"]),
    ];
    let mut types: Vec<(Text, Text)> = vec![];
    for (width, keys) in widths {
        for k in keys {
            let key = g(k);
            match types.iter_mut().find(|(a, _)| *a == key) {
                Some(x) => x.1 = cs(width),
                None => types.push((key, cs(width))),
            }
        }
    }
    if types.len() != 17 || types.iter().any(|(k, _)| *k == left || *k == right || *k == out) || !same_map(locals, &types) {
        return Ok(None);
    }
    let p = PREFIX;
    let (l, r, o) = (st(&left), st(&right), st(&out));
    let text = format!(
        "\n    f32 (*{p}left)[4] = (f32 (*)[4]){l};\n    f32 (*{p}right)[4] = (f32 (*)[4]){r};\n    f32 (*{p}out)[4] = (f32 (*)[4]){o};\n    int {p}i, {p}j, {p}k;\n    f32 {p}result[4][4];\n\n    for ({p}i = 0; {p}i < 4; {p}i++) {{\n        for ({p}j = 0; {p}j < 4; {p}j++) {{\n            {p}result[{p}i][{p}j] = 0.0f;\n            for ({p}k = 0; {p}k < 4; {p}k++) {{\n                {p}result[{p}i][{p}j] += {p}left[{p}i][{p}k] * {p}right[{p}k][{p}j];\n            }}\n        }}\n    }}\n    for ({p}i = 0; {p}i < 4; {p}i++) {{\n        for ({p}j = 0; {p}j < 4; {p}j++) {{\n            {p}out[{p}i][{p}j] = {p}result[{p}i][{p}j];\n        }}\n    }}\n}}"
    );
    Ok(Some(cat(&[&part.source[..part.opening + 1], &cs(&text), slice(&part.source, end + 1, part.source.len())])))
}

/// `rewrite(source, name, asm, context='')`: the source rebuilt, or `None` (Python's `None`).
pub fn rewrite(source: &[char], name: &[char], asm: &[char], context: &[char]) -> R<Option<Text>> {
    let mut both = source.to_vec();
    both.push('\n');
    both.extend_from_slice(context);
    if !contains(source, " = sp;") || contains(source, PREFIX) || contains(context, PREFIX) || re_m(r"^\s*#\s*define\s+bytes\b").search(&both, 0).is_some() {
        return Ok(None);
    }
    let Some(part) = view(source, name) else { return Ok(None) };
    let (locals, body, end) = body_of(&part);
    let lines = lines_of(asm).ok_or(())?;
    if let Some(t) = blob(&part, name, context, &locals, &body, end, &lines)? {
        return Ok(Some(t));
    }
    matrix(&part, name, &locals, &body, end, &lines)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "large_stack_drafts.applies" => Some(applies(&text(a[0])).map_or("ni".into(), b)),
        "large_stack_drafts.rewrite" => {
            let context = a.get(3).map_or(vec![], |c| text(c));
            Some(rewrite(&text(a[0]), &text(a[1]), &text(a[2]), &context).map_or("ni".into(), |r| opt(r, |t| s(&t))))
        }
        _ => None,
    }
}
