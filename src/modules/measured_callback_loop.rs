//! measured_callback_loop.py: recover a measured indexed callback and its surrounding loop.
//! `applies(asm)` and `rewrite(source, name, asm, header, resolve)`; `resolve` is the caller's symbol-to-address lookup
//! (a Python callable), taken here as a closure. The module_diff stand-in (tests/modgen/measured_callback_loop.py
//! `RESOLVE`, mirrored by `stand_in` below): `D_XXXXXXXX` (8 upper/lower hex digits) -> that address, `sTable`
//! 0x80100000, `sOther` 0x80100100, `sRes` 0x80100200, `sAlt` 0x80100300, anything else unknown (None).
//! Answers: `rewrite` is `Some(None)` for Python's `None` (no candidate), `Some(Some(text))` for a candidate; the outer
//! `None` (`ni`, keep the Python) when an integer literal exceeds 128 bits.
use super::csource::{splitlines, sub};
use super::integer_repair_support::{edit, integer, view, IDENT, NUMBER};
use super::mips::abi_register_names;
use super::pattern_repairs::{finditer, group, lstrip, re, re_m, rstrip, slice, slice_from, span};
use super::{cs, escape};
use crate::scan::py_isspace;

type Text = Vec<char>;
const SAVED: &str = r"\$s[0-7]";
const REG: &str = r"\$\w+";
const PREFIX: &str = "__m2c_callback_";

struct Witness {
    arg: Text,
    offset: Text,
    label: Text,
    slot: Text,
    receive: Text,
    field: Text,
    table: Text,
    addresses: Vec<(Text, Text)>,
    rest: Text,
}

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn has(hay: &[char], needle: &str) -> bool {
    let n: Text = needle.chars().collect();
    hay.windows(n.len()).any(|w| w == n.as_slice())
}
/// `integer(text)`; `None` when it exceeds 128 bits.
fn int(t: &[char]) -> Option<i128> {
    integer(t)
}

/// `_witness(asm)`: outer `None` is `ni`; inner `None` is Python's `None`.
fn witness(asm: &[char]) -> Option<Option<Witness>> {
    if !has(asm, "lhu") || !has(asm, "jalr") || !has(asm, "%hi(") {
        return Some(None);
    }
    let names = abi_register_names(asm)?;
    let comments = re(r"/\*.*?\*/|#.*");
    let mut lines: Vec<Text> = vec![];
    for line in splitlines(&names) {
        let cleaned = sub(&comments, line, &[]);
        let words: Vec<&[char]> = cleaned.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()).collect();
        let joined: Text = words.join(&' ');
        if !joined.is_empty() {
            lines.push(joined);
        }
    }
    let text: Text = lines.join(&'\n');
    let backedge = re_m(&format!(r"^addiu \$a0, ({SAVED}), ({NUMBER})\n(\.L\w+):\naddiu \$a1, \$sp, ({NUMBER})\njal ({IDENT})\n"));
    let Some(lp) = backedge.search(&text, 0) else { return Some(None) };
    let (lstart, lend) = span(&lp, 0);
    let arg = group(&text, &lp, 1).to_vec();
    let (loop_offset, label, slot, receive) = (group(&text, &lp, 2).to_vec(), group(&text, &lp, 3).to_vec(), group(&text, &lp, 4).to_vec(), group(&text, &lp, 5).to_vec());
    let after = slice_from(&text, lend);
    let jump = re_m(&format!(r"^j {}\naddiu \$a0, {}, ({NUMBER})$", esc(&label), esc(&arg))).search(after, 0);
    let Some(jump) = jump else { return Some(None) };
    if int(&loop_offset)? != int(group(after, &jump, 1))? {
        return Some(None);
    }
    let preamble = slice(&text, 0, lstart);
    let body = slice(&text, lend, lend + jump[0].unwrap());
    let a = esc(&arg);
    if re_m(&format!(r"^(?:addu {a}, \$a0, \$zero|move {a}, \$a0)$")).search(preamble, 0).is_none() {
        return Some(None);
    }
    let indexed = re_m(&format!(
        r"^lhu ({REG}), ({NUMBER})\(({SAVED})\)\nlw \$a0, ({NUMBER})\(\$sp\)\nsll \1, \1, 2\naddu \1, \1, ({SAVED})\nlw \1, (?:0x0|0)?\(\1\)\njalr \1\nnop$"
    ));
    let Some(call) = indexed.search(body, 0) else { return Some(None) };
    if group(body, &call, 3) != arg.as_slice() || int(group(body, &call, 4))? != int(&slot)? {
        return Some(None);
    }
    let field = group(body, &call, 2).to_vec();
    let table = group(body, &call, 5).to_vec();
    let prologue = re_m(&format!(r"^lui ({SAVED}), %hi\(({IDENT}(?: \+ {NUMBER})?)\)\naddiu \1, \1, %lo\(\2\)"));
    let found = finditer(&prologue, preamble, 0, preamble.len());
    let mut addresses: Vec<(Text, Text)> = vec![];
    for hit in &found {
        let (reg, expr) = (group(preamble, hit, 1).to_vec(), group(preamble, hit, 2).to_vec());
        match addresses.iter_mut().find(|e| e.0 == reg) {
            Some(e) => e.1 = expr,
            None => addresses.push((reg, expr)),
        }
    }
    if found.len() != addresses.len() || !addresses.iter().any(|e| e.0 == table) {
        return Some(None);
    }
    let rest = slice_from(body, call[1].unwrap()).to_vec();
    Some(Some(Witness { arg, offset: loop_offset, label, slot, receive, field, table, addresses, rest }))
}

/// `applies(asm)`; outer `None` is `ni`.
pub fn applies(asm: &[char]) -> Option<bool> {
    Some(witness(asm)?.is_some())
}

/// `_absolute(expr, resolve)`; outer `None`: a literal beyond 128 bits.
fn absolute(expr: &[char], resolve: &dyn Fn(&[char]) -> Option<i128>) -> Option<Option<i128>> {
    let sep: Text = cs(" + ");
    let (base, offset): (&[char], &[char]) = match expr.windows(3).position(|w| w == sep.as_slice()) {
        Some(p) => (&expr[..p], &expr[p + 3..]),
        None => (expr, &[]),
    };
    let Some(address) = resolve(base) else { return Some(None) };
    let add = if offset.is_empty() { 0 } else { int(offset)? };
    let result = address.checked_add(add)?;
    Some(if (0..=0xFFFF_FFFF).contains(&result) { Some(result) } else { None })
}

/// The `tests/modgen/measured_callback_loop.py` stand-in resolver.
pub fn stand_in(symbol: &[char]) -> Option<i128> {
    let s = st(symbol);
    if let Some(hex) = s.strip_prefix("D_") {
        if hex.len() == 8 && hex.chars().all(|c| c.is_ascii_hexdigit()) {
            return i128::from_str_radix(hex, 16).ok();
        }
    }
    match s.as_str() {
        "sTable" => Some(0x80100000),
        "sOther" => Some(0x80100100),
        "sRes" => Some(0x80100200),
        "sAlt" => Some(0x80100300),
        _ => None,
    }
}

type Binding = (Text, Option<i128>, (usize, usize, Text));

fn base_bindings(
    part: &super::integer_repair_support::View,
    preamble: usize,
    header: &[char],
    addresses: &[Option<i128>],
    table: &[char],
    table_address: Option<i128>,
    resolve: &dyn Fn(&[char]) -> Option<i128>,
) -> Option<Option<Vec<Binding>>> {
    let pattern = re_m(&format!(
        r"^    ({IDENT}) = (?:(?&)({IDENT}) \+ ({NUMBER})|\(\(u8 \*\)&({IDENT}) \+ ({NUMBER})\));"
    ));
    let mut result: Vec<Binding> = vec![];
    for hit in finditer(&pattern, &part.clean, part.opening + 1, preamble) {
        let var = group(&part.clean, &hit, 1).to_vec();
        let (base, offset) = if hit[4].is_some() {
            (group(&part.clean, &hit, 2).to_vec(), group(&part.clean, &hit, 3).to_vec())
        } else {
            (group(&part.clean, &hit, 4).to_vec(), group(&part.clean, &hit, 5).to_vec())
        };
        let mut expr = base.clone();
        expr.extend(cs(" + "));
        expr.extend_from_slice(&offset);
        let address = absolute(&expr, resolve)?;
        if address.is_none() || !addresses.contains(&address) {
            continue;
        }
        let b = esc(&base);
        if re(&format!(r"\bextern M2C_UNK {b};")).search(slice(&part.clean, 0, part.opening), 0).is_none() || re(&format!(r"\b{b}\b")).search(header, 0).is_some() {
            return Some(None);
        }
        let v = esc(&var);
        if re_m(&format!(r"^    void \*{v};$")).search(part.body(), 0).is_none() || re(&format!(r"\b{v}\s*=(?!=)")).find_all(part.body()).len() != 1 {
            return Some(None);
        }
        let text = cs(&format!("    {} = ((u8 *)&{} + {});", st(&var), st(&base), st(&offset)));
        result.push((var, address, (hit[0].unwrap(), hit[1].unwrap(), text)));
    }
    if result.len() != 2 || !result.iter().any(|(v, a, _)| v == table && *a == table_address) {
        return Some(None);
    }
    Some(Some(result))
}

pub fn rewrite(source: &[char], name: &[char], asm: &[char], header: &[char], resolve: Option<&dyn Fn(&[char]) -> Option<i128>>) -> Option<Option<Text>> {
    let none = Some(None);
    let Some(resolve) = resolve else { return none };
    let mut both = source.to_vec();
    both.extend_from_slice(header);
    if !has(source, "goto ") || !has(source, "M2C_FIELD") || has(&both, PREFIX) {
        return none;
    }
    let Some(w) = witness(asm)? else { return none };
    let Some(part) = view(source, name) else { return none };
    let clean = &part.clean;
    let opening = part.opening;
    let end = rstrip(slice(clean, 0, part.end)).len() as isize - 1;
    if end < 0 {
        return none;
    }
    let end = end as usize;
    let inner = slice(clean, opening + 1, end);
    let back_re = re_m(&format!(r"^    ({IDENT}) = ({IDENT}) \+ ({NUMBER});\n    goto ({IDENT});\s*$"));
    let Some(back) = back_re.search(inner, 0) else { return none };
    let (b_cursor, b_arg, b_off, b_label) = (group(inner, &back, 1).to_vec(), group(inner, &back, 2).to_vec(), group(inner, &back, 3).to_vec(), group(inner, &back, 4).to_vec());
    if int(&b_off)? != int(&w.offset)? {
        return none;
    }
    let head = slice(clean, 0, opening);
    if re(&format!(r"\bvoid\s+{}\(void \*{}\)\s*$", esc(name), st(&b_arg))).search(head, 0).is_none() {
        return none;
    }
    let (cu, ar, of, la) = (st(&b_cursor), st(&b_arg), st(&b_off), st(&b_label));
    let begin_re = re_m(&format!(r"^    {cu} = {ar} \+ {of};\n{la}:\n    {}\({cu}, &({IDENT}),", st(&w.receive)));
    let Some(begin) = begin_re.search(clean, 0) else { return none };
    let (bstart, bend) = span(&begin, 0);
    let task = group(clean, &begin, 1).to_vec();
    if !(opening < bstart && bstart < opening + 1 + back[0].unwrap()) {
        return none;
    }
    let pre = slice(clean, opening + 1, bstart);
    let Some(cursor) = re_m(&format!(r"^    void \*{cu};\n")).search(pre, 0) else { return none };
    let body = part.body();
    if re(&format!(r"\b{cu}\b")).find_all(body).len() != 4
        || re(&format!(r"\b{la}\b")).find_all(body).len() != 2
        || re(r"\b(?:continue|break|return)\b").search(slice(clean, bend, end), 0).is_some()
        || re(r"\bgoto\b").find_all(body).len() != 1
    {
        return none;
    }
    // The call: two source shapes; `(arg, field, table, task)` spans.
    let p1 = re(&format!(r"\*\(\(M2C_FIELD\(({IDENT}), u16 \*, ({NUMBER})\) \* 4\) \+ ({IDENT})\)\(({IDENT})\);"));
    let p2 = re(&format!(r"\(\*\(void \(\*\*\)\(void \*\)\)\(\(u8 \*\)({IDENT}) \+ M2C_FIELD\(({IDENT}), u16 \*, ({NUMBER})\) \* 4\)\)\(({IDENT})\);"));
    let mut found: Vec<(usize, usize, Text, Text, Text, Text)> = vec![];
    for hit in finditer(&p1, clean, bend, end) {
        found.push((hit[0].unwrap(), hit[1].unwrap(), group(clean, &hit, 1).to_vec(), group(clean, &hit, 2).to_vec(), group(clean, &hit, 3).to_vec(), group(clean, &hit, 4).to_vec()));
    }
    for hit in finditer(&p2, clean, bend, end) {
        found.push((hit[0].unwrap(), hit[1].unwrap(), group(clean, &hit, 2).to_vec(), group(clean, &hit, 3).to_vec(), group(clean, &hit, 1).to_vec(), group(clean, &hit, 4).to_vec()));
    }
    if found.len() != 1 {
        return none;
    }
    let (c_start, c_end, c_arg, c_field, c_table, c_task) = found.remove(0);
    if c_arg != b_arg || c_task != task || int(&c_field)? != int(&w.field)? {
        return none;
    }
    let table_expr = &w.addresses.iter().find(|e| e.0 == w.table).unwrap().1;
    let table_address = absolute(table_expr, resolve)?;
    let mut all: Vec<Option<i128>> = vec![];
    for (_, expr) in &w.addresses {
        let a = absolute(expr, resolve)?;
        if !all.contains(&a) {
            all.push(a);
        }
    }
    let Some(bindings) = base_bindings(&part, bstart, header, &all, &c_table, table_address, resolve)? else { return none };
    let resident = re(&format!(
        r"M2C_FIELD\({}, void \*\*, ({NUMBER})\) = \(void \*\) \(((?&){IDENT}|\(\(u8 \*\)&{IDENT}) \+ ({NUMBER})\)\)*;",
        st(&c_task)
    ));
    let matches = finditer(&resident, clean, c_end, end);
    if matches.len() != 1 {
        return none;
    }
    let store = &matches[0];
    let (s_start, s_end) = span(store, 0);
    let s_field = group(clean, store, 1).to_vec();
    let s_base = group(clean, store, 2);
    let base = s_base.split(|&c| c == '&').nth(1).unwrap().to_vec();
    let mut expr = base.clone();
    expr.extend(cs(" + "));
    expr.extend_from_slice(group(clean, store, 3));
    let Some(addr) = absolute(&expr, resolve)? else { return none };
    if bindings.iter().any(|b| b.1 == Some(addr)) {
        return none;
    }
    let mut registers: Vec<&Text> = vec![];
    for (reg, e) in &w.addresses {
        if absolute(e, resolve)? == Some(addr) {
            registers.push(reg);
        }
    }
    if registers.len() != 1 {
        return none;
    }
    let destination = re_m(&format!(
        r"^lw \$a0, ({NUMBER})\(\$sp\)\n(?:sw \$a0, {NUMBER}\({SAVED}\)\n)?jal {IDENT}\nsw {}, ({NUMBER})\(\$a0\)$",
        esc(registers[0])
    ));
    let mut any = false;
    for hit in finditer(&destination, &w.rest, 0, w.rest.len()) {
        if int(group(&w.rest, &hit, 1))? == int(&w.slot)? && int(group(&w.rest, &hit, 2))? == int(&s_field)? {
            any = true;
            break;
        }
    }
    if !any {
        return none;
    }
    let alias = format!("D_{addr:08X}");
    let alias_t = cs(&alias);
    let mut sh = source.to_vec();
    sh.push('\n');
    sh.extend_from_slice(header);
    if resolve(&alias_t) != Some(addr) || re(&format!(r"\b{alias}\b")).search(&sh, 0).is_some() {
        return none;
    }

    let top = opening + 1;
    let mut edits: Vec<(usize, usize, Text)> = bindings.iter().map(|b| b.2.clone()).collect();
    edits.push((top + cursor[0].unwrap(), top + cursor[1].unwrap(), cs(&format!("    u8 *{PREFIX}resident;\n"))));
    let prefix = edit(slice(source, 0, bstart), &edits);
    let Some(sig) = re(&format!(r"\bvoid\s+{}\(", esc(name))).search(&prefix, 0) else { return none };
    let mut prefix2 = prefix[..sig[0].unwrap()].to_vec();
    prefix2.extend(cs(&format!("extern u8 {alias};\n")));
    prefix2.extend_from_slice(&prefix[sig[0].unwrap()..]);
    let prefix = prefix2;
    let recv_call: Text = cs(&format!("{}(", st(&w.receive)));
    let body_start = (bstart..clean.len()).find(|&i| clean[i..].starts_with(&recv_call)).unwrap();
    let arg_start = body_start + w.receive.len() + 1;
    let call_text = format!(
        "(*(void (**)(void *))((u8 *){} + M2C_FIELD({}, u16 *, {}) * 4))({});",
        st(&c_table), st(&c_arg), st(&c_field), st(&c_task)
    );
    let active_edits: Vec<(usize, usize, Text)> = vec![
        (arg_start, arg_start + b_cursor.len(), cs(&format!("{} + {}", st(&b_arg), st(&b_off)))),
        (c_start, c_end, cs(&call_text)),
        (s_start, s_end, cs(&format!("M2C_FIELD({}, void **, {}) = {PREFIX}resident;", st(&c_task), st(&s_field)))),
    ];
    let active_full = edit(slice(source, 0, top + back[0].unwrap()), &active_edits);
    let active = slice_from(&active_full, body_start).to_vec();
    let mut padded = cs("    ");
    padded.extend_from_slice(rstrip(&active));
    let mut lines: Vec<Text> = vec![];
    for line in splitlines(&padded) {
        if lstrip(rstrip(line)).is_empty() {
            lines.push(line.to_vec());
        } else {
            let mut l = cs("    ");
            l.extend_from_slice(line);
            lines.push(l);
        }
    }
    let joined: Text = lines.join(&'\n');
    let mut out = prefix;
    out.extend(cs(&format!("    {PREFIX}resident = (u8 *)&{alias};\n    for (;;) {{\n")));
    out.extend_from_slice(&joined);
    out.extend(cs("\n    }\n"));
    out.extend_from_slice(slice_from(source, end));
    Some(Some(out))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_callback_loop.applies" => Some(match applies(&text(a[0])) {
            Some(v) => b(v),
            None => "ni".into(),
        }),
        "measured_callback_loop.rewrite" => {
            let resolver: Option<&dyn Fn(&[char]) -> Option<i128>> = if boolean(a[4]) { Some(&stand_in) } else { None };
            Some(match rewrite(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3]), resolver) {
                Some(v) => opt(v, |t| s(&t)),
                None => "ni".into(),
            })
        }
        _ => None,
    }
}
