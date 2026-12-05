//! table_base_stage.py: a table slot's address written with the base and the index staged before it.
//! Complete for every argument.
use super::arm_block_support::{brace_pairs, local_declaration, statements, IDENT};
use super::csource::blank;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{re, re_m, slice, slice_from, Edit};
use super::wave3_m_util::{find_ch, grp, rfind_ch, strip};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "table_base_stage";

fn arrays(text: &[char]) -> Vec<Text> {
    let clean = blank(text);
    re_m(&format!(r"(?m)^[ \t]*extern\b[^;()]*?\b({IDENT})\s*\[\s*[^\]]*\]\s*;"))
        .find_all(&clean)
        .iter()
        .map(|m| grp(&clean, m, 1).unwrap().to_vec())
        .collect()
}

fn leading_blanks(t: &[char]) -> &[char] {
    let n = t.iter().take_while(|&&c| c == ' ' || c == '\t').count();
    &t[..n]
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let mut known = arrays(slice(clean, 0, part.opening));
    known.extend(arrays(header));
    let Some(Some(mut pairs)) = brace_pairs(clean, part.opening as isize, part.end as isize) else { return vec![] };
    if pairs.is_empty() || known.is_empty() {
        return vec![];
    }
    pairs.sort();
    let slot = re(&format!(r"(?:(?P<v>{IDENT})\s*=(?!=)\s*&\s*(?P<sym>{IDENT})\s*\[(?P<idx>[^\[\];]+)\]\s*;)\Z"));
    let narrow = re(r"\(\s*(?:s16|u16|s8|u8|short|unsigned short|signed char|unsigned char)\s*\)");
    struct Site {
        start: usize,
        end: usize,
        v: Text,
        sym: Text,
        idx: Text,
        declared: (Text, Text),
    }
    let mut sites: Vec<Site> = vec![];
    for (open, shut) in pairs {
        let Some(spans) = statements(clean, open as isize + 1, shut as isize) else { continue };
        for (start, end) in spans {
            let stripped = strip(slice(clean, start, end));
            let Some(hit) = slot.match_at(stripped, 0) else { continue };
            let (v, sym, idx) = (grp(stripped, &hit, 1).unwrap(), grp(stripped, &hit, 2).unwrap(), grp(stripped, &hit, 3).unwrap());
            if !known.iter().any(|a| a == sym) || narrow.search(idx, 0).is_none() {
                continue;
            }
            let Some(declared) = local_declaration(clean, part.opening, v) else { continue };
            if declared.1.is_empty() {
                continue;
            }
            sites.push(Site { start, end, v: v.to_vec(), sym: sym.to_vec(), idx: idx.to_vec(), declared });
        }
    }
    if sites.is_empty() {
        return vec![];
    }
    let decl_at = find_ch(clean, '\n', part.opening, clean.len()).map_or(0, |p| p + 1);
    let indent = {
        let b = leading_blanks(slice_from(source, decl_at));
        if b.is_empty() { cs("  ") } else { b.to_vec() }
    };
    let s = |t: &[char]| -> String { t.iter().collect() };
    let mut out: Vec<(Text, Text)> = vec![];
    let mut all_edits: Vec<Edit> = vec![];
    for (k, site) in sites.iter().enumerate() {
        let number = k + 1;
        let (index, table) = (format!("slot{number}_index"), format!("slot{number}_table"));
        if [&index, &table].iter().any(|n| re(&format!(r"\b{}\b", s(&escape(&cs(n))))).search(clean, 0).is_some()) {
            continue;
        }
        let line = rfind_ch(source, '\n', 0, site.start).map_or(0, |p| p + 1);
        let pad = s(leading_blanks(slice(source, line, site.start)));
        let (ty, stars) = (s(&site.declared.0), s(&site.declared.1));
        let (v, sym) = (s(&site.v), s(&site.sym));
        let body = format!("{index} = {};\n{pad}{table} = {sym};\n{pad}{v} = &{table}[{index}];", s(strip(&site.idx)));
        let ind = s(&indent);
        let edits: Vec<Edit> = vec![
            (site.start, site.end, cs(&body)),
            (decl_at, decl_at, cs(&format!("{ind}s32 {index};\n{ind}{ty} {stars}{table};\n"))),
        ];
        let text = edit(source, &edits);
        if text != source {
            let item = (cs(FAMILY), text);
            if !out.contains(&item) {
                out.push(item);
            }
        }
        all_edits.extend(edits);
    }
    if sites.len() > 1 && !all_edits.is_empty() {
        let item = (cs(FAMILY), edit(source, &all_edits));
        if !out.contains(&item) {
            out.push(item);
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "table_base_stage.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
