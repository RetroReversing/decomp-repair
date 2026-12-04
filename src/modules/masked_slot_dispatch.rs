//! masked_slot_dispatch.py: typed slot and mask tables used by a shared switch guard.
//!
//! `None` / `ni` (keep the Python): `abi_register_names` hands over. `variants`' `read_data` is a closure (`None` for
//! Python's `None`; its answer is the 36 table bytes or `None`).
use super::escape;
use super::integer_repair_support::{edit, view, View, IDENT, NUMBER};
use super::pattern_repairs::{contains, finditer, group, re, span, Edit};
use super::shared_default_drafts::{entries, instructions};
use super::wave6m_util::*;
use std::collections::{BTreeMap, BTreeSet};

type R<T> = Result<T, ()>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

const GROUPS: [(&[u32], u32); 5] = [(&[3, 5], 0x8000), (&[4, 6], 0x4000), (&[10], 0x800), (&[11], 0x2000), (&[9], 0x1000)];

const DISPATCH: &str = r"addiu \$v1, \$s0, -0x3\nsltiu \$v0, \$v1, 0x9\nbeqz \$v0, (\.L\w+)\nsll \$v0, \$v1, 2\naddu \$v0, \$v0, \$(?:fp|s8)\nlw \$v0, 0x0\(\$v0\)\njr \$v0\nnop";

/// `_target(lines)`: (default label, table symbol).
fn target(lines: &[Text]) -> Option<(Text, Text)> {
    let text = join_lines(lines);
    let d = re(DISPATCH).search(&text, 0)?;
    let start = span(&d, 0).0;
    let table = re(&format!(r"lui (\$(?:fp|s8)), %hi\(({IDENT})\)\naddiu \1, \1, %lo\(\2\)")).search(&text[..start], 0)?;
    Some((group(&text, &d, 1).to_vec(), group(&text, &table, 2).to_vec()))
}

/// `applies(asm)`.
pub fn applies(asm: &[char]) -> Option<bool> {
    if !contains(asm, "0x24") || !contains(asm, "sltiu") {
        return Some(false);
    }
    Some(target(&instructions(asm).ok()?.0).is_some())
}

struct Start {
    offset: Text,
    index: Text,
    offset_index: Text,
    stride: Text,
    flag: Text,
    entry: Text,
    state: Text,
    mode: Text,
    offsets: Text,
    masks: Text,
}

struct Source {
    sig_start: usize,
    start: Start,
    flag_off: Text,
    join: Text,
    callee: Text,
    names: Vec<Text>,
    closing: usize,
}

fn labels_of(cases: &[u32]) -> String {
    cases.iter().map(|n| format!("case {n}: ")).collect()
}

/// `_source(part, name)`.
fn source_of(part: &View, name: &[char]) -> Option<Source> {
    let end = part.end.min(part.clean.len());
    let closing = part.clean[part.opening..end].iter().rposition(|&c| c == '}').map(|i| i + part.opening)?;
    let compact = squeeze_ws(&part.clean[part.opening + 1..closing]);
    let nm = s(&escape(name));
    let signature = re(&format!(r"\bvoid\s+{nm}\(([^()]*)\)\s*$")).search(&part.clean[..part.opening], 0);
    let prefix_p = format!(
        r"s32 ({IDENT}); s32 ({IDENT}); s32 ({IDENT}); s32 ({IDENT}); s32 ({IDENT}); \2 = 0; if \(\(s32\) M2C_FIELD\(({IDENT}), u16 \*, 4\) > 0\) \{{ \3 = 0; \4 = 0; do \{{ if \(\((\*\(\3 \+ \(\(M2C_FIELD\(&({IDENT}), u8 \*, ({NUMBER})\) \* 0x22\) \+ &({IDENT})\)\)) >= 0\) && \(({IDENT}) & \*\(&({IDENT}) \+ \(\(\(M2C_FIELD\(&\8, u8 \*, \9\) \* 0x11\) \+ \2\) \* 4\)\)\)\) \{{ switch \(\2\) \{{ "
    );
    let start = re(&prefix_p).match_at(&compact, 0);
    let (Some(start), Some(signature)) = (start, signature) else { return None };
    let sig_text = group(&part.clean, &signature, 1);
    // `signature[1].split(', ')`
    let sep = chars(", ");
    let mut formals: Vec<Text> = vec![];
    let mut at = 0;
    let mut i = 0;
    while i + 2 <= sig_text.len() {
        if sig_text[i..i + 2] == sep[..] {
            formals.push(sig_text[at..i].to_vec());
            at = i + 2;
            i += 2;
        } else {
            i += 1;
        }
    }
    formals.push(sig_text[at..].to_vec());
    let names: Vec<Text> = formals
        .iter()
        .map(|p| {
            let last = p.iter().rposition(|&c| c == ' ').map_or(&p[..], |i| &p[i + 1..]);
            let k = last.iter().position(|&c| c != '*').unwrap_or(last.len());
            last[k..].to_vec()
        })
        .collect();
    let g = |k: usize| group(&compact, &start, k).to_vec();
    let (obj, mask) = (g(6), g(11));
    let mut uniq: Vec<&Text> = vec![];
    for n in &names {
        if !uniq.contains(&n) {
            uniq.push(n);
        }
    }
    if (names.len() != 5 && names.len() != 6) || uniq.len() != names.len() || names[0] != obj || names[4] != mask {
        return None;
    }
    let ident_full = re(&format!(r"(?:{IDENT})\Z"));
    if names.iter().any(|n| ident_full.match_at(n, 0).is_none()) {
        return None;
    }
    let extra = names.len() == 6;
    let (o, a, b, c, m) = (s(&names[0]), s(&names[1]), s(&names[2]), s(&names[3]), s(&names[4]));
    let mut types = vec![format!("void *{o}"), format!("s32 {a}"), format!("{} {b}", if extra { "M2C_UNK" } else { "s32" }), format!("M2C_UNK {c}"), format!("s32 {m}")];
    if extra {
        types.push(format!("s32 {}", s(&names[5])));
    }
    if formals.len() != types.len() || formals.iter().zip(&types).any(|(f, t)| f.iter().copied().ne(t.chars())) {
        return None;
    }
    let st = Start {
        offset: g(1),
        index: g(2),
        offset_index: g(3),
        stride: g(4),
        flag: g(5),
        entry: g(7),
        state: g(8),
        mode: g(9),
        offsets: g(10),
        masks: g(12),
    };
    let (flag, state, stride) = (s(&st.flag), s(&st.state), s(&st.stride));
    let field = |off: &str| format!(r"{flag} = M2C_FIELD\(&{state}, u16 \*, {off}\) & ");
    let mut args = vec![format!("M2C_FIELD({o}, s32 *, 0) + {stride}"), format!("{a} + {}", s(&st.offset))];
    if extra {
        args.extend([b.clone(), c.clone(), format!("{} + {}", s(&names[5]), s(&st.offset))]);
    } else {
        args.extend([format!("{b} + {}", s(&st.offset)), c.clone()]);
    }
    let esc_args = s(&escape(&chars(&args.join(", "))));
    let common = format!(
        r"({IDENT}): if \({flag} == 0\) \{{ default: {} = {} \* 4; ({IDENT})\({esc_args}\); \}} break; ",
        s(&st.offset),
        s(&escape(&st.entry))
    );
    let (first_cases, first_mask) = GROUPS[0];
    let first_p = format!("{}{}0x{first_mask:X}; {common}", labels_of(first_cases), field(&format!("({NUMBER})")));
    let tail_src = &compact[start[1].unwrap()..];
    let first = re(&first_p).match_at(tail_src, 0)?;
    let flag_off = group(tail_src, &first, 1).to_vec();
    let join = group(tail_src, &first, 2).to_vec();
    let callee = group(tail_src, &first, 3).to_vec();
    let mut rest = String::new();
    for (cases, mask) in &GROUPS[1..] {
        rest.push_str(&format!("{}{}0x{mask:X}; goto {}; ", labels_of(cases), field(&s(&escape(&flag_off))), s(&join)));
    }
    let (index, offset_index) = (s(&st.index), s(&st.offset_index));
    let tail = format!(
        r"\}} \}} {offset_index} \+= 2; {index} \+= 1; {stride} \+= 0x24; \}} while \({index} < \(s32\) M2C_FIELD\({o}, u16 \*, 4\)\); \}}"
    );
    let rest_src = &tail_src[first[1].unwrap()..];
    re(&format!(r"(?:{rest}{tail})\Z")).match_at(rest_src, 0)?;
    let mut in_use: Vec<&Text> = vec![];
    for x in names.iter().chain([&st.offset, &st.index, &st.offset_index, &st.stride, &st.flag, &st.state, &st.offsets, &st.masks, &callee]) {
        if !in_use.contains(&x) {
            in_use.push(x);
        }
    }
    if in_use.len() != names.len() + 9 {
        return None;
    }
    Some(Source { sig_start: span(&signature, 0).0, start: st, flag_off, join, callee, names, closing })
}

fn sl<T>(v: &[T], a: usize, b: usize) -> &[T] {
    let b = b.min(v.len());
    if a >= b { &[] } else { &v[a..b] }
}

fn eqs(rows: &[Text], want: &[String]) -> bool {
    rows.len() == want.len() && rows.iter().zip(want).all(|(r, w)| r.iter().copied().eq(w.chars()))
}

fn is(line: &Text, text: &str) -> bool {
    line.iter().copied().eq(text.chars())
}

/// `_verified(asm, data, source, body, extra_argument)`.
fn verified(asm: &[char], data: &[char], src: &Source, extra: bool) -> R<bool> {
    let (lines, labels): (Vec<Text>, BTreeMap<Text, usize>) = instructions(asm)?;
    let Some((default_label, table)) = target(&lines) else { return Ok(false) };
    let Some(targets) = entries(data, &table, 9) else { return Ok(false) };
    if targets.is_empty() || targets.iter().chain([&default_label]).any(|l| !labels.contains_key(l)) {
        return Ok(false);
    }
    let default = labels[&default_label];
    let mut masked: BTreeMap<u32, u32> = BTreeMap::new();
    for (cases, mask) in GROUPS {
        for c in cases {
            masked.insert(*c, mask);
        }
    }
    let (state, flag_off) = (s(&src.start.state), s(&src.flag_off));
    let mut join: Option<usize> = None;
    for (number, label) in (3u32..).zip(&targets) {
        let at = labels[label];
        let Some(&mask) = masked.get(&number) else {
            if at != default {
                return Ok(false);
            }
            continue;
        };
        if at >= default
            || at + 3 >= lines.len()
            || !eqs(sl(&lines, at, at + 2), &[format!("lui $v0, %hi({state} + {flag_off})"), format!("lhu $v0, %lo({state} + {flag_off})($v0)")])
        {
            return Ok(false);
        }
        let flag = format!("andi $v0, $v0, 0x{mask:X}");
        let mut branch = at + 2;
        if number != 9 {
            let row = &lines[branch];
            let jump: &[char] = if row.starts_with(&chars("j ")) { &row[2..] } else { row };
            let edge = labels.get(jump).copied();
            let Some(edge) = edge else { return Ok(false) };
            if join.is_some() && Some(edge) != join {
                return Ok(false);
            }
            join = Some(edge);
            branch += 1;
        } else if join.is_none() || Some(branch + 1) != join {
            return Ok(false);
        }
        if !is(&lines[branch], &flag) {
            return Ok(false);
        }
    }
    let mode = s(&src.start.mode);
    let required: BTreeSet<String> = [
        format!("lbu $v1, %lo({state} + {mode})($v1)"),
        format!("lhu $v0, %lo({})($at)", s(&src.start.masks)),
        format!("addiu $s4, $s4, %lo({})", s(&src.start.offsets)),
        "lhu $v0, 0x4($s3)".into(),
        "lh $v0, 0x0($v0)".into(),
        "addiu $s1, $s1, 0x2".into(),
        "addiu $s2, $s2, 0x24".into(),
        "addu $a0, $a0, $s2".into(),
    ]
    .into_iter()
    .collect();
    let calls: Vec<usize> =
        lines.iter().enumerate().filter(|(_, l)| l.starts_with(&chars("jal ")) || l.starts_with(&chars("jalr "))).map(|(i, _)| i).collect();
    if calls.len() != 1 || !is(&lines[calls[0]], &format!("jal {}", s(&src.callee))) {
        return Ok(false);
    }
    let slot = if extra { "sw $v0, 0x10($sp)" } else { "addu $a2, $s6, $a2" };
    let Some(j) = join else { return Ok(false) };
    let present: BTreeSet<String> = lines.iter().map(|l| s(l)).collect();
    Ok(j < lines.len()
        && lines[j].starts_with(&chars("bnel $v0, $zero, "))
        && eqs(sl(&lines, calls[0] + 1, calls[0] + 2), &[slot.to_string()])
        && required.is_subset(&present))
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
    let Some(src) = source_of(&part, name) else { return Some(None) };
    if !verified(asm, data, &src, src.names.len() == 6).ok()? {
        return Some(None);
    }
    let (base, offsets, masks, callee) = (s(&src.start.state), s(&src.start.offsets), s(&src.start.masks), s(&src.callee));
    let both = cat(&[source, header]);
    if contains(&both, "__m2c_slot_") {
        return Some(None);
    }
    for sym in [&base, &offsets, &masks, &callee] {
        if re(&format!(r"\b{sym}\b")).search(header, 0).is_some() {
            return Some(None);
        }
    }
    let prefix = &part.clean[..src.sig_start];
    let decls: Vec<_> = [&base, &offsets, &masks].iter().map(|sym| re(&format!(r"\bextern M2C_UNK {sym};")).search(prefix, 0)).collect();
    let extra = src.names.len() == 6;
    let old_proto = if extra { "s32, s32, M2C_UNK, M2C_UNK, s32" } else { "s32, s32, s32, M2C_UNK" };
    let proto_m = re(&format!(r"\bM2C_UNK {callee}\({old_proto}\);")).search(prefix, 0);
    if decls.iter().any(|d| d.is_none()) || proto_m.is_none() || re(&format!(r"\b{callee}\b")).find_all(&part.clean).len() != 2 {
        return Some(None);
    }
    for (sym, count) in [(&base, 9), (&offsets, 3), (&masks, 2)] {
        if re(&format!(r"\b{sym}\b")).find_all(&part.clean).len() != count {
            return Some(None);
        }
    }
    let _ = finditer;
    let (obj, a, b, c, mask) = (s(&src.names[0]), s(&src.names[1]), s(&src.names[2]), s(&src.names[3]), s(&src.names[4]));
    let (ix, stride, off) = ("__m2c_slot_index", "__m2c_slot_stride", "__m2c_slot_offset");
    let mode = format!("{base}[{}]", s(&src.start.mode));
    let (mask_decl, mask_ref, params, proto, arguments);
    if extra {
        let e = s(&src.names[5]);
        mask_decl = format!("typedef struct {{ u16 mask, reserved; }} __m2c_slot_mask;\nextern __m2c_slot_mask {masks}[][17];");
        mask_ref = format!("{masks}[{mode}][{ix}].mask");
        params = format!("s32 *{a}, void *{b}, s32 {c}, u32 {mask}, s32 *{e}");
        proto = "void *, void *, void *, s32, void *".to_string();
        arguments = format!("{a} + {off}, {b}, {c}, {e} + {off}");
    } else {
        mask_decl = format!("extern u16 {masks}[][2];");
        mask_ref = format!("{masks}[{mode} * 17 + {ix}][0]");
        params = format!("s32 *{a}, s32 *{b}, s32 {c}, s32 {mask}");
        proto = "u8 *, s32 *, s32 *, s32".to_string();
        arguments = format!("{a} + {off}, {b} + {off}, {c}");
    }
    let mut body: Vec<String> = vec![
        format!("void {}(__m2c_slot_list *{obj}, {params}) {{", s(name)),
        format!("    s32 {ix}, {stride};"),
        format!("    s16 {off};"),
        format!("    for ({ix} = 0; {ix} < {obj}->count; {ix}++) {{"),
        format!("        if ({offsets}[{mode}][{ix}] < 0) continue;"),
        format!("        if (!({mask} & {mask_ref})) continue;"),
        format!("        switch ({ix}) {{"),
    ];
    for (cases, value) in GROUPS {
        for case in cases {
            body.push(format!("        case {case}:"));
        }
        body.push(format!("            if ((*(u16 *)({base} + {})) & {value}) continue;", s(&src.flag_off)));
        body.push("            break;".into());
    }
    body.extend([
        "        }".into(),
        format!("        {stride} = {ix} * 36;"),
        format!("        {off} = {offsets}[{mode}][{ix}];"),
        format!("        {callee}({obj}->data + {stride}, {arguments});"),
        "    }".into(),
        "}".into(),
    ]);
    let sp = |m: &Vec<Option<usize>>| span(m, 0);
    let d: Vec<(usize, usize)> = decls.iter().map(|d| sp(d.as_ref().unwrap())).collect();
    let p = sp(proto_m.as_ref().unwrap());
    let edits: Vec<Edit> = vec![
        (d[0].0, d[0].1, chars(&format!("extern u8 {base}[];"))),
        (d[1].0, d[1].1, chars(&format!("extern s16 {offsets}[][17];"))),
        (d[2].0, d[2].1, chars(&mask_decl)),
        (p.0, p.1, chars(&format!("void {callee}({proto});"))),
        (src.sig_start, src.closing + 1, chars(&format!("typedef struct {{ u8 *data; u16 count; }} __m2c_slot_list;\n{}", body.join("\n")))),
    ];
    let _ = &src.join;
    let _ = (&src.start.offset, &src.start.index, &src.start.offset_index, &src.start.stride, &src.start.flag, &src.start.entry);
    Some(Some(edit(source, &edits)))
}

/// `variants(source, name, asm, header, read_data=, big_endian=)`; `None` keeps the Python.
pub fn variants(
    source: &[char], name: &[char], asm: &[char], header: &[char],
    read_data: Option<&dyn Fn(&[char], usize) -> Option<Vec<u8>>>, big_endian: bool,
) -> Option<Vec<(String, Text)>> {
    let Some(read_data) = read_data else { return Some(vec![]) };
    if !contains(source, "goto ") || !applies(asm)? {
        return Some(vec![]);
    }
    let (_, symbol) = target(&instructions(asm).ok()?.0)?;
    let data = match read_data(&symbol, 36) {
        Some(d) if d.len() == 36 => d,
        _ => return Some(vec![]),
    };
    let mut lines = vec![format!("dlabel {}", s(&symbol))];
    for at in (0..36).step_by(4) {
        let w = [data[at], data[at + 1], data[at + 2], data[at + 3]];
        let word = if big_endian { u32::from_be_bytes(w) } else { u32::from_le_bytes(w) };
        lines.push(format!(".word .L{word:08X}"));
    }
    match rewrite(source, name, asm, &chars(&lines.join("\n")), header)? {
        Some(fixed) if !fixed.is_empty() => Some(vec![("masked_slot_dispatch".into(), fixed)]),
        _ => Some(vec![]),
    }
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "masked_slot_dispatch.applies" => Some(applies(&text(a[0])).map_or("ni".into(), b)),
        "masked_slot_dispatch.rewrite" => {
            let header = if a.len() > 4 { text(a[4]) } else { vec![] };
            Some(rewrite(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3]), &header).map_or("ni".into(), |v| opt(v, |t| super::fmt::s(&t))))
        }
        "masked_slot_dispatch.variants" => {
            let dsym = text(a[5]);
            let data: Vec<u8> = items(a[6]).iter().map(|x| x.parse().unwrap()).collect();
            let reader = move |sym: &[char], _n: usize| -> Option<Vec<u8>> { if sym == &dsym[..] { Some(data.clone()) } else { None } };
            let r: Option<&dyn Fn(&[char], usize) -> Option<Vec<u8>>> = if boolean(a[4]) { Some(&reader) } else { None };
            Some(variants(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3]), r, boolean(a[7]))
                .map_or("ni".into(), |v| list(&v, |(f, t)| tuple(&[super::fmt::s(&chars(f)), super::fmt::s(t)]))))
        }
        _ => None,
    }
}
