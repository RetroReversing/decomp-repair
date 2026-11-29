//! decision_address_repairs.py: bounded decision, halfword and selector-address hypotheses (`variants`, MIPS only).
//! Complete for every argument; a flow nested beyond `local_flow::MAX_DEPTH` is handed back (`ni`).
use super::call_lifetime_repairs::block_path;
use super::csource::sub_with;
use super::integer_repair_support::{edit, integer, view, Decl, View, IDENT, INTEGER, NUMBER};
use super::local_flow::Flow;
use super::pattern_repairs::{close, finditer, group, re, re_m, rstrip, span, Edit};
use super::wave21a_util::*;
use super::wave3_m_util::{fullmatch, strip};
use super::{cs, rx};
use crate::pyre::{DOTALL, MULTILINE};

const MAX_SITES: usize = 4;
const MAX_VARIANTS: usize = 32;

type Ctx = (View, Vec<Text>);

/// `context(source, name, header)`: the view of the directive-masked source and the macros that hide control flow.
fn context(source: &[char], name: &[char], header: &[char]) -> Option<Ctx> {
    let directive = re_m(r"^[ \t]*\#(?:[^\n]*\\\n)*[^\n]*");
    let masked = sub_with(&directive, source, |t, m| t[m[0].unwrap()..m[1].unwrap()].iter().map(|&c| if c == '\n' { c } else { ' ' }).collect());
    let part = view(&masked, name)?;
    if re(r"\b(?:asm|__asm__|class|template)\b").search(&part.clean, 0).is_some() {
        return None;
    }
    if re_m(r"^[ \t]*#\s*(?!define\b|line\b)\w+").search(&source[part.opening..part.end.min(source.len())], 0).is_some() {
        return None;
    }
    let mut macros: Vec<Text> = vec![];
    let both = joined(header, source);
    let def = rx(&[&cs(&format!(r"\#\s*define\s+({IDENT})(.*)"))], DOTALL);
    let body = re(r"\b(?:if|else|break|continue|goto|return|case|default)\b|[{};]");
    for m in finditer(&directive, &both, 0, both.len()) {
        let text = &both[m[0].unwrap()..m[1].unwrap()];
        let lead = text.iter().take_while(|&&c| crate::scan::py_isspace(c)).count();
        let text = &text[lead..];
        if let Some(d) = def.match_at(text, 0) {
            if body.search(group(text, &d, 2), 0).is_some() {
                macros.push(group(text, &d, 1).to_vec());
            }
        }
    }
    Some((part, macros))
}

fn safe(text: &[char], macros: &[Text]) -> bool {
    let words = re(IDENT).find_all(text);
    !words.iter().any(|w| macros.iter().any(|m| m[..] == text[w[0].unwrap()..w[1].unwrap()]))
}

fn integer_type(typ: &[char], text: &[char]) -> bool {
    if fullmatch(&[&cs(r"[su](8|16|32)")], 0, typ).is_some() {
        let scalar = match typ[1..] {
            ['8'] => "char",
            ['1', '6'] => "short",
            _ => "int",
        };
        let sign = if typ[0] == 'u' { r"unsigned\s+" } else { r"(?:signed\s+)?" };
        return re(&format!(r"\btypedef\s+{sign}{scalar}\s+{}\s*;", esc(typ))).search(text, 0).is_some();
    }
    fullmatch(&[&cs(INTEGER)], 0, typ).is_some()
}

fn integer_condition(condition: &[char], part: &View, source: &[char], header: &[char]) -> bool {
    let text = joined(header, source);
    match condition.windows(2).position(|w| w == ['-', '>']) {
        None => finditer(&re(&format!(r"\b({INTEGER})\s+{}\s*(?=[;=,)])", esc(condition))), &part.clean, 0, part.clean.len())
            .iter()
            .any(|m| integer_type(group(&part.clean, m, 1), &text)),
        Some(p) => {
            let pointer = rstrip(&condition[..p]);
            let field = super::pattern_repairs::lstrip(&condition[p + 2..]);
            let mut types: Vec<Text> = vec![];
            for m in finditer(&re(&format!(r"\b({IDENT})\s*\*\s*{}\s*(?=[=;,)]|$)", st(pointer))), &part.clean, 0, part.clean.len()) {
                let t = group(&part.clean, &m, 1).to_vec();
                if !types.contains(&t) {
                    types.push(t);
                }
            }
            if types.len() != 1 {
                return false;
            }
            let typ = &types[0];
            let records = finditer(&re(&format!(r"typedef\s+struct(?:\s+{IDENT})?\s*{{([^{{}}]*)}}\s*{}\s*;", st(typ))), &text, 0, text.len());
            if records.len() != 1 {
                return false;
            }
            let inner = group(&text, &records[0], 1);
            finditer(&re(&format!(r"\b({INTEGER})\s+{}\s*;", st(field))), inner, 0, inner.len()).iter().any(|m| integer_type(group(inner, m, 1), &text))
        }
    }
}

fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

fn halfwords(source: &[char], name: &[char], header: &[char]) -> Vec<Edit> {
    let Some((part, macros)) = context(source, name, header) else { return vec![] };
    let mut narrow: Vec<Text> = vec![];
    let all = joined(header, source);
    let body = part.body();
    for hit in finditer(&re(&format!(r"\b(?:s16|short|signed\s+short)\s+({IDENT}(?:\s*,\s*{IDENT})*)\s*;")), body, 0, body.len()) {
        let whole = &body[hit[0].unwrap()..hit[1].unwrap()];
        if !whole.windows(3).any(|w| w == ['s', '1', '6']) || integer_type(&cs("s16"), &all) {
            let g = group(body, &hit, 1);
            for w in re(IDENT).find_all(g) {
                narrow.push(g[w[0].unwrap()..w[1].unwrap()].to_vec());
            }
        }
    }
    let mut result: Vec<Edit> = vec![];
    for hit in finditer(&re(&format!(r"\b({IDENT})\s*=\s*({IDENT})\s*-\s*({NUMBER})\s*;")), body, 0, body.len()) {
        let (a, b, n) = (group(body, &hit, 1), group(body, &hit, 2), group(body, &hit, 3));
        let ok = narrow.iter().any(|x| x[..] == *a) && integer(n).map_or(false, |v| 0 < v && v <= 32767);
        if !ok || !safe(&body[hit[0].unwrap()..hit[1].unwrap()], &macros) {
            continue;
        }
        let start = part.opening + 1 + hit[0].unwrap();
        let end = part.opening + 1 + hit[1].unwrap();
        result.push((start, end, cat(&[a, &cs(" = (unsigned short)"), b, &cs(" + (unsigned short)-"), n, &cs(";")])));
    }
    let key = |c: &Edit| -> u8 {
        let m = re(r"unsigned short\)([A-Za-z_]\w*)").search(&c.2, 0).unwrap();
        let v = group(&c.2, &m, 1);
        if re(&format!(r"\b{}\s*=\s*[^;{{}}]+-\s*{NUMBER}", esc(v))).search(body, 0).is_some() { 0 } else { 1 }
    };
    result.sort_by_key(|c| key(c));
    result.truncate(3);
    result
}

fn switches(source: &[char], name: &[char], header: &[char]) -> Vec<Edit> {
    let Some((part, macros)) = context(source, name, header) else { return vec![] };
    let clean = &part.clean;
    let inner = &clean[part.opening + 1..part.end - 1];
    let mut result: Vec<(u8, usize, usize, Text)> = vec![];
    let stop_re = re(r"\b(?:break|continue|goto|case|default)\b|(?<![?:]):(?!:)");
    let else_re = re(r"\s*else\s*\{");
    for hit in finditer(&re(&format!(r"\bif\s*\(\s*({IDENT}(?:\s*->\s*{IDENT})?)\s*==\s*({NUMBER})\s*\)\s*\{{")), inner, 0, inner.len()) {
        let start = part.opening + 1 + hit[0].unwrap();
        let opening = part.opening + hit[1].unwrap();
        let Some(end) = close(clean, opening, '{', '}') else { continue };
        let Some(other) = else_re.match_at(&clean[end..], 0) else { continue };
        let second = end + other[1].unwrap() - 1;
        let Some(stop) = close(clean, second, '{', '}') else { continue };
        let body = cat(&[&clean[opening + 1..end - 1], &clean[second + 1..stop - 1]]);
        if stop_re.search(&body, 0).is_some() || !safe(&clean[start..stop], &macros) {
            continue;
        }
        let condition = strip(group(inner, &hit, 1)).to_vec();
        let constant = group(inner, &hit, 2).to_vec();
        if !integer_condition(&condition, &part, source, header) {
            continue;
        }
        let replacement = cat(&[
            &cs("switch ("),
            &condition,
            &cs("){case "),
            &constant,
            &cs(":{"),
            &source[opening + 1..end - 1],
            &cs("}break;default:{"),
            &source[second + 1..stop - 1],
            &cs("}break;}"),
        ]);
        let preceding = &clean[part.opening.max(start.saturating_sub(160))..start];
        let hot = re(&format!(r"{}\s*==\s*{}\s*\)\s*\?", esc(&condition), esc(&constant))).search(preceding, 0).is_some();
        result.push((if hot { 0 } else { 1 }, start, stop, replacement));
    }
    result.sort();
    result.into_iter().take(3).map(|(_, a, b, c)| (a, b, c)).collect()
}

fn shared_guard(source: &[char], name: &[char], header: &[char]) -> Option<Text> {
    let (part, macros) = context(source, name, header)?;
    if source.windows(18).any(|w| w.iter().collect::<String>() == "__repair_flag_join") {
        return None;
    }
    let clean = &part.clean;
    let pattern = re(&format!(r"\bif\s*\(\s*({IDENT})->({IDENT})\[\s*\1->({IDENT})\[\s*([0-9]+)\s*\]\s*\]\.({IDENT})\s*&\s*({NUMBER})\s*\)\s*\{{"));
    let hits = finditer(&pattern, clean, 0, clean.len());
    let g = |h: &Vec<Option<usize>>, k: usize| group(clean, h, k).to_vec();
    let five = |h: &Vec<Option<usize>>| (1..=5).map(|k| g(h, k)).collect::<Vec<_>>();
    for k in 0..hits.len().saturating_sub(2) {
        let (first, second, third) = (&hits[k], &hits[k + 1], &hits[k + 2]);
        if five(first) != five(second) || g(first, 6) != g(second, 6) || five(first) != five(third) {
            continue;
        }
        let Some(a) = close(clean, first[1].unwrap() - 1, '{', '}') else { continue };
        let Some(b) = close(clean, second[1].unwrap() - 1, '{', '}') else { continue };
        let reload = format!(r"{}\s*=\s*({IDENT})\s*;", st(&g(first, 1)));
        let between = &clean[a..second[0].unwrap().max(a)];
        let last = &clean[b..third[0].unwrap().max(b)];
        let one = fullmatch(&[&cs(&format!(r"\s*}}\s*{reload}\s*"))], 0, between);
        let two = fullmatch(&[&cs(&format!(r"\s*{reload}\s*"))], 0, last);
        let (Some(one), Some(two)) = (one, two) else { continue };
        if group(between, &one, 1) != group(last, &two, 1) || !safe(&clean[first[0].unwrap()..third[1].unwrap()], &macros) {
            continue;
        }
        let v = esc(group(between, &one, 1));
        let all = joined(header, source);
        if re(&format!(r"(?:^|[;{{}}])[^;{{}}]*\bvolatile\b[^;{{}}]*\b(?:{v}|{})\b", esc(&g(first, 1)))).search(&all, 0).is_some() {
            continue;
        }
        let old = strip(&source[first[0].unwrap()..first[1].unwrap() - 1]);
        let lp = old.iter().position(|&c| c == '(');
        let from = lp.map_or(0, |p| p + 1);
        let rp = old.iter().rposition(|&c| c == ')');
        let to = rp.unwrap_or(old.len() - 1); // rfind == -1 slices up to the last character
        let condition = if from <= to { &old[from..to] } else { &old[0..0] };
        let head = cat(&[&cs("if (!("), condition, &cs(")) goto __repair_flag_join; ")]);
        return Some(edit(source, &[(first[0].unwrap(), first[1].unwrap() - 1, head), (b, b, cs("\n__repair_flag_join:;\n"))]));
    }
    None
}

fn combos<T: Clone>(items: &[T]) -> Vec<Vec<T>> {
    let mut out = vec![];
    for i in 0..items.len() {
        for j in i + 1..items.len() {
            out.push(vec![items[i].clone(), items[j].clone()]);
        }
    }
    out
}

fn addresses(source: &[char], name: &[char], header: &[char]) -> Result<Vec<(&'static str, Text)>, Bail> {
    let Some((part, macros)) = context(source, name, header) else { return Ok(vec![]) };
    if source.windows(17).any(|w| w.iter().collect::<String>() == "__repair_selector") {
        return Ok(vec![]);
    }
    let clean = &part.clean;
    let pattern = re(&format!(r"\bif\s*\(\s*({IDENT})->({IDENT})\[\s*\1->({IDENT})\[\s*([0-9]+)\s*\]\s*\]\.({IDENT})\s*&\s*({NUMBER})\s*\)\s*\{{"));
    let mut groups: Vec<(Vec<Text>, Vec<Vec<Option<usize>>>)> = vec![];
    for hit in finditer(&pattern, clean, 0, clean.len()) {
        if safe(&clean[hit[0].unwrap()..hit[1].unwrap()], &macros) {
            let key: Vec<Text> = (1..=4).map(|k| group(clean, &hit, k).to_vec()).collect();
            match groups.iter_mut().find(|(k, _)| *k == key) {
                Some(e) => e.1.push(hit),
                None => groups.push((key, vec![hit])),
            }
        }
    }
    let mut result: Vec<(&'static str, Text)> = vec![];
    let all = joined(header, source);
    for (key, mut hits) in groups.into_iter().take(2) {
        hits.truncate(MAX_SITES);
        let (pointer, entries, selector, index) = (&key[0], &key[1], &key[2], &key[3]);
        let decl_re = re(&format!(r"\b({IDENT})\s*\*\s*({})\s*(?:=\s*[^;{{}}]+)?;", st(pointer)));
        let first = finditer(&decl_re, clean, part.opening + 1, part.end);
        if first.len() != 1 {
            continue;
        }
        if re_m(&format!(r"^\s*#\s*define[^\n]*\b{}\b", st(pointer))).search(&all, 0).is_some() {
            continue;
        }
        let declaration = finditer(&decl_re, clean, 0, clean.len());
        if declaration.len() != 1 {
            continue;
        }
        let d = &declaration[0];
        let decl = Decl { start: d[0].unwrap(), end: d[1].unwrap(), type_span: span(d, 1), name_span: span(d, 2) };
        let Some(flow) = Flow::build(part.clone(), &[decl])? else { continue };
        if !flow.names.contains(pointer) {
            continue;
        }
        let mut eligible = vec![];
        for hit in &hits {
            let nodes: Vec<usize> = (0..flow.nodes.len()).filter(|&n| hit[0].unwrap() <= flow.nodes[n].start && flow.nodes[n].start < hit[1].unwrap()).collect();
            if nodes.len() == 1 && flow.nodes[nodes[0]].successors.iter().all(|&n| !flow.nodes[n].live.contains(pointer)) {
                eligible.push(hit.clone());
            }
        }
        let hits = eligible;
        let mut types: Vec<Text> = vec![];
        for m in finditer(&re(&format!(r"\b({IDENT})\s*\*\s*{}\s*(?=[=;,)]|$)", st(pointer))), clean, 0, clean.len()) {
            let t = group(clean, &m, 1).to_vec();
            if !types.contains(&t) {
                types.push(t);
            }
        }
        if types.len() != 1 {
            continue;
        }
        let typ = &types[0];
        if re(&format!(r"\bstruct\s+{}\s*\*\s*{}\b", st(typ), st(pointer))).search(clean, 0).is_some() {
            continue;
        }
        let mut selections: Vec<Vec<Vec<Option<usize>>>> = combos(&hits);
        selections.extend(hits.iter().map(|h| vec![h.clone()]));
        let rank = |s: &Vec<Vec<Option<usize>>>| -> (u8, isize) {
            let same = s.len() == 2 && block_path(&part, s[0][0].unwrap()) == block_path(&part, s[1][0].unwrap());
            (if same { 0 } else { 1 }, -(s.len() as isize))
        };
        selections.sort_by_key(|s| rank(s));
        for selected in &selections {
            for qualified in [true, false] {
                let mut edits: Vec<Edit> = vec![];
                let mut broke = false;
                for hit in selected {
                    let Some(end) = close(clean, hit[1].unwrap() - 1, '{', '}') else {
                        broke = true;
                        break;
                    };
                    let load = if qualified {
                        cat(&[&cs("((volatile "), typ, &cs("*)"), pointer, &cs(")->"), selector, &cs("["), index, &cs("]")])
                    } else {
                        cat(&[pointer, &cs("->"), selector, &cs("["), index, &cs("]")])
                    };
                    let size = cat(&[&cs("sizeof("), pointer, &cs("->"), entries, &cs("[0])")]);
                    let prefix = cat(&[
                        &cs("{typedef char __repair_stride_contract[("),
                        &size,
                        &cs("%8==0 && "),
                        &size,
                        &cs("<=4096)?1:-1];int __repair_selector="),
                        &load,
                        &cs(";__repair_selector=__repair_selector*(int)("),
                        &size,
                        &cs("/8);__repair_selector<<=3;"),
                        pointer,
                        &cs("=("),
                        typ,
                        &cs("*)((unsigned char*)"),
                        pointer,
                        &cs("+__repair_selector);if("),
                        pointer,
                        &cs("->"),
                        entries,
                        &cs("[0]."),
                        group(clean, hit, 5),
                        &cs(" & "),
                        group(clean, hit, 6),
                        &cs(")"),
                    ]);
                    edits.push((hit[0].unwrap(), hit[1].unwrap() - 1, prefix));
                    edits.push((end, end, cs("}")));
                }
                if !broke {
                    result.push((if qualified { "qualified_selector_load" } else { "selector_address_staging" }, edit(source, &edits)));
                }
            }
        }
        break;
    }
    result.truncate(20);
    Ok(result)
}

/// `variants(source, name, arch, header='')`.
pub fn variants(source: &[char], name: &[char], arch: Option<&[char]>, header: &[char]) -> Result<Vec<(&'static str, Text)>, Bail> {
    if arch != Some(&cs("mips")[..]) {
        return Ok(vec![]);
    }
    let narrow = halfwords(source, name, header);
    let mut base = if narrow.is_empty() { source.to_vec() } else { edit(source, &narrow[..1]) };
    let joined_guard = shared_guard(&base, name, header).filter(|t| !t.is_empty());
    if let Some(j) = &joined_guard {
        base = j.clone();
    }
    let mut result: Vec<(&'static str, Text)> = vec![];
    let decisions = switches(&base, name, header);
    if let Some(d) = decisions.first() {
        let decision = edit(&base, &[d.clone()]);
        for (_, candidate) in addresses(&decision, name, header)? {
            result.push(("decision_address_bundle", candidate));
        }
        result.push(("decision_address_bundle", decision));
    }
    for c in &narrow {
        result.push(("halfword_arithmetic", edit(source, &[c.clone()])));
    }
    for c in switches(source, name, header) {
        result.push(("single_case_switch", edit(source, &[c])));
    }
    if let Some(j) = joined_guard {
        result.push(("shared_flag_guard", j));
    }
    result.extend(addresses(source, name, header)?);
    let mut seen: Vec<Text> = vec![];
    let mut out = vec![];
    for (f, t) in result {
        if t != source && !seen.contains(&t) {
            seen.push(t.clone());
            out.push((f, t));
        }
    }
    out.truncate(MAX_VARIANTS);
    Ok(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::text;
    match name {
        "decision_address_repairs.variants" => Some(match variants(&text(a[0]), &text(a[1]), arch_of(a[2]).as_deref(), &text(a[3])) {
            Ok(r) => encode(&r),
            Err(_) => "ni".to_string(),
        }),
        _ => Some("ni".to_string()),
    }
}
