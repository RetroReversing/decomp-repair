//! stack_word_index_drafts.py: a grouped word copy restored when m2c keeps its stack stores and loses their indexed base.
//! Public: [`applies`]`(asm)` and [`rewrite`]`(source, name, asm, header)`. Complete. `None` (`ni`) only where the Python raises
//! (an `int` beyond `i128`, or `abi_register_names` handing back).
use super::integer_repair_support::{edit, integer, view, View, IDENT};
use super::mips::abi_register_names;
use super::pattern_repairs::{group, re, re_m, rstrip, slice};
use super::wave3_m_util::{fullmatch, strip};
use super::{cs, escape, rx};
use crate::pyre::{Regex, IGNORECASE};
use crate::scan::py_isspace;
use std::collections::BTreeMap;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;
type R<T> = Option<T>;
type Mem = (Text, Text, Option<Text>, Text);

const WORDS: usize = 8;
const PREFIX: &str = "__repair_indexed_words";
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*";

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn full(p: &str, t: &[char]) -> Option<Caps> {
    fullmatch(&[&cs(p)], 0, t)
}
fn ng(re: &Regex, t: &[char], m: &Caps, name: &str) -> Option<Text> {
    let k = *re.names.get(name)?;
    match (m[2 * k], m[2 * k + 1]) {
        (Some(a), Some(b)) => Some(t[a..b].to_vec()),
        _ => None,
    }
}
fn split_join(line: &[char]) -> Text {
    line.split(|c| py_isspace(*c)).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(&' ')
}

/// `measured_stack_drafts._lines(asm)`.
fn lines_of(asm: &[char]) -> R<Vec<Text>> {
    let named = abi_register_names(asm)?;
    let comments = re(r"/\*.*?\*/|#.*");
    Some(
        super::csource::splitlines(&named)
            .into_iter()
            .map(|raw| strip(&super::csource::sub(&comments, raw, &[])).to_vec())
            .filter(|l| !l.is_empty())
            .collect(),
    )
}

/// `MEMORY.fullmatch(line)`: `(op, register, displacement or None, base)`.
fn memory(line: &[char]) -> Option<Mem> {
    let m = full(&format!(r"(\w+)\s+(\$\w+),\s*({NUMBER})?\((\$\w+)\)"), line)?;
    let g = |k: usize| m[2 * k].map(|a| line[a..m[2 * k + 1].unwrap()].to_vec());
    Some((g(1).unwrap(), g(2).unwrap(), g(3), g(4).unwrap()))
}
fn disp(d: &Option<Text>) -> R<i128> {
    match d {
        Some(t) => integer(t),
        None => Some(0),
    }
}

/// `measured_stack_drafts._word_copy(lines, size, base=base)`.
fn word_copy(lines: &[Text], size: usize, base: &[char]) -> R<bool> {
    let prologue = rx(&[&cs(&format!(r"addiu\s+\$sp,\s*\$sp,\s*-(?:0x{size:X}|{size})"))], IGNORECASE);
    if !lines.iter().any(|l| prologue.match_at(l, 0).map_or(false, |m| m[1] == Some(l.len()))) {
        return Some(false);
    }
    let mems: Vec<Option<Mem>> = lines.iter().map(|l| memory(l)).collect();
    let sp = cs("$sp");
    let stack: Vec<&Mem> = mems.iter().flatten().filter(|m| m.0 == cs("sw") && m.3 == sp).collect();
    let mut stack_offsets = vec![];
    for m in &stack {
        stack_offsets.push(disp(&m.2)?);
    }
    let want: Vec<i128> = (0..size as i128).step_by(4).collect();
    if stack_offsets != want {
        return Some(false);
    }
    let first = mems.iter().position(|m| matches!(m, Some(m) if m.0 == cs("sw") && m.3 == sp)).unwrap_or(0);
    let lo = first.saturating_sub(3);
    let hi = ((first as isize) - 3 + (size / 2) as isize).max(0) as usize;
    let window = &mems[lo.min(mems.len())..hi.min(mems.len())];
    if window.len() != size / 2 || !window.iter().all(|m| m.is_some()) {
        return Some(false);
    }
    let copies: Vec<&Mem> = window.iter().map(|m| m.as_ref().unwrap()).collect();
    let mut loads: Vec<&Mem> = vec![];
    let mut offset = 0;
    while offset < size / 4 {
        let count = 3.min(size / 4 - offset);
        let a = (2 * offset).min(copies.len());
        let b = (2 * offset + count).min(copies.len());
        loads.extend(copies[a..b].iter().copied());
        offset += 3;
    }
    let bases: std::collections::BTreeSet<&Text> = loads.iter().map(|m| &m.3).collect();
    if bases.len() != 1 || loads[0].3 == sp || loads[0].3[..] != base[..] || !loads.iter().all(|m| m.0 == cs("lw")) {
        return Some(false);
    }
    let mut load_offsets = vec![];
    for m in &loads {
        load_offsets.push(disp(&m.2)?);
    }
    if load_offsets != want || loads.iter().map(|m| &m.1).ne(stack.iter().map(|m| &m.1)) {
        return Some(false);
    }
    for i in 0..lines.len().saturating_sub(2) {
        let shift = full(r"sll\s+(\$\w+),\s*\$\w+,\s*(?:2|0x2)", &lines[i]);
        let address = full(r"addu\s+(\$\w+),\s*(\$\w+),\s*\$sp", &lines[i + 1]);
        if let (Some(sh), Some(ad), Some(ld)) = (shift, address, &mems[i + 2]) {
            if group(&lines[i], &sh, 1) == group(&lines[i + 1], &ad, 2) && ld.0 == cs("lw") && ld.3[..] == *group(&lines[i + 1], &ad, 1) {
                return Some(true);
            }
        }
    }
    Some(false)
}

/// `_evidence(asm)`: `(table symbol, exit value)` or `None` (Python `None`); the outer `None` is a Python exception.
fn evidence(asm: &[char]) -> R<Option<(Text, i128)>> {
    let count = asm.windows(5).filter(|w| **w == cs("($sp)")[..]).count();
    if asm.is_empty() || !has(asm, "divu") || !has(asm, "sll") || count < WORDS {
        return Some(None);
    }
    let lines = lines_of(asm)?;
    let text: Text = lines
        .iter()
        .filter(|l| !l.starts_with(&cs("glabel ")) && !l.starts_with(&cs("endlabel ")))
        .map(|l| split_join(l))
        .collect::<Vec<_>>()
        .join(&'\n');
    let table_re = re_m(r"^lui (?P<base>\$\w+), %hi\((?P<symbol>[A-Za-z_]\w*)\)\naddiu (?P=base), (?P=base), %lo\((?P=symbol)\)\nlw \$\w+, (?:0x0|0)?\((?P=base)\)");
    let exit_re = re_m(&format!(
        r"^j (?P<done>\.L\w+)\n(?:addu \$v0, \$a3, \$zero|move \$v0, \$a3)\n\.L\w+:\nlui \$a3, \((?P<value>{NUMBER}) >> 16\)\nori \$a3, \$a3, \((?P=value) & 0xFFFF\)\n(?:addu \$v0, \$a3, \$zero|move \$v0, \$a3)\n(?P=done):\njr \$ra\naddiu \$sp, \$sp, (?:32|0x20)$"
    ));
    let lookup_re = re_m(r"^sll (?P<index>\$\w+), \$\w+, (?:2|0x2)\naddu (?P<address>\$\w+), (?P=index), \$sp\nlw (?P<value>\$\w+), (?:0x0|0)?\((?P=address)\)\ndivu \$zero, \$\w+, (?P=value)$");
    let (Some(table), Some(exit_), Some(lookup)) = (table_re.search(&text, 0), exit_re.search(&text, 0), lookup_re.search(&text, 0)) else {
        return Some(None);
    };
    let _ = lookup;
    let base = ng(&table_re, &text, &table, "base").unwrap();
    if !word_copy(&lines, 4 * WORDS, &base)? {
        return Some(None);
    }
    if re_m(&format!(r"^slti \$\w+, \$\w+, (?:{WORDS}|0x{WORDS:X})$")).search(&text, 0).is_none() {
        return Some(None);
    }
    let value = integer(&ng(&exit_re, &text, &exit_, "value").unwrap())?;
    Some(Some((ng(&table_re, &text, &table, "symbol").unwrap(), value)))
}

fn has(t: &[char], s: &str) -> bool {
    super::pattern_repairs::contains(t, s)
}

/// `applies(asm)`.
pub fn applies(asm: &[char]) -> R<bool> {
    Some(evidence(asm)?.is_some())
}

/// `measured_stack_drafts._body(part)`: `(locals, body, end)`; `locals` empty on a repeated name.
fn body_of(part: &View) -> (Vec<(Text, Text)>, Text, usize) {
    let end = rstrip(slice(&part.clean, 0, part.end)).len() as isize - 1;
    let region = if end < 0 { &part.clean[0..0] } else { slice(&part.clean, part.opening + 1, end as usize) };
    let mut body = split_join(region);
    let decl = re(&format!(r"(s8|u8|s16|u16|s32|u32|f32|void|M2C_UNK) (\*)?({IDENT}); "));
    let mut locals: Vec<(Text, Text)> = vec![];
    while let Some(hit) = decl.match_at(&body, 0) {
        let name = group(&body, &hit, 3).to_vec();
        if locals.iter().any(|(k, _)| *k == name) {
            return (vec![], vec![], end.max(0) as usize);
        }
        let mut ty = group(&body, &hit, 1).to_vec();
        if hit[4].is_some() {
            ty.push('*');
        }
        locals.push((name, ty));
        body = body[hit[1].unwrap()..].to_vec();
    }
    (locals, body, end.max(0) as usize)
}

/// `rewrite(source, name, asm, header='')`: `Some(None)` is Python's `None`.
pub fn rewrite(source: &[char], name: &[char], asm: &[char], header: &[char]) -> R<Option<Text>> {
    let mut both = source.to_vec();
    both.extend_from_slice(header);
    if !has(source, "+ sp)") || has(&both, PREFIX) {
        return Some(None);
    }
    let Some((base, fallback)) = evidence(asm)? else { return Some(None) };
    let Some(part) = view(source, name) else { return Some(None) };
    let (locals_, body, end) = body_of(&part);
    let word_run = format!(r"(?P<local>sp[0-9A-F]+) = M2C_FIELD\(&(?P<base>{IDENT}), s32 \*, (?P<off>{NUMBER})\);");
    let word_re = re(&word_run);
    let body_re = format!(
        r"(?P<value>{IDENT}) = (?P<arg>{IDENT}); (?P<copy>(?:{word_run} ){{{WORDS}}})(?P<result>{IDENT}) = 0; if \((?P=value) <= (?P<limit>{NUMBER})\) {{ (?P<digit>{IDENT}) = (?P<top>{NUMBER}); (?P<index>{IDENT}) = 0; do {{ (?P<divisor>{IDENT}) = \*\(\((?P=index) \* 4\) \+ sp\); (?P=result) \|= \((?P=value) / (?P=divisor)\) \* (?P=digit); (?P=value) = (?P=value) % (?P=divisor); (?P=index) \+= 1; (?P=digit) = (?P=digit) >> (?P<shift>{NUMBER}); }} while \((?P=index) < (?P<count>{NUMBER})\); return (?P=result); }} return (?P<fallback>{NUMBER});"
    );
    let body_rx = re(&format!(r"(?:{body_re})\Z"));
    let matched = body_rx.match_at(&body, 0);
    let sig_re = re(&format!(r"\bs32 {}\(u32 ({IDENT})\)\s*$", st(&escape(name))));
    let sig_text = &part.clean[..part.opening];
    let signature = sig_re.search(sig_text, 0);
    let (Some(m), Some(sig)) = (matched, signature) else { return Some(None) };
    let g = |k: &str| ng(&body_rx, &body, &m, k).unwrap();
    if group(sig_text, &sig, 1) != &g("arg")[..] {
        return Some(None);
    }
    if integer(&g("count"))? != WORDS as i128 || integer(&g("fallback"))? != fallback {
        return Some(None);
    }
    let clean = &part.clean;
    let base_re = re(&format!(r"\b{}\b", st(&escape(&base))));
    if base_re.find_all(clean).len() != WORDS + 1 || base_re.search(header, 0).is_some() {
        return Some(None);
    }
    let copy = g("copy");
    let copies = word_re.find_all(&copy);
    let offsets: Vec<i128> = (0..WORDS as i128 * 4).step_by(4).collect();
    let mut got = vec![];
    for h in &copies {
        got.push(integer(&ng(&word_re, &copy, h, "off").unwrap())?);
    }
    if got != offsets {
        return Some(None);
    }
    let mut got = vec![];
    for h in &copies {
        let local = ng(&word_re, &copy, h, "local").unwrap();
        got.push(i128::from_str_radix(&st(&local[2..]), 16).ok()?);
    }
    if got != offsets || copies.iter().any(|h| ng(&word_re, &copy, h, "base").unwrap() != base) {
        return Some(None);
    }
    let (value, result, index, digit, divisor) = (g("value"), g("result"), g("index"), g("digit"), g("divisor"));
    let mut expected: BTreeMap<Text, Text> = BTreeMap::new();
    for h in &copies {
        expected.insert(ng(&word_re, &copy, h, "local").unwrap(), cs("s32"));
    }
    for (k, t) in [(&value, "u32"), (&result, "s32"), (&index, "s32"), (&digit, "u32"), (&divisor, "u32")] {
        expected.insert(k.clone(), cs(t));
    }
    let actual: BTreeMap<Text, Text> = locals_.iter().cloned().collect();
    if actual != expected || locals_.len() != actual.len() || expected.len() != WORDS + 5 {
        return Some(None);
    }
    let decl_re = re(&format!(r"\bextern (?:M2C_UNK|s32) {};", st(&escape(&base))));
    let Some(declaration) = decl_re.search(sig_text, 0) else { return Some(None) };
    let typed = cs(&format!("typedef struct {{ u32 words[{WORDS}]; }} {PREFIX}_t;\nextern {PREFIX}_t {};", st(&base)));
    let (value, result, index, digit, divisor) = (st(&value), st(&result), st(&index), st(&digit), st(&divisor));
    let (arg, limit, top, shift, fallback_t) = (st(&g("arg")), st(&g("limit")), st(&g("top")), st(&g("shift")), st(&g("fallback")));
    let b = st(&base);
    let new_body = format!(
        "\n    {PREFIX}_t {PREFIX};\n    s32 {index};\n    s32 {result};\n    u32 {divisor};\n    u32 {digit};\n    u32 {value};\n\n    {value} = {arg};\n    {PREFIX} = {b};\n    {result} = 0;\n    if ({value} <= {limit}) {{\n        {digit} = {top};\n        {index} = 0;\n        do {{\n            {divisor} = {PREFIX}.words[{index}];\n            {result} |= ({value} / {divisor}) * {digit};\n            {value} = {value} % {divisor};\n            {index} += 1;\n            {digit} = {digit} >> {shift};\n        }} while ({index} < {WORDS});\n    }} else {{\n        {result} = {fallback_t};\n    }}\n    return {result};\n"
    );
    let (ds, de) = (declaration[0].unwrap(), declaration[1].unwrap());
    Some(Some(edit(source, &[(ds, de, typed), (part.opening + 1, end, cs(&new_body))])))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stack_word_index_drafts.applies" => {
            if a.len() != 1 || a[0] == "none" {
                return Some("ni".into());
            }
            Some(applies(&text(a[0])).map_or("ni".into(), b))
        }
        "stack_word_index_drafts.rewrite" => {
            if a.len() < 3 || a[..3].iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            let header = a.get(3).map_or(vec![], |h| text(h));
            Some(rewrite(&text(a[0]), &text(a[1]), &text(a[2]), &header).map_or("ni".into(), |x| opt(x, |t| s(&t))))
        }
        _ => None,
    }
}
