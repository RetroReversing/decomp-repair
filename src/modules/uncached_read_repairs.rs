//! uncached_read_repairs.py: restore the typed load and early failure return of a measured uncached read.
//! `applies(asm)`, `rewrite(source, name, asm, resolve=None)`. `resolve` is a symbol-address lookup (`None` = no lookup).
//! `Err(())`: `abi_register_names` keeps the Python (a non-ASCII digit after `$`).
use super::csource::splitlines;
use super::integer_repair_support::{edit, locals_for, refs, view, IDENT};
use super::mips::abi_register_names;
use super::pattern_repairs::{group, re, re_m, rstrip, slice};
use super::wave3_m_util::sub;
use super::{cs, escape};
use crate::scan::py_isspace;

type Text = Vec<char>;

const SAVED: &str = r"\$s[0-7]";
const REG: &str = r"\$\w+";

/// `' '.join(text.split())`.
pub fn squash(t: &[char]) -> Text {
    let mut out: Text = vec![];
    for w in t.split(|c| py_isspace(*c)).filter(|w| !w.is_empty()) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.extend_from_slice(w);
    }
    out
}

/// `_evidence(asm)`: the callee the witness names, or `None`.
pub fn evidence(asm: &[char]) -> Result<Option<Text>, ()> {
    if !asm.windows(10).any(|w| w.iter().copied().eq("D_A0000000".chars())) {
        return Ok(None);
    }
    let comment = re(r"/\*.*?\*/|#.*");
    let named = abi_register_names(asm).ok_or(())?;
    let mut joined: Text = vec![];
    for line in splitlines(&named) {
        let l = squash(&sub(&comment, &[], line, 0));
        if l.is_empty() {
            continue;
        }
        if !joined.is_empty() {
            joined.push('\n');
        }
        joined.extend(l);
    }
    let witness = re_m(&format!(
        r"^jal (?P<callee>{IDENT})\n(?P<delay>nop|(?:addu|move) {SAVED}, \$a1(?:, \$zero)?)\nbnez \$v0, (?P<exit>\.L\w+)\naddiu \$v0, \$zero, -(?:0x)?1\nlui \$v0, %hi\(D_A0000000\)\nor \$v0, (?P<addr>{SAVED}), \$v0\nlw (?P<value>{REG}), %lo\(D_A0000000\)\(\$v0\)\n(?:addu \$v0, \$zero, \$zero|move \$v0, \$zero)\nsw (?P=value), (?:0x0|0)?\((?P<out>{SAVED})\)\n(?P=exit):$"
    ));
    let Some(hit) = witness.search(&joined, 0) else { return Ok(None) };
    let g = |k: &str| group(&joined, &hit, witness.names[k]).to_vec();
    let (addr, out, value, delay) = (g("addr"), g("out"), g("value"), g("delay"));
    let zero = cs("$zero");
    let v0 = cs("$v0");
    if addr == out || value == zero || value == v0 || value == addr || value == out {
        return Ok(None);
    }
    let mut before = joined[..hit[0].unwrap()].to_vec();
    if delay != cs("nop") {
        let o: String = escape(&out).iter().collect();
        let ok = re(&format!(r"(?:(?:addu {o}, \$a1, \$zero|move {o}, \$a1))\Z")).match_at(&delay, 0).is_some_and(|m| m[1] == Some(delay.len()));
        if !ok {
            return Ok(None);
        }
        // The delay slot consumes the original incoming output pointer.
        if re_m(r"^(?:[bj]\w*\s|\w+ \$a1(?:,|$))").search(&before, 0).is_some() {
            return Ok(None);
        }
        before.extend_from_slice(&delay);
        before.push('\n');
    }
    for (address, incoming) in [(&addr, "$a0"), (&out, "$a1")] {
        let reg: String = escape(address).iter().collect();
        let arg: String = escape(&cs(incoming)).iter().collect();
        let moves = re_m(&format!(r"^(?!sw |sd |sh |sb |b\w* |j\w* )\w+ {reg}, [^\n]+")).find_all(&before);
        if moves.len() != 1 {
            return Ok(None);
        }
        let m0 = &before[moves[0][0].unwrap()..moves[0][1].unwrap()];
        let full = re(&format!(r"(?:addu {reg}, {arg}, \$zero|move {reg}, {arg})\Z"));
        if !full.match_at(m0, 0).is_some_and(|m| m[1] == Some(m0.len())) {
            return Ok(None);
        }
    }
    Ok(Some(g("callee")))
}

/// `applies(asm)`.
pub fn applies(asm: &[char]) -> Result<bool, ()> {
    Ok(evidence(asm)?.is_some())
}

/// `rewrite(source, name, asm, resolve=None)`: `resolve` is the symbol lookup, `None` when the Python gets none.
pub fn rewrite(source: &[char], name: &[char], asm: &[char], resolve: Option<&dyn Fn(&[char]) -> Option<i128>>) -> Result<Option<Text>, ()> {
    let has = |t: &[char], p: &str| t.windows(p.len()).any(|w| w.iter().copied().eq(p.chars()));
    if !has(source, "D_A0000000") && !has(source, "0xA0000000") {
        return Ok(None);
    }
    let Some(callee) = evidence(asm)? else { return Ok(None) };
    if let Some(r) = resolve {
        if !matches!(r(&cs("D_A0000000")), None | Some(0xA0000000)) {
            return Ok(None);
        }
    }
    let Some(part) = view(source, name) else { return Ok(None) };
    let clean = &part.clean;
    let n: String = escape(name).iter().collect();
    let signature = re(&format!(r"\bs32\s+{n}\(\s*s32\s+({IDENT}),\s*s32\s*\*\s*({IDENT})\s*\)\s*$")).search(slice(clean, 0, part.opening), 0);
    let Some(signature) = signature else { return Ok(None) };
    let sig_head = slice(clean, 0, part.opening);
    let (sig_addr, sig_out) = (group(sig_head, &signature, 1).to_vec(), group(sig_head, &signature, 2).to_vec());
    let end = rstrip(slice(clean, 0, part.end)).len() as isize - 1;
    if end < 0 {
        return Ok(None);
    }
    let end = end as usize;
    let tail_rx = re(&format!(
        r"(?:(?P<status>{IDENT}) = -1; if \((?P<callee>{IDENT})\(\) == 0\) {{ (?P=status) = 0; \*(?P<out>{IDENT}) = \*(?:\(s32 \*\))?\((?P<addr>{IDENT}) \| (?:\(s32\)\s*&D_A0000000|0xA0000000[Uu]?)\); }} return (?P=status);)\Z"
    ));
    let region = slice(clean, part.opening + 1, end);
    for hit in re_m(&format!(r"^[ \t]*(?={IDENT}\s*=\s*-1\s*;)")).find_all(region) {
        let start = part.opening + 1 + hit[0].unwrap();
        let squashed = squash(slice(clean, start, end));
        let Some(tail) = tail_rx.match_at(&squashed, 0) else { continue };
        if tail[1] != Some(squashed.len()) {
            continue;
        }
        let t = |k: &str| group(&squashed, &tail, tail_rx.names[k]).to_vec();
        if t("callee") != callee || t("addr") != sig_addr || t("out") != sig_out {
            continue;
        }
        let previous = rstrip(slice(clean, part.opening + 1, start));
        if !matches!(previous.last(), Some('}') | Some(';')) {
            continue;
        }
        let status = t("status");
        let local = locals_for(&part).into_iter().find(|d| d.name(&part) == &status[..] && d.type_(&part) == &cs("s32")[..]);
        let Some(local) = local else { continue };
        if refs(&part, &local).iter().any(|(s, _)| *s < start) {
            continue;
        }
        let (c, o, a) = (callee.iter().collect::<String>(), sig_out.iter().collect::<String>(), sig_addr.iter().collect::<String>());
        let body = cs(&format!("    if ({c}() != 0) {{\n        return -1;\n    }}\n    *{o} = *(s32 *)({a} | 0xA0000000);\n    return 0;\n"));
        return Ok(Some(edit(source, &[(local.start, local.end, vec![]), (start, end, body)])));
    }
    Ok(None)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "uncached_read_repairs.applies" => Some(applies(&text(a[0])).map_or("ni".into(), b)),
        "uncached_read_repairs._evidence" => Some(evidence(&text(a[0])).map_or("ni".into(), |r| opt(r, |t| s(&t)))),
        "uncached_read_repairs.rewrite" => {
            let table: Option<Vec<(Text, i128)>> = if a[3] == "none" {
                None
            } else {
                Some(items(a[3]).iter().map(|p| {
                    let kv = items(p);
                    (text(kv[0]), kv[1].parse::<i128>().unwrap())
                }).collect())
            };
            let lookup = |sym: &[char]| table.as_ref().and_then(|t| t.iter().find(|(k, _)| k == sym).map(|(_, v)| *v));
            let resolve: Option<&dyn Fn(&[char]) -> Option<i128>> = if table.is_some() { Some(&lookup) } else { None };
            Some(rewrite(&text(a[0]), &text(a[1]), &text(a[2]), resolve).map_or("ni".into(), |r| opt(r, |t| s(&t))))
        }
        _ => None,
    }
}
