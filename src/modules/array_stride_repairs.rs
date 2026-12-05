//! Rust twin of `array_stride_repairs.py`: a typed record tried when an incoming base and index form a measured MIPS
//! address. `evidence(asm)`, `variants(source, name, header, observed)` and `global_variants(source, name, header, groups)`.
//! Each answers `None` (`ni`) where Python raises (a literal beyond 128 bits, a blank instruction line, a zero field width).
//! Python's dict/set arguments travel flattened (see `dispatch` and tests/modgen/array_stride_repairs.py): `observed` as
//! `[[base_arg, index_arg, stride, offset, [type text, ...]], ...]` and `groups` as `[[register, stride, [[symbol, width], ...]], ...]`.
use super::csource::strip;
use super::escape;
use super::integer_repair_support::{edit, split_args, view};
use super::measured_storage_repairs::strided_fields;
use super::mips_returns::instructions;
use super::pattern_repairs::{finditer, group, re, re_m, slice, span};
use super::wave3_m_util::fullmatch;
use super::{cs};
use crate::scan::py_isspace;
use std::collections::BTreeMap;

type Text = Vec<char>;

const FAMILY: &str = "inferred_array_stride";
const IDENT: &str = r"[A-Za-z_]\w*";
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|0[0-7]*|[1-9][0-9]*)";
const TYPE: &str = r"(?:unsigned\s+(?:char|short|int)|signed\s+char|void\s*\*|char|short|int|float|[su](?:8|16|32)|f32)";
const BYTE: &str = r"(?:unsigned\s+char|signed\s+char|char|[su]8)";
const CONDITIONAL: &str = "beq bne beqz bnez bgtz blez bltz bgez beql bnel beqzl bnezl bgtzl blezl bltzl bgezl bc1t bc1f bc1tl bc1fl";
const CALLS: &str = "jal jalr bal bgezal bltzal bgezall bltzall";
const JUMPS: &str = "b j jr";
const LOADS: &str = "lb lbu lh lhu lw lwu ld lwc1 ldc1 lui li la";
const STORES: &str = "sb sh sw sd swc1 sdc1";
const ALU: &str = "move addu addiu add subu sub slt sltu slti sltiu and andi or ori xor xori nor sll sllv srl srlv sra srav dsll dsrl dsra mfhi mflo negu neg not";

fn t(x: &str) -> Text {
    x.chars().collect()
}

fn s(x: &[char]) -> String {
    x.iter().collect()
}

fn esc(x: &[char]) -> String {
    s(&escape(x))
}

fn inn(words: &str, op: &str) -> bool {
    words.split(' ').any(|w| w == op)
}

fn load_type(op: &str) -> Option<&'static str> {
    Some(match op {
        "lb" => "signed char",
        "lbu" => "unsigned char",
        "lh" => "short",
        "lhu" => "unsigned short",
        "lw" => "word",
        "lwc1" => "float",
        _ => return None,
    })
}

fn store_width(op: &str) -> Option<&'static str> {
    Some(match op {
        "sb" => "1",
        "sh" => "2",
        "sw" | "swc1" => "4",
        _ => return None,
    })
}

/// `number(text)` of `compiler_shape_repairs`.
fn number(x: &[char]) -> Option<i128> {
    super::compiler_shape_repairs::number(x)
}

fn pymod(a: i128, b: i128) -> i128 {
    let r = a % b;
    if r != 0 && ((r < 0) != (b < 0)) { r + b } else { r }
}

type State = ([i128; 4], i128);
/// `{(base, index): {(stride, offset): {types}}}` in insertion order (types as text, widths as digits).
pub type Evidence = Vec<((usize, usize), Vec<((i128, i128), std::collections::BTreeSet<String>)>)>;

/// `evidence(asm)`.
pub fn evidence(asm: &[char]) -> Option<Evidence> {
    let mut state: BTreeMap<String, State> = BTreeMap::new();
    for i in 0..4usize {
        let mut c = [0i128; 4];
        c[i] = 1;
        state.insert(format!("$a{i}"), (c, 0));
    }
    state.insert("$zero".into(), ([0; 4], 0));
    let mut found: Evidence = vec![];
    let access_re = re(&format!(r"\s*({NUMBER})?\((\$\w+)\)"));
    let number_full = |x: &[char]| fullmatch(&[&cs(NUMBER)], 0, x).is_some();
    for line in instructions(asm).into_iter().take(128) {
        // `op, *rest = line.split(None, 1)`
        let start = line.iter().position(|&c| !py_isspace(c))?;
        let rest_line = &line[start..];
        let op_end = rest_line.iter().position(|&c| py_isspace(c)).unwrap_or(rest_line.len());
        let op = s(&rest_line[..op_end]);
        let operands: Text = match rest_line[op_end..].iter().position(|&c| !py_isspace(c)) {
            Some(p) => rest_line[op_end + p..].to_vec(),
            None => vec![],
        };
        let args: Vec<Text> = operands.split(|&c| c == ',').map(|a| strip(a).to_vec()).collect();
        let arg = |k: usize| s(&args[k]);
        if inn(CALLS, &op) || inn(CONDITIONAL, &op) || inn(JUMPS, &op) || op == "break" || op == "syscall" {
            break;
        }
        if op == "nop" {
            continue;
        }
        let ltype = load_type(&op);
        let stype = store_width(&op);
        if ltype.is_some() || stype.is_some() {
            let last = args.last().unwrap();
            if let Some(m) = fullmatch(&[&cs(&format!(r"\s*({NUMBER})?\((\$\w+)\)"))], 0, last) {
                let reg = s(group(last, &m, 2));
                if let Some(&(coeffs, offset0)) = state.get(&reg) {
                    let _ = &access_re;
                    let mut offset = offset0;
                    if m[2].is_some() {
                        offset += number(group(last, &m, 1))?;
                    }
                    let bases: Vec<usize> = (0..4).filter(|&i| coeffs[i] == 1).collect();
                    let indices: Vec<(usize, i128)> = (0..4).filter(|&i| (2..=256).contains(&coeffs[i])).map(|i| (i, coeffs[i])).collect();
                    if bases.len() == 1 && indices.len() == 1 && coeffs.iter().filter(|&&c| c != 0).count() == 2 {
                        let (index, stride) = indices[0];
                        if 0 <= offset && offset < stride {
                            let key = (bases[0], index);
                            let kind = ltype.or(stype).unwrap().to_string();
                            let pos = match found.iter().position(|(k, _)| *k == key) {
                                Some(p) => p,
                                None => {
                                    found.push((key, vec![]));
                                    found.len() - 1
                                }
                            };
                            let inner = &mut found[pos].1;
                            let sub = match inner.iter().position(|(k, _)| *k == (stride, offset)) {
                                Some(p) => p,
                                None => {
                                    inner.push(((stride, offset), Default::default()));
                                    inner.len() - 1
                                }
                            };
                            inner[sub].1.insert(kind);
                        }
                    }
                }
            }
        }
        if inn(STORES, &op) {
            continue;
        }
        if !(inn(ALU, &op) || inn(LOADS, &op) || op == "lui") {
            break;
        }
        let dst = arg(0);
        if dst == "$zero" {
            continue;
        }
        let mut value: Option<State> = None;
        if op == "move" && args.len() == 2 {
            value = state.get(&arg(1)).copied();
        } else if args.len() == 3 && state.contains_key(&arg(1)) {
            let (left, off) = state[&arg(1)];
            if (op == "addu" || op == "subu" || op == "or") && state.contains_key(&arg(2)) {
                let (right, right_off) = state[&arg(2)];
                if op != "or" || arg(1) == "$zero" || arg(2) == "$zero" {
                    let sign: i128 = if op == "subu" { -1 } else { 1 };
                    let mut c = [0i128; 4];
                    for k in 0..4 {
                        c[k] = left[k].checked_add(sign.checked_mul(right[k])?)?;
                    }
                    value = Some((c, off.checked_add(sign.checked_mul(right_off)?)?));
                }
            } else if op == "sll" && number_full(&args[2]) {
                let shift = number(&args[2])?;
                if (0..=8).contains(&shift) {
                    let mut c = [0i128; 4];
                    for k in 0..4 {
                        c[k] = left[k].checked_mul(1i128 << shift)?;
                    }
                    value = Some((c, off.checked_mul(1i128 << shift)?));
                }
            } else if op == "addiu" && number_full(&args[2]) {
                let immediate = number(&args[2])? & 0xffff;
                value = Some((left, off.checked_add(if immediate < 0x8000 { immediate } else { immediate - 0x10000 })?));
            }
        }
        state.remove(&dst);
        if let Some(v) = value {
            state.insert(dst, v);
        }
    }
    Some(found)
}

fn access_regex() -> crate::pyre::Regex {
    re(&format!(
        r"\bM2C_FIELD\s*\(\s*(\()?\s*(\(\s*{BYTE}\s*\*\s*\)\s*)?({IDENT})\s*\+\s*(\()?\s*({IDENT})\s*\*\s*({NUMBER})\s*(?(4)\))\s*(?(1)\))\s*,\s*({TYPE})\s*\*\s*,\s*({NUMBER})\s*\)"
    ))
}

fn ws_join(x: &[char]) -> Text {
    // `' '.join(x.split())`
    let mut out: Text = vec![];
    let mut word = false;
    for &c in x {
        if py_isspace(c) {
            word = false;
        } else {
            if !word && !out.is_empty() {
                out.push(' ');
            }
            word = true;
            out.push(c);
        }
    }
    out
}

fn scalar_width(typ: &str) -> Option<i128> {
    Some(match typ {
        "char" | "signed char" | "unsigned char" | "s8" | "u8" => 1,
        "short" | "unsigned short" | "s16" | "u16" => 2,
        "int" | "unsigned int" | "s32" | "u32" | "float" | "f32" => 4,
        _ => return None,
    })
}

fn canonical(typ: &str) -> &str {
    match typ {
        "s8" => "signed char",
        "u8" => "unsigned char",
        "s16" => "short",
        "u16" => "unsigned short",
        "s32" => "int",
        "u32" => "unsigned int",
        "f32" => "float",
        other => other,
    }
}

/// `observed`: `{(base arg, index arg): {(stride, offset): {types}}}`.
pub type Observed = Vec<((usize, usize), Vec<((i128, i128), Vec<String>)>)>;

fn comment_in(x: &[char]) -> bool {
    re(r"/[*/]").search(x, 0).is_some()
}

/// `variants(source, name, header, observed)`.
pub fn variants(source: &[char], name: &[char], header: &[char], observed: &Observed) -> Option<Vec<(String, Text)>> {
    let mut result: Vec<(String, Text)> = vec![];
    if observed.is_empty() {
        return Some(result);
    }
    let Some(part) = view(source, name) else { return Some(result) };
    let mut context = header.to_vec();
    context.push('\n');
    context.extend_from_slice(&part.clean);
    if re(r"\b(?:volatile|restrict|asm|__asm__|__attribute__)\b").search(part.body(), 0).is_some()
        || re_m(r"^\s*#\s*(?:pragma|undef)\b").search(&context, 0).is_some()
    {
        return Some(result);
    }
    let Some(sig) = re(&format!(r"\b{}\s*\(([^()]*)\)\s*$", esc(name))).search(&part.clean[..part.opening], 0) else { return Some(result) };
    let sig_text = group(&part.clean[..part.opening], &sig, 1).to_vec();
    let params: Vec<Text> = split_args(&sig_text).into_iter().map(|(a, b)| sig_text[a..b].to_vec()).collect();
    let mut entries: Vec<(Text, usize)> = vec![];
    for (i, p) in params.iter().enumerate() {
        if let Some(m) = re(&format!(r"\b({IDENT})\s*$")).search(p, 0) {
            let n = group(p, &m, 1).to_vec();
            match entries.iter_mut().find(|(k, _)| *k == n) {
                Some(e) => e.1 = i,
                None => entries.push((n, i)),
            }
        }
    }
    let lookup = |n: &[char]| entries.iter().find(|(k, _)| k == n).map(|(_, i)| *i);
    let access = access_regex();
    let mut groups: Vec<((Text, Text), Vec<Vec<Option<usize>>>)> = vec![];
    for hit in finditer(&access, &part.clean, part.opening + 1, part.end - 1) {
        let key = (group(&part.clean, &hit, 3).to_vec(), group(&part.clean, &hit, 5).to_vec());
        match groups.iter_mut().find(|(k, _)| *k == key) {
            Some(e) => e.1.push(hit),
            None => groups.push((key, vec![hit])),
        }
    }
    for ((base, index), sites) in &groups {
        let (Some(bi), Some(ii)) = (lookup(base), lookup(index)) else { continue };
        let pb = esc(base);
        let pi = esc(index);
        if fullmatch(&[&cs(&format!(r"\s*(?:{BYTE}|void)\s*\*\s*{}\s*", s(base)))], 0, &params[bi]).is_none() {
            continue;
        }
        if fullmatch(&[&cs(&format!(r"\s*(?:int|unsigned(?:\s+int)?|[su]32)\s+{}\s*", s(index)))], 0, &params[ii]).is_none() {
            continue;
        }
        if re(&format!(r"\b{pb}\b")).find_all(part.body()).len() != sites.len() || re(&format!(r"\b{pi}\b")).find_all(part.body()).len() != sites.len() {
            continue;
        }
        let mut scales: Vec<i128> = vec![];
        for site in sites {
            let v = number(group(&part.clean, site, 6))?;
            if !scales.contains(&v) {
                scales.push(v);
            }
        }
        if scales.len() != 1 {
            continue;
        }
        if sites.iter().any(|site| site[4].is_none() && re(r"\bvoid\b").search(&params[bi], 0).is_some()) {
            continue;
        }
        let verified: Vec<&((i128, i128), Vec<String>)> = observed.iter().filter(|(k, _)| *k == (bi, ii)).flat_map(|(_, v)| v.iter()).collect();
        let mut strides: Vec<i128> = vec![];
        for ((st, _), _) in verified.iter().copied() {
            if !strides.contains(st) {
                strides.push(*st);
            }
        }
        if strides.len() != 1 {
            continue;
        }
        let stride = strides[0];
        let record = "__repair_array_record";
        let in_context = |needle: &str| context.windows(needle.chars().count()).any(|w| w.iter().copied().eq(needle.chars()));
        if in_context(record) || in_context("__repair_array_size") {
            continue;
        }
        let mut fields: Vec<(i128, (String, i128))> = vec![];
        let mut replacements: Vec<(usize, usize, Text)> = vec![];
        let mut broke = false;
        for site in sites {
            let typ0 = s(&ws_join(group(&part.clean, site, 7)));
            let typ = canonical(&typ0).to_string();
            let width = scalar_width(&typ);
            let offset = number(group(&part.clean, site, 8))?;
            let mut actual: Vec<String> = vec![];
            for ((st, off), types) in verified.iter().copied() {
                if (*st, *off) == (stride, offset) {
                    actual.extend(types.iter().cloned());
                }
            }
            let (ss, se) = span(site, 0);
            let Some(width) = width else { broke = true; break };
            let bad = pymod(offset, width) != 0
                || offset + width > stride
                || pymod(stride, width) != 0
                || actual.is_empty()
                || actual.iter().any(|x| !(*x == typ || *x == width.to_string() || (width == 4 && typ != "float" && x == "word")))
                || fields.iter().find(|(o, _)| *o == offset).map_or(false, |(_, v)| *v != (typ.clone(), width))
                || comment_in(&source[ss..se]);
            if bad {
                broke = true;
                break;
            }
            match fields.iter_mut().find(|(o, _)| *o == offset) {
                Some(e) => e.1 = (typ.clone(), width),
                None => fields.push((offset, (typ.clone(), width))),
            }
            replacements.push((ss, se, t(&format!("(({record} *){})[{}].field_{:X}", s(base), s(index), offset))));
        }
        if !broke {
            fields.sort_by_key(|(o, _)| *o);
            let mut cursor: i128 = 0;
            let mut members: Vec<String> = vec![];
            let mut bad = false;
            for (offset, (typ, width)) in &fields {
                if *offset < cursor {
                    bad = true;
                    break;
                }
                if *offset > cursor {
                    members.push(format!("unsigned char pad_{cursor:X}[{}];", offset - cursor));
                }
                members.push(format!("{typ} field_{offset:X};"));
                cursor = offset + width;
            }
            if !bad {
                if cursor < stride {
                    members.push(format!("unsigned char pad_{cursor:X}[{}];", stride - cursor));
                }
                let declaration = format!("typedef struct {{ {} }} {record};", members.join(" "));
                let check = format!("typedef char __repair_array_size[(sizeof({record}) == {stride}) ? 1 : -1];");
                let mut edits = vec![(part.opening + 1, part.opening + 1, t(&format!("\n{declaration}\n{check}\n")))];
                edits.extend(replacements);
                result.push((FAMILY.to_string(), edit(source, &edits)));
            }
        }
        if result.len() >= 2 {
            break;
        }
    }
    Some(result)
}

/// `global_variants(source, name, header, groups)`: `groups` is `[((register, stride), [(symbol, width)])]`.
pub fn global_variants(source: &[char], name: &[char], header: &[char], groups: &[((Text, i128), Vec<(Text, i128)>)]) -> Option<Vec<(String, Text)>> {
    // by_symbol: symbol -> {(stride, width)} in first-seen order
    let mut by_symbol: Vec<(Text, Vec<(i128, i128)>)> = vec![];
    for ((_, stride), fields) in groups {
        for (symbol, width) in fields {
            let pos = match by_symbol.iter().position(|(k, _)| k == symbol) {
                Some(p) => p,
                None => {
                    by_symbol.push((symbol.clone(), vec![]));
                    by_symbol.len() - 1
                }
            };
            if !by_symbol[pos].1.contains(&(*stride, *width)) {
                by_symbol[pos].1.push((*stride, *width));
            }
        }
    }
    let mut by_stride: Vec<(i128, Vec<(Text, i128)>)> = vec![];
    for (symbol, sizes) in &by_symbol {
        if sizes.len() == 1 {
            let (stride, width) = sizes[0];
            match by_stride.iter_mut().find(|(k, _)| *k == stride) {
                Some(e) => e.1.push((symbol.clone(), width)),
                None => by_stride.push((stride, vec![(symbol.clone(), width)])),
            }
        }
    }
    by_stride.sort_by_key(|(k, _)| *k);
    let views = by_stride;
    let mut result: Vec<(String, Text)> = strided_fields(source, name, header, &views, 1)?.into_iter().map(|(_, c)| (FAMILY.to_string(), c)).collect();
    let Some(part) = view(source, name) else { return Some(result) };
    let mut context = part.clean[..part.opening].to_vec();
    context.push('\n');
    context.extend_from_slice(header);
    let mut whole = context.clone();
    whole.extend_from_slice(part.body());
    if re_m(r"\b(?:volatile|restrict|asm|__asm__|__attribute__)\b|^\s*#\s*pragma\b").search(&whole, 0).is_some() {
        return Some(result);
    }
    for (stride, fields) in &views {
        for (symbol, width) in fields {
            let sym = esc(symbol);
            let decl: Vec<Text> = re(&format!(r"\bextern\s+({TYPE})\s+{sym}\s*\[\s*\]\s*;"))
                .find_all(&context)
                .iter()
                .map(|m| group(&context, m, 1).to_vec())
                .collect();
            if decl.len() != 1 || *stride <= *width {
                continue;
            }
            if *width == 0 {
                return None;
            }
            if pymod(*stride, *width) != 0 {
                continue;
            }
            let typ = ws_join(&decl[0]);
            if scalar_width(&s(&typ)) != Some(*width) {
                continue;
            }
            let access = re(&format!(r"\b{sym}\s*\[\s*({IDENT})\s*\*\s*({NUMBER})\s*\]"));
            let mut edits: Vec<(usize, usize, Text)> = vec![];
            for hit in finditer(&access, &part.clean, part.opening + 1, part.end - 1) {
                let (hs, he) = span(&hit, 0);
                if number(group(&part.clean, &hit, 2))?.checked_mul(*width)? == *stride && !comment_in(&source[hs..he]) {
                    let view_type = format!("struct {{ {} value; unsigned char padding[{}]; }}", s(&typ), stride - width);
                    edits.push((hs, he, t(&format!("(({view_type} *){})[{}].value", s(symbol), s(group(&part.clean, &hit, 1))))));
                }
            }
            if !edits.is_empty() && re(&format!(r"\b{sym}\b")).find_all(part.body()).len() == edits.len() {
                edits.truncate(8);
                result.push((FAMILY.to_string(), edit(source, &edits)));
            }
            if result.len() == 4 {
                return Some(result);
            }
        }
    }
    let _ = slice;
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{int, items, list, s as fs, text, tuple};
    let pairs = |r: Vec<(String, Text)>| list(&r, |(f, x)| tuple(&[fs(&t(f)), fs(x)]));
    match name {
        "array_stride_repairs.evidence" => {
            let r = evidence(&text(a[0]))?;
            let mut rows: Vec<String> = vec![];
            for ((b, i), inner) in &r {
                for ((stride, offset), types) in inner {
                    let ts: Vec<String> = types.iter().map(|x| fs(&t(x))).collect();
                    rows.push(format!("({b},{i},{stride},{offset},[{}])", ts.join(",")));
                }
            }
            Some(format!("[{}]", rows.join(",")))
        }
        "array_stride_repairs.variants" => {
            let mut observed: Observed = vec![];
            for e in items(a[3]) {
                let p = items(e);
                let types: Vec<String> = items(p[4]).into_iter().map(|x| s_of(&text(x))).collect();
                let key = (int(p[0]) as usize, int(p[1]) as usize);
                let row = ((int(p[2]) as i128, int(p[3]) as i128), types);
                match observed.iter_mut().find(|(k, _)| *k == key) {
                    Some(e) => e.1.push(row),
                    None => observed.push((key, vec![row])),
                }
            }
            Some(pairs(variants(&text(a[0]), &text(a[1]), &text(a[2]), &observed)?))
        }
        "array_stride_repairs.global_variants" => {
            let mut groups: Vec<((Text, i128), Vec<(Text, i128)>)> = vec![];
            for e in items(a[3]) {
                let p = items(e);
                let fields = items(p[2]).into_iter().map(|kv| { let q = items(kv); (text(q[0]), int(q[1]) as i128) }).collect();
                groups.push(((text(p[0]), int(p[1]) as i128), fields));
            }
            Some(pairs(global_variants(&text(a[0]), &text(a[1]), &text(a[2]), &groups)?))
        }
        _ => None,
    }
}

fn s_of(x: &[char]) -> String {
    x.iter().collect()
}
