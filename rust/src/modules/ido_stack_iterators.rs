//! ido_stack_iterators.py: restore typed cursors and local records split into stack words by m2c.
//! The patterns are the Python module's own, copied expanded (generated from the compiled patterns). The outer `None` of
//! `rewrite`/`applies` (`ni`): Python would raise (an index past the listing, a number beyond `i128`).
use super::ido_mapped_poll::{decimal, fullmatch, indent, search, words, Named};
use super::integer_repair_support::{integer, view};
use super::mips_returns::instructions;
use super::pattern_repairs::{close, contains, re, slice};
use super::{cs, escape};

type Text = Vec<char>;

const CALLS: &str = r##"jal (?P<start>[A-Za-z_]\w*)\nor \$a1, (?P<req>\$s[0-7]), \$zero\nor \$a0, (?P<iter_reg>\$s[0-7]), \$zero\njal (?P<read>[A-Za-z_]\w*)\nor \$a1, (?P<record_reg>\$s[0-7]), \$zero\n"##;
const NEXT: &str = r##"lw (?P<head>\$\w+), (?P<stride>\d+)\((?P<base>\$s[0-7])\)\naddiu (?P=base), (?P=base), (?P=stride)\nbnel (?P=head), \$zero, \.L(?P<back>[0-9a-fA-F]{8})\n"##;
const SCAN: &str = r##"M2C_UNK (?P<it>sp[0-9A-Fa-f]+); M2C_UNK (?P<buffer>sp[0-9A-Fa-f]+); M2C_UNK (?P<record>sp[0-9A-Fa-f]+); (?P<slot_type>[A-Za-z_]\w*) \*(?P<slot>[A-Za-z_]\w*); s32 (?P<next>[A-Za-z_]\w*); s32 (?P<cursor>[A-Za-z_]\w*); (?P=cursor) = (?P<global>[A-Za-z_]\w*); if \(\*(?P=cursor) != 0\) \{ do \{ (?P<start>[A-Za-z_]\w*)\(&(?P=it), \(void \*\) (?P=cursor)\); if \((?P<read>[A-Za-z_]\w*)\(&(?P=it), &(?P=record)\) != 0\) \{ do \{ if \((?P<index>sp[0-9A-Fa-f]+) >= 0\) \{ (?P=slot) = &\(&(?P<table>[A-Za-z_]\w*)\)\[(?P=index)\]; (?P<copy>[A-Za-z_]\w*)\(&(?P=slot)->(?P<member>[A-Za-z_]\w*)\[(?P<byte>(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*)\], &(?P=buffer)\); M2C_FIELD\((?P=slot), s32 \*, (?P<store>(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*)\) = (?P<word>sp[0-9A-Fa-f]+); \} (?P<advance>[A-Za-z_]\w*)\(&(?P=it)\); \} while \((?P=read)\(&(?P=it), &(?P=record)\) != 0\); \} (?P=next) = M2C_FIELD\((?P=cursor), s32 \*, (?P<stride>(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*)\); (?P=cursor) \+= (?P=stride); \} while \((?P=next) != 0\); \}"##;
const LOOKUP: &str = r##"M2C_UNK (?P<it>sp[0-9A-Fa-f]+); M2C_UNK (?P<buffer>sp[0-9A-Fa-f]+); M2C_UNK (?P<record>sp[0-9A-Fa-f]+); s32 \*(?P<slot>[A-Za-z_]\w*); s32 (?P<item>[A-Za-z_]\w*); s32 (?P<next>[A-Za-z_]\w*); s32 (?P<cursor>[A-Za-z_]\w*); s32 (?P<index_local>[A-Za-z_]\w*); u8 \*(?P<out_cursor>[A-Za-z_]\w*); u8 (?P<c>[A-Za-z_]\w*); u8 (?P<last>[A-Za-z_]\w*); (?P=slot) = &(?P<table>[A-Za-z_]\w*)\[(?P<key>[A-Za-z_]\w*)\]; (?P=item) = \*(?P=slot); (?P=cursor) = (?P<global>[A-Za-z_]\w*); if \((?P=item) != 0\) \{ (?P=c) = M2C_FIELD\((?P=item), u8 \*, (?P<byte>(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*)\); (?P=index_local) = 0; \*(?P<out>[A-Za-z_]\w*) = (?P=c); if \((?P=c) != 0\) \{ (?P=out_cursor) = (?P=out); do \{ (?P=index_local) \+= 1; (?P=out_cursor) \+= 1; (?P=last) = M2C_FIELD\(\(\*(?P=slot) \+ (?P=index_local)\), u8 \*, (?P=byte)\); \*(?P=out_cursor) = (?P=last); \} while \((?P=last) != 0\); \} return (?P<cached>\d+); \} if \(\*(?P=cursor) != 0\) \{ (?P<outer>loop_\d+): (?P<start>[A-Za-z_]\w*)\(&(?P=it), \(void \*\) (?P=cursor)\); if \((?P<read>[A-Za-z_]\w*)\(&(?P=it), &(?P=record)\) != 0\) \{ (?P<inner>loop_\d+): if \((?P<index>sp[0-9A-Fa-f]+) == (?P=key)\) \{ (?P<copy>[A-Za-z_]\w*)\((?P=out), &(?P=buffer)\); return (?P<found>\d+); \} if \((?P<advance>[A-Za-z_]\w*)\(&(?P=it)\) < 0\) \{ return (?P<failure>[A-Za-z_]\w*); \} if \((?P=read)\(&(?P=it), &(?P=record)\) == 0\) \{ goto (?P<finish>block_\d+); \} goto (?P=inner); \} (?P=finish): (?P<cleanup>[A-Za-z_]\w*)\(&(?P=it)\); (?P=next) = M2C_FIELD\((?P=cursor), s32 \*, (?P<stride>(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*)\); (?P=cursor) \+= (?P=stride); if \((?P=next) == 0\) \{ goto (?P<done>block_\d+); \} goto (?P=outer); \} (?P=done): return 0;"##;
const ENCODED: &str = r##"/\*\s*[0-9a-fA-F]+\s+([0-9a-fA-F]{8})\s+([0-9a-fA-F]{8})\s*\*/"##;
const WORD: &str = r##"lw \$\w+, (\d+)\(\$sp\)"##;

const SAVE: &str = r"\$s[0-7]";
const REG: &str = r"\$\w+";

struct Target {
    text: Text,
    start: String,
    read: String,
    stride: String,
    symbol: String,
    record: i128,
    iter: i128,
    state_size: i128,
}

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn hex(t: &str) -> Option<i128> {
    i128::from_str_radix(t, 16).ok()
}

/// `_target(asm)`. Outer `None`: Python raises; inner `None`: not a target.
fn target(asm: &[char]) -> Option<Option<Target>> {
    if asm.is_empty() || !contains(asm, "bnel") || !contains(asm, "jal") {
        return Some(None);
    }
    let rows = instructions(asm);
    if !(30..=128).contains(&rows.len()) {
        return Some(None);
    }
    let mut joined: Text = vec![];
    for (k, r) in rows.iter().enumerate() {
        if k > 0 {
            joined.push('\n');
        }
        joined.extend(words(r));
    }
    joined.push('\n');
    let text = decimal(&joined);
    let Some(calls) = search(CALLS, 0, &text, 0) else { return Some(None) };
    let Some(tail) = search(NEXT, 0, &text, calls.whole().1) else { return Some(None) };
    let Some(frame) = search(r"(?m)^addiu \$sp, \$sp, -(\d+)$", 0, &text, 0) else { return Some(None) };
    if tail.g("base") != calls.g("req") {
        return Some(None);
    }
    let addresses = re(ENCODED).find_all(asm);
    if addresses.len() != rows.len() {
        return Some(None);
    }
    let nl_before = |at: usize| text[..at].iter().filter(|&&c| c == '\n').count();
    let group = |m: &Vec<Option<usize>>, k: usize| st(&asm[m[2 * k].unwrap()..m[2 * k + 1].unwrap()]);
    let entry = hex(&group(addresses.get(nl_before(calls.whole().0))?, 1))?;
    let pc = hex(&group(addresses.get(nl_before(tail.whole().0) + 2)?, 1))?;
    let word = hex(&group(addresses.get(nl_before(tail.whole().0) + 2)?, 2))?;
    let mut displacement = word & 0xFFFF;
    if displacement & 0x8000 != 0 {
        displacement -= 0x10000;
    }
    if word >> 26 != 0x15 || pc + 4 + 4 * displacement != entry || hex(&tail.s("back"))? != entry {
        return Some(None);
    }
    let prefix = &text[..calls.whole().0];
    let req = st(&escape(calls.g("req")));
    let ident = r"[A-Za-z_]\w*";
    let Some(global_load) = search(&format!(r"(?m)^lw {req}, %lo\(({ident})\)\({req}\)$"), 0, prefix, 0) else { return Some(None) };
    if re(&format!(r"lw {REG}, 0\({req}\)")).search(prefix, 0).is_none() {
        return Some(None);
    }
    let mut offs = vec![];
    for key in ["record", "iter"] {
        let reg = st(&escape(calls.g(&format!("{key}_reg"))));
        let Some(m) = search(&format!(r"(?m)^addiu {reg}, \$sp, (\d+)$"), 0, prefix, 0) else { return Some(None) };
        let (a, b) = (m.m[2].unwrap(), m.m[3].unwrap());
        offs.push(st(&prefix[a..b]).parse::<i128>().ok()?);
    }
    let (record, iter) = (offs[0], offs[1]);
    let stride: i128 = tail.s("stride").parse().ok()?;
    let fr = {
        let (a, b) = (frame.m[2].unwrap(), frame.m[3].unwrap());
        st(&text[a..b]).parse::<i128>().ok()?
    };
    let state_size = (fr - iter) & !7;
    if !(8..=128).contains(&stride) || stride % 4 != 0 || !(16..=128).contains(&state_size) || !(16 <= record && record < iter) || record % 4 != 0 || iter % 4 != 0 {
        return Some(None);
    }
    let symbol = {
        let (a, b) = (global_load.m[2].unwrap(), global_load.m[3].unwrap());
        st(&prefix[a..b])
    };
    Some(Some(Target { start: calls.s("start"), read: calls.s("read"), stride: tail.s("stride"), symbol, record, iter, state_size, text: text.clone() }))
}

/// `applies(asm)`. `None`: Python raises.
pub fn applies(asm: &[char]) -> Option<bool> {
    Some(target(asm)?.is_some())
}

fn word_at(text: &[char], slot: i128) -> bool {
    re(&format!(r"lw {REG}, (\d+)\(\$sp\)")).find_all(text).iter().any(|m| st(&text[m[2].unwrap()..m[3].unwrap()]).parse::<i128>().ok() == Some(slot))
}

/// `rewrite(source, name, asm, header='')`. Outer `None`: Python raises.
pub fn rewrite(source: &[char], name: &[char], asm: &[char], header: &[char]) -> Option<Option<Text>> {
    let mut both = source.to_vec();
    both.extend_from_slice(header);
    if source.is_empty() || !contains(source, "M2C_UNK sp") || contains(&both, "_m2c_iter_") {
        return Some(None);
    }
    let Some(t) = target(asm)? else { return Some(None) };
    let Some(part) = view(source, name) else { return Some(None) };
    let Some(end) = close(&part.clean, part.opening, '{', '}') else { return Some(None) };
    let clean = words(slice(&part.clean, part.opening + 1, end - 1));
    let scan = fullmatch(SCAN, 0, &clean);
    let is_scan = scan.is_some();
    let Some(draft) = scan.or_else(|| fullmatch(LOOKUP, 0, &clean)) else { return Some(None) };
    let mut slots = vec![];
    for key in ["it", "record", "buffer", "index"] {
        slots.push(hex(&draft.s(key)[2..])?);
    }
    let (it, record, buffer, index) = (slots[0], slots[1], slots[2], slots[3]);
    if it != t.iter || record != t.record || index != record + 4 || draft.s("global") != t.symbol || integer(draft.g("stride"))? != t.stride.parse::<i128>().ok()?
        || draft.s("start") != t.start || draft.s("read") != t.read
    {
        return Some(None);
    }
    if !word_at(&t.text, index) || ["copy", "advance"].iter().any(|k| !contains(&t.text, &format!("jal {}\n", draft.s(k)))) {
        return Some(None);
    }
    if re(&format!(r"\b{}\b", st(&escape(draft.g("index"))))).search(header, 0).is_some() {
        return Some(None);
    }
    let body = if is_scan { scan_body(&draft, it, record, buffer, &t, header)? } else { lookup_body(&draft, record, buffer, it, &t, &part.clean[..part.opening], name)? };
    let Some(body) = body else { return Some(None) };
    let mut out = source[..part.opening + 1].to_vec();
    out.push('\n');
    out.extend(indent(&cs(&body), "    "));
    out.push('\n');
    out.extend_from_slice(&source[end - 1..]);
    Some(Some(out))
}

fn scan_body(d: &Named, it: i128, record: i128, buffer: i128, t: &Target, header: &[char]) -> Option<Option<String>> {
    let scratch = it - buffer;
    let word = hex(&d.s("word")[2..])?;
    let byte = integer(d.g("byte"))?;
    let store = integer(d.g("store"))?;
    if buffer != record + 12 || !(8..=128).contains(&scratch) || word != it + 4 || !word_at(&t.text, word)
        || re(&format!(r"\b{}\b", st(&escape(d.g("word"))))).search(header, 0).is_some()
        || re(&format!(r"addiu {SAVE}, \$sp, {buffer}\n")).search(&t.text, 0).is_none()
        || re(&format!(r"jal {}\naddiu \$a0, {SAVE}, {byte}\nlw (?P<word>{REG}), {word}\(\$sp\)\nsw (?P=word), {store}\({SAVE}\)", d.s("copy"))).search(&t.text, 0).is_none()
    {
        return Some(None);
    }
    let stride = integer(d.g("stride"))?;
    let g = |k: &str| d.s(k);
    let lines = [
        format!("struct {{ s32 start; s32 word; u8 rest[{}]; }} _m2c_iter_state;", t.state_size - 8),
        format!("u8 _m2c_iter_scratch[{scratch}];"),
        "struct { s32 start; s32 index; s32 end; } _m2c_iter_record;".into(),
        format!("struct {{ s32 head; u8 rest[{}]; }} *{};", stride - 4, g("cursor")),
        format!("{} *{};", g("slot_type"), g("slot")),
        String::new(),
        format!("{} = (void *){};", g("cursor"), g("global")),
        format!("for (; {c}->head != 0; {c}++) {{", c = g("cursor")),
        format!("    {}((void *)&_m2c_iter_state, (void *){});", g("start"), g("cursor")),
        format!("    while ({}((void *)&_m2c_iter_state, (void *)&_m2c_iter_record) != 0) {{", g("read")),
        "        if (_m2c_iter_record.index >= 0) {".into(),
        format!("            {} = &(&{})[_m2c_iter_record.index];", g("slot"), g("table")),
        format!("            {}(&{}->{}[{}], _m2c_iter_scratch);", g("copy"), g("slot"), g("member"), g("byte")),
        format!("            M2C_FIELD({}, s32 *, {}) = _m2c_iter_state.word;", g("slot"), g("store")),
        "        }".into(),
        format!("        {}((void *)&_m2c_iter_state);", g("advance")),
        "    }".into(),
        "}".into(),
    ];
    Some(Some(lines.join("\n")))
}

fn lookup_body(d: &Named, record: i128, buffer: i128, it: i128, t: &Target, head: &[char], name: &[char]) -> Option<Option<String>> {
    let size = it - buffer - 8;
    let byte = integer(d.g("byte"))?;
    let signature = search(&format!(r"\b{}\(\s*u8\s*\*\s*{},\s*s32\s+{}\s*\)\s*$", st(&escape(name)), d.s("out"), d.s("key")), 0, head, 0);
    if signature.is_none() || !(4..=128).contains(&size) || size % 4 != 0 || buffer != record + 12
        || re(&format!(r"jal {}\naddiu \$a1, \$sp, {buffer}\n", d.s("copy"))).search(&t.text, 0).is_none()
        || re(&format!(r"jal {}\nor \$a0, {SAVE}, \$zero\n", d.s("cleanup"))).search(&t.text, 0).is_none()
        || re(&format!(r"lbu \$v0, {byte}\({REG}\)")).find_all(&t.text).len() != 2
    {
        return Some(None);
    }
    let stride = integer(d.g("stride"))?;
    let g = |k: &str| d.s(k);
    let lines = [
        format!("struct {{ s32 head; u8 rest[{}]; }} *{};", stride - 4, g("cursor")),
        format!("struct {{ s32 start; s32 word; u8 rest[{}]; }} _m2c_iter_state;", t.state_size - 8),
        "u8 *_m2c_iter_slot;".into(),
        format!("s32 {};", g("index_local")),
        format!("struct {{ s32 start; s32 index; s32 end; u8 name[{size}]; }} _m2c_iter_record;"),
        format!("u8 {};", g("c")),
        String::new(),
        format!("_m2c_iter_slot = (u8 *){}[{}];", g("table"), g("key")),
        format!("{} = (void *){};", g("cursor"), g("global")),
        "if (_m2c_iter_slot != 0) {".into(),
        format!("    {} = _m2c_iter_slot[{}];", g("c"), g("byte")),
        format!("    {} = 0;", g("index_local")),
        format!("    {}[0] = {};", g("out"), g("c")),
        format!("    if ({} != 0) {{", g("c")),
        "        do {".into(),
        format!("            {}++;", g("index_local")),
        format!("            {} = ((u8 *){}[{}])[{} + {}];", g("c"), g("table"), g("key"), g("index_local"), g("byte")),
        format!("            {}[{}] = {};", g("out"), g("index_local"), g("c")),
        format!("        }} while ({} != 0);", g("c")),
        "    }".into(),
        format!("    return {};", g("cached")),
        "}".into(),
        format!("for (; {c}->head != 0; {c}++) {{", c = g("cursor")),
        format!("    {}((void *)&_m2c_iter_state, (void *){});", g("start"), g("cursor")),
        format!("    while ({}((void *)&_m2c_iter_state, (void *)&_m2c_iter_record) != 0) {{", g("read")),
        format!("        if (_m2c_iter_record.index == {}) {{", g("key")),
        format!("            {}({}, _m2c_iter_record.name);", g("copy"), g("out")),
        format!("            return {};", g("found")),
        "        }".into(),
        format!("        if ({}((void *)&_m2c_iter_state) < 0) {{", g("advance")),
        format!("            return {};", g("failure")),
        "        }".into(),
        "    }".into(),
        format!("    {}((void *)&_m2c_iter_state);", g("cleanup")),
        "}".into(),
        "return 0;".into(),
    ];
    Some(Some(lines.join("\n")))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ido_stack_iterators.applies" => Some(if a[0] == "none" { "ni".into() } else { applies(&text(a[0])).map_or("ni".into(), b) }),
        "ido_stack_iterators.rewrite" => {
            if a[..4].iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            Some(rewrite(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3])).map_or("ni".into(), |x| opt(x, |t| s(&t))))
        }
        _ => None,
    }
}
