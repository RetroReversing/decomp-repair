//! measured_record_pointer_update.py: recover the measured write-before-read order for a record pointer update.
//! Domain: a number with more than 128 bits, or a decimal literal with a leading zero (Python's `int(..., 0)` raises), makes
//! `variants` answer `None` (keep the Python) when the comparison that reads it is reached.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, re, re_m, Edit};
use super::wave3_m_util::{grp, int0, span};
use super::{cs, escape};
use crate::scan::py_isspace;

type Text = Vec<char>;
type Row = (Text, Text, Text);

const NUM: &str = r"(?:0x[0-9a-fA-F]+|[0-9]+)";
const FAMILY: &str = "measured_record_pointer_update";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `' '.join(text.split())`.
fn squeeze(t: &[char]) -> Text {
    let mut out: Text = vec![];
    let mut in_word = false;
    for &c in t {
        if py_isspace(c) {
            in_word = false;
        } else {
            if !in_word && !out.is_empty() {
                out.push(' ');
            }
            out.push(c);
            in_word = true;
        }
    }
    out
}

fn joined(rows: &[Row], left: bool) -> Text {
    let mut out: Text = vec![];
    let mut first = true;
    for r in rows {
        let t = if left { &r.1 } else { &r.2 };
        if t.is_empty() {
            continue;
        }
        if !first {
            out.push('\n');
        }
        first = false;
        out.extend(squeeze(t));
    }
    out
}

/// `int(text, 0)`; `Err(())` where the Python raises or the value does not fit (the `None` domain).
fn num0(t: &[char]) -> Result<u128, ()> {
    int0(t).ok().flatten().ok_or(())
}

fn num16(t: &[char]) -> Result<u128, ()> {
    u128::from_str_radix(&st(t), 16).map_err(|_| ())
}

/// `variants(source, name, header, rows)`; `None`: see the domain note at the top.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[Row]) -> Option<Vec<(Text, Text)>> {
    let none = Some(vec![]);
    let (target, candidate) = (joined(rows, true), joined(rows, false));
    let target_re = re(&format!(
        r"lui \$a0, %hi\(({IDENT})\)\nlw \$a0, %lo\(\1\)\(\$a0\)\nsw \$s0, ({NUM})\(\$a0\)\nlw \$a1, \2\(\$a0\)\naddiu \$v1, \$zero, ({NUM})\nsh \$v1, ({NUM})?\(\$a0\)\nlw \$v1, ({NUM})\(\$a1\)\nsw \$v1, ({NUM})\(\$a0\)\njal ({IDENT})\nmove \$a0, \$v0"
    ));
    let cand_re = re(&format!(
        r"lui \$a0, %hi\(({IDENT})\)\nlw \$a0, %lo\(\1\)\(\$a0\)\nlw \$a1, ({NUM})\(\$a0\)\nsw \$s0, \2\(\$a0\)\nlw \$a2, ({NUM})\(\$a1\)\naddiu \$v1, \$zero, ({NUM})\nsh \$v1, ({NUM})?\(\$a0\)\nsw \$a2, ({NUM})\(\$a0\)"
    ));
    let (Some(t), Some(c)) = (target_re.search(&target, 0), cand_re.search(&candidate, 0)) else { return none };
    // target: global1 slot2 flagvalue3 flag4 src5 dest6 restore7; candidate: global1 slot2 src3 flagvalue4 flag5 dest6
    let tg = |n: usize| grp(&target, &t, n);
    let cg = |n: usize| grp(&candidate, &c, n);
    if tg(1) != cg(1) || tg(2) != cg(2) || tg(5) != cg(3) || tg(6) != cg(6) || tg(4) != cg(5) || tg(3) != cg(4) {
        return none;
    }
    let restore = tg(7).unwrap().to_vec();
    let Some(part) = view(source, name) else { return none };
    if re(r"\b(?:volatile|asm|__asm__)\b").search(&part.clean, 0).is_some() {
        return none;
    }
    let pattern = re(&format!(
        r"((?P<tmp>{IDENT})\s*=\s*\(\(\s*(?P<type>__repair_record_{IDENT})\s*\*\s*\)\s*(?P<global>{IDENT})\s*\)\s*->\s*field_(?P<slot>[0-9a-fA-F]+)\s*;)\s*(\(\(\s*(?P=type)\s*\*\s*\)\s*(?P=global)\s*\)\s*->\s*field_(?P=slot)\s*=\s*(?P<owner>{IDENT})\s*;)\s*(\(\(\s*(?P=type)\s*\*\s*\)\s*(?P=global)\s*\)\s*->\s*field_(?P<dest>[0-9a-fA-F]+)\s*=\s*\(s32\)\s*M2C_FIELD\(\s*(?P=tmp)\s*,\s*s32\s*\*\s*,\s*(?P<src>{NUM})\s*\)\s*;)\s*(\(\(\s*(?P=type)\s*\*\s*\)\s*(?P=global)\s*\)\s*->\s*field_(?P<flagoff>[0-9a-fA-F]+)\s*=\s*(?P<flagvalue>{NUM})\s*;)\s*{}\(\s*{IDENT}\s*,\s*(?P=tmp)\s*\)\s*;",
        escape(&restore).iter().collect::<String>()
    ));
    let body = part.body().to_vec();
    let hits = finditer(&pattern, &body, 0, body.len());
    if hits.len() != 1 {
        return none;
    }
    let m = &hits[0];
    // groups: read1 tmp2 type3 global4 slot5 write6 owner7 copy8 dest9 src10 flag11 flagoff12 flagvalue13
    let g = |n: usize| grp(&body, m, n).unwrap().to_vec();
    let (tmp, global, slot, owner, dest, src, flagoff, flagvalue) = (g(2), g(4), g(5), g(7), g(9), g(10), g(12), g(13));
    if global != tg(1).unwrap() {
        return none;
    }
    let (slot_v, dest_v, flag_v) = (num16(&slot).ok()?, num16(&dest).ok()?, num16(&flagoff).ok()?);
    if slot_v != num0(tg(2).unwrap()).ok()? || dest_v != num0(tg(6).unwrap()).ok()? || num0(&src).ok()? != num0(tg(5).unwrap()).ok()? {
        return none;
    }
    let flag_t = tg(4).map(|x| x.to_vec()).unwrap_or_else(|| cs("0"));
    if flag_v != num0(&flag_t).ok()? || num0(&flagvalue).ok()? != num0(tg(3).unwrap()).ok()? {
        return none;
    }
    if slot_v == dest_v || slot_v == flag_v || dest_v == flag_v {
        return none;
    }
    let head = &part.clean[..part.opening];
    if re(&format!(r"\bextern\s+void\s*\*\s*{}\s*;", st(&escape(&global)))).search(head, 0).is_none() {
        return none;
    }
    if re(&format!(r"\bvoid\s*\*\s*{}\s*;", st(&escape(&tmp)))).search(&body, 0).is_none() {
        return none;
    }
    if re(&format!(r"\bvoid\s*\*\s*{}\b", st(&escape(&owner)))).search(head, 0).is_none() {
        return none;
    }
    if re(&format!(r"\b{}\b", st(&escape(&tmp)))).find_all(&body).len() != 4 {
        return none;
    }
    let mut both = source.to_vec();
    both.push('\n');
    both.extend_from_slice(header);
    for k in [&tmp, &owner, &global] {
        if re_m(&format!(r"^\s*#\s*define\s+{}\b", st(&escape(k)))).search(&both, 0).is_some() {
            return none;
        }
    }
    let start = part.opening + 1;
    let (read_s, _) = span(m, 1);
    let (_, flag_e) = span(m, 11);
    let line_start = source[..start + read_s].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    let mut original: Text = source[line_start..start + read_s].to_vec();
    original.extend_from_slice(&source[start + read_s..start + flag_e]);
    let has = |n: &str| original.windows(n.len()).any(|w| w.iter().collect::<String>() == n);
    if has("/*") || has("//") || original.contains(&'#') {
        return none;
    }
    let mut replacement: Text = vec![];
    for (k, key) in [6usize, 11, 1, 8].iter().enumerate() {
        if k > 0 {
            replacement.extend(cs("\n    "));
        }
        let (a, b) = span(m, *key);
        replacement.extend_from_slice(&source[start + a..start + b]);
    }
    let edits: Vec<Edit> = vec![(start + read_s, start + flag_e, replacement)];
    Some(vec![(cs(FAMILY), edit(source, &edits))])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_record_pointer_update.variants" => {
            let rows: Vec<Row> = items(a[3]).iter().map(|r| { let p = items(r); (text(p[0]), text(p[1]), text(p[2])) }).collect();
            let Some(r) = variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows) else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
