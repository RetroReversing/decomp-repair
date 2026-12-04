//! rmw_compound_temp.py: a field's read-modify-write written the other ways the game wrote it (through a temporary, with a compound update).
use super::arm_block_support::{brace_pairs, statements, IDENT, NUMBER};
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::re;
use super::wave3_m_util::{fullmatch, grp};
use super::{cs, escape};

const FAMILY: &str = "rmw_compound_temp";
type Text = Vec<char>;

fn tx(t: &[char]) -> String {
    t.iter().collect()
}
fn strip(t: &[char]) -> Text {
    super::csource::strip(t).to_vec()
}

/// `str.isupper()`.
fn is_upper(s: &[char]) -> bool {
    s.iter().any(|c| c.is_uppercase()) && !s.iter().any(|c| c.is_lowercase())
}

/// `_plain(text)`.
fn plain(text: &[char]) -> bool {
    if re(r"\+\+|--|[^=!<>]=[^=]").search(text, 0).is_some() {
        return false;
    }
    let call = re(&format!(r"(?<![\w.>]){IDENT}\s*\("));
    let ident = re(&format!(r"({IDENT})"));
    call.find_all(text).iter().all(|m| {
        let g = strip(&text[m[0].unwrap()..m[1].unwrap()]);
        let n = ident.match_at(&g, 0).unwrap();
        let w = &g[n[2].unwrap()..n[3].unwrap()];
        is_upper(w) || w == ['F']
    })
}

/// `_type(lvalue)`.
fn type_of(lvalue: &[char]) -> Option<Text> {
    let typed = re(&format!(
        r"(?:\*\s*\(\s*(?P<t1>[A-Za-z_][\w ]*?)\s*\*\s*\)|F\([^;]*?,\s*(?P<t2>[A-Za-z_][\w ]*?)\s*,\s*{NUMBER}\s*\))"
    ));
    let hit = typed.search(lvalue, 0);
    let name = match hit {
        Some(h) => {
            let (a, b) = (typed.names["t1"], typed.names["t2"]);
            grp(lvalue, &h, a).or_else(|| grp(lvalue, &h, b)).map(strip).unwrap_or_default()
        }
        None => vec![],
    };
    if fullmatch(&[&cs(r"(?:u|s)(?:8|16|32)")], 0, &name).is_some() {
        Some(name)
    } else {
        None
    }
}

#[derive(Clone)]
struct Site {
    kind: u8, // 0 word, 1 or, 2 temp
    start: usize,
    end: usize,
    lv: Text,
    mask: Option<Text>,
    k: Text,
}

fn replacement(site: &Site, tmp: &str) -> (usize, usize, Text, Option<Text>) {
    let (lv, k) = (tx(&site.lv), tx(&site.k));
    let mask = site.mask.as_ref().map(|m| tx(m)).unwrap_or_default();
    match site.kind {
        0 => (site.start, site.end, cs(&format!("{tmp} = {lv}; {tmp} &= {mask}; {tmp} |= {k}; {lv} = {tmp};")), type_of(&site.lv)),
        1 => (site.start, site.end, cs(&format!("{lv} = {lv} | {k};")), None),
        _ => (site.start, site.end, cs(&format!("{lv} &= {mask}; {lv} |= {k};")), None),
    }
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let Some(Some(pairs)) = brace_pairs(clean, part.opening as isize, part.end as isize) else { return vec![] };
    if pairs.is_empty() {
        return vec![];
    }
    let mut pairs = pairs;
    pairs.sort();
    let word_rx = cs(r"(?P<lv>[^;{}=]+?)\s*=(?!=)\s*\(\s*(?P=lv)\s*&\s*(?P<mask>[^;{}|&]+?)\s*\)\s*\|\s*(?P<k>[^;{}|&]+?)\s*;");
    let or_rx = cs(r"(?P<lv>[^;{}=|]+?)\s*\|=\s*(?P<k>[^;{}]+?)\s*;");
    let m1_rx = cs(&format!(r"(?P<t>{IDENT})\s*=(?!=)\s*(?P<lv>[^;{{}}]+?)\s*;"));
    let m2_rx = cs(&format!(
        r"(?P<t>{IDENT})\s*=(?!=)\s*\(\s*(?P=t)\s*&\s*(?P<mask>[^;{{}}|&]+?)\s*\)\s*\|\s*(?P<k>[^;{{}}|&]+?)\s*;"
    ));
    let m3_rx = cs(&format!(r"(?P<lv>[^;{{}}=]+?)\s*=(?!=)\s*(?P<t>{IDENT})\s*;"));
    let names_of = |p: &Text| crate::pyre::Regex::new(p, 0).unwrap().names.clone();
    let (nw, no, n1, n2, n3) = (names_of(&word_rx), names_of(&or_rx), names_of(&m1_rx), names_of(&m2_rx), names_of(&m3_rx));
    let mut sites: Vec<Site> = vec![];
    for (block_open, block_close) in pairs {
        let Some(units) = statements(clean, block_open as isize + 1, block_close as isize) else { return vec![] };
        for (index, &(start, end)) in units.iter().enumerate() {
            let text = strip(&clean[start..end]);
            if let Some(h) = fullmatch(&[&word_rx], 0, &text) {
                let lv = grp(&text, &h, nw["lv"]).unwrap();
                if plain(lv) && type_of(lv).is_some() {
                    sites.push(Site {
                        kind: 0, start, end, lv: strip(lv),
                        mask: Some(strip(grp(&text, &h, nw["mask"]).unwrap())),
                        k: strip(grp(&text, &h, nw["k"]).unwrap()),
                    });
                    continue;
                }
            }
            if let Some(h) = fullmatch(&[&or_rx], 0, &text) {
                let lv = grp(&text, &h, no["lv"]).unwrap();
                if plain(lv) && type_of(lv).is_some() {
                    sites.push(Site { kind: 1, start, end, lv: strip(lv), mask: None, k: strip(grp(&text, &h, no["k"]).unwrap()) });
                    continue;
                }
            }
            if index + 2 < units.len() {
                let (a, b, c) = (units[index], units[index + 1], units[index + 2]);
                let (ta, tb, tc) = (strip(&clean[a.0..a.1]), strip(&clean[b.0..b.1]), strip(&clean[c.0..c.1]));
                let (m1, m2, m3) = (fullmatch(&[&m1_rx], 0, &ta), fullmatch(&[&m2_rx], 0, &tb), fullmatch(&[&m3_rx], 0, &tc));
                if let (Some(m1), Some(m2), Some(m3)) = (m1, m2, m3) {
                    let t1 = grp(&ta, &m1, n1["t"]).unwrap();
                    let t2 = grp(&tb, &m2, n2["t"]).unwrap();
                    let t3 = grp(&tc, &m3, n3["t"]).unwrap();
                    let lv1 = grp(&ta, &m1, n1["lv"]).unwrap();
                    let lv3 = grp(&tc, &m3, n3["lv"]).unwrap();
                    if t1 == t2 && t2 == t3 && strip(lv1) == strip(lv3) && plain(lv1) {
                        sites.push(Site {
                            kind: 2, start: b.0, end: b.1, lv: t1.to_vec(),
                            mask: Some(strip(grp(&tb, &m2, n2["mask"]).unwrap())),
                            k: strip(grp(&tb, &m2, n2["k"]).unwrap()),
                        });
                    }
                }
            }
        }
    }
    let mut out: Vec<(Text, Text)> = vec![];
    let decl_at = (part.opening..clean.len()).find(|&i| clean[i] == '\n').map_or(0, |i| i + 1);
    let lead: Text = source[decl_at.min(source.len())..].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect();
    let indent = if lead.is_empty() { cs("  ") } else { lead };
    let indent_s = tx(&indent);
    let mut names: Vec<String> = vec![];
    for number in 1..=sites.len() {
        let fresh = format!("rmw{number}");
        if re(&format!(r"\b{fresh}\b")).search(clean, 0).is_some() {
            return vec![];
        }
        names.push(fresh);
    }
    let made: Vec<(Site, (usize, usize, Text, Option<Text>))> =
        sites.iter().enumerate().map(|(n, s)| (s.clone(), replacement(s, &names[n]))).collect();
    let push = |out: &mut Vec<(Text, Text)>, result: Text| {
        let item = (cs(FAMILY), result);
        if item.1 != source && !out.contains(&item) {
            out.push(item);
        }
    };
    for (number, (_, (start, end, text, ty))) in made.iter().enumerate() {
        let mut edits = vec![(*start, *end, text.clone())];
        if let Some(t) = ty {
            edits.push((decl_at, decl_at, cs(&format!("{indent_s}{} {};\n", tx(t), names[number]))));
        }
        push(&mut out, edit(source, &edits));
    }
    if made.len() > 1 {
        let mut edits = vec![];
        for (number, (_, (start, end, text, ty))) in made.iter().enumerate() {
            edits.push((*start, *end, text.clone()));
            if let Some(t) = ty {
                edits.push((decl_at, decl_at, cs(&format!("{indent_s}{} {};\n", tx(t), names[number]))));
            }
        }
        push(&mut out, edit(source, &edits));
    }
    let word: Vec<usize> = made.iter().enumerate().filter(|(_, (s, _))| s.kind == 0).map(|(n, _)| n).collect();
    if word.len() > 1 {
        let shared = names[word[0]].clone();
        let mut subsets: Vec<Vec<usize>> = vec![word.clone()];
        if word.len() > 2 {
            for i in 0..word.len() {
                for j in i + 1..word.len() {
                    subsets.push(vec![word[i], word[j]]);
                }
            }
        }
        for subset in subsets {
            let mut types: Vec<&Option<Text>> = vec![];
            for &n in &subset {
                if !types.contains(&&made[n].1 .3) {
                    types.push(&made[n].1 .3);
                }
            }
            if types.len() != 1 {
                continue;
            }
            let mut edits = vec![];
            for &n in &subset {
                let s = &made[n].0;
                let (lv, k, mask) = (tx(&s.lv), tx(&s.k), tx(s.mask.as_ref().unwrap()));
                edits.push((made[n].1 .0, made[n].1 .1, cs(&format!("{shared} = {lv}; {shared} &= {mask}; {shared} |= {k}; {lv} = {shared};"))));
            }
            let ty = types[0].as_ref().map(|t| tx(t)).unwrap_or_default();
            edits.push((decl_at, decl_at, cs(&format!("{indent_s}{ty} {shared};\n"))));
            push(&mut out, edit(source, &edits));
        }
    }
    let _ = escape;
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "rmw_compound_temp.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
