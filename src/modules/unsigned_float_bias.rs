//! unsigned_float_bias.py: bind a generated unsigned-to-float conversion bias to its verified ROM constant.
//! Texts are `&[char]`, every index a code-point offset. `read_data(symbol, 8)` is a closure (the app's reader of ROM
//! data); `None` stands for Python's falsy `read_data`. Its answer is the bytes, or `None` when Python's would be
//! anything that is not those eight bytes.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, slice, slice_from, span};
use super::cs;

const FAMILY: &str = "unsigned_float_bias";

type Text = Vec<char>;

/// A table row `(kind, left, right)`.
pub type Row = (Text, Text, Text);

/// `variants(source, name, header, rows, read_data, big_endian)`.
pub fn variants(
    source: &[char], name: &[char], header: &[char], rows: &[Row],
    read_data: Option<&dyn Fn(&[char], usize) -> Option<Vec<u8>>>, big_endian: bool,
) -> Vec<(String, Text)> {
    let Some(read_data) = read_data else { return vec![] };
    let pool = re(&format!(r"ldc1 (\$f\d+), %lo\(({IDENT})\)\(\$at\)\Z"));
    let mut pools: Vec<(Text, Text)> = vec![];
    for (kind, target, candidate) in rows {
        if kind.as_slice() == [' '] || !super::pattern_repairs::contains(candidate, "?local") { continue; }
        if let Some(hit) = pool.match_at(target, 0) {
            let key = (group(target, &hit, 1).to_vec(), group(target, &hit, 2).to_vec());
            if !pools.contains(&key) { pools.push(key); }
        }
    }
    if pools.len() != 1 { return vec![]; }
    let (reg, symbol) = pools.pop().unwrap();
    let mut target: Text = vec![];
    let mut first = true;
    for (_, left, _) in rows {
        if left.is_empty() { continue; }
        if !first { target.push('\n'); }
        first = false;
        target.extend_from_slice(left);
    }
    let conversion = re(r"cvt\.d\.w (\$f\d+), \1\nbltzl \$\w+, [^\n]+\nadd\.d \1, \1, (\$f\d+)\n(?:(?:addiu|addu|sll|move|lw|lui|nop)\b[^\n]*\n){0,8}cvt\.s\.d \1, \1");
    let count = conversion.find_all(&target).iter().filter(|m| group(&target, m, 2) == &reg[..]).count();
    if count != 3 { return vec![]; }
    let expect: [u8; 8] = if big_endian { [0x41, 0xf0, 0, 0, 0, 0, 0, 0] } else { [0, 0, 0, 0, 0, 0, 0xf0, 0x41] };
    if read_data(&symbol, 8).as_deref() != Some(&expect[..]) { return vec![]; }
    let Some(part) = view(source, name) else { return vec![] };
    let mut declarations = header.to_vec();
    declarations.push('\n');
    declarations.extend_from_slice(source);
    let sym: String = symbol.iter().collect();
    if re(&format!(r"\b(?:{sym}|repair_unsigned_float|repair_conversion_bias)\b")).search(&declarations, 0).is_some() { return vec![]; }
    let lp = re_m(&format!(
        r"(^[ \t]+)({IDENT}\s*=\s*{IDENT};\s*do\s*\{{\s*do\s*\{{\s*u32\s+({IDENT})\s*=\s*{IDENT}\[{IDENT}\s*\+\s*{IDENT}\];\s*)"));
    let comp = re(&format!(
        r"({IDENT})\[([012])\]\s*=\s*\(f32\)\s*\(\(f64\)\s*\((\(({IDENT})\s*(?:>>|<<)\s*\d+\)\s*(?:\*|&)\s*(?:0x[\da-fA-F]+|\d+)U)\)\)\s*;\s*"));
    let clean = &part.clean;
    let mut matches: Vec<(Vec<Option<usize>>, Vec<Vec<Option<usize>>>)> = vec![];
    for l in finditer(&lp, clean, part.opening, part.end) {
        let mut pos = l[1].unwrap();
        let mut comps = vec![];
        for index in 0..3 {
            let Some(m) = comp.match_at(slice(clean, 0, part.end), pos) else { break };
            if group(clean, &m, 4) != group(clean, &l, 3) || group(clean, &m, 2) != [char::from_digit(index, 10).unwrap()] { break; }
            pos = m[1].unwrap();
            comps.push(m);
        }
        if comps.len() == 3 && group(clean, &comps[0], 1) == group(clean, &comps[1], 1) && group(clean, &comps[0], 1) == group(clean, &comps[2], 1) {
            matches.push((l, comps));
        }
    }
    if matches.len() != 1 { return vec![]; }
    let (l, comps) = matches.pop().unwrap();
    let word = group(clean, &l, 3).to_vec();
    let dest = group(clean, &comps[0], 1).to_vec();
    let mut names: Vec<Text> = vec![word, dest];
    names.extend(["u32", "s32", "f32", "f64"].iter().map(|s| cs(s)));
    let define = re_m(&format!(r"^\s*#\s*define\s+({IDENT})"));
    for m in define.find_all(&declarations) {
        if names.iter().any(|n| n[..] == *group(&declarations, &m, 1)) { return vec![]; }
    }
    let mut ins = group(clean, &l, 1).to_vec();
    ins.extend(cs("f64 repair_conversion_bias = "));
    ins.extend_from_slice(&symbol);
    ins.extend(cs(";\n"));
    let l0 = l[0].unwrap();
    let mut rewritten = vec![(l0, l0, ins)];
    for m in &comps {
        let (begin, end) = span(m, 0);
        let original = &source[begin..end];
        if super::pattern_repairs::contains(original, "/*") || super::pattern_repairs::contains(original, "//") { return vec![]; }
        let expr = group(source, m, 3);
        let mut rep = group(source, m, 1).to_vec();
        rep.push('[');
        rep.extend_from_slice(group(source, m, 2));
        rep.extend(cs("] = repair_unsigned_float("));
        rep.extend_from_slice(expr);
        rep.extend(cs(", repair_conversion_bias);"));
        let trimmed = super::pattern_repairs::rstrip(original).len();
        rep.extend_from_slice(slice_from(original, trimmed));
        rewritten.push((begin, end, rep));
    }
    let mut out = cs(&format!(
        "extern const f64 {sym};\nstatic inline f32 repair_unsigned_float(u32 x, f64 bias) {{\n    f64 result = (s32)x;\n    if ((s32)x < 0) result += bias;\n    return (f32)result;\n}}\n"));
    out.extend(edit(source, &rewritten));
    vec![(FAMILY.to_string(), out)]
}

/// The wire form of `variants`: `(source, name, header, rows, has_reader, data_symbol, data, big_endian)`, where the reader
/// answers `data` for `data_symbol` and `b''` for any other symbol (the generator's `WRAPPERS` stand-in does the same).
pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "unsigned_float_bias.variants" => {
            let rows: Vec<Row> = items(a[3]).iter().map(|r| { let p = items(r); (text(p[0]), text(p[1]), text(p[2])) }).collect();
            let dsym = text(a[5]);
            let data: Vec<u8> = items(a[6]).iter().map(|x| x.parse().unwrap()).collect();
            let reader = move |sym: &[char], _n: usize| -> Option<Vec<u8>> { Some(if sym == &dsym[..] { data.clone() } else { vec![] }) };
            let r: Option<&dyn Fn(&[char], usize) -> Option<Vec<u8>>> = if boolean(a[4]) { Some(&reader) } else { None };
            Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows, r, boolean(a[7])), |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
