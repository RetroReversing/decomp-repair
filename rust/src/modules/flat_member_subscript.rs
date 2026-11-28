//! flat_member_subscript.py: a second member of a table element, reached by a subscript of its own.
//! `variants` returns `None` where a literal does not fit 128 bits (the Python's unbounded ints): the caller keeps the Python.
use super::integer_repair_support::{view, View};
use super::pattern_repairs::{close, slice, slice_from};
use super::wave10_p_util::*;
use super::wave3_m_util::strip;
use crate::pyre::Regex;
use crate::scan::py_isspace;

const MEMBER: &str = "member_flat_subscript";
const SUBSCRIPT: &str = "subscript_sum_local";
const OFFSET: &str = "or_offset_element";
const LIMIT: usize = 8;
const WIDTH: &str = r"(?:[su](?:8|16|32)|(?:(?:unsigned|signed)\s+)?(?:char|short|int))";

type Records = Vec<(Text, (Text, Vec<Text>))>;

/// `_records(text)`: `{struct typedef name: (member type, [member names])}` for structs whose members are one integer type.
fn records(text: &[char]) -> Records {
    let st_rx = rxf(r"\btypedef\s+struct\s*(?:[A-Za-z_]\w*\s*)?\{([^{}]*)\}\s*([A-Za-z_]\w*)\s*;", 0);
    let mem_rx = rxf(&format!(r"\s*({WIDTH})\s+([A-Za-z_]\w*(?:\s*,\s*[A-Za-z_]\w*)*)\s*;"), 0);
    let mut found: Records = vec![];
    for c in st_rx.find_all(text) {
        let body = &text[c[2].unwrap()..c[3].unwrap()];
        let name = text[c[4].unwrap()..c[5].unwrap()].to_vec();
        let (mut pos, mut kinds, mut members): (usize, Vec<Text>, Vec<Text>) = (0, vec![], vec![]);
        while let Some(h) = mem_rx.match_at(body, pos) {
            let kind: Vec<&[char]> = body[h[2].unwrap()..h[3].unwrap()].split(|&c| py_isspace(c)).filter(|p| !p.is_empty()).collect();
            let kind = kind.join(&' ');
            if !kinds.contains(&kind) {
                kinds.push(kind);
            }
            for item in body[h[4].unwrap()..h[5].unwrap()].split(|&c| c == ',') {
                members.push(strip(item).to_vec());
            }
            pos = h[1].unwrap();
        }
        if strip(slice_from(body, pos)).is_empty() && kinds.len() == 1 && members.len() > 1 {
            let rec = (kinds.pop().unwrap(), members);
            match found.iter_mut().find(|(n, _)| *n == name) {
                Some(e) => e.1 = rec,
                None => found.push((name, rec)),
            }
        }
    }
    found
}

/// `_statement_start(part, at)`.
fn statement_start(part: &View, at: usize) -> Option<usize> {
    let clean = &part.clean;
    let mut depth = 0i64;
    let mut pos = at as isize - 1;
    while pos >= part.opening as isize {
        let c = clean[pos as usize];
        if c == ')' {
            depth += 1;
        } else if c == '(' {
            depth -= 1;
        } else if depth <= 0 && (c == ';' || c == '{' || c == '}') {
            let mut start = pos as usize + 1;
            while py_isspace(clean[start]) {
                start += 1;
            }
            return if rxf(r"(?:else|for|while|do|case|default)\b", 0).match_at(clean, start).is_some() { None } else { Some(start) };
        }
        pos -= 1;
    }
    None
}

fn local_name(part: &View) -> Text {
    let mut index = 0;
    while rxf(&format!(r"\bflat_index{index}\b"), 0).search(&part.clean, 0).is_some() {
        index += 1;
    }
    tx(&format!("flat_index{index}"))
}

/// `_with_local`: `source` with `[lo, hi)` read as `use(local)`, the local set to `value` on the line before.
fn with_local(source: &[char], part: &View, lo: usize, hi: usize, value: &[char], use_: impl Fn(&[char]) -> Text) -> Option<Text> {
    let start = statement_start(part, lo)?;
    let local = local_name(part);
    let line = line_start(source, start);
    let seg = slice(source, line, start);
    let indent: Text = if strip(seg).is_empty() { seg.to_vec() } else { tx("    ") };
    let changed: Text = [
        slice(source, 0, start),
        &tx(&format!("{} = {};\n", st(&local), st(value)))[..],
        &indent[..],
        slice(source, start, lo),
        &use_(&local)[..],
        slice_from(source, hi),
    ]
    .concat();
    Some([slice(&changed, 0, part.opening + 1), &tx(&format!("\n    int {};", st(&local)))[..], slice_from(&changed, part.opening + 1)].concat())
}

struct Site {
    lo: usize,
    hi: usize,
    value: Text,
    width: Text,
    array: Text,
}

fn members(source: &[char], part: &View, header: &[char]) -> Vec<Site> {
    let context: Text = [&part.clean[..], &['\n'][..], header].concat();
    let recs = records(&context);
    if recs.is_empty() {
        return vec![];
    }
    let ext = rxf(r"\bextern\s+([A-Za-z_]\w*)\s+([A-Za-z_]\w*)\s*\[\s*\d*\s*\]\s*;", 0);
    let mut arrays: Records = vec![];
    for c in ext.find_all(&context) {
        let kind = &context[c[2].unwrap()..c[3].unwrap()];
        let array = context[c[4].unwrap()..c[5].unwrap()].to_vec();
        if let Some((_, rec)) = recs.iter().find(|(n, _)| &n[..] == kind) {
            match arrays.iter_mut().find(|(n, _)| *n == array) {
                Some(e) => e.1 = rec.clone(),
                None => arrays.push((array, rec.clone())),
            }
        }
    }
    let region = slice(&part.clean, part.opening, part.end);
    let member_rx = rxf(r"\s*\.\s*([A-Za-z_]\w*)", 0);
    let bad_index = rxf(r"\+\+|--|\(|=", 0);
    let mut out = vec![];
    for (array, (width, mems)) in &arrays {
        let hits = rxf(&format!(r"(?<![\w.>]){}\s*\[", st(array)), 0).find_all(region);
        for hit in hits {
            let open_at = part.opening + hit[1].unwrap() - 1;
            let Some(stop) = close(&part.clean, open_at, '[', ']') else { continue };
            let index = strip(slice(source, open_at + 1, stop - 1)).to_vec();
            let Some(m) = member_rx.match_at(slice_from(&part.clean, stop), 0) else { continue };
            let mname = &slice_from(&part.clean, stop)[m[2].unwrap()..m[3].unwrap()];
            if !mems[1..].iter().any(|x| &x[..] == mname) || bad_index.search(&index, 0).is_some() {
                continue;
            }
            let plain = rxf(r"(?:[A-Za-z_]\w*)\Z", 0).match_at(&index, 0).is_some();
            let index = if plain { index } else { [&['('][..], &index, &[')'][..]].concat() };
            let k = mems.iter().position(|x| &x[..] == mname).unwrap();
            out.push(Site {
                lo: part.opening + hit[0].unwrap(),
                hi: stop + m[1].unwrap(),
                value: tx(&format!("{} * {} + {}", st(&index), mems.len(), k)),
                width: width.clone(),
                array: array.clone(),
            });
        }
    }
    out
}

fn dec_cmp(a: &[char], b: &[char]) -> std::cmp::Ordering {
    let (a, b) = (trim_zeros(a), trim_zeros(b));
    a.len().cmp(&b.len()).then_with(|| a.cmp(b))
}

fn trim_zeros(a: &[char]) -> &[char] {
    let n = a.iter().take_while(|&&c| c == '0').count();
    &a[n..]
}

fn dec_u128(a: &[char]) -> Option<u128> {
    st(trim_zeros(a)).parse::<u128>().ok()
}

/// `variants(source, name, header='')`; `None` when a number exceeds 128 bits.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let mut found: Vec<(&str, Option<Text>)> = vec![];
    for site in members(source, &part, header) {
        let (width, array) = (site.width.clone(), site.array.clone());
        found.push((
            MEMBER,
            with_local(source, &part, site.lo, site.hi, &site.value, move |j| tx(&format!("(({} *) {})[{}]", st(&width), st(&array), st(j)))),
        ));
    }
    let body_start = part.opening;
    let sum: Regex = fm(r"\s*([A-Za-z_]\w*)\s*\*\s*(\d+)\s*\+\s*(\d+)\s*", 0);
    let region = slice(&part.clean, body_start, part.end);
    for (i, &c) in region.iter().enumerate() {
        if c != '[' {
            continue;
        }
        let open_at = body_start + i;
        let Some(stop) = close(&part.clean, open_at, '[', ']') else { continue };
        let inner = slice(&part.clean, open_at + 1, stop - 1);
        if let Some(t) = sum.match_at(inner, 0) {
            let (g2, g3) = (&inner[t[4].unwrap()..t[5].unwrap()], &inner[t[6].unwrap()..t[7].unwrap()]);
            let positive = !trim_zeros(g3).is_empty();
            if positive && dec_cmp(g3, g2) == std::cmp::Ordering::Less {
                let value = strip(slice(source, open_at + 1, stop - 1)).to_vec();
                found.push((SUBSCRIPT, with_local(source, &part, open_at + 1, stop - 1, &value, |j| j.to_vec())));
            }
        }
    }
    let or_rx = rxf(r"\(\s*(?:\(\s*([A-Za-z_]\w*)\s*\*\s*(\d+)\s*\)|([A-Za-z_]\w*)\s*\*\s*(\d+))\s*\|\s*(\d+)\s*\)", 0);
    for hit in super::pattern_repairs::finditer(&or_rx, &part.clean, body_start, part.end) {
        let g = |k: usize| hit[2 * k].map(|a| part.clean[a..hit[2 * k + 1].unwrap()].to_vec());
        let index = g(1).or_else(|| g(3)).unwrap();
        let scale_t = g(2).or_else(|| g(4)).unwrap();
        let (Some(scale), Some(low)) = (dec_u128(&scale_t), dec_u128(&g(5).unwrap())) else { return None };
        if low != 0 && low & (low - 1) == 0 && scale % low == 0 && scale / low > 1 {
            let text = tx(&format!("((({}) * {} + 1) * {})", st(&index), scale / low, low));
            found.push((OFFSET, Some([slice(source, 0, hit[0].unwrap()), &text[..], slice_from(source, hit[1].unwrap())].concat())));
        }
    }
    Some(found.into_iter().filter_map(|(f, c)| c.map(|c| (f.to_string(), c))).take(LIMIT).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "flat_member_subscript.variants" => match variants(&text(a[0]), &text(a[1]), &text(a[2])) {
            None => Some("ni".into()),
            Some(r) => Some(list(&r, |(f, x)| tuple(&[s(&super::cs(f)), s(x)]))),
        },
        _ => None,
    }
}
