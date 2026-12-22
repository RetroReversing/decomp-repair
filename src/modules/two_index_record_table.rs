//! Rust-only repair: a table of records read through byte sums of two scaled indexes,
//! `*(s32 *)((G * 0x10) + (i * 0x50) + recs)`, written as `T[i][G].member` at every site: `0x10` is the record's size
//! and `0x50 / 0x10` its column count. The sums may also pass through a local (`p = (G * 0x10) + (i * 0x50) + recs;`
//! then `*(s32 *)(p)` or `((R *)p)->field_8`), which is inlined; `recs = SYM;` over `extern char SYM[];` is followed
//! and dropped. The record's members come from every site at once, so no rule can say it; a narrower read inside a
//! word member is written as a cast of the member (big-endian, the word's low half).
//!
//! A 99-instruction N64 menu loop (SN GCC 2.7.2 `-O2`): 1225 to 945 with this alone, and it is one of the steps the
//! function needs to reach 0.
use super::field_offsets::Layouts;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re, re_m, Edit};
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 187,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "two_index_record_table";

type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn esc(t: &str) -> String {
    s(&escape(&cs(t)))
}

fn number(t: &str) -> Option<i64> {
    t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")).map_or_else(|| t.parse().ok(), |h| i64::from_str_radix(h, 16).ok())
}

fn size_of(ty: &str) -> i64 {
    match ty {
        "u8" | "s8" | "char" => 1,
        "u16" | "s16" | "short" => 2,
        "f64" | "s64" | "u64" => 8,
        _ => 4,
    }
}

/// The text's matches of `pattern` in `clean[lo..hi]` as (start, end, groups).
fn all(clean: &[char], pattern: &str, lo: usize, hi: usize) -> Vec<(usize, usize, Vec<String>)> {
    let pattern = re(pattern);
    finditer(&pattern, clean, lo, hi)
        .iter()
        .map(|m| {
            let groups = (1..m.len() / 2).map(|i| s(group(clean, m, i))).collect();
            (m[0].unwrap(), m[1].unwrap(), groups)
        })
        .collect()
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end);
    let text = s(clean);
    let mut out = vec![];
    let decl = re_m(r"^[ \t]*extern[ \t]+(?:char|u8|s8|unsigned char)[ \t]+([A-Za-z_]\w*)[ \t]*\[[ \t]*\][ \t]*;[ \t]*\r?\n");
    for d in finditer(&decl, clean, 0, part.opening) {
        let symbol = s(group(clean, &d, 1));
        // The locals that only hold the table's address.
        let aliases = all(clean, &format!(r"(?<![\w.>])([A-Za-z_]\w*)\s*=\s*{}\s*;", esc(&symbol)), lo, hi);
        let mut bases = vec![esc(&symbol)];
        bases.extend(aliases.iter().map(|a| esc(&a.2[0])));
        let base = bases.join("|");
        let sum = format!(
            r"\(\s*([A-Za-z_]\w*)\s*\*\s*(0x[0-9A-Fa-f]+|\d+)\s*\)\s*\+\s*\(\s*([A-Za-z_]\w*)\s*\*\s*(0x[0-9A-Fa-f]+|\d+)\s*\)\s*\+\s*(?:\(\s*s32\s*\)\s*)?(?:{base})\b"
        );
        let sums = all(clean, &sum, lo, hi);
        if sums.is_empty() {
            continue;
        }
        // Column, record size, row, row size: the small stride is the record.
        let parts: Vec<(String, i64, String, i64)> = sums
            .iter()
            .filter_map(|x| {
                let (a, m, b, n) = (x.2[0].clone(), number(&x.2[1])?, x.2[2].clone(), number(&x.2[3])?);
                Some(if m <= n { (a, m, b, n) } else { (b, n, a, m) })
            })
            .collect();
        let (column, record, row, stride) = parts[0].clone();
        if parts.len() != sums.len()
            || parts.iter().any(|p| *p != parts[0])
            || record <= 0
            || stride % record != 0
            || stride == record
        {
            continue;
        }
        let element = format!("{symbol}[{row}][{column}]");
        // (start, end, offset, type, cast) of each access, and the address statements to drop.
        let mut sites: Vec<(usize, usize, i64, String)> = vec![];
        let mut drops: Vec<(usize, usize)> = vec![];
        let mut locals: Vec<String> = vec![];
        let mut bad = false;
        for (start, end, _) in &sums {
            let head = &text[..text.char_indices().nth(*start).map_or(text.len(), |x| x.0)];
            let head: Text = head.chars().collect();
            // `*(T *)(SUM)` in place.
            if let Some(m) = all(&head, r"\*\s*\(\s*([A-Za-z_]\w*)\s*\*\s*\)\s*\(\s*$", head.len().saturating_sub(40), head.len()).first() {
                let close = (*end..hi).find(|&i| !clean[i].is_whitespace());
                match close.filter(|&c| clean[c] == ')') {
                    Some(close) => sites.push((m.0, close + 1, 0, m.2[0].clone())),
                    None => bad = true,
                }
                continue;
            }
            // `p = SUM;` or `p = (char *)(SUM);`
            let held = all(&head, r"(?<![\w.>])([A-Za-z_]\w*)\s*=\s*(?:\(\s*[A-Za-z_]\w*\s*\*\s*\)\s*\(\s*)?$", head.len().saturating_sub(60), head.len());
            let semi = (*end..hi).find(|&i| clean[i] == ';');
            let (Some(held), Some(semi)) = (held.first(), semi) else {
                bad = true;
                continue;
            };
            if clean[*end..semi].iter().any(|c| !c.is_whitespace() && *c != ')') {
                bad = true;
                continue;
            }
            drops.push((held.0, semi + 1));
            if !locals.contains(&held.2[0]) {
                locals.push(held.2[0].clone());
            }
        }
        // Every use of a holding local is one of the two reads.
        let mut layouts = Layouts::new(source, header);
        for local in &locals {
            let l = esc(local);
            for (start, end, g) in all(clean, &format!(r"\*\s*\(\s*([A-Za-z_]\w*)\s*\*\s*\)\s*\(\s*{l}\s*\)"), lo, hi) {
                sites.push((start, end, 0, g[0].clone()));
            }
            for (start, end, g) in all(clean, &format!(r"\(\s*\(\s*([A-Za-z_]\w*)\s*\*\s*\)\s*{l}\s*\)\s*->\s*([A-Za-z_]\w*)"), lo, hi) {
                let member = layouts
                    .members(&cs(&g[0]))
                    .flatten()
                    .and_then(|ms| ms.into_iter().find(|m| s(&m.0) == g[1] && !m.1).map(|m| (m.3 as i64, m.2 as i64)));
                let Some((offset, size)) = member else {
                    bad = true;
                    continue;
                };
                // The member's type as the record spells it.
                let body = all(&cs(&text), &format!(r"typedef\s+struct\s*\w*\s*\{{([^{{}}]*)\}}\s*{}\s*;", esc(&g[0])), 0, clean.len());
                let ty = body.first().and_then(|b| {
                    let body = cs(&b.2[0]);
                    all(&body, &format!(r"([A-Za-z_]\w*)\s+{}\s*(?=;)", esc(&g[1])), 0, body.len()).first().map(|m| m.2[0].clone())
                });
                let ty = ty.unwrap_or_else(|| match size { 1 => "u8", 2 => "s16", _ => "s32" }.to_string());
                sites.push((start, end, offset, ty));
            }
            let used = all(clean, &format!(r"(?<![\w.>]){l}\b"), lo, hi);
            let covered = |at: usize| sites.iter().any(|x| x.0 <= at && at < x.1) || drops.iter().any(|x| x.0 <= at && at < x.1);
            let declaration = re_m(&format!(r"^[ \t]*(?:[A-Za-z_]\w*[ \t]+)+\*?[ \t]*{l}[ \t]*;[ \t]*\r?\n"));
            match finditer(&declaration, clean, lo, hi).first() {
                Some(m) => {
                    let (a, b) = (m[0].unwrap(), m[1].unwrap());
                    if used.iter().any(|u| !covered(u.0) && !(a <= u.0 && u.0 < b)) {
                        bad = true;
                    }
                    drops.push((a, b));
                }
                None => bad = true,
            }
        }
        // The aliases go with their declarations; nothing else may name them or the table.
        for (start, end, g) in &aliases {
            let a = esc(&g[0]);
            let declaration = re_m(&format!(r"^[ \t]*(?:[A-Za-z_]\w*[ \t]+)+\*?[ \t]*{a}[ \t]*;[ \t]*\r?\n"));
            let Some(m) = finditer(&declaration, clean, lo, hi).first().cloned() else {
                bad = true;
                continue;
            };
            let (da, db) = (m[0].unwrap(), m[1].unwrap());
            let extra = all(clean, &format!(r"(?<![\w.>]){a}\b"), lo, hi).iter().any(|u| {
                !(da <= u.0 && u.0 < db) && !(*start <= u.0 && u.0 < *end) && !sums.iter().any(|x| x.0 <= u.0 && u.0 < x.1)
            });
            bad |= extra;
            drops.push((da, db));
            drops.push((*start, *end));
        }
        let mentions = all(clean, &format!(r"(?<![\w.>]){}\b", esc(&symbol)), lo, hi);
        bad |= mentions.iter().any(|u| !aliases.iter().any(|a| a.0 <= u.0 && u.0 < a.1) && !sums.iter().any(|x| x.0 <= u.0 && u.0 < x.1));
        if bad || sites.is_empty() {
            continue;
        }
        // One member per offset, the widest read there; a narrower read inside it is a cast of it.
        let mut members: Vec<(i64, String)> = vec![];
        let mut ordered: Vec<(i64, i64, String)> = sites.iter().map(|x| (x.2, -size_of(&x.3), x.3.clone())).collect();
        ordered.sort_by(|a, b| (a.0, a.1).cmp(&(b.0, b.1)));
        let mut end = 0;
        for (offset, size, ty) in ordered {
            if offset >= end {
                members.push((offset, ty));
                end = offset - size;
            }
        }
        if end > record {
            continue;
        }
        let type_name = format!("__repair_row_{symbol}");
        let mut body = String::new();
        let mut at = 0;
        for (offset, ty) in &members {
            if *offset > at {
                body.push_str(&format!(" u8 pad_{at:X}[{}];", offset - at));
            }
            body.push_str(&format!(" {ty} field_{offset:X};"));
            at = offset + size_of(ty);
        }
        if at < record {
            body.push_str(&format!(" u8 pad_{at:X}[{}];", record - at));
        }
        let declared = format!("typedef struct {{{body} }} {type_name};\nextern {type_name} {symbol}[][{}];\n", stride / record);
        let mut edits: Vec<Edit> = vec![(d[0].unwrap(), d[1].unwrap(), cs(&declared))];
        for (start, end, offset, ty) in &sites {
            let Some((home, home_type)) = members.iter().rev().find(|m| m.0 <= *offset) else { continue };
            let access = format!("{element}.field_{home:X}");
            let access = if *home == *offset && home_type == ty { access } else { format!("({ty}){access}") };
            edits.push((*start, *end, cs(&access)));
        }
        // A dropped statement takes its whole line when nothing else is on it.
        for (start, end) in drops {
            let line = clean[..start].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
            let next = clean[end.saturating_sub(1)..].iter().position(|&c| c == '\n').map_or(clean.len(), |i| end.saturating_sub(1) + i + 1);
            let alone = clean[line..start].iter().all(|c| c.is_whitespace()) && clean[end.min(next)..next].iter().all(|c| c.is_whitespace());
            let edit = if alone { (line, next, vec![]) } else { (start, end, vec![]) };
            if !edits.iter().any(|e| e.0 < edit.1 && edit.0 < e.1) {
                edits.push(edit);
            }
        }
        out.push((cs(FAMILY), edit(source, &edits)));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "two_index_record_table.variants" => {
            let get = |i: usize| text(a.get(i).copied().unwrap_or("\"\""));
            let v = variants(&get(0), &get(1), &get(2));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn byte_sums_become_one_record_table() {
        let src = "typedef struct { u8 pad0[4]; int field_4; } R;\nextern char D_1000[];\nextern int G;\n\
void f(int i) {\n    char *recs;\n    void *tmp;\n    recs = D_1000;\n    if (*(s32 *)((G * 0x10) + (i * 0x50) + recs)) {\n        tmp = (G * 0x10) + (i * 0x50) + recs;\n        g(((R *)tmp)->field_4);\n    }\n}\n";
        let out = variants(&cs(src), &cs("f"), &[]);
        assert_eq!(out.len(), 1);
        let txt = s(&out[0].1);
        assert!(txt.contains("typedef struct { s32 field_0; int field_4; u8 pad_8[8]; } __repair_row_D_1000;\nextern __repair_row_D_1000 D_1000[][5];\n"), "{txt}");
        assert!(txt.contains("if (D_1000[i][G].field_0) {"), "{txt}");
        assert!(txt.contains("g(D_1000[i][G].field_4);") && !txt.contains("recs") && !txt.contains("tmp"), "{txt}");
    }
}
