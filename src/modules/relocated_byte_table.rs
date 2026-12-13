//! relocated_byte_table.py: recover separate byte-table and output-buffer objects in a KMC remainder loop.
//! `applies(asm)`, `rewrite(source, name, asm, header='', resolve=None)`; `resolve` is a symbol-address lookup (the
//! Python returns `None` without one). `Err(())`: the Python raises or reads its arguments in its own way
//! (non-ASCII digit after `$`, an unparsable offset, an address field longer than the port reads, a negative address).
use super::csource::{find, splitlines};
use super::integer_repair_support::{edit, integer, view, IDENT, NUMBER};
use super::mips::abi_register_names;
use super::mips_addresses::addresses;
use super::pattern_repairs::{finditer, group, re, re_m, slice, span};
use super::uncached_read_repairs::squash;
use super::wave3_m_util::sub;
use super::escape;
use super::cs;

type Text = Vec<char>;

const LABEL: &str = r"\.L\w+";
const ZERO: &str = r"(?:0x0|0)?";

fn has(t: &[char], p: &str) -> bool {
    t.windows(p.len()).any(|w| w.iter().copied().eq(p.chars()))
}

/// `_target(asm)`: the witness match, as the cleaned listing it was found in and its captures plus the regex's names.
pub struct Target {
    pub text: Text,
    pub caps: Vec<Option<usize>>,
    pub names: std::collections::HashMap<String, usize>,
}

impl Target {
    fn get(&self, k: &str) -> Option<Text> {
        let n = self.names[k];
        match (self.caps[2 * n], self.caps[2 * n + 1]) {
            (Some(a), Some(b)) => Some(self.text[a..b].to_vec()),
            _ => None,
        }
    }
}

pub fn target(asm: &[char]) -> Result<Option<Target>, ()> {
    if !has(asm, "divu") || !has(asm, "lbu") || !has(asm, "%hi(") {
        return Ok(None);
    }
    let comment = re(r"/\*[^\n]*?\*/|#.*");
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
        r"^lui \$a2, %hi\((?P<buffer>{IDENT})(?: \+ (?P<bufferoff>{NUMBER}))?\)\naddiu \$a2, \$a2, %lo\((?P=buffer)(?(bufferoff) \+ (?:(?P=bufferoff)|\((?P=bufferoff) & 0xFFFF\)))\)\n(?P<loop>{LABEL}):\ndivu \$zero, \$a0, \$a1\nbnez \$a1, (?P<divide>{LABEL})\nnop\nbreak (?:7|0x7)\n(?P=divide):\nmflo \$a0\nmfhi \$v1\nlui \$v0, %hi\((?P<table>{IDENT})(?: \+ (?P<tableoff>{NUMBER}))?\)\nlw \$v0, %lo\((?P=table)(?(tableoff) \+ (?P=tableoff))\)\(\$v0\)\naddu \$v0, \$v0, \$v1\nlbu \$v0, {ZERO}\(\$v0\)\naddiu \$a2, \$a2, -(?:1|0x1)\nbnez \$a0, (?P=loop)\nsb \$v0, {ZERO}\(\$a2\)\njr \$ra\n(?:addu \$v0, \$a2, \$zero|move \$v0, \$a2)$"
    ));
    Ok(witness.search(&joined, 0).map(|caps| Target { text: joined, caps, names: witness.names.clone() }))
}

/// `applies(asm)`.
pub fn applies(asm: &[char]) -> Result<bool, ()> {
    Ok(target(asm)?.is_some())
}

/// `_address(resolve, name, offset)`: `base + integer(offset or '0')`, `None` when the symbol has no address.
fn address(resolve: &dyn Fn(&[char]) -> Option<i128>, name: &[char], offset: Option<&[char]>) -> Result<Option<i128>, ()> {
    let Some(base) = resolve(name) else { return Ok(None) };
    let zero = cs("0");
    let off = match offset {
        Some(o) if !o.is_empty() => o,
        _ => &zero[..],
    };
    Ok(Some(base + integer(off).ok_or(())?))
}

/// `rewrite(source, name, asm, header='', resolve=None)`.
pub fn rewrite(source: &[char], name: &[char], asm: &[char], header: &[char], resolve: Option<&dyn Fn(&[char]) -> Option<i128>>) -> Result<Option<Text>, ()> {
    let Some(resolve) = resolve else { return Ok(None) };
    if !has(source, "M2C_FIELD") {
        return Ok(None);
    }
    let Some(tgt) = target(asm)? else { return Ok(None) };
    let Some(part) = view(source, name) else { return Ok(None) };
    let clean = &part.clean;
    let start = part.opening + 1;
    let buffer_rx = re_m(&format!(
        r"^[ \t]*var_a2 = (?:(?&)(?P<raw>{IDENT}) \+ (?P<rawoff>{NUMBER})|\(void \*\)\(&(?P<cast>{IDENT})\); var_a2 = \(void \*\)\(\(char \*\)var_a2 \+ \(s32\)\((?P<castoff>{NUMBER})\)\));"
    ));
    let lookup_rx = re(&format!(
        r"(?<== )\*(?:\(s32 \*\))?\(M2C_FIELD\(&(?P<table>{IDENT}), s32 \*, (?P<offset>{NUMBER})\) \+ temp_hi\)(?=;)"
    ));
    let buffers = finditer(&buffer_rx, clean, start, part.end);
    let lookups = finditer(&lookup_rx, clean, start, part.end);
    if buffers.len() != 1 || lookups.len() != 1 {
        return Ok(None);
    }
    let (buffer, lookup) = (&buffers[0], &lookups[0]);
    let (bs, be) = span(buffer, 0);
    let (ls, le) = span(lookup, 0);
    if be >= ls || re(r"\btemp_hi = var_a0 % arg1;\s+var_a0 = var_a0 / arg1;").search(slice(clean, be, ls), 0).is_none() {
        return Ok(None);
    }
    if re(r"\b(?:u8|char) \*var_a2;").search(slice(clean, start, bs), 0).is_none() {
        return Ok(None);
    }
    let bg = |k: &str| -> Option<Text> {
        let n = buffer_rx.names[k];
        buffer[2 * n].map(|a| clean[a..buffer[2 * n + 1].unwrap()].to_vec())
    };
    let lg = |k: &str| group(clean, lookup, lookup_rx.names[k]).to_vec();
    let bname = bg("raw").or_else(|| bg("cast")).unwrap();
    let boff = bg("rawoff").or_else(|| bg("castoff"));
    let buffer_addr = address(resolve, &bname, boff.as_deref())?;
    let table_addr = address(resolve, &lg("table"), Some(&lg("offset")))?;
    let raw = addresses(asm).ok_or(())?;
    let known = |a: Option<i128>| a.is_some_and(|x| i64::try_from(x).is_ok_and(|v| raw.contains(&v)));
    if buffer_addr == table_addr || !known(buffer_addr) || !known(table_addr) {
        return Ok(None);
    }
    let (buffer_addr, table_addr) = (buffer_addr.unwrap(), table_addr.unwrap());
    let t_buffer = tgt.get("buffer").unwrap();
    if buffer_addr != address(resolve, &t_buffer, tgt.get("bufferoff").as_deref())?.unwrap_or(i128::MIN) {
        return Ok(None);
    }
    let t_table = tgt.get("table").unwrap();
    if table_addr != address(resolve, &t_table, tgt.get("tableoff").as_deref())?.unwrap_or(i128::MIN) {
        return Ok(None);
    }
    if buffer_addr < 0 || table_addr < 0 {
        return Err(());
    }
    let buffer_alias = cs(&format!("D_{buffer_addr:08X}"));
    let table_alias = cs(&format!("D_{table_addr:08X}"));
    let mut both = source.to_vec();
    both.push('\n');
    both.extend_from_slice(header);
    for (alias, addr) in [(&buffer_alias, buffer_addr), (&table_alias, table_addr)] {
        let a: String = escape(alias).iter().collect();
        if resolve(alias) != Some(addr) || re(&format!(r"\b{a}\b")).search(&both, 0).is_some() {
            return Ok(None);
        }
    }
    let declaration = find(source, name).unwrap().0;
    let region = slice(clean, bs, be);
    let indentation: Text = match region.windows(6).position(|w| w.iter().copied().eq("var_a2".chars())) {
        Some(p) => region[..p].to_vec(),
        None => region.to_vec(),
    };
    let s = |t: &[char]| t.iter().collect::<String>();
    let mut b_rep = indentation;
    b_rep.extend(cs("var_a2 = "));
    b_rep.extend_from_slice(&buffer_alias);
    b_rep.push(';');
    let mut l_rep = table_alias.clone();
    l_rep.extend(cs("[temp_hi]"));
    let decl = cs(&format!("extern u8 {}[];\nextern u8 *{};\n\n", s(&buffer_alias), s(&table_alias)));
    Ok(Some(edit(source, &[(declaration, declaration, decl), (bs, be, b_rep), (ls, le, l_rep)])))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "relocated_byte_table.applies" => Some(applies(&text(a[0])).map_or("ni".into(), b)),
        "relocated_byte_table.rewrite" => {
            let table: Option<Vec<(Text, i128)>> = if a[4] == "none" {
                None
            } else {
                Some(items(a[4]).iter().map(|p| {
                    let kv = items(p);
                    (text(kv[0]), kv[1].parse::<i128>().unwrap())
                }).collect())
            };
            let lookup = |sym: &[char]| table.as_ref().and_then(|t| t.iter().find(|(k, _)| k == sym).map(|(_, v)| *v));
            let resolve: Option<&dyn Fn(&[char]) -> Option<i128>> = if table.is_some() { Some(&lookup) } else { None };
            Some(rewrite(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3]), resolve).map_or("ni".into(), |r| opt(r, |t| s(&t))))
        }
        _ => None,
    }
}
