//! float_zero_local_repairs.py: `0.0f` stores written through a float zero, where the target stores the FPU's zero.
use super::csource::{blank, find, find_char};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, finditer, group, re, re_m, span};
use super::wave5_l_util::*;
use super::cs;

/// `variants(source, name, asm)`.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(String, Text)> {
    let Some(sp) = find(source, name) else { return vec![] };
    if asm.is_empty() || re(r"\bmtc1\s+\$zero\b").search(asm, 0).is_none() {
        return vec![];
    }
    let clean = blank(source);
    let o = find_char(&clean, '{', sp.0);
    let opening = if o >= 0 && (o as usize) < sp.1 { o as usize } else { return vec![] };
    let end = match close(&clean, opening, '{', '}') {
        Some(e) if e != 0 => e,
        _ => return vec![],
    };
    let region = &clean[opening..end];
    let stores = finditer(&re(r"=\s*0\.0f?\s*;"), region, 0, region.len());
    if stores.is_empty() || super::pattern_repairs::contains(&clean, "__repair_fzero") {
        return vec![];
    }
    let mut text = source.to_vec();
    for m in stores.iter().rev() {
        let a = opening + m[0].unwrap();
        let mut t = text[..a].to_vec();
        t.extend(cs("= __repair_fzero;"));
        t.extend_from_slice(&text[opening + m[1].unwrap()..]);
        text = t;
    }
    let mut t = text[..opening + 1].to_vec();
    t.extend(cs("\n    f32 __repair_fzero = 0.0f;\n"));
    t.extend_from_slice(&text[opening + 1..]);
    vec![("float_zero_local".to_string(), t)]
}

/// `int(text, 0)` for the offsets the stack-store pattern reads (`0x..` or decimal): `None` where Python raises
/// (a decimal with a leading zero) or the number does not fit.
fn int0(t: &[char]) -> Option<i128> {
    let s: String = t.iter().collect();
    if let Some(h) = s.strip_prefix("0x") {
        return i128::from_str_radix(h, 16).ok();
    }
    if s.len() > 1 && s.starts_with('0') {
        return if s.chars().all(|c| c == '0') { Some(0) } else { None };
    }
    s.parse().ok()
}

/// `loop_variants(source, name, asm, header='')`. `None` where `int(offset, 0)` would raise in Python.
pub fn loop_variants(source: &[char], name: &[char], asm: &[char], header: &[char]) -> Option<Vec<(String, Text)>> {
    if !super::pattern_repairs::contains(asm, "swc1") {
        return Some(vec![]);
    }
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let assembly = super::csource::sub(&re(r"/\*[^\n]*?\*/"), asm, &[]);
    let stack_store = re(r"\bswc1\s+(\$\w+),\s*(0x[0-9a-fA-F]+|[0-9]+)\(\$sp\)");
    let zero_re = re(r"\bmtc1\s+\$zero,\s*(\$\w+)");
    let mut zero_registers: Vec<Text> = vec![];
    for m in finditer(&zero_re, &assembly, 0, assembly.len()) {
        let r = group(&assembly, &m, 1).to_vec();
        if !zero_registers.contains(&r) {
            zero_registers.push(r);
        }
    }
    if zero_registers.is_empty() {
        return Some(vec![]);
    }
    let mut slots: Vec<((Text, i128), usize)> = vec![];
    for m in finditer(&stack_store, &assembly, 0, assembly.len()) {
        let register = group(&assembly, &m, 1).to_vec();
        if zero_registers.contains(&register) {
            let offset = int0(group(&assembly, &m, 2))?;
            match slots.iter_mut().find(|(k, _)| *k == (register.clone(), offset)) {
                Some(s) => s.1 += 1,
                None => slots.push(((register, offset), 1)),
            }
        }
    }
    let get = |r: &Text, o: i128| slots.iter().find(|(k, _)| k.0 == *r && k.1 == o).map_or(0, |s| s.1);
    if !slots.iter().any(|((r, o), c)| *c >= 3 && [4, 8].iter().all(|s| get(r, o + s) >= 3)) {
        return Some(vec![]);
    }
    let initial = re(&format!(
        r"\bdo\s*\{{(?P<gap>\s*)\{{\s*(?:register\s+)?(?P<type>f32|float)\s+(?P<zero>{IDENT})\s*=\s*0\.0f\s*;\s*(?P<array>{IDENT})\[2\]\s*=\s*(?P=zero)\s*;\s*(?P=array)\[1\]\s*=\s*(?P=zero)\s*;\s*(?P=array)\[0\]\s*=\s*(?P=zero)\s*;\s*\}}"
    ));
    let clean = &part.clean;
    for m in finditer(&initial, clean, part.opening, part.end) {
        let array = group(clean, &m, 4);
        let a: String = array.iter().collect();
        let definition = re(&format!(r"(?:^|[;{{])\s*(?:f32|float)\s+{a}\s*\[\s*(?:[3-9]|[1-9][0-9]+)\s*\]\s*;"));
        let body = part.body();
        let decl_count = finditer(&re(&format!(r"\b(?:f32|float)\s+{a}\s*\[")), body, 0, body.len()).len();
        let (ms, me) = span(&m, 0);
        if decl_count != 1 || definition.search(&clean[part.opening..ms], 0).is_none() {
            continue;
        }
        let gap_span = span(&m, 1);
        let lo = find_char(&clean[..gap_span.0], '{', ms);
        let end = close(clean, lo as usize, '{', '}');
        let end = match end {
            Some(e) if e != 0 => e,
            _ => continue,
        };
        if re_m(&format!(r"^\s*{IDENT}\s*:")).search(&clean[me..end], 0).is_some() {
            continue;
        }
        let one = |index: usize| {
            format!(r"\b{a}\s*\[\s*{index}\s*\]\s*=\s*(?P<zero{index}>0\.0f)\s*;")
        };
        let triples = re(&[2, 1, 0].iter().map(|&i| one(i)).collect::<Vec<_>>().join(r"\s*"));
        let groups = finditer(&triples, clean, me, end);
        if groups.len() < 2 {
            continue;
        }
        let ident_re = re(IDENT);
        let mut all = clean.to_vec();
        all.push('\n');
        all.extend_from_slice(header);
        let mut carrier = "__repair_loop_fzero".to_string();
        let used: Vec<Text> = finditer(&ident_re, &all, 0, all.len()).iter().map(|x| group(&all, x, 0).to_vec()).collect();
        while used.contains(&cs(&carrier)) {
            carrier.push('_');
        }
        let gap = group(clean, &m, 1);
        let mut inline = group(clean, &m, 2).to_vec();
        inline.push(' ');
        inline.extend(cs(&carrier));
        inline.extend(cs(" = 0.0f;"));
        inline.extend_from_slice(gap);
        for (n, index) in [2, 1, 0].iter().enumerate() {
            if n > 0 {
                inline.extend_from_slice(gap);
            }
            inline.extend_from_slice(array);
            inline.extend(cs(&format!("[{index}] = {carrier};")));
        }
        let mut changes = vec![(gap_span.1, me, inline)];
        for hit in &groups {
            for k in 1..=3 {
                let (s, e) = span(hit, k);
                changes.push((s, e, cs(&carrier)));
            }
        }
        return Some(vec![("loop_float_zero".to_string(), edit(source, &changes))]);
    }
    Some(vec![])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_zero_local_repairs.variants" => Some(answer(Some(variants(&text(a[0]), &text(a[1]), &text(a[2]))))),
        "float_zero_local_repairs.loop_variants" => Some(answer(loop_variants(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3])))),
        _ => None,
    }
}
