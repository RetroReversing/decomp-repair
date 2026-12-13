//! counter_array_push.py: a store into a global array at a global count, then the count advanced: the store through the old
//! count, the array's pointer first. `variants(source, name, header)` answers `Err(())` (`ni`) where the Python raises (the
//! `BASE_FIRST` child when the base local is still read elsewhere: `*None`).
use super::increment_old_value_copy::{assignment, closes_at_end, increment};
use super::integer_repair_support::{edit, view, View, IDENT, NUMBER};
use super::pattern_repairs::{group, re, re_m, rstrip, slice, slice_from, Edit};
use super::csource::{strip, sub};
use super::wave3_m_util::fullmatch;
use super::{cs, escape, rx};
use crate::pyre::{Regex, DOTALL};
use std::collections::BTreeMap;

type Text = Vec<char>;
pub type Seg = (usize, usize, char);
type R<T> = Result<T, ()>;
const FAMILY: &str = "counter_array_push";
const ORDER: &str = "counter_array_push_order";
const BASE_FIRST: &str = "counter_array_base_first";
const WIDE: &str = r"(?:s32|u32|int|unsigned\s+int|unsigned|signed\s+int)";
const BYTE: &str = r"(?:u8|s8|char|unsigned\s+char|signed\s+char|void)";
const DECLARATION: &str = r"(?:(?:static|const|unsigned|signed|extern)\s+)*(?:[su](?:8|16|32|64)|f(?:32|64)|int|char|short|float|double)\s*\**\s*[A-Za-z_]\w*\s*(?:=[^=].*)?";

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn esc(t: &[char]) -> String {
    st(&escape(t))
}
fn squash(t: &[char]) -> Text {
    let mut out = vec![];
    let mut space = false;
    for &c in t {
        if crate::scan::py_isspace(c) {
            if !space {
                out.push(' ');
            }
            space = true;
        } else {
            out.push(c);
            space = false;
        }
    }
    out
}
fn full(p: &str, flags: u32, t: &[char]) -> Option<Vec<Option<usize>>> {
    fullmatch(&[&cs(p)], flags, t)
}
fn size_of(kind: &str) -> Option<i128> {
    Some(match kind {
        "s32" | "u32" | "int" | "f32" | "float" => 4,
        "s16" | "u16" | "short" => 2,
        "s8" | "u8" | "char" => 1,
        "s64" | "u64" | "f64" | "double" => 8,
        _ => return None,
    })
}
fn digits(t: &[char]) -> i128 {
    t.iter().fold(0i128, |a, c| a.saturating_mul(10).saturating_add(c.to_digit(10).unwrap_or(0) as i128))
}

fn naked(text: &[char]) -> Text {
    let cast = re(&format!(r"\(\s*(?:const\s+)?(?:(?:unsigned|signed)\s+)?{IDENT}\s*\**\s*\)\s*"));
    let mut text = strip(text).to_vec();
    let mut previous: Option<Text> = None;
    while previous.as_ref() != Some(&text) {
        previous = Some(text.clone());
        text = strip(&sub(&cast, &text, &[])).to_vec();
        while text.first() == Some(&'(') && closes_at_end(&text) {
            text = strip(&text[1..text.len() - 1]).to_vec();
        }
    }
    text.into_iter().filter(|&c| !crate::scan::py_isspace(c)).collect()
}

/// (array or base name, '&' or '', count name, scale).
fn address(right: &[char]) -> Option<(Text, Text, Text, i128)> {
    let text = naked(right);
    let scaled = format!(r"\(?(?P<g>{IDENT})(?:\*(?P<m>\d+)|<<(?P<k>\d+))\)?");
    let forms = [
        format!(r"{scaled}\+(?P<amp>&?)(?P<b>{IDENT})"),
        format!(r"(?P<amp>(?&)?)(?P<b>{IDENT})\+{scaled}"),
        format!(r"(?P<amp>(?&)?)(?P<b>{IDENT})-\(-{scaled}\)"),
    ];
    for f in &forms {
        let r = rx(&[&cs("(?:"), &cs(f), &cs(r")\Z")], 0);
        if let Some(h) = r.match_at(&text, 0) {
            let g = |n: &str| {
                let i = r.names[n];
                h[2 * i].map(|a| text[a..h[2 * i + 1].unwrap()].to_vec())
            };
            let scale = match g("m") {
                Some(m) => digits(&m),
                None => {
                    let k = digits(&g("k").unwrap());
                    if k >= 100 { i128::MAX } else { 1i128 << k }
                }
            };
            return Some((g("b").unwrap(), g("amp").unwrap(), g("g").unwrap(), scale));
        }
    }
    None
}

pub fn type_of(text: &[char], name: &[char]) -> (Option<Text>, bool) {
    let r = re_m(&format!(
        r"^[ \t]*(?:extern[ \t]+)?((?:unsigned[ \t]+|signed[ \t]+)?[A-Za-z_]\w*)[ \t]+{}[ \t]*(\[[^\]]*\])?[ \t]*;",
        esc(name)
    ));
    match r.search(text, 0) {
        Some(h) => (Some(group(text, &h, 1).to_vec()), h[4].is_some()),
        None => (None, false),
    }
}

fn clean_ref(name: &[char]) -> Regex {
    re(&format!(r"(?<![\w.>])(?<!->){}\b", esc(name)))
}

pub fn statement(clean: &[char], seg: Seg) -> (usize, usize) {
    let (begin, stop, _) = seg;
    let line = clean[..begin].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    let start = if strip(&clean[line..begin]).is_empty() { line } else { begin };
    let tail = re(r"[ \t]*\n").match_at(slice_from(clean, stop + 1), 0);
    (start, stop + 1 + tail.map_or(0, |t| t[1].unwrap()))
}

pub fn indent_of(clean: &[char], at: usize) -> String {
    let line = clean[..at].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    let lead = &clean[line..at];
    if strip(lead).is_empty() { st(lead) } else { "    ".to_string() }
}

pub fn fresh(source: &[char], base: &str) -> String {
    let (mut name, mut number) = (base.to_string(), 1);
    while re(&format!(r"\b{name}\b")).search(source, 0).is_some() {
        number += 1;
        name = format!("{base}{number}");
    }
    name
}

fn declaration_spans(clean: &[char], segments: &[Seg], first: usize, names: &[Text]) -> Vec<Edit> {
    let mut spans = vec![];
    for &seg in &segments[..first] {
        let text = strip(slice(clean, seg.0, seg.1));
        if names.iter().any(|n| full(&format!(r"(?:\w+\s+)*\w+\s*\**\s*{}(?:\s*=[^=].*)?", esc(n)), DOTALL, text).is_some()) {
            let (a, b) = statement(clean, seg);
            spans.push((a, b, vec![]));
        }
    }
    spans
}

type Decl = BTreeMap<Text, (Text, Text)>;

#[allow(clippy::too_many_arguments)]
fn site(
    source: &[char],
    part: &View,
    segments: &[Seg],
    first: usize,
    index: usize,
    pointer: &[char],
    found: &(Text, Text, Text, i128),
    declared: &Decl,
    initial: &BTreeMap<Text, Text>,
    params: &BTreeMap<Text, ()>,
    context: &[char],
) -> R<Vec<(&'static str, Text)>> {
    let clean = &part.clean;
    let (base, amp, count, scale) = (&found.0, &found.1, &found.2, found.3);
    let (kind, stars) = &declared[pointer];
    if stars != &cs("*") || size_of(&st(&squash(kind))) != Some(scale) {
        return Ok(vec![]);
    }
    let element = st(&squash(kind));
    let (ctype, _) = type_of(context, count);
    let Some(ctype) = ctype else { return Ok(vec![]) };
    if declared.contains_key(count) || params.contains_key(count) || full(WIDE, 0, &ctype).is_none() {
        return Ok(vec![]);
    }
    let end_later = (index + 1 + 3).min(segments.len());
    let later: Vec<usize> = (index + 1..end_later).collect();
    if later.len() != 3 || later.iter().any(|&i| segments[i].2 != ';') {
        return Ok(vec![]);
    }
    let (mut sum_at, mut store_at, mut write_at): (Option<usize>, Option<usize>, Option<usize>) = (None, None, None);
    let (mut total, mut step, mut written, mut value) = (vec![], None, vec![], vec![]);
    for &i in &later {
        let (begin, stop, _) = segments[i];
        let Some((left, right)) = assignment(strip(slice(clean, begin, stop))) else { return Ok(vec![]) };
        let inc = if full(IDENT, 0, &left).is_some() && declared.contains_key(&left) && sum_at.is_none() { increment(&right, count) } else { None };
        if inc.is_some() {
            sum_at = Some(i);
            total = left;
            step = inc;
        } else if left == *count && full(IDENT, 0, strip(&right)).is_some() && write_at.is_none() {
            write_at = Some(i);
            written = strip(&right).to_vec();
        } else if store_at.is_none() && full(&format!(r"\*\s*{p}|{p}\s*\[\s*0\s*\]", p = esc(pointer)), 0, &left).is_some() {
            store_at = Some(i);
            value = strip(&right).to_vec();
        } else {
            return Ok(vec![]);
        }
    }
    let (Some(sum_at), Some(_store_at), Some(write_at)) = (sum_at, store_at, write_at) else { return Ok(vec![]) };
    if written != total || write_at < sum_at {
        return Ok(vec![]);
    }
    let (qtype, qstars) = &declared[&total];
    if !qstars.is_empty() || full(WIDE, 0, qtype).is_none() {
        return Ok(vec![]);
    }
    let (sign, constant) = step.unwrap();
    let last = segments[index + 3].1;
    let body_end = part.end - 1;
    let number_ok = full(NUMBER, 0, &value).is_some();
    let ident_ok = full(IDENT, 0, &value).is_some()
        && value != *pointer
        && value != total
        && value != *count
        && value != *base
        && (params.contains_key(&value) || declared.get(&value).is_some_and(|d| d.1.is_empty()));
    if !(number_ok || ident_ok) {
        return Ok(vec![]);
    }
    let v = esc(&value);
    let fstart = segments[first].0;
    if re(&format!(r"(?<![\w.>]){v}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)")).search(slice(clean, fstart, body_end), 0).is_some()
        && full(IDENT, 0, &value).is_some()
        && declared.contains_key(&value)
    {
        return Ok(vec![]);
    }
    let after = slice(clean, last + 1, body_end);
    let t = esc(&total);
    if re(&format!(
        r"(?<![\w.>]){t}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?<![\w.>])(?:\+\+|--)\s*{t}|(?<![\w.>]){t}\s*(?:\+\+|--)|(?&)\s*{t}\b"
    ))
    .search(after, 0)
    .is_some()
    {
        return Ok(vec![]);
    }
    if re_m(&format!(r"^[ \t]*(?!(?:case|default)\b){IDENT}[ \t]*:(?!:)")).search(slice(clean, segments[index].0, last), 0).is_some() {
        return Ok(vec![]);
    }
    if clean_ref(&total).search(slice(clean, fstart, segments[index].0), 0).is_some() {
        return Ok(vec![]);
    }
    let inside = slice(clean, fstart, body_end);
    if clean_ref(pointer).find_all(inside).len() != 2 {
        return Ok(vec![]);
    }
    let (mut root, mut spelled, mut assign_at): (Text, Text, Option<isize>) = (base.clone(), amp.clone(), None);
    if let Some((btype, bstars)) = declared.get(base) {
        if bstars != &cs("*") || full(BYTE, 0, strip(btype)).is_none() {
            return Ok(vec![]);
        }
        for back in (first..index).rev() {
            let (start, end, mark) = segments[back];
            let hit = if mark == ';' {
                full(&format!(r"{}\s*=\s*(&?)\s*(?:\(\s*[\w\s]*\*\s*\)\s*)?({IDENT})", esc(base)), 0, strip(slice(clean, start, end)))
            } else {
                None
            };
            if let Some(h) = hit {
                let t = strip(slice(clean, start, end));
                let sym = group(t, &h, 2).to_vec();
                if declared.contains_key(&sym) || params.contains_key(&sym) {
                    return Ok(vec![]);
                }
                root = sym;
                spelled = group(t, &h, 1).to_vec();
                assign_at = Some(back as isize);
                break;
            }
            let seg_text = slice(clean, start, end);
            if clean_ref(base).search(seg_text, 0).is_some() {
                return Ok(vec![]);
            }
        }
        if assign_at.is_none() {
            if let Some(init) = initial.get(base) {
                let h = full(&format!(r"(&?)\s*(?:\(\s*[\w\s]*\*\s*\)\s*)?({IDENT})"), 0, init);
                let Some(h) = h else { return Ok(vec![]) };
                let sym = group(init, &h, 2).to_vec();
                if declared.contains_key(&sym) || params.contains_key(&sym) {
                    return Ok(vec![]);
                }
                root = sym;
                spelled = group(init, &h, 1).to_vec();
                assign_at = Some(-1);
            }
        }
        if assign_at.is_none() {
            return Ok(vec![]);
        }
    } else if params.contains_key(base) {
        return Ok(vec![]);
    } else {
        let (etype, array) = type_of(context, base);
        let Some(etype) = etype else { return Ok(vec![]) };
        if !(full(BYTE, 0, &etype).is_some() || (etype == cs("M2C_UNK") && !amp.is_empty())) || (!array && amp.is_empty()) {
            return Ok(vec![]);
        }
    }
    if root == *count || declared.contains_key(&root) {
        return Ok(vec![]);
    }
    let base_refs = if declared.contains_key(base) { clean_ref(base).find_all(inside).len() } else { 0 };
    let droppable = declared.contains_key(base) && base_refs == if assign_at == Some(-1) { 1 } else { 2 };
    let table = fresh(source, "table");
    let slot = fresh(source, "slot");
    let hoist = format!("{table} = ({element} *){}{};", st(&spelled), st(&root));
    let count_sum = format!("{slot} {} {}", sign, st(&constant));
    let mut flips: Vec<Edit> = vec![];
    for hit in clean_ref(&total).find_all(after) {
        let (at, stop) = (last + 1 + hit[0].unwrap(), last + 1 + hit[1].unwrap());
        let pre = slice(clean, at.saturating_sub(8), at);
        let bare = re(r"(?:[(=,]|>=|<=|==|!=|<|>|&&|\|\||\breturn)\s*$").search(pre, 0).is_some()
            && re(r"\s*(?:[),;]|>=|<=|==|!=|<|>|&&|\|\|)").match_at(slice(clean, stop, stop + 4), 0).is_some();
        flips.push((at, stop, cs(&if bare { count_sum.clone() } else { format!("({count_sum})") })));
    }
    let mut names = vec![pointer.to_vec(), total.clone()];
    if droppable {
        names.push(base.clone());
    }
    let removals = declaration_spans(clean, segments, first, &names);
    let lead = indent_of(clean, fstart);
    let declare: Edit = (part.opening + 1, part.opening + 1, cs(&format!("\n{lead}{element} *{table};\n{lead}{} {slot};", st(&ctype))));
    let dropped = if droppable && assign_at.unwrap() >= 0 { Some(statement(clean, segments[assign_at.unwrap() as usize])) } else { None };
    let first_at = segments[first];
    let block = (statement(clean, segments[index]).0, statement(clean, segments[index + 3]).1);
    let indent = indent_of(clean, segments[index].0);
    let lines = |texts: &[String]| -> Text { cs(&texts.iter().map(|t| format!("{indent}{t}\n")).collect::<String>()) };
    let vs = st(&value);
    let cs_ = st(count);
    let body = vec![format!("{slot} = {cs_};"), format!("{table}[{slot}] = {vs};"), format!("{cs_} = {count_sum};")];
    let mut out: Vec<(&'static str, Text)> = vec![];
    let before = statement(clean, first_at).0;
    let hoist_line = cs(&format!("{}{hoist}\n", indent_of(clean, first_at.0)));
    let head: Vec<Edit> = if assign_at == Some(-1) {
        vec![(before, before, hoist_line.clone())]
    } else if droppable && assign_at == Some(first as isize) {
        let d = dropped.unwrap();
        vec![(d.0, d.1, hoist_line.clone())]
    } else {
        let mut h = vec![(before, before, hoist_line.clone())];
        if droppable {
            let d = dropped.unwrap();
            h.push((d.0, d.1, vec![]));
        }
        h
    };
    let mut all: Vec<Edit> = vec![declare.clone()];
    all.extend(head);
    all.push((block.0, block.1, lines(&body)));
    all.extend(flips.iter().cloned());
    all.extend(removals.iter().cloned());
    out.push((FAMILY, edit(source, &all)));
    let mut ordered: Vec<Edit> = vec![declare.clone()];
    if let Some(d) = dropped {
        ordered.push((d.0, d.1, vec![]));
    }
    let mut with_hoist = vec![hoist.clone()];
    with_hoist.extend(body.iter().cloned());
    ordered.push((block.0, block.1, lines(&with_hoist)));
    ordered.extend(flips.iter().cloned());
    ordered.extend(removals.iter().cloned());
    out.push((ORDER, edit(source, &ordered)));
    if declared.contains_key(base) && assign_at.is_some() && assign_at != Some(-1) && assign_at != Some(first as isize) {
        let at = assign_at.unwrap() as usize;
        let text = strip(slice(clean, segments[at].0, segments[at].1));
        let Some(d) = dropped else { return Err(()) };
        let moved: Vec<Edit> = vec![(d.0, d.1, vec![]), (before, before, cs(&format!("{}{};\n", indent_of(clean, first_at.0), st(text))))];
        out.push((BASE_FIRST, edit(source, &moved)));
    }
    Ok(out)
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> R<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    if re(r"\b(?:asm|__asm__|volatile|goto)\b").search(part.body(), 0).is_some() {
        return Ok(vec![]);
    }
    let clean = &part.clean;
    let segments = crate::scan::segments(clean, part.opening as isize + 1, part.end as isize - 1).unwrap_or_default();
    let declaration = cs(DECLARATION);
    let mut first = segments.len();
    for (index, &(begin, stop, mark)) in segments.iter().enumerate() {
        if mark != ';' || fullmatch(&[&declaration], DOTALL, strip(slice(clean, begin, stop))).is_none() {
            first = index;
            break;
        }
    }
    let mut initial: BTreeMap<Text, Text> = BTreeMap::new();
    let mut declared: Decl = BTreeMap::new();
    let dre = format!(r"(?:(?:static|const)\s+)*((?:unsigned\s+|signed\s+)?[A-Za-z_]\w*)\s*(\**)\s*({IDENT})\s*(?:=\s*([^=].*))?");
    for &(begin, stop, _) in &segments[..first] {
        let t = strip(slice(clean, begin, stop));
        if let Some(h) = full(&dre, DOTALL, t) {
            let n = group(t, &h, 3).to_vec();
            declared.insert(n.clone(), (group(t, &h, 1).to_vec(), group(t, &h, 2).to_vec()));
            if h[8].is_some() && h[9] != h[8] {
                initial.insert(n, strip(group(t, &h, 4)).to_vec());
            }
        }
    }
    let mut params: BTreeMap<Text, ()> = BTreeMap::new();
    let head = re(&format!(r"\b{}\s*\(([^{{}};]*)\)\s*\{{", esc(name))).search(slice(clean, 0, part.opening + 1), 0);
    if let Some(h) = head {
        let list = slice(clean, h[2].unwrap(), h[3].unwrap());
        for argument in list.split(|&c| c == ',') {
            let a = strip(argument);
            if let Some(w) = re(&format!(r"({IDENT})\s*(?:\[[^\]]*\])?\s*$")).search(a, 0) {
                params.insert(group(a, &w, 1).to_vec(), ());
            }
        }
    }
    let mut context = source.to_vec();
    context.push('\n');
    context.extend_from_slice(header);
    let mut results: Vec<(&'static str, Text)> = vec![];
    for index in first..segments.len() {
        let (begin, stop, mark) = segments[index];
        let text = strip(slice(clean, begin, stop));
        let assigned = if mark == ';' { assignment(text) } else { None };
        let Some((pointer, right)) = assigned else { continue };
        if full(IDENT, 0, &pointer).is_none() || !declared.contains_key(&pointer) {
            continue;
        }
        let Some(found) = address(&right) else { continue };
        results.extend(site(source, &part, &segments, first, index, &pointer, &found, &declared, &initial, &params, &context)?);
    }
    let mut out: Vec<(String, Text)> = vec![];
    for (family, text) in results {
        if text != source && !out.iter().any(|(_, t)| *t == text) {
            out.push((family.to_string(), text));
        }
    }
    Ok(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "counter_array_push.variants" => {
            let header = if a.len() > 2 { text(a[2]) } else { vec![] };
            Some(match variants(&text(a[0]), &text(a[1]), &header) {
                Err(()) => "ni".to_string(),
                Ok(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            })
        }
        _ => None,
    }
}
