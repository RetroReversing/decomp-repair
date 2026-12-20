//! join_copy_arm_anchor.py: a join copy kept by a first reference above the join; the flag stores follow their guards.
//! Complete for every argument.
use super::pattern_repairs::blank_tail;
use super::integer_repair_support::{edit, view, View, IDENT, INTEGER};
use super::pattern_repairs::{close_paren, finditer, group, re, re_m, slice, Edit};
use super::{cs, escape};

type Text = Vec<char>;
const FAMILY: &str = "join_copy_arm_anchor";
const SINK_FAMILY: &str = "join_copy_arm_anchor_sink";
const LIMIT: usize = 4;
const KEYWORDS: [&str; 12] = ["case", "default", "return", "else", "goto", "break", "continue", "switch", "if", "while", "for", "do"];

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn locals(part: &View) -> Vec<Text> {
    let head = slice(&part.clean, part.opening + 1, part.end);
    let r = re_m(&format!(r"(?:^|(?<=[;{{}}]))\s*(?:register\s+)?{INTEGER}\s+({IDENT})\s*;"));
    let mut names: Vec<Text> = vec![];
    for hit in finditer(&r, head, 0, head.len()) {
        let n = group(head, &hit, 1).to_vec();
        if !names.contains(&n) {
            names.push(n);
        }
    }
    names
}

fn rstrip_len(t: &[char]) -> usize {
    super::pattern_repairs::rstrip(t).len()
}

fn standalone(clean: &[char], start: usize) -> bool {
    let before = &clean[..rstrip_len(&clean[..start])];
    let ok = before.last().map_or(true, |c| ";{}:".contains(*c));
    ok && re(r"\b(?:else|do)$").search(before, 0).is_none()
}

fn gotos(part: &View, label: &[char]) -> Vec<(usize, usize)> {
    let region = slice(&part.clean, part.opening + 1, part.end);
    re(&format!(r"\bgoto\s+{}\s*;", st(&escape(label)))).find_all(region).iter().map(|g| (g[0].unwrap(), g[1].unwrap())).collect()
}

fn trailing_blanks(t: &[char]) -> Text {
    let m = blank_tail(t);
    t[m[0].unwrap()..m[1].unwrap()].to_vec()
}

struct Join {
    start: usize,
    end: usize,
    first: Text,
    second: Text,
    second_start: usize,
    dst: Text,
    src: Text,
}

fn anchor(source: &[char], part: &View, hit: &Join, names: &[Text]) -> Option<(Vec<Edit>, Text, Text, Text)> {
    let (first, second, dst, src) = (&hit.first, &hit.second, &hit.dst, &hit.src);
    let kw = |t: &Text| KEYWORDS.contains(&st(t).as_str());
    if kw(first) || kw(second) || dst == src || !names.contains(dst) || !names.contains(src) {
        return None;
    }
    if !standalone(&part.clean, hit.start) {
        return None;
    }
    let shift = part.opening + 1;
    let gs: Vec<(usize, usize)> = gotos(part, second).iter().map(|g| (shift + g.0, shift + g.1)).collect();
    if gs.is_empty() || gs.iter().any(|g| !standalone(&part.clean, g.0)) {
        return None;
    }
    let copy = format!("{} = {};", st(dst), st(src));
    let indent = trailing_blanks(&source[..hit.start]);
    let mut edits: Vec<Edit> = vec![(hit.second_start, hit.end, cs(&format!("{} = {};\n{}{}:", st(dst), st(src), st(&indent), st(second))))];
    for (begin, _) in &gs {
        edits.push((*begin, *begin, cs(&format!("{copy} "))));
    }
    Some((edits, first.clone(), second.clone(), src.clone()))
}

fn sinks(source: &[char], part: &View, label_names: &[&Text], src: &[char]) -> Vec<Vec<Edit>> {
    let clean = &part.clean;
    let mut moves = vec![];
    let flag = re(&format!(r"(?P<var>{IDENT})\s*=(?!=)\s*(?P<value>-?(?:0[xX][0-9a-fA-F]+|[0-9]+))\s*;"));
    let word = re(&format!(r"\b{}\b", st(&escape(src))));
    let guard_re = re(r"\s*if\s*\(");
    let labels: Vec<String> = label_names.iter().map(|l| st(&escape(l))).collect();
    let alt = labels.join("|");
    let follow_re = re(&format!(r"\s*(?:goto\s+(?:{alt})\s*;|[}}]|case\b|{alt}\s*:)"));
    for hit in finditer(&flag, clean, part.opening + 1, part.end) {
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        if group(clean, &hit, 1) != src || !standalone(clean, hs) {
            continue;
        }
        let Some(guard) = guard_re.match_at(clean, he) else { continue };
        let Some(condition) = close_paren(clean, guard[1].unwrap() - 1) else { continue };
        if condition == 0 {
            continue;
        }
        let inside = slice(clean, guard[1].unwrap() - 1, condition);
        if word.search(inside, 0).is_some() {
            continue;
        }
        let stop = if let Some(b) = re(r"\s*\{\s*return\s*;\s*\}").match_at(clean, condition) {
            b[1].unwrap()
        } else if let Some(b) = re(r"\s*return\s*;").match_at(clean, condition) {
            b[1].unwrap()
        } else {
            continue;
        };
        if re(r"\s*else\b").match_at(slice(clean, stop, stop + 8), 0).is_some() {
            continue;
        }
        let follow = slice(clean, stop, stop + 60);
        if follow_re.match_at(follow, 0).is_none() {
            continue;
        }
        let indent = trailing_blanks(&clean[..hs]);
        let line = &source[hs..he];
        let cut = he + (clean.get(he) == Some(&'\n')) as usize;
        let start = hs - indent.len();
        let mut tail = cs("\n");
        tail.extend_from_slice(&indent);
        tail.extend_from_slice(line);
        moves.push(vec![(start, cut, vec![]), (stop, stop, tail)]);
    }
    moves
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let names = locals(&part);
    let join = re(&format!(
        r"(?P<first>{IDENT})\s*:\s*(?P<second>{IDENT})\s*:\s*(?P<dst>{IDENT})\s*=\s*(?P<src>{IDENT})\s*;"
    ));
    let (g1, g2, g3, g4) = (join.names["first"], join.names["second"], join.names["dst"], join.names["src"]);
    let mut result: Vec<(String, Text)> = vec![];
    for m in finditer(&join, &part.clean, part.opening + 1, part.end) {
        let c = &part.clean;
        let hit = Join {
            start: m[0].unwrap(),
            end: m[1].unwrap(),
            first: group(c, &m, g1).to_vec(),
            second: group(c, &m, g2).to_vec(),
            second_start: m[2 * g2].unwrap(),
            dst: group(c, &m, g3).to_vec(),
            src: group(c, &m, g4).to_vec(),
        };
        let Some((edits, first, second, src)) = anchor(source, &part, &hit, &names) else { continue };
        let item = (FAMILY.to_string(), edit(source, &edits));
        if !result.contains(&item) {
            result.push(item);
        }
        let moves = sinks(source, &part, &[&first, &second], &src);
        if !moves.is_empty() {
            let mut all = edits.clone();
            all.extend(moves.into_iter().flatten());
            let item = (SINK_FAMILY.to_string(), edit(source, &all));
            if !result.contains(&item) {
                result.push(item);
            }
        }
    }
    result.truncate(LIMIT);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "join_copy_arm_anchor.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}
