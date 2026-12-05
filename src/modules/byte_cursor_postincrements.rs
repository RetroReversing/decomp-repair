//! byte_cursor_postincrements.py: recover the four read-and-advance operations of a KMC byte cursor.
//! A Python `ValueError` (an `int()` that cannot be read, or a number past 128 bits) is `Err(())`: `ni`.
use super::integer_repair_support::{edit, integer, view, IDENT, NUMBER};
use super::measured_stack_drafts::lines_of;
use super::mips_return_paths;
use super::pattern_repairs::{py_int, re, Edit};
use super::wave3_m_util::{fullmatch, grp};
use super::{cs, escape, rx};
use crate::pyre::VERBOSE;
use crate::scan::py_isspace;

type Text = Vec<char>;
type R<T> = Result<T, ()>;
const REG: &str = r"\$\w+";
const PREFIX: &str = "__repair_cursor_byte";
const RESERVED: [&str; 4] = ["$a0", "$zero", "$sp", "$ra"];

fn tx(t: &[char]) -> String {
    t.iter().collect()
}
fn value() -> String {
    format!("(?:{NUMBER})?")
}
fn join_ws(t: &[char]) -> Text {
    t.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(&' ')
}
fn int_of(t: &[char]) -> R<i128> {
    integer(t).ok_or(())
}
fn int_or_zero(t: Option<&[char]>) -> R<i128> {
    match t {
        Some(x) if !x.is_empty() => int_of(x),
        _ => Ok(0),
    }
}
fn esc(t: &str) -> String {
    tx(&escape(&cs(t)))
}

/// `_field(asm)`: the cursor's slot offset when the target is the four-step byte reader.
fn field(asm: &[char]) -> R<Option<i128>> {
    let has = |w: &str| asm.windows(w.len()).any(|x| x.iter().copied().eq(w.chars()));
    if !has("lbu") || !has("sll") {
        return Ok(None);
    }
    let all = lines_of(asm).ok_or(())?;
    let lines: Vec<Text> = all
        .iter()
        .filter(|l| !(l.starts_with(&cs("glabel ")) || l.starts_with(&cs("endlabel "))))
        .map(|l| join_ws(l))
        .collect();
    if lines.len() != 20 {
        return Ok(None);
    }
    let v = value();
    let load_p = format!(r"lw (?P<cursor>{REG}), (?P<field>{v})\(\$a0\)");
    let load_re = re(&load_p);
    let Some(load) = fullmatch(&[&cs(&load_p)], 0, &lines[0]) else { return Ok(None) };
    let cursor = tx(grp(&lines[0], &load, load_re.names["cursor"]).unwrap());
    if RESERVED.contains(&cursor.as_str()) {
        return Ok(None);
    }
    let fld = int_or_zero(grp(&lines[0], &load, load_re.names["field"]))?;
    if fld > 0x7FFF || fld % 4 != 0 {
        return Ok(None);
    }
    let step_p = format!(
        r"addiu (?P<next>{REG}), (?P<cursor>{REG}), (?P<advance>{NUMBER})\nsw (?P=next), (?P<field>{v})\(\$a0\)\nlbu (?P<byte>{REG}), (?P<index>{v})\((?P=cursor)\)"
    );
    let step_re = re(&step_p);
    let mut values: Vec<String> = vec![];
    for i in 0..4 {
        let joined: Text = lines[1 + i * 3..4 + i * 3].join(&'\n');
        let Some(step) = fullmatch(&[&cs(&step_p)], 0, &joined) else { return Ok(None) };
        let g = |n: &str| grp(&joined, &step, step_re.names[n]);
        let ok = tx(g("cursor").unwrap()) == cursor
            && int_or_zero(g("field"))? == fld
            && int_of(g("advance").unwrap())? == i as i128 + 1
            && int_or_zero(g("index"))? == i as i128;
        if !ok {
            return Ok(None);
        }
        let (next, byte) = (tx(g("next").unwrap()), tx(g("byte").unwrap()));
        let clash = |r: &String| RESERVED.contains(&r.as_str()) || *r == cursor || values.contains(r);
        if clash(&next) || clash(&byte) {
            return Ok(None);
        }
        values.push(byte);
    }
    if values[0] != "$v0" {
        return Ok(None);
    }
    let (first, second, third, last) = (esc(&values[0]), esc(&values[1]), esc(&values[2]), esc(&values[3]));
    let tail: Text = lines[13..].join(&'\n');
    let p = format!(
        r"sll {first}, {first}, (?:24|0x18)\nsll {second}, {second}, (?:16|0x10)\nor {first}, {first}, {second}\nsll {third}, {third}, (?:8|0x8)\nor {first}, {first}, {third}\njr \$ra\nor {first}, {first}, {last}"
    );
    if fullmatch(&[&cs(&p)], 0, &tail).is_none() {
        return Ok(None);
    }
    Ok(Some(fld))
}

/// `applies(asm)`.
pub fn applies(asm: &[char]) -> R<bool> {
    Ok(field(asm)?.is_some())
}

fn draft_pattern() -> String {
    let mut p = format!(
        r"\s*void \*(?P<cursor>{IDENT});\s*(?P=cursor) = M2C_FIELD\((?P<base>{IDENT}), void \*\*, (?P<field>{NUMBER})\);\s*"
    );
    for i in 0..4 {
        p += &format!(
            r"M2C_FIELD\((?P=base), void \*\*, (?P<write{i}>{NUMBER})\) = \(void \*\) \((?P=cursor) \+ (?P<advance{i}>{NUMBER})\);\s*"
        );
    }
    p += "return ";
    let parts: Vec<String> = (0..3)
        .map(|i| format!(r"\(M2C_FIELD\((?P=cursor), u8 \*, (?P<index{i}>{NUMBER})\) << (?P<shift{i}>{NUMBER})\)"))
        .collect();
    p += &parts.join(r" \| ");
    p += &format!(r" \| M2C_FIELD\((?P=cursor), u8 \*, (?P<index3>{NUMBER})\);\s*");
    p
}

/// `rewrite(source, name, asm, header='')`.
pub fn rewrite(source: &[char], name: &[char], asm: &[char], header: &[char]) -> R<Option<Text>> {
    let has = |t: &[char], w: &str| t.windows(w.len()).any(|x| x.iter().copied().eq(w.chars()));
    if !has(source, "M2C_FIELD") {
        return Ok(None);
    }
    let both: Text = [source, header].concat();
    if has(&both, PREFIX) {
        return Ok(None);
    }
    let Some(fld) = field(asm)? else { return variable_word(source, name, asm, header) };
    let Some(part) = view(source, name) else { return Ok(None) };
    let sig_p = format!(r"\bs32\s+{}\(void \*(?P<base>{IDENT})\)\s*$", esc(&tx(name)));
    let sig_re = re(&sig_p);
    let Some(sig) = sig_re.search(&part.clean[..part.opening], 0) else { return Ok(None) };
    let sig_base = grp(&part.clean, &sig, sig_re.names["base"]).unwrap().to_vec();
    let start = part.opening + 1;
    let Some(end) = part.clean[start..part.end].iter().rposition(|&c| c == '}').map(|i| i + start) else { return Ok(None) };
    let body = join_ws(&part.clean[start..end]);
    let dp = draft_pattern();
    let dre = re(&dp);
    let Some(d) = fullmatch(&[&cs(&dp)], 0, &body) else { return Ok(None) };
    let g = |n: &str| grp(&body, &d, dre.names[n]).unwrap();
    if g("base") != sig_base.as_slice() || int_of(g("field"))? != fld {
        return Ok(None);
    }
    for i in 0..4usize {
        if int_of(g(&format!("write{i}")))? != fld
            || int_of(g(&format!("advance{i}")))? != i as i128 + 1
            || int_of(g(&format!("index{i}")))? != i as i128
            || (i < 3 && int_of(g(&format!("shift{i}")))? != 24 - i as i128 * 8)
        {
            return Ok(None);
        }
    }
    let values: Vec<String> = (0..4).map(|i| format!("{PREFIX}{i}")).collect();
    let (base, fieldtxt) = (tx(g("base")), tx(g("field")));
    let reads: String = values.iter().map(|v| format!("    {v} = *(M2C_FIELD({base}, u8 **, {fieldtxt}))++;\n")).collect();
    let (a, b, c, dd) = (&values[0], &values[1], &values[2], &values[3]);
    let new = format!("\n    u8 {a}, {b};\n    u8 {c}, {dd};\n\n{reads}    return ((u32){a} << 24) | ({b} << 16) | ({c} << 8) | {dd};\n");
    let e: Edit = (start, end, cs(&new));
    Ok(Some(edit(source, &[e])))
}

const VARIABLE_WORD: &str = r"lbu \$v1, (?:0)?\(\$a1\)\nandi \$v0, \$v1, 255\nsltiu \$v0, \$v0, 128\nbeqz \$v0, \S+\naddiu \$a1, \$a1, 1\nj \S+\nsh \$v1, (?P<slot>\d+)\(\$a0\)\nandi \$v0, \$v1, 127\nsll \$v0, \$v0, 8\nsh \$v0, (?P=slot)\(\$a0\)\nlbu \$v1, (?:0)?\(\$a1\)\naddiu \$a1, \$a1, 1\naddu \$v0, \$v0, \$v1\nsh \$v0, (?P=slot)\(\$a0\)\njr \$ra\n(?:addu \$v0, \$a1, \$zero|move \$v0, \$a1)";

const VARIABLE_BODY: &str = r"
    \s*(?P<width>s16|s32)\s+(?P<high>IDENT);\s*u8\s+(?P<byte>IDENT);\s*void\s*\*\s*(?P<next>IDENT);
    \s*(?P=byte)\s*=\s*M2C_FIELD\((?P<input>IDENT),\s*u8\s*\*,\s*0\);
    \s*(?P=next)\s*=\s*\(void\s*\*\)\((?P=input)\);
    \s*(?P=next)\s*=\s*\(void\s*\*\)\(\(char\s*\*\)(?P=next)\s*\+\s*\(s32\)\(1\)\);
    \s*if\s*\(\(u32\)\s*\((?P=byte)\s*&\s*0x[fF][fF]\)\s*<\s*0x80U\)\s*\{
    \s*M2C_FIELD\((?P<out>IDENT),\s*s16\s*\*,\s*(?P<slot>NUMBER)\)\s*=\s*\(s16\)\s*(?P=byte);
    \s*\}\s*else\s*\{
    \s*(?P=high)\s*=\s*\((?P=byte)\s*&\s*0x7[fF]\)\s*<<\s*8;
    \s*M2C_FIELD\((?P=out),\s*s16\s*\*,\s*(?P=slot)\)\s*=\s*(?P=high);
    \s*(?P=next)\s*\+=\s*1;
    \s*M2C_FIELD\((?P=out),\s*s16\s*\*,\s*(?P=slot)\)\s*=\s*\(s16\)\s*
    \((?P=high)\s*\+\s*M2C_FIELD\((?P=input),\s*u8\s*\*,\s*1\)\);
    \s*\}\s*return\s+(?P=next);\s*
";

fn variable_word(source: &[char], name: &[char], asm: &[char], header: &[char]) -> R<Option<Text>> {
    let has = |t: &[char], w: &str| t.windows(w.len()).any(|x| x.iter().copied().eq(w.chars()));
    let n = esc(&tx(name));
    if !has(source, "0x80U") || asm.is_empty() || re(&format!(r"\b{n}\s*\(")).search(header, 0).is_some() {
        return Ok(None);
    }
    let Some((rows, dest)) = mips_return_paths::graph(asm, &[])? else { return Ok(None) };
    let mut dest = dest.clone();
    dest.sort();
    if dest != [(3, 7), (5, 14)] {
        return Ok(None);
    }
    let text: Text = rows.iter().map(|r| join_ws(r)).collect::<Vec<_>>().join(&'\n');
    // re.sub(r'(?<!\w)0x[\da-fA-F]+\b', int(m[0], 16))
    let mut norm: Text = vec![];
    let mut last = 0;
    for m in re(r"(?<!\w)0x[\da-fA-F]+\b").find_all(&text) {
        let (s, e) = (m[0].unwrap(), m[1].unwrap());
        norm.extend_from_slice(&text[last..s]);
        norm.extend(py_int(&text[s..e], 16).ok_or(())?.to_string().chars());
        last = e;
    }
    norm.extend_from_slice(&text[last..]);
    let wre = re(VARIABLE_WORD);
    let Some(target) = fullmatch(&[&cs(VARIABLE_WORD)], 0, &norm) else { return Ok(None) };
    let tslot = py_int(grp(&norm, &target, wre.names["slot"]).unwrap(), 10).ok_or(())?;
    let Some(part) = view(source, name) else { return Ok(None) };
    let start = part.opening + 1;
    let Some(end) = part.clean[start..part.end].iter().rposition(|&c| c == '}').map(|i| i + start) else { return Ok(None) };
    let bp = VARIABLE_BODY.replace("IDENT", IDENT).replace("NUMBER", NUMBER);
    let bre = rx(&[&cs(&bp)], VERBOSE);
    let body = &part.clean[start..end];
    let Some(d) = fullmatch(&[&cs(&bp)], VERBOSE, body) else { return Ok(None) };
    let g = |k: &str| tx(grp(body, &d, bre.names[k]).unwrap());
    if int_of(&cs(&g("slot")))? != tslot {
        return Ok(None);
    }
    let (cursor, output, high, first, low) = (g("input"), g("out"), g("high"), g("byte"), g("next"));
    let mut uniq = vec![&cursor, &output, &high, &first, &low];
    uniq.sort();
    uniq.dedup();
    if uniq.len() != 5 {
        return Ok(None);
    }
    let sp = format!(
        r"\bvoid\s*\*\s*{n}\(\s*void\s*\*\s*{output}\s*,\s*(?P<type>void\s*\*)\s*{cursor}\s*\)\s*$"
    );
    let sre = re(&sp);
    let Some(sig) = sre.search(&part.clean[..part.opening], 0) else { return Ok(None) };
    let gt = sre.names["type"];
    let (ts, te) = (sig[2 * gt].unwrap(), sig[2 * gt + 1].unwrap());
    let fld = format!("M2C_FIELD({output}, s16 *, {})", g("slot"));
    let width = g("width");
    let new = format!(
        "\n    {width} {high};\n    u8 {first};\n    s32 {low};\n    {first} = *{cursor}++;\n    if ((u32) ({first} & 0xFF) < 0x80U) {{\n        {fld} = (s16) {first};\n    }} else {{\n        {high} = ({first} & 0x7F) << 8;\n        {fld} = {high};\n        {low} = *{cursor}++;\n        {fld} = (s16) ({high} + {low});\n    }}\n    return {cursor};\n"
    );
    Ok(Some(edit(source, &[(ts, te, cs("u8 *")), (start, end, cs(&new))])))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let wrap = |r: R<Option<Text>>| match r {
        Err(()) => "ni".to_string(),
        Ok(v) => opt(v, |t| s(&t)),
    };
    match name {
        "byte_cursor_postincrements.applies" => Some(match applies(&text(a[0])) {
            Ok(v) => b(v),
            Err(()) => "ni".into(),
        }),
        "byte_cursor_postincrements.rewrite" => {
            let header = if a.len() > 3 { text(a[3]) } else { vec![] };
            Some(wrap(rewrite(&text(a[0]), &text(a[1]), &text(a[2]), &header)))
        }
        _ => None,
    }
}
