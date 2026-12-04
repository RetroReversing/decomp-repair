//! shared_reset_rebalance.py: reuse a proven reset at its stores and release unnecessary call-argument references.
//! `variants(source, name, rows, header='', max_bytes=65536)`; `rows` are `(mark, target, candidate)` triples.
//! Complete for every argument (nothing here raises in Python).
use super::call_lifetime_repairs::block_path;
use super::integer_repair_support::{edit, View, IDENT};
use super::natural_pointer_spill::{call_moves, word_float, zero_phase};
use super::operand_lifetime_repairs::{escaped, visible};
use super::pattern_repairs::{finditer, group, re, re_m, rstrip, slice, span, Edit};
use super::escape;
use std::collections::{BTreeSet, HashSet};

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;
type Row = (Text, Text, Text);

const FAMILY: &str = "shared_reset_rebalance";
const REG: &str = r"\$(?:s[0-7]|fp)";

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn tx(s: &str) -> Text {
    s.chars().collect()
}

fn fm(pattern: &str, text: &[char]) -> Option<Vec<String>> {
    let m = re(&format!(r"(?:{pattern})\Z")).match_at(text, 0)?;
    Some((0..m.len() / 2).map(|k| match (m[2 * k], m[2 * k + 1]) { (Some(a), Some(b)) => st(&text[a..b]), _ => String::new() }).collect())
}

/// `_store_witnesses(rows)` as a set of (symbol, register).
fn store_witnesses(rows: &[Row]) -> BTreeSet<(String, String)> {
    let mut out = BTreeSet::new();
    for i in 0..rows.len().saturating_sub(1) {
        let (target, candidate) = (&rows[i].1, &rows[i].2);
        let Some(g) = fm(&format!(r"sw ({REG}), (%lo\(({IDENT})\)\(\$\w+\))"), target) else { continue };
        if st(candidate) != format!("sw $zero, {}", g[2]) {
            continue;
        }
        let (stack_target, stack_candidate) = (&rows[i + 1].1, &rows[i + 1].2);
        if let Some(s) = fm(&format!(r"sw ({REG}), (0x[\da-f]+\(\$sp\))"), stack_target) {
            if s[1] == g[1] && st(stack_candidate) == format!("sw $zero, {}", s[2]) {
                out.insert((g[3].clone(), s[1].clone()));
            }
        }
    }
    out
}

// _START groups: 1 pad, 2 init, 3 owner, 4 bits, 5 value, 6 type, 7 param, 8 slot, 9 view, 10 float, 11 external,
// 12 kind, 13 first, 14 setup, 15 third, 16 second.
fn start_regex() -> crate::pyre::Regex {
    re_m(&format!(
        r"^([ \t]*)(({IDENT})\.({IDENT})\s*=\s*(\((u32|unsigned\s+int)\)\s*({IDENT})\s*&\s*~\(\6\)\s*\7))\s*;[ \t]*\n[ \t]*({IDENT}\.{IDENT})\s*=\s*(\3\.({IDENT}))\s*;[ \t]*\n[ \t]*({IDENT})\s*=\s*\9\s*;[ \t]*\n[ \t]*\{{[ \t]*\n[ \t]*(f32|float)\s+({IDENT})\s*=\s*0\.0f\s*;[ \t]*\n[ \t]*({IDENT})\(\s*\7\s*\)\s*;[ \t]*\n[ \t]*({IDENT})\s*=\s*\9\s*;[ \t]*\n[ \t]*({IDENT})\s*=\s*0\.0f\s*;[ \t]*\n"
    ))
}

fn unescaped_float_copies(part: &View, setup: &Caps) -> bool {
    let clean = &part.clean;
    let g = |k: usize| group(clean, setup, k);
    if escaped(part.body(), g(13)) {
        return false;
    }
    let kind = st(g(12));
    for role in [16usize, 15] {
        let name = st(g(role));
        let declarations = finditer(&re_m(&format!(r"^[ \t]*{kind}\s+{name}\s*;")), clean, part.opening + 1, span(setup, 0).0);
        if declarations.len() != 1
            || re(&format!(r"\b(?:f32|float)\s+{name}\b")).find_all(part.body()).len() != 1
            || escaped(part.body(), &tx(&name))
            || block_path(part, span(&declarations[0], 0).0) != vec![part.opening]
        {
            return false;
        }
        if !matches!(rstrip(slice(clean, part.opening, span(&declarations[0], 0).0)).last(), Some('{' | '}' | ';')) {
            return false;
        }
    }
    true
}

fn paired_stores(part: &View, setup: &Caps, scope: (usize, usize)) -> Option<Edit> {
    let clean = &part.clean;
    let (opening, stop) = scope;
    let g = |k: usize| st(group(clean, setup, k));
    let slot = g(8);
    let slot_re: String = escape(&tx(&slot)).iter().collect();
    let reset = re_m(&format!(r"^([ \t]*){}\s*=\s*0\.0f\s*;[ \t]*\n[ \t]*{slot_re}\s*=\s*0\.0f\s*;[ \t]*\n", g(11)));
    let sites = finditer(&reset, clean, span(setup, 0).1, stop);
    if sites.len() != 1 {
        return None;
    }
    let stores = &sites[0];
    let (s0, s1) = span(stores, 0);
    let bits = format!("{}.{}", g(3), g(4));
    let bits_re: String = escape(&tx(&bits)).iter().collect();
    let from = (s0 as isize - 1500).max(opening as isize) as usize;
    let initial = finditer(&re_m(&format!(r"^[ \t]*{bits_re}\s*=\s*0\s*;")), clean, from, s0);
    let zero_store = initial.last()?;
    let between = slice(clean, span(zero_store, 0).1, s0);
    if block_path(part, span(zero_store, 0).0) != block_path(part, s0)
        || re(&format!(r"\b(?:if|else|for|do|while|switch|goto|return|break|continue)\b|\b{IDENT}\s*:")).search(between, 0).is_some()
    {
        return None;
    }
    let pad = g_pad(clean, stores);
    Some((s0, s1, tx(&format!("{pad}{bits} = {};\n{pad}{} = {};\n{pad}{slot} = {};\n", g(5), g(11), g(9), g(9)))))
}

fn g_pad(clean: &[char], stores: &Caps) -> String {
    st(group(clean, stores, 1))
}

fn setup_edit(clean: &[char], setup: &Caps) -> Edit {
    let g = |k: usize| st(group(clean, setup, k));
    let pad = g(1);
    let (a, b) = span(setup, 0);
    (
        a,
        b,
        tx(&format!(
            "{pad}{{\n{pad}{} {};\n{pad}{};\n{pad}{}(({} = {}, {} = {}, {}));\n{pad}{} = 0.0f;\n{pad}{} = {};\n{pad}{} = 0.0f;\n",
            g(12), g(13), g(2), g(14), g(8), g(9), g(11), g(9), g(7), g(13), g(16), g(9), g(15)
        )),
    )
}

/// `variants(source, name, rows, header='', max_bytes=65536)`.
pub fn variants(source: &[char], name: &[char], rows: &[Row], header: &[char], max_bytes: i64) -> Vec<(String, Text)> {
    let witnesses = store_witnesses(rows);
    if witnesses.is_empty() {
        return vec![];
    }
    let Some((part, context)) = visible(source, name, header) else { return vec![] };
    let clean = &part.clean;
    let macros: HashSet<Text> = re_m(&format!(r"^\s*#\s*(?:define|undef)\s+({IDENT})")).find_all(&context).iter().map(|m| group(&context, m, 1).to_vec()).collect();
    let signature = slice(clean, clean[..part.opening].iter().rposition(|&c| c == '}').map_or(0, |p| p + 1), part.opening);
    let ident = re(IDENT);
    let call_re = re_m(&format!(
        r"^[ \t]*({IDENT})\(\s*({IDENT})\s*,\s*(\(\s*(?:s32|int)\s*\)\s*{IDENT}\.{IDENT})\s*\)\s*;"
    ));
    for setup in finditer(&start_regex(), clean, part.opening + 1, part.end) {
        let g = |k: usize| group(clean, &setup, k);
        let whole = group(clean, &setup, 0);
        let param = st(g(7));
        if ident.find_all(whole).iter().any(|m| macros.contains(group(whole, m, 0)))
            || re(&format!(r"[(,]\s*void\s*\*\s*{param}\s*[,)]")).search(signature, 0).is_none()
            || !unescaped_float_copies(&part, &setup)
        {
            continue;
        }
        let global_name = st(g(11));
        let kind = st(g(12));
        let typedefs = re(r"\btypedef\s+([^;{}]+?)\s+f32\s*;").find_all(&context);
        if re_m(&format!(r"^[ \t]*extern\s+{kind}\s+{global_name}\s*;")).find_all(&context).len() != 1
            || re(&format!(r"\b(?:f32|float)\s+{global_name}\b")).find_all(&context).len() != 1
            || typedefs.iter().any(|m| {
                let w: Vec<String> = group(&context, m, 1).split(|c| crate::scan::py_isspace(*c)).filter(|w| !w.is_empty()).map(st).collect();
                w.join(" ") != "float"
            })
        {
            continue;
        }
        let (owner, bits, number_field) = (g(3), g(4), g(10));
        let words: Vec<Caps> = finditer(&word_float(), clean, part.opening + 1, span(&setup, 0).0)
            .into_iter()
            .filter(|w| {
                group(clean, w, 5) == owner && group(clean, w, 2) == bits && group(clean, w, 4) == number_field && group(clean, w, 3) == g(12) && group(clean, w, 1) == g(6)
            })
            .collect();
        if words.len() != 1 {
            continue;
        }
        let Some((_, opening, stop)) = zero_phase(&part, &words[0], g(7), true) else { continue };
        let Some(stores) = paired_stores(&part, &setup, (opening, stop)) else { continue };
        let distinct: HashSet<&[char]> = [g(13), g(16), g(15)].into_iter().collect();
        if distinct.len() != 3 {
            continue;
        }
        let call_arg = re(&format!(r"\([ \t]*(?:s32|int)[ \t]*\)[ \t]*{}\.{}\Z", st(owner), st(bits)));
        let mut calls: Vec<(Text, Vec<Caps>)> = vec![];
        for call in finditer(&call_re, clean, span(&setup, 0).1, stop) {
            let cname = group(clean, &call, 1);
            if !macros.contains(cname) && group(clean, &call, 2) == g(7) && call_arg.match_at(group(clean, &call, 3), 0).is_some() {
                match calls.iter_mut().find(|(k, _)| k == cname) {
                    Some((_, v)) => v.push(call.clone()),
                    None => calls.push((cname.to_vec(), vec![call.clone()])),
                }
            }
        }
        let mut choices: Vec<(String, Text)> = vec![];
        let wanted = format!("jal {}", st(g(14)));
        for (symbol, reg) in &witnesses {
            if *symbol != global_name || !rows.iter().any(|(_, a, b)| st(a) == wanted && st(b) == wanted) {
                continue;
            }
            let moves = call_moves(rows, "move $a1, $zero", &format!("move $a1, {reg}"));
            for (callee, sites) in &calls {
                let cn = st(callee);
                let prototype = format!(r"\b{cn}\s*\(\s*void\s*\*\s*(?:{IDENT}\s*)?,\s*(?:s32|int)(?:\s+{IDENT})?\s*\)\s*;");
                let have = moves.get(&cn).copied().unwrap_or(0);
                if !(4 <= sites.len() && sites.len() <= 8.min(have)) || re(&prototype).search(&context, 0).is_none() {
                    continue;
                }
                let n = sites.len();
                for keep in [vec![], vec![0, 1], vec![n - 2, n - 1]] {
                    let mut edits: Vec<Edit> = vec![setup_edit(clean, &setup), stores.clone()];
                    for (i, site) in sites.iter().enumerate() {
                        if !keep.contains(&i) {
                            edits.push((span(site, 3).0, span(site, 3).1, tx("0")));
                        }
                    }
                    let variant = edit(source, &edits);
                    let bytes: usize = variant.iter().map(|c| c.len_utf8()).sum();
                    if (bytes as i64) <= max_bytes {
                        choices.push((FAMILY.to_string(), variant));
                    }
                }
            }
        }
        if !choices.is_empty() {
            choices.truncate(6);
            return choices;
        }
    }
    vec![]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "shared_reset_rebalance.variants" => {
            if a.len() < 3 || a.len() > 5 || a.iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            let mut rows: Vec<Row> = vec![];
            for r in items(a[2]) {
                let p = items(r);
                if p.len() != 3 {
                    return Some("ni".into());
                }
                rows.push((text(p[0]), text(p[1]), text(p[2])));
            }
            let header = a.get(3).map_or(vec![], |h| text(h));
            let max = a.get(4).map_or(65536, |m| int(m) as i64);
            Some(list(&variants(&text(a[0]), &text(a[1]), &rows, &header, max), |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}
