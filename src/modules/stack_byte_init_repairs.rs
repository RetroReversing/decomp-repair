//! stack_byte_init_repairs.py: a byte initialiser kept inside the stack buffer passed to two measured calls
//! (`measured_stack_buffer_byte_init`), from the target/candidate assembly rows `(marker, instruction, previous)`.
//! `variants` returns `None` where Python raises or the value passes an `i128` (an `integer` that fails).
use super::csource::strip;
use super::integer_repair_support::{calls, edit, integer, split_args, view, IDENT};
use super::pattern_repairs::{finditer, group, lstrip, re, re_m, slice, span};
use super::cs;

const FAMILY: &str = "measured_stack_buffer_byte_init";
const NUM: &str = r"(?:0x[0-9a-fA-F]+|\d+)";
type Text = Vec<char>;

/// `re.fullmatch(pattern, text)`: the groups, `None` when it does not match all of `text`.
fn full(pattern: &str, text: &[char]) -> Option<Vec<Option<usize>>> {
    let m = re(&format!("(?:{pattern})\\Z")).match_at(text, 0)?;
    Some(m)
}

fn s(t: &[char]) -> String {
    t.iter().collect()
}

/// `variants(source, name, header, rows)`.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[(Text, Text, Text)]) -> Option<Vec<(Text, Text)>> {
    let none = Some(vec![]);
    let changed: Vec<usize> = (0..rows.len()).filter(|&i| rows[i].0 != [' ']).collect();
    if changed.len() != 1 {
        return none;
    }
    let row = changed[0];
    let (marker, instruction, previous) = &rows[row];
    if marker != &['<'] || !previous.is_empty() || row < 3 || row + 8 >= rows.len() {
        return none;
    }
    let store = full(&format!(r"sb \$zero, ({NUM})\(\$sp\)"), instruction);
    let base_t = &rows[row - 3].1;
    let base = full(&format!(r"addiu \$a0, \$sp, ({NUM})"), base_t);
    let fmt_t = &rows[row - 2].1;
    let format_load = full(&format!(r"lui \$a1, %hi\(({IDENT})\)"), fmt_t);
    let call_t = &rows[row + 1].1;
    let call = full(&format!(r"jal ({IDENT})"), call_t);
    let use_t = &rows[row + 6].1;
    let use_ = full(&format!(r"jal ({IDENT})"), use_t);
    let (Some(store), Some(base), Some(format_load), Some(call), Some(use_)) = (store, base, format_load, call, use_) else { return none };
    let (store_n, base_n) = (group(instruction, &store, 1), group(base_t, &base, 1));
    let (fmt_name, call_name, use_name) = (group(fmt_t, &format_load, 1), group(call_t, &call, 1), group(use_t, &use_, 1));
    if call_name == use_name || s(&rows[row - 1].1) != format!("addiu $a1, $a1, %lo({})", s(fmt_name)) {
        return none;
    }
    let recv_t = &rows[row + 7].1;
    let Some(receiver) = full(&format!(r"addiu \$a3, \$sp, ({NUM})"), recv_t) else { return none };
    if integer(group(recv_t, &receiver, 1))? != integer(base_n)? {
        return none;
    }
    let mut saved = vec![];
    for r in &rows[..row - 3] {
        if let Some(hit) = full(&format!(r"sw \$(?:ra|s[0-7]), ({NUM})\(\$sp\)"), &r.1) {
            saved.push(integer(group(&r.1, &hit, 1))?);
        }
    }
    if saved.is_empty() {
        return none;
    }
    let (start, slot) = (integer(base_n)?, integer(store_n)?);
    let size = saved.iter().min().unwrap() - start;
    if start < 16 || start % 4 != 0 || !(4 <= slot - start && slot - start < size) || !(5..=64).contains(&size) {
        return none;
    }
    let local = "__repair_print_buffer";
    let mut joined = source.to_vec();
    joined.extend_from_slice(header);
    if s(&joined).contains(local) {
        return none;
    }
    let Some(part) = view(source, name) else { return none };
    let (buf, byte) = (format!("sp{start:X}"), format!("sp{slot:X}"));
    let decl_rx = re_m(&format!(r"^[ \t]*(?P<decl>M2C_UNK {buf};\n[ \t]*s8 {byte};)"));
    let init_rx = re_m(&format!(r"^[ \t]*(?P<init>{byte} = 0;)"));
    let (Some(declarations), Some(initialize)) = (decl_rx.search(&part.clean, 0), init_rx.search(&part.clean, 0)) else { return none };
    let body = part.body();
    let count = |w: &str| finditer(&re(&format!(r"\b{w}\b")), body, 0, body.len()).len();
    if !(part.opening < declarations[0].unwrap() && declarations[0].unwrap() < initialize[0].unwrap() && initialize[0].unwrap() < part.end)
        || count(&buf) != 3
        || count(&byte) != 2
    {
        return none;
    }
    let mut init_end = initialize[1].unwrap();
    let mut edits = vec![
        (span(&declarations, decl_rx.names["decl"]).0, span(&declarations, decl_rx.names["decl"]).1, cs(&format!("char {local}[{size}];"))),
        (span(&initialize, init_rx.names["init"]).0, span(&initialize, init_rx.names["init"]).1, cs(&format!("{local}[{}] = 0;", slot - start))),
    ];
    for (callee, pos) in [(call_name, 0usize), (use_name, 3usize)] {
        let sites = calls(&part, callee);
        if sites.len() != 1 || sites[0].0 <= init_end {
            return none;
        }
        let (a, b) = sites[0];
        let args = split_args(slice(&part.clean, a, b));
        if pos >= args.len() {
            return none;
        }
        let (x, y) = args[pos];
        let raw = slice(&part.clean, a + x, a + y);
        if s(strip(raw)) != format!("&{buf}") {
            return none;
        }
        if pos == 0 {
            let (x1, y1) = if args.len() > 1 { args[1] } else { (0, 0) };
            if s(strip(slice(&part.clean, a + x1, a + y1))) != format!("&{}", s(fmt_name)) {
                return none;
            }
        }
        init_end = b;
        edits.push((a + x + raw.len() - lstrip(raw).len(), a + y, cs(&format!("(M2C_UNK *){local}"))));
    }
    Some(vec![(cs(FAMILY), edit(source, &edits))])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stack_byte_init_repairs.variants" => {
            let rows: Vec<(Text, Text, Text)> = items(a[3])
                .iter()
                .map(|r| {
                    let p = items(r);
                    (text(p[0]), text(p[1]), text(p[2]))
                })
                .collect();
            Some(variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s_(f), s_(t)]))))
        }
        _ => None,
    }
}

fn s_(t: &[char]) -> String {
    super::fmt::s(t)
}
