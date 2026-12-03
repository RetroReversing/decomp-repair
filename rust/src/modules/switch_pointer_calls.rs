//! switch_pointer_calls.py: recover a masked dispatch that feeds one pointer-and-byte call.
//!
//! `None` / `ni` (keep the Python): `abi_register_names` hands over, or a matched number does not fit an `i128`.
//! `variants`' `read_data` is a closure (`None` for Python's `None`); its answer is the table bytes or `None`.
use super::csource::strip;
use super::escape;
use super::integer_repair_support::{edit, integer, view, View, IDENT, NUMBER};
use super::pattern_repairs::{contains, finditer, group, py_int, re, re_m, span};
use super::shared_default_drafts::{entries, instructions};
use super::wave6m_util::*;
use std::collections::BTreeMap;

type R<T> = Result<T, ()>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn dispatch_re() -> super::super::pyre::Regex {
    re(&format!(
        r"\Aaddiu \$sp, \$sp, -0x18\naddu \$t0, \$a0, \$zero\naddu \$a0, \$a1, \$zero\nandi \$a1, \$a0, 0xFF\nsltiu \$v0, \$a1, 0x1B\nbeqz \$v0, (\.L\w+)\nsw \$ra, 0x10\(\$sp\)\nsll \$v0, \$a1, 2\nlui \$at, %hi\(({IDENT})\)\naddu \$at, \$at, \$v0\nlw \$v0, %lo\(\2\)\(\$at\)\njr \$v0\nnop(?:\n|$)"
    ))
}

const RUN: [&str; 9] = [
    "andi $a1, $t0, 0xFF", "andi $a0, $a0, 0xFF", "sll $a0, $a0, 2", "andi $v1, $a2, 0xFF", "sll $v0, $v1, 1", "addu $v0, $v0, $v1",
    "sll $v0, $v0, 2", "subu $v0, $v0, $v1", "sll $v0, $v0, 4",
];
const TAIL: [&str; 3] = ["lw $ra, 0x10($sp)", "jr $ra", "addiu $sp, $sp, 0x18"];

/// `_dispatch(asm)`: `(default label, table symbol)`.
fn dispatch_of(asm: &[char]) -> R<Option<(Text, Text)>> {
    if !contains(asm, "0x1B") || !contains(asm, "subu") {
        return Ok(None);
    }
    let text = join_lines(&instructions(asm)?.0);
    Ok(dispatch_re().match_at(&text, 0).map(|m| (group(&text, &m, 1).to_vec(), group(&text, &m, 2).to_vec())))
}

/// `applies(asm)`.
pub fn applies(asm: &[char]) -> Option<bool> {
    dispatch_of(asm).ok().map(|d| d.is_some())
}

struct Main {
    mode: Text,
    bank: Text,
    col: Text,
    base: Text,
    offset: Text,
    callee: Text,
}

fn full(p: &str, t: &[char]) -> Option<Vec<Option<usize>>> {
    re(&format!(r"(?:{p})\Z")).match_at(t, 0)
}

/// `_body(part, name)`.
fn body(part: &View, name: &[char]) -> R<Option<(Vec<Text>, Main, Vec<Text>)>> {
    let nm = s(&escape(name));
    let prefix = re(&format!(r"\bvoid\s+{nm}\((s32 {IDENT}(?:, s32 {IDENT}){{3}})\)\s*$"));
    let Some(sig) = prefix.search(&part.clean[..part.opening], 0) else { return Ok(None) };
    let sig_text = group(&part.clean, &sig, 1).to_vec();
    let args: Vec<Text> =
        finditer(&re(&format!(r"s32 ({IDENT})")), &sig_text, 0, sig_text.len()).iter().map(|m| group(&sig_text, m, 1).to_vec()).collect();
    let end = part.end.min(part.clean.len());
    let closing = part.clean[part.opening..end].iter().rposition(|&c| c == '}').map(|i| i + part.opening).ok_or(())?;
    let compact = squeeze_ws(&part.clean[part.opening + 1..closing]);
    // `re.split(r'\bcase (\d+): ', compact)`
    let mut sections: Vec<Text> = vec![];
    let mut at = 0;
    for m in finditer(&re(r"\bcase (\d+): "), &compact, 0, compact.len()) {
        sections.push(compact[at..m[0].unwrap()].to_vec());
        sections.push(group(&compact, &m, 1).to_vec());
        at = m[1].unwrap();
    }
    sections.push(compact[at..].to_vec());
    let mut values: Vec<i128> = vec![];
    let mut arms: Vec<Text> = vec![];
    for (i, x) in sections.iter().enumerate().skip(1) {
        if i % 2 == 1 {
            values.push(py_int(x, 10).ok_or(())?);
        } else {
            arms.push(x.clone());
        }
    }
    if values != [0, 1, 2, 3, 4, 5, 22, 23, 24, 25, 26] || arms.iter().take(5).any(|a| !a.is_empty()) {
        return Ok(None);
    }
    let base_p = format!(
        r"({IDENT}) = ({IDENT}) & 0xFF; ({IDENT}) = \*(?:\(s32 \*\))?\((?:\(char \*\))?&({IDENT}) \+ ({NUMBER}) \+ \(\(({IDENT}) & 0xFF\) \* 4\)\) \+ \(\(\3 & 0xFF\) \* 0x2C4\); ({IDENT}) = \3 \+ \(\(\(({IDENT}) & 0xFF\) << 6\) \+ 0x2C\); ({IDENT}): ({IDENT})\(\7, \1, \3\); break;"
    );
    let a5 = strip(&arms[5]).to_vec();
    let Some(m) = full(&base_p, &a5) else { return Ok(None) };
    let g = |k: usize| group(&a5, &m, k).to_vec();
    let (local, mode, row, base, offset, bank, ptr, col, shared, callee) = (g(1), g(2), g(3), g(4), g(5), g(6), g(7), g(8), g(9), g(10));
    if [&mode, &bank, &col] != [&args[0], &args[1], &args[3]] {
        return Ok(None);
    }
    let mut uniq: Vec<&Text> = vec![];
    for x in args.iter().chain([&local, &row, &ptr, &base, &callee]) {
        if !uniq.contains(&x) {
            uniq.push(x);
        }
    }
    if uniq.len() != 9 {
        return Ok(None);
    }
    let (l, r, p) = (s(&local), s(&row), s(&ptr));
    let start_p = format!(
        r"s32 {l}; s32 {r}; u32 ({IDENT}); void \*{p}; {r} = {}; \1 = {} & 0xFF; switch \(\1\) \{{ ",
        s(&args[2]),
        s(&args[1])
    );
    if full(&start_p, &sections[0]).is_none() {
        return Ok(None);
    }
    let (ms, cs_, bs, sh) = (s(&mode), s(&col), s(&base), s(&shared));
    let computed = format!(r"{p} = \(\({cs_} & 0xFF\) << 6\) \+ \(&{bs} \+ ({NUMBER})\); ");
    let reload = format!(r"{l} = {ms} & 0xFF; goto {sh};");
    let a6 = strip(&arms[6]).to_vec();
    let Some(first) = full(&format!(r"{computed}({IDENT}): {reload}"), &a6) else { return Ok(None) };
    let join = s(group(&a6, &first, 2));
    let first_off = group(&a6, &first, 1).to_vec();
    let a7 = strip(&arms[7]).to_vec();
    let second = full(&format!(r"{computed}goto {join};"), &a7);
    let fixed = format!(r"{p} = &{bs} \+ ({NUMBER}); ");
    let mut others: Vec<Option<Text>> = vec![];
    for arm in &arms[8..10] {
        let a = strip(arm).to_vec();
        others.push(full(&format!(r"{fixed}{reload}"), &a).map(|m| group(&a, &m, 1).to_vec()));
    }
    let a10 = strip(&arms[10]).to_vec();
    others.push(full(&format!(r"{fixed}goto {join}; \}}"), &a10).map(|m| group(&a10, &m, 1).to_vec()));
    let Some(second) = second else { return Ok(None) };
    if others.iter().any(|o| o.is_none()) {
        return Ok(None);
    }
    let mut offsets = vec![first_off, group(&a7, &second, 1).to_vec()];
    offsets.extend(others.into_iter().map(|o| o.unwrap()));
    Ok(Some((args, Main { mode, bank, col, base, offset, callee }, offsets)))
}

fn sl<T>(v: &[T], a: usize, b: usize) -> &[T] {
    let b = b.min(v.len());
    if a >= b { &[] } else { &v[a..b] }
}

fn eq(rows: &[Text], want: &[&str]) -> bool {
    rows.len() == want.len() && rows.iter().zip(want).all(|(r, w)| r.iter().copied().eq(w.chars()))
}

/// `_targets(asm, data, main, offsets)`.
fn targets(asm: &[char], data: &[char], main: &Main, offsets: &[Text]) -> R<bool> {
    let (lines, labels): (Vec<Text>, BTreeMap<Text, usize>) = instructions(asm)?;
    let text = join_lines(&lines);
    let Some(m) = dispatch_re().match_at(&text, 0) else { return Ok(false) };
    let (default_label, table) = (group(&text, &m, 1).to_vec(), group(&text, &m, 2).to_vec());
    if lines.len() < 3 || !eq(&lines[lines.len() - 3..], &TAIL) {
        return Ok(false);
    }
    let Some(ents) = entries(data, &table, 27) else { return Ok(false) };
    if ents.is_empty() || ents.iter().chain([&default_label]).any(|l| !labels.contains_key(l)) {
        return Ok(false);
    }
    let idx: Vec<usize> = ents.iter().map(|v| labels[v]).collect();
    let default = labels[&default_label];
    let tail_idx = &idx[22.min(idx.len())..];
    let strictly = tail_idx.windows(2).all(|w| w[0] < w[1]);
    if default + 3 != lines.len() || idx[..6.min(idx.len())] != [13; 6] || idx[6..22.min(idx.len())] != [default; 16] || !strictly {
        return Ok(false);
    }
    if !eq(sl(&lines, 13, 22), &RUN) {
        return Ok(false);
    }
    let (callee, base, table_off) = (s(&main.callee), s(&main.base), s(&main.offset));
    let call = default - 2;
    let load_kind = "andi $a1, $t0, 0xFF";
    if !eq(sl(&lines, call - 1, default), &[load_kind, &format!("jal {callee}"), "nop"]) {
        return Ok(false);
    }
    let calls: Vec<&Text> = lines.iter().filter(|l| l.starts_with(&chars("jal ")) || l.starts_with(&chars("jalr "))).collect();
    if calls.len() != 1 || calls[0].iter().copied().ne(format!("jal {callee}").chars()) {
        return Ok(false);
    }
    let first_arm = sl(&lines, 22, idx[22]);
    if first_arm.is_empty() || first_arm[0].iter().copied().ne(format!("lui $a2, %hi({base} + {table_off})").chars()) {
        return Ok(false);
    }
    let lw = re_m(&format!(r"^lw \$a2, %lo\({base} \+ (?:\()?{table_off}(?: & 0xFFFF\))?\)\(\$a2\)$"));
    if lw.search(&join_lines(first_arm), 0).is_none() {
        return Ok(false);
    }
    if !eq(sl(first_arm, 3, 8), &["addu $v0, $v0, $v1", "sll $v0, $v0, 2", "andi $a0, $a3, 0xFF", "sll $a0, $a0, 6", "addiu $a0, $a0, 0x2C"]) {
        return Ok(false);
    }
    let jumps_to = |line: &Text, target: usize| -> bool {
        line.starts_with(&chars("j ")) && labels.get(&line[2..]) == Some(&target)
    };
    let n = first_arm.len();
    if n != 11 || !jumps_to(&first_arm[n - 2], call) || first_arm[n - 3].iter().copied().ne("addu $a2, $a2, $v0".chars())
        || first_arm[n - 1].iter().copied().ne("addu $a0, $a2, $a0".chars())
    {
        return Ok(false);
    }
    let mut ends: Vec<usize> = idx[23..].to_vec();
    ends.push(call - 1);
    for (number, ((&start, &end), off)) in idx[22..].iter().zip(&ends).zip(offsets).enumerate() {
        let reg = if number < 2 { "$v0" } else { "$a0" };
        let at = start + if number < 2 { 2 } else { 0 };
        let expr = format!("{base} + {}", s(off));
        if !eq(sl(&lines, at, at + 2), &[&format!("lui {reg}, %hi({expr})"), &format!("addiu {reg}, {reg}, %lo({expr})")]) {
            return Ok(false);
        }
        let tail = sl(&lines, at + 2, end);
        if number < 2 {
            if !eq(sl(&lines, start, at), &["andi $a0, $a3, 0xFF", "sll $a0, $a0, 6"])
                || tail.len() != 2
                || !jumps_to(&tail[0], call - 1)
                || tail[1].iter().copied().ne("addu $a0, $a0, $v0".chars())
            {
                return Ok(false);
            }
        } else if number < 4 {
            if tail.len() != 2 || !jumps_to(&tail[0], call) || tail[1].iter().copied().ne(load_kind.chars()) {
                return Ok(false);
            }
        } else if !tail.is_empty() {
            return Ok(false);
        }
    }
    Ok(true)
}

/// `rewrite(source, name, asm, data, header='')`: `Some(None)` is Python's `None`, `None` keeps the Python.
pub fn rewrite(source: &[char], name: &[char], asm: &[char], data: &[char], header: &[char]) -> Option<Option<Text>> {
    if data.is_empty() || !contains(source, "goto ") {
        return Some(None);
    }
    if !applies(asm)? {
        return Some(None);
    }
    let Some(part) = view(source, name) else { return Some(None) };
    let Some((params, main, offsets)) = body(&part, name).ok()? else { return Some(None) };
    if !targets(asm, data, &main, &offsets).ok()? {
        return Some(None);
    }
    let (base, callee) = (s(&main.base), s(&main.callee));
    if re(&format!(r"\b(?:{base}|{callee}|__m2c_dispatch_\w+)\b")).search(header, 0).is_some() || contains(source, "__m2c_dispatch_") {
        return Some(None);
    }
    let head = &part.clean[..part.opening];
    let decl = re(&format!(r"\bextern M2C_UNK {base};")).search(head, 0);
    let proto = re(&format!(r"\bM2C_UNK {callee}\(void \*, s32, s32\);")).search(head, 0);
    let (Some(decl), Some(proto)) = (decl, proto) else { return Some(None) };
    if re(&format!(r"\b{callee}\b")).find_all(&part.clean).len() != 2 || re(&format!(r"\b{base}\b")).find_all(&part.clean).len() != 7 {
        return Some(None);
    }
    let lo = "__m2c_dispatch_";
    let (mode, bank, row, col) = (format!("{lo}mode"), format!("{lo}bank"), format!("{lo}row"), format!("{lo}column"));
    let mut out: Vec<String> = vec![String::new()];
    for (var, param) in [&mode, &bank, &row, &col].iter().zip(&params) {
        out.push(format!("    unsigned char {var} = {} & 255;", s(param)));
    }
    out.push(format!("    switch ({bank}) {{"));
    for index in 0..6 {
        out.push(format!("    case {index}:"));
    }
    out.push(format!("        {callee}(((unsigned char **)({base} + {}))[{bank}] + {row} * 708 + (({col} << 6) + 44), {mode});", s(&main.offset)));
    out.push("        break;".into());
    for (number, address) in (22..).zip(&offsets) {
        let step = if number < 24 { format!(" + ({col} << 6)") } else { String::new() };
        out.push(format!("    case {number}:"));
        out.push(format!("        {callee}({base} + {}{step}, {mode});", integer(address)?));
        out.push("        break;".into());
    }
    out.push("    }".into());
    out.push(String::new());
    let end = part.end.min(part.clean.len());
    let closing = part.clean[part.opening..end].iter().rposition(|&c| c == '}').map(|i| i + part.opening)?;
    let (ds, de) = span(&decl, 0);
    let (ps, pe) = span(&proto, 0);
    Some(Some(edit(
        source,
        &[
            (ds, de, chars(&format!("extern unsigned char {base}[];"))),
            (ps, pe, chars(&format!("void {callee}(unsigned char *, unsigned char);"))),
            (part.opening + 1, closing, chars(&out.join("\n"))),
        ],
    )))
}

/// `variants(source, name, asm, header, read_data=, big_endian=)`; `None` keeps the Python.
pub fn variants(
    source: &[char], name: &[char], asm: &[char], header: &[char],
    read_data: Option<&dyn Fn(&[char], usize) -> Option<Vec<u8>>>, big_endian: bool,
) -> Option<Vec<(String, Text)>> {
    let Some(read_data) = read_data else { return Some(vec![]) };
    if !contains(source, "goto ") {
        return Some(vec![]);
    }
    let Some((_, table)) = dispatch_of(asm).ok()? else { return Some(vec![]) };
    let data = match read_data(&table, 27 * 4) {
        Some(d) if d.len() == 27 * 4 => d,
        _ => return Some(vec![]),
    };
    let mut lines = vec![format!("dlabel {}", s(&table))];
    for at in (0..data.len()).step_by(4) {
        let b = [data[at], data[at + 1], data[at + 2], data[at + 3]];
        let word = if big_endian { u32::from_be_bytes(b) } else { u32::from_le_bytes(b) };
        lines.push(format!(".word .L{word:08X}"));
    }
    let directives = chars(&lines.join("\n"));
    match rewrite(source, name, asm, &directives, header)? {
        Some(fixed) if !fixed.is_empty() => Some(vec![("masked_switch_pointer_calls".into(), fixed)]),
        _ => Some(vec![]),
    }
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "switch_pointer_calls.applies" => Some(applies(&text(a[0])).map_or("ni".into(), b)),
        "switch_pointer_calls.rewrite" => {
            let header = if a.len() > 4 { text(a[4]) } else { vec![] };
            Some(rewrite(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3]), &header).map_or("ni".into(), |v| opt(v, |t| s_(&t))))
        }
        "switch_pointer_calls.variants" => {
            let dsym = text(a[5]);
            let data: Vec<u8> = items(a[6]).iter().map(|x| x.parse().unwrap()).collect();
            let reader = move |sym: &[char], _n: usize| -> Option<Vec<u8>> { if sym == &dsym[..] { Some(data.clone()) } else { None } };
            let r: Option<&dyn Fn(&[char], usize) -> Option<Vec<u8>>> = if boolean(a[4]) { Some(&reader) } else { None };
            Some(variants(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3]), r, boolean(a[7]))
                .map_or("ni".into(), |v| list(&v, |(f, t)| tuple(&[s_(&chars(f)), s_(t)]))))
        }
        _ => None,
    }
}

fn s_(t: &[char]) -> String {
    super::fmt::s(t)
}
