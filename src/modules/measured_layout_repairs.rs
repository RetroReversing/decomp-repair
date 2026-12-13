//! measured_layout_repairs.py: small layout candidates with matching stack or word-store evidence.
//! Wire formats (the Python takes a `report` dict and a `symbols` object): rows are `[mark, target, candidate]` lists of
//! strings, the report a dict (list of `[key, value]` pairs), `symbols` `none` or a list of `[name, size, address, kind]`
//! (the tests' wrapper builds the object). `Err` = where the Python would raise (`ni`).
use super::csource::{blank, strip};
use super::integer_repair_support::{edit, integer, split_args, view, View, IDENT, INTEGER, NUMBER};
use super::pattern_repairs::{close, finditer, group, lstrip, re, rstrip, slice, slice_from};
use super::{cs, escape};
use crate::pyre::{Regex, DOTALL};
use std::collections::HashMap;

type Text = Vec<char>;
type Row = (Text, Text, Text);

const NAME: &str = r"D_[0-9A-Fa-f]{8}";
const REG: &str = r"\$\w+";

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}
fn full(p: &str) -> Regex {
    re(&format!(r"^(?:{p})\Z"))
}
fn is(t: &[char], s: &str) -> bool {
    st(t) == s
}
fn int(t: &[char]) -> Result<i128, ()> {
    integer(t).ok_or(())
}

/// The report fields the functions read.
#[derive(Default)]
pub struct Report {
    pub frame_delta: Option<i128>,
    pub saved_deltas: Option<Vec<i128>>,
    pub local_deltas: Option<Vec<i128>>,
    pub frame_only_gap: Option<i128>,
    pub local_operands: Option<Vec<(Option<i128>, Option<i128>)>>,
}

fn int_list(s: &str) -> Option<Vec<i128>> {
    if !s.starts_with('[') {
        return None;
    }
    super::fmt::items(s).iter().map(|x| x.parse().ok()).collect()
}

fn pairs(s: &str) -> Vec<(Text, String)> {
    super::fmt::items(s)
        .iter()
        .map(|p| {
            let kv = super::fmt::items(p);
            (super::fmt::text(kv[0]), kv[1].to_string())
        })
        .collect()
}

pub fn parse_report(s: &str) -> Report {
    let mut r = Report::default();
    for (k, v) in pairs(s) {
        match st(&k).as_str() {
            "frame_delta" => r.frame_delta = v.parse().ok(),
            "saved_deltas" => r.saved_deltas = int_list(&v),
            "local_deltas" => r.local_deltas = int_list(&v),
            "frame_only_gap" => r.frame_only_gap = v.parse().ok(),
            "local_operands" => {
                r.local_operands = Some(
                    super::fmt::items(&v)
                        .iter()
                        .map(|d| {
                            let m: HashMap<String, String> = pairs(d).into_iter().map(|(k, v)| (st(&k), v)).collect();
                            (m.get("target").and_then(|x| x.parse().ok()), m.get("delta").and_then(|x| x.parse().ok()))
                        })
                        .collect(),
                )
            }
            _ => {}
        }
    }
    r
}

pub fn parse_rows(s: &str) -> Vec<Row> {
    super::fmt::items(s)
        .iter()
        .map(|r| {
            let v = super::fmt::items(r);
            (super::fmt::text(v[0]), super::fmt::text(v[1]), super::fmt::text(v[2]))
        })
        .collect()
}

fn unused_outer_declarations(part: &View, pattern: &Regex) -> Vec<Vec<Option<usize>>> {
    let mut out = vec![];
    for hit in finditer(pattern, &part.clean, part.opening + 1, part.end) {
        let prefix = slice(&part.clean, part.opening + 1, hit[0].unwrap());
        let (o, c) = (prefix.iter().filter(|&&x| x == '{').count(), prefix.iter().filter(|&&x| x == '}').count());
        let pr = rstrip(prefix);
        let name = esc(group(&part.clean, &hit, 1));
        if o == c
            && (pr.is_empty() || pr.last() == Some(&';'))
            && re(&format!(r"\b{name}\b")).find_all(part.body()).len() == 1
            && re(r"/[*/]").search(slice(&part.source, hit[0].unwrap(), hit[1].unwrap()), 0).is_none()
        {
            out.push(hit);
        }
    }
    out
}

fn decl_re() -> Regex {
    re(r"\b(?:char|s8|u8|unsigned\s+char)\s+((?:frame|padd?|pad|unused)\w*)\s*\[\s*(0x[0-9a-fA-F]+|\d+)\s*\]\s*;")
}

/// `unused_frame_array(source, name, rows, report)`.
pub fn unused_frame_array(source: &[char], name: &[char], rows: &[Row], report: &Report) -> Result<Vec<(String, Text)>, ()> {
    let delta = report.frame_delta;
    let ok = matches!(delta, Some(-32) | Some(-24) | Some(-16) | Some(-8) | Some(-4) | Some(8) | Some(16) | Some(24) | Some(32));
    let Some(delta) = delta.filter(|_| ok) else { return Ok(vec![]) };
    if report.saved_deltas != Some(vec![delta]) || !(report.local_deltas == Some(vec![]) || report.local_deltas == Some(vec![0])) {
        return Ok(vec![]);
    }
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let marks = |ms: &[&str]| rows.iter().all(|r| ms.iter().any(|m| is(&r.0, m)));
    if delta > 0 {
        let arrays = unused_outer_declarations(&part, &decl_re());
        if arrays.len() != 1 || !rows.iter().any(|r| is(&r.0, "s")) {
            return Ok(vec![]);
        }
        let hit = &arrays[0];
        let count = int(group(&part.clean, hit, 2))?;
        if !(1..=64).contains(&count) {
            return Ok(vec![]);
        }
        let rep = cs(&(count + delta).to_string());
        return Ok(vec![("measured_grow_unused_frame_array".into(), edit(source, &[(hit[4].unwrap(), hit[5].unwrap(), rep)]))]);
    }
    if delta == -8 && marks(&[" ", "s", "r"]) {
        let words = unused_outer_declarations(&part, &re(&format!(r"\bvolatile\s+[su]64\s+({IDENT})\s*;")));
        if words.len() == 1 {
            return Ok(vec![("measured_unused_frame_word".into(), edit(source, &[(words[0][0].unwrap(), words[0][1].unwrap(), vec![])]))]);
        }
    }
    if !marks(&[" ", "s"]) {
        return Ok(vec![]);
    }
    for hit in unused_outer_declarations(&part, &decl_re()) {
        if int(group(&part.clean, &hit, 2))? != -delta {
            continue;
        }
        let span = (hit[0].unwrap(), hit[1].unwrap());
        let rep = vec!['\n'; slice(source, span.0, span.1).iter().filter(|&&c| c == '\n').count()];
        return Ok(vec![("measured_unused_frame_array".into(), edit(source, &[(span.0, span.1, rep)]))]);
    }
    let candidate = trim_generated_frame_view(&part, (-delta) as usize);
    Ok(candidate.map(|c| vec![("measured_trim_frame_view".to_string(), c)]).unwrap_or_default())
}

fn trim_generated_frame_view(part: &View, excess: usize) -> Option<Text> {
    let body = part.body();
    if re(r"\b(?:volatile|asm|__asm__)\b").search(body, 0).is_some() {
        return None;
    }
    let overlay = Regex::new(&cs(r"\s*union\s*\{\s*unsigned char bytes\[(\d+)\];(.*?)\} m2c_initial_frame;"), DOTALL).ok()?.match_at(body, 0)?;
    let member = re(r"struct \{ (?:unsigned char pad\[(\d+)\]; )?(M2C_UNK|[su](?:8|16|32)|f32) value; \} (view_sp[0-9A-Fa-f]+);");
    let mut remaining: Text = group(body, &overlay, 2).to_vec();
    let mut fields: Vec<(Text, usize)> = vec![];
    loop {
        remaining = lstrip(&remaining).to_vec();
        if remaining.is_empty() {
            break;
        }
        let hit = member.match_at(&remaining, 0)?;
        let fname = group(&remaining, &hit, 3).to_vec();
        if fields.iter().any(|f| f.0 == fname) {
            return None;
        }
        let width = match st(group(&remaining, &hit, 2)).as_str() {
            "s8" | "u8" => 1,
            "s16" | "u16" => 2,
            _ => 4,
        };
        let offset: usize = if hit[2].is_some() { st(group(&remaining, &hit, 1)).parse().ok()? } else { 0 };
        if offset % width != 0 {
            return None;
        }
        fields.push((fname, offset + width));
        remaining = slice_from(&remaining, hit[1].unwrap()).to_vec();
    }
    let count = st(group(body, &overlay, 1)).parse::<i128>().ok()? - excess as i128;
    if fields.is_empty() || count < fields.iter().map(|f| f.1).max().unwrap() as i128 {
        return None;
    }
    let tail = slice_from(body, overlay[1].unwrap());
    let names: Vec<String> = fields.iter().map(|f| st(&f.0)).collect();
    let covered = super::csource::sub(&re(&format!(r"\bm2c_initial_frame\.(?:{})\.value\b", names.join("|"))), tail, &[]);
    if covered == tail || re(r"\bm2c_initial_frame\b").search(&covered, 0).is_some() {
        return None;
    }
    let (s, e) = (part.opening + 1 + overlay[2].unwrap(), part.opening + 1 + overlay[3].unwrap());
    Some(edit(&part.source, &[(s, e, cs(&count.to_string()))]))
}

/// `scoped_frame_array(source, name, rows, report)`.
pub fn scoped_frame_array(source: &[char], name: &[char], rows: &[Row], report: &Report) -> Result<Option<Text>, ()> {
    let Some(gap) = report.frame_only_gap.filter(|g| [8, 16, 24, 32].contains(g)) else { return Ok(None) };
    let Some(part) = view(source, name) else { return Ok(None) };
    let fresh = "__repair_stack_padding";
    if re(fresh).search(&part.clean, 0).is_some() || re(r"\b(?:volatile|asm|__asm__)\b").search(part.body(), 0).is_some() {
        return Ok(None);
    }
    let clean = &part.clean;
    let rf = slice(clean, part.opening, part.end).iter().rposition(|&c| c == '}').map(|p| p + part.opening);
    let stop = match rf {
        Some(p) => p,
        None => clean.len() - 1,
    };
    let body = slice(clean, part.opening + 1, stop);
    for call in re(&format!(r"(?:^|(?<=[;}}]))\s*({IDENT})\s*\(")).find_all(body) {
        let start = call[1].unwrap() - 1;
        let end = close(body, start, '(', ')').filter(|&e| e != 0);
        let Some(end) = end else { continue };
        if !is(strip(slice_from(body, end)), ";") {
            continue;
        }
        let prefix = &body[..call[0].unwrap()];
        if prefix.iter().filter(|&&c| c == '{').count() != prefix.iter().filter(|&&c| c == '}').count() {
            continue;
        }
        let callee = format!("jal {}", st(group(body, &call, 1)));
        let matches: Vec<usize> = rows.iter().enumerate().filter(|(_, r)| is(&r.0, " ") && is(&r.1, &callee) && is(&r.2, &callee)).map(|(i, _)| i).collect();
        if matches.len() != 1 {
            return Ok(None);
        }
        let index = matches[0];
        let incoming: Vec<&Text> = rows[index.saturating_sub(8)..index].iter().filter(|r| is(&r.0, " ") && r.1 == r.2).map(|r| &r.1).collect();
        let offsets: Vec<Option<i128>> =
            report.local_operands.as_ref().ok_or(())?.iter().filter(|s| s.1 == Some(0)).map(|s| s.0).collect();
        let arguments = slice(body, start + 1, end.saturating_sub(1));
        for (position, (begin, finish)) in split_args(arguments).into_iter().take(4).enumerate() {
            let piece = slice(arguments, begin, finish);
            let Some(local) = full(&format!(r"\s*(?&)\s*({IDENT})\s*")).match_at(piece, 0) else { continue };
            let lname = esc(group(piece, &local, 1));
            if re(&format!(r"\b{INTEGER}\s+{lname}\s*;")).search(prefix, 0).is_none() {
                continue;
            }
            let assign = re(&format!(r"\w+ \$a{position},"));
            let assignment: Text = incoming.iter().rev().find(|l| assign.match_at(l, 0).is_some()).map(|l| (*l).clone()).unwrap_or_default();
            if let Some(setup) = full(&format!(r"addiu \$a{position}, \$sp, ({NUMBER})")).match_at(&assignment, 0) {
                if offsets.contains(&Some(int(group(&assignment, &setup, 1))?)) {
                    let from = part.opening + 1 + end;
                    let insert = clean.iter().skip(from).position(|&c| c == ';').map(|p| p + from + 1).ok_or(())?;
                    let addition = format!("\n    {{\n        /* Inferred frame reservation; original purpose unknown. */\n        char {fresh}[{gap}];\n    }}");
                    return Ok(Some(edit(source, &[(insert, insert, cs(&addition))])));
                }
            }
        }
        return Ok(None);
    }
    Ok(None)
}

/// `copy_witness(rows)` as a list: `(destination, first, second)` symbol names.
pub fn copy_witness(rows: &[Row]) -> Result<Vec<(Text, Text, Text)>, ()> {
    let target: Vec<(&Text, &Text)> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| (&r.0, &r.1)).collect();
    let high = full(&format!(r"lui\s+({REG}),\s*%hi\(({NAME})\)"));
    let base = full(&format!(r"addiu\s+({REG}),\s*\1,\s*%lo\(({NAME})\)"));
    let load = full(&format!(r"lw\s+({REG}),\s*%lo\(({NAME})\)\(({REG})\)"));
    let store = full(&format!(r"sw\s+({REG}),\s*(0x[0-9a-fA-F]+|\d+)?\(({REG})\)"));
    let mut out = vec![];
    if target.len() < 3 {
        return Ok(out);
    }
    for i in 1..target.len() - 1 {
        let (marker, line) = target[i];
        let (next_marker, next_line) = target[i + 1];
        let (Some(a), Some(b)) = (store.match_at(line, 0), store.match_at(next_line, 0)) else { continue };
        if is(marker, " ") && marker == next_marker || group(line, &a, 3) != group(next_line, &b, 3) {
            continue;
        }
        let off = |t: &[char], m: &Vec<Option<usize>>| -> Result<i128, ()> {
            if m[4].is_some() { int(group(t, m, 2)) } else { Ok(0) }
        };
        if off(line, &a)? != 0 || off(next_line, &b)? != 4 || group(line, &a, 1) == group(next_line, &b, 1) {
            continue;
        }
        let window: Vec<&Text> = target[i.saturating_sub(6)..i].iter().map(|t| t.1).collect();
        if window.len() != 6 {
            continue;
        }
        let pats = [&high, &base, &high, &load, &high, &load];
        let ms: Vec<Option<Vec<Option<usize>>>> = pats.iter().zip(window.iter()).map(|(p, t)| p.match_at(t, 0)).collect();
        if ms.iter().any(|m| m.is_none()) {
            continue;
        }
        let g = |k: usize, n: usize| group(window[k], ms[k].as_ref().unwrap(), n);
        let (dest_hi, base_m, first_hi, first, second_hi, second) = (0, 1, 2, 3, 4, 5);
        let (a1, a3, b1) = (group(line, &a, 1), group(line, &a, 3), group(next_line, &b, 1));
        let _ = dest_hi;
        if (g(0, 1), g(0, 2)) != (g(base_m, 1), g(base_m, 2))
            || g(base_m, 1) != a3
            || (g(first_hi, 1), g(first_hi, 2)) != (g(first, 3), g(first, 2))
            || (g(second_hi, 1), g(second_hi, 2)) != (g(second, 3), g(second, 2))
            || (g(first, 1), g(second, 1)) != (a1, b1)
            || [g(first, 1), g(first, 3), g(second, 1), g(second, 3)].contains(&g(base_m, 1))
            || g(first, 1) == g(second, 3)
        {
            continue;
        }
        out.push((g(base_m, 2).to_vec(), g(first, 2).to_vec(), g(second, 2).to_vec()));
    }
    Ok(out)
}

pub type Symbols = HashMap<Text, (i128, i128, String)>;

/// `paired_word_copy(source, name, header, rows, symbols, flags)`.
pub fn paired_word_copy(source: &[char], name: &[char], header: &[char], rows: &[Row], symbols: Option<&Symbols>, flags: &[Text]) -> Result<Vec<(String, Text)>, ()> {
    let Some(symbols) = symbols else { return Ok(vec![]) };
    if flags.iter().any(|f| is(f, "-fstrict-aliasing")) {
        return Ok(vec![]);
    }
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    if re("__repair_word_pair").search(&part.clean, 0).is_some() {
        return Ok(vec![]);
    }
    let mut context = blank(header);
    context.push('\n');
    context.extend_from_slice(slice(&part.clean, 0, part.opening));
    let data = |k: &str| k == "data" || k == "bss";
    for (dest, first, second) in copy_witness(rows)? {
        let (Some(to), Some(lo), Some(hi)) = (symbols.get(&dest), symbols.get(&first), symbols.get(&second)) else { continue };
        if to.0 < 8 || (to.1 | lo.1) & 3 != 0 || hi.1 != lo.1 + 4 || (to.1 - lo.1).abs() < 8 || !data(&to.2) || !data(&lo.2) || !data(&hi.2) {
            continue;
        }
        let mut names: Vec<Text> = vec![];
        for g in re(r"\bextern\s+s32\s+([^;{}]+);").find_all(&context) {
            for sym in group(&context, &g, 1).split(|&c| c == ',') {
                names.push(strip(sym).to_vec());
            }
        }
        if !names.contains(&first) || !names.contains(&second) {
            continue;
        }
        let (d, f, s2) = (esc(&dest), esc(&first), esc(&second));
        let forms = [
            format!(r"M2C_FIELD\s*\(\s*&\s*{d}\s*,\s*s32\s*\*\s*,\s*0\s*\)\s*=\s*{f}\s*;\s*M2C_FIELD\s*\(\s*&\s*{d}\s*,\s*s32\s*\*\s*,\s*4\s*\)\s*=\s*{s2}\s*;"),
            format!(r"\{{\s*s32\s*\*\s*({IDENT})\s*=\s*\(\s*s32\s*\*\s*\)\s*&\s*{d}\s*;\s*\1\s*\[\s*0\s*\]\s*=\s*{f}\s*;\s*\1\s*\[\s*1\s*\]\s*=\s*{s2}\s*;\s*\}}"),
        ];
        for pattern in forms {
            let hits = finditer(&re(&pattern), &part.clean, part.opening + 1, part.end);
            if hits.len() != 1 {
                continue;
            }
            let (s, e) = (hits[0][0].unwrap(), hits[0][1].unwrap());
            let original = slice(source, s, e);
            if re(r"/[*/]").search(original, 0).is_some() {
                continue;
            }
            let (ds, fs) = (st(&dest), st(&first));
            let mut rep = cs(&format!("{{ typedef struct {{ s32 words[2]; }} __repair_word_pair; *(__repair_word_pair *)&{ds} = *(__repair_word_pair *)&{fs}; }}"));
            rep.extend(vec!['\n'; original.iter().filter(|&&c| c == '\n').count()]);
            return Ok(vec![("measured_paired_word_copy".into(), edit(source, &[(s, e, rep)]))]);
        }
    }
    Ok(vec![])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let fams = |r: Result<Vec<(String, Text)>, ()>| match r {
        Ok(r) => list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
        Err(()) => "ni".into(),
    };
    match name {
        "measured_layout_repairs.unused_frame_array" => {
            Some(fams(unused_frame_array(&text(a[0]), &text(a[1]), &parse_rows(a[2]), &parse_report(a[3]))))
        }
        "measured_layout_repairs.scoped_frame_array" => Some(match scoped_frame_array(&text(a[0]), &text(a[1]), &parse_rows(a[2]), &parse_report(a[3])) {
            Ok(r) => opt(r, |t| s(&t)),
            Err(()) => "ni".into(),
        }),
        "measured_layout_repairs.copy_witness" => Some(match copy_witness(&parse_rows(a[0])) {
            Ok(r) => list(&r, |(x, y, z)| tuple(&[s(x), s(y), s(z)])),
            Err(()) => "ni".into(),
        }),
        "measured_layout_repairs.paired_word_copy" => {
            let symbols: Option<Symbols> = if a[4] == "none" {
                None
            } else {
                Some(
                    items(a[4])
                        .iter()
                        .map(|e| {
                            let v = items(e);
                            (text(v[0]), (v[1].parse().unwrap(), v[2].parse().unwrap(), st(&text(v[3]))))
                        })
                        .collect(),
                )
            };
            let flags: Vec<Text> = items(a[5]).iter().map(|f| text(f)).collect();
            Some(fams(paired_word_copy(&text(a[0]), &text(a[1]), &text(a[2]), &parse_rows(a[3]), symbols.as_ref(), &flags)))
        }
        n if n.starts_with("measured_layout_repairs.") => Some("ni".into()),
        _ => None,
    }
}
