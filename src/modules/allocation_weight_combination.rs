//! allocation_weight_combination.py: edits that only pay off together (loop-depth weights, a spilled stack local used
//! directly, an init sunk into its guard). Complete.
use super::integer_repair_support::{address_taken, edit, locals_for, view, View, IDENT, INTEGER};
use super::pattern_repairs::{close, close_paren, finditer, re, re_m, slice, slice_from, Edit};
use super::wave3_m_util::strip;
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;
type Set = BTreeSet<Text>;

const LIMIT: usize = 15;
const CONSTANT: &str = r"(?:NULL|0|\(\(void\s*\*\)\s*0\)|0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

pub type Wrapper = (usize, usize, usize, usize);

/// `_wrappers(clean, start, end)`: `(do_start, open_brace, close_brace_end, while_end)` of each `do { } while (0);`.
pub fn wrappers(clean: &[char], start: usize, end: usize) -> Vec<Wrapper> {
    let mut found = vec![];
    let tailre = re(r"\s*while\s*\(\s*0\s*\)\s*;");
    for hit in re(r"\bdo\s*\{").find_all(slice(clean, start, end)) {
        let opening = start + hit[1].unwrap() - 1;
        let stop = close(clean, opening, '{', '}');
        let tail = stop.and_then(|s| tailre.match_at(slice(clean, s, end), 0));
        if let (Some(stop), Some(tail)) = (stop, tail) {
            found.push((start + hit[0].unwrap(), opening, stop, stop + tail[1].unwrap()));
        }
    }
    found
}

fn find_group_set(pattern: &str, text: &[char]) -> Set {
    re(pattern).find_all(text).iter().map(|m| text[m[2].unwrap()..m[3].unwrap()].to_vec()).collect()
}

fn self_contained(clean: &[char], inner: Wrapper, whole: (usize, usize)) -> bool {
    let inner_text = slice(clean, inner.1 + 1, inner.2.saturating_sub(1));
    let label_pat = format!(r"(?:^|[;{{}}])\s*({IDENT})\s*:(?!:)");
    let goto_pat = format!(r"\bgoto\s+({IDENT})\s*;");
    let mut labels = find_group_set(&label_pat, inner_text);
    labels.remove(&cs("default"));
    labels.remove(&cs("case"));
    let gotos = find_group_set(&goto_pat, inner_text);
    let mut outside = slice(clean, whole.0, inner.0).to_vec();
    outside.extend_from_slice(slice(clean, inner.3, whole.1));
    let outside_gotos = find_group_set(&goto_pat, &outside);
    let outside_labels = find_group_set(&label_pat, &outside);
    if gotos.difference(&labels).next().is_some()
        || labels.intersection(&outside_gotos).next().is_some()
        || gotos.intersection(&outside_labels).next().is_some()
    {
        return false;
    }
    if re(r"\b(?:break|continue)\b").search(inner_text, 0).is_some() {
        return false;
    }
    re(r"(?:^|[;{}])\s*(?:s32|u32|u16|s16|u8|s8|f32|f64|int|char|short|void)\s*\*?\s*\w+\s*;").search(inner_text, 0).is_none()
}

pub fn unwrap_edit(w: Wrapper) -> Vec<Edit> {
    vec![(w.0, w.1, vec![]), (w.2, w.3, vec![])]
}

fn scope_edits(part: &View) -> (Option<Vec<Edit>>, Vec<Edit>) {
    let clean = &part.clean;
    let (start, end) = (part.opening + 1, part.end - 1);
    let mut outer: Option<Vec<Edit>> = None;
    let mut inner: Vec<Vec<Edit>> = vec![];
    for w in wrappers(clean, start, end) {
        if !self_contained(clean, w, (start, end)) {
            continue;
        }
        let body = slice(clean, w.1 + 1, w.2.saturating_sub(1));
        let after = strip(slice(clean, w.3, end));
        if outer.is_none() && (after.is_empty() || after == ['}']) {
            outer = Some(unwrap_edit(w));
        } else if body.iter().filter(|&&c| c == ';').count() == 1 && re(r"[{}:]").search(body, 0).is_none() {
            inner.push(unwrap_edit(w));
        }
    }
    (outer, inner.into_iter().flatten().collect())
}

fn declared(part: &View, name: &[char]) -> bool {
    let n = st(name);
    let a = re(&format!(r"(?:^|[;{{}}])\s*[A-Za-z_][\w \t\*]*[\s\*]{n}\s*;"));
    let b = re(&format!(r"(?:^|[;{{}}\)])\s*[A-Za-z_][\w \t\*]*[\s\*]{n}\s*;"));
    a.search(slice(&part.clean, part.opening, part.end), 0).is_some() || b.search(slice(&part.clean, 0, part.end), 0).is_some()
}

fn sets(text: &[char], n: &[char]) -> usize {
    re(&format!(r"(?<![\w.>]){}\s*=(?!=)", st(n))).find_all(text).len()
}

fn collapse_edits(part: &View) -> Vec<Vec<Edit>> {
    let clean = &part.clean;
    let mut out = vec![];
    let body_start = part.opening + 1;
    let whole = slice(clean, body_start, part.end);
    for copy in re(&format!(r"(?<![\w.>])({IDENT})\s*=\s*({IDENT})\s*;")).find_all(whole) {
        let slot = &whole[copy[2].unwrap()..copy[3].unwrap()];
        let temp = &whole[copy[4].unwrap()..copy[5].unwrap()];
        if slot == temp || !(declared(part, slot) && declared(part, temp)) {
            continue;
        }
        let absolute = body_start + copy[0].unwrap();
        let later = slice(clean, body_start + copy[1].unwrap(), part.end);
        let before = slice(clean, body_start, absolute);
        if sets(whole, slot) != 1 || sets(whole, temp) != 1 {
            continue;
        }
        if re(&format!(r"\b{}\b", st(temp))).search(later, 0).is_some() || re(&format!(r"\b{}\b", st(slot))).find_all(before).len() > 1 {
            continue;
        }
        let stepped = |n: &[char]| {
            let n = st(n);
            re(&format!(r"(?<![\w.>]){n}\s*(?:\+\+|--|(?:[-+*/%&|^]|<<|>>)=)|(?:\+\+|--)\s*{n}\b")).search(whole, 0).is_some()
        };
        if stepped(slot) || stepped(temp) {
            continue;
        }
        let Some(assign) = re(&format!(r"(?<![\w.>]){}\s*=(?!=)", st(temp))).search(before, 0) else { continue };
        let region = (body_start + assign[0].unwrap(), absolute);
        let mut edits: Vec<Edit> = re(&format!(r"\b{}\b", st(temp)))
            .find_all(slice(clean, region.0, region.1))
            .iter()
            .map(|m| (region.0 + m[0].unwrap(), region.0 + m[1].unwrap(), slot.to_vec()))
            .collect();
        edits.push((absolute, body_start + copy[1].unwrap(), vec![]));
        out.push(edits);
    }
    out
}

pub fn sink_edits(part: &View) -> Vec<Vec<Edit>> {
    let clean = &part.clean;
    let body = part.body();
    let mut out = vec![];
    let mut local_names: Set = locals_for(part).iter().map(|d| d.name(part).to_vec()).collect();
    let comma = re(&format!(r"(?:^|[;{{}}])\s*(?:{INTEGER})\s+({IDENT}(?:\s*,\s*{IDENT})+)\s*;"));
    for decl in comma.find_all(body) {
        let names = &body[decl[2].unwrap()..decl[3].unwrap()];
        for m in re(IDENT).find_all(names) {
            let name = &names[m[0].unwrap()..m[1].unwrap()];
            if !address_taken(body, name)
                && re(&format!(
                    r"(?:^|[;{{}}])\s*(?:{INTEGER})\s+(?:{IDENT}\s*,\s*)*{}(?:\s*,\s*{IDENT})*\s*;",
                    st(&escape(name))
                ))
                .find_all(body)
                .len()
                    == 1
            {
                local_names.insert(name.to_vec());
            }
        }
    }
    let pointer_decls = re_m(&format!(r"^\s*(?:s32|u32|int|char|void)\s*\*\s*({IDENT})\s*;")).find_all(body);
    for decl in &pointer_decls {
        let name = &body[decl[2].unwrap()..decl[3].unwrap()];
        let count = pointer_decls.iter().filter(|d| &body[d[2].unwrap()..d[3].unwrap()] == name).count();
        if count == 1 && re(&format!(r"(?&)\s*{}\b", st(&escape(name)))).search(body, 0).is_none() {
            local_names.insert(name.to_vec());
        }
    }
    let base = part.opening + 1;
    let region = slice(clean, base, part.end);
    let brace_re = re(r"\s*\{");
    for hit in finditer(&re(&format!(r"(?<![\w.>])({IDENT})\s*=\s*({CONSTANT})\s*;(\s*)if\s*\(")), region, 0, region.len()) {
        let v = &region[hit[2].unwrap()..hit[3].unwrap()];
        if !local_names.contains(v) {
            continue;
        }
        let opening = base + hit[1].unwrap() - 1;
        let Some(stop) = close_paren(clean, opening) else { continue };
        let Some(brace) = brace_re.match_at(slice(clean, stop, part.end), 0) else { continue };
        let vs = st(v);
        if re(&format!(r"\b{vs}\b")).search(slice(clean, opening, stop), 0).is_some() {
            continue;
        }
        let block = stop + brace[1].unwrap();
        let block_end = close(clean, block - 1, '{', '}');
        let Some(block_end) = block_end else { continue };
        if re(&format!(r"(?<![\w.>]){vs}\s*=(?!=)")).search(slice(clean, block, block_end), 0).is_some()
            || re(&format!(r"\b{vs}\b")).search(slice(clean, block_end, part.end), 0).is_some()
        {
            continue;
        }
        let g3 = hit[6].unwrap();
        let statement = slice(clean, base + hit[0].unwrap(), base + g3).to_vec();
        let mut moved = cs("\n      ");
        moved.extend(statement);
        out.push(vec![(base + hit[0].unwrap(), base + g3 + (hit[7].unwrap() - hit[6].unwrap()), vec![]), (block, block, moved)]);
    }
    out
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let (outer, inner) = scope_edits(&part);
    let mut groups: Vec<(char, Vec<Edit>)> = vec![];
    if let Some(o) = outer {
        if !o.is_empty() {
            groups.push(('U', o));
        }
    }
    if !inner.is_empty() {
        groups.push(('I', inner));
    }
    let collapse = collapse_edits(&part);
    if let Some(c) = collapse.first() {
        groups.push(('D', c.clone()));
    }
    let sink = sink_edits(&part);
    if let Some(s) = sink.first() {
        groups.push(('S', s.clone()));
    }
    let family = |k: char| match k {
        'U' | 'I' => "weight_scope_unwrap",
        'D' => "spill_slot_copy_collapse",
        _ => "init_sink_into_guard",
    };
    let mut result: Vec<(String, Text)> = groups.iter().map(|(k, v)| (family(*k).to_string(), edit(source, v))).collect();
    for site in sink.iter().skip(1).take(7) {
        result.push(("init_sink_into_guard".to_string(), edit(source, site)));
    }
    if sink.len() > 1 {
        let all: Vec<Edit> = sink.iter().flatten().cloned().collect();
        result.push(("init_sink_into_guard".to_string(), edit(source, &all)));
    }
    let mut keys: Vec<char> = groups.iter().map(|(k, _)| *k).collect();
    keys.sort();
    let mut subsets: Vec<Vec<char>> = vec![];
    let mut n = keys.len();
    while n > 1 {
        combos(&keys, n, 0, &mut vec![], &mut subsets);
        n -= 1;
    }
    for combo in subsets.iter().take(LIMIT) {
        let edits: Vec<Edit> = combo.iter().flat_map(|k| groups.iter().find(|(g, _)| g == k).unwrap().1.clone()).collect();
        result.push(("weight_combination".to_string(), edit(source, &edits)));
    }
    let mut seen: Vec<Text> = vec![];
    let mut out = vec![];
    for (f, t) in result {
        if t != source && !seen.contains(&t) {
            seen.push(t.clone());
            out.push((f, t));
        }
    }
    out.truncate(LIMIT + 12);
    let _ = slice_from;
    out
}

fn combos(keys: &[char], n: usize, from: usize, cur: &mut Vec<char>, out: &mut Vec<Vec<char>>) {
    if cur.len() == n {
        out.push(cur.clone());
        return;
    }
    for i in from..keys.len() {
        cur.push(keys[i]);
        combos(keys, n, i + 1, cur, out);
        cur.pop();
    }
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "allocation_weight_combination.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
