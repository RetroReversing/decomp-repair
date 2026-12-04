//! constant_channel_locals.py: a literal stored into one field of every record of a run, as one local per field set at
//! the function's entry. `variants` is `None` where `int()` of a (non-ASCII) record index would be read in Python's own way.
use super::csource::strip;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, py_int, re, re_m, slice, span, Edit};
use super::{cs, escape};
use crate::pyre::Regex;

type Text = Vec<char>;
const MIN_RUN: usize = 8;
const FAMILY: &str = "constant_channel_locals";

struct Store {
    start: usize,
    end: usize,
    indent: Text,
    base: Text,
    rec: Text,
    field: Text,
    elem: Option<Text>,
    value: Text,
    vstart: usize,
    vend: usize,
}

fn store_regex() -> Regex {
    re_m(r"^([ \t]*)([A-Za-z_]\w*)\[(\d+)\]\.([A-Za-z_]\w*)(?:\[(\d+)\])?\s*=\s*([^;=]+?)\s*;[ \t]*$")
}

fn runs(clean: &[char], start: usize, end: usize) -> Vec<Vec<Store>> {
    let rx = store_regex();
    let (mut runs, mut current): (Vec<Vec<Store>>, Vec<Store>) = (vec![], vec![]);
    let mut position = start;
    for m in finditer(&rx, clean, start, end) {
        let (s, e) = span(&m, 0);
        let between = slice(clean, position, s);
        let store = Store {
            start: s,
            end: e,
            indent: group(clean, &m, 1).to_vec(),
            base: group(clean, &m, 2).to_vec(),
            rec: group(clean, &m, 3).to_vec(),
            field: group(clean, &m, 4).to_vec(),
            elem: m[10].map(|_| group(clean, &m, 5).to_vec()),
            value: group(clean, &m, 6).to_vec(),
            vstart: m[12].unwrap(),
            vend: m[13].unwrap(),
        };
        let same = current.last().map_or(false, |l: &Store| l.base == store.base) && strip(between).is_empty();
        if !same {
            if current.len() >= MIN_RUN {
                runs.push(std::mem::take(&mut current));
            }
            current = vec![];
        }
        current.push(store);
        position = e;
    }
    if current.len() >= MIN_RUN {
        runs.push(current);
    }
    runs
}

/// `_entry_places`: `Some((places, first))`, `None` for Python's empty list.
fn entry_places(clean: &[char], opening: usize, end: usize) -> Option<(Vec<usize>, usize)> {
    let declaration = re(r"^[ \t]*(?:(?:const|unsigned|signed|struct|volatile|register)\s+)*[A-Za-z_]\w*(?:\s*\*+\s*|\s+)[A-Za-z_]\w*(?:\s*\[[^\]]*\])*\s*;[ \t]*$");
    let assign = re(r"^[ \t]*[A-Za-z_]\w*\s*=\s*-?(?:0[xX][0-9A-Fa-f]+|[0-9]+)\s*;[ \t]*$");
    let mut lines: Vec<(usize, &[char])> = vec![];
    let mut position = opening + 1;
    for line in slice(clean, opening + 1, end).split(|&c| c == '\n') {
        lines.push((position, line));
        position += line.len() + 1;
    }
    let mut index = 0;
    while index < lines.len() && (strip(lines[index].1).is_empty() || declaration.match_at(lines[index].1, 0).is_some()) {
        index += 1;
    }
    if index >= lines.len() {
        return None;
    }
    let first = lines[index].0;
    let mut places = vec![first];
    let mut after = index;
    while after < lines.len() && assign.match_at(lines[after].1, 0).is_some() {
        after += 1;
    }
    if after > index && after < lines.len() {
        places.push(lines[after].0);
    }
    Some((places, first))
}

fn nonzero(literal: &[char]) -> bool {
    let t: &[char] = {
        let mut e = literal.len();
        while e > 0 && (literal[e - 1] == 'u' || literal[e - 1] == 'U') {
            e -= 1;
        }
        &literal[..e]
    };
    let digits = if t.len() > 1 && t[0] == '0' && (t[1] == 'x' || t[1] == 'X') { &t[2..] } else { t };
    digits.iter().any(|&c| c != '0')
}

pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if re(r"\b(?:asm|__asm__)\b").search(part.body(), 0).is_some() {
        return Some(vec![]);
    }
    let clean = &part.clean;
    let number = re(r"^(?:0[xX][0-9A-Fa-f]+|[0-9]+)[uU]?$");
    let call = re(r"\b[A-Za-z_]\w*\s*\(");
    let mut found: Vec<(Text, Text)> = vec![];
    for run in runs(clean, part.opening + 1, part.end) {
        let base = run[0].base.clone();
        let before = slice(clean, 0, run[0].start);
        if call.search(before, part.opening + 1).is_none() {
            continue;
        }
        let base_rx = re(&format!(r"\b{}\b", escape(&base).iter().collect::<String>()));
        let bad = run.iter().any(|h| {
            call.search(&h.value, 0).is_some()
                || h.value.windows(2).any(|w| w == ['+', '+'] || w == ['-', '-'])
                || base_rx.search(&h.value, 0).is_some()
        });
        if bad {
            continue;
        }
        // literal -> (field, index) -> hits, both in insertion order
        let mut channels: Vec<(Text, Vec<((Text, Option<Text>), Vec<&Store>)>)> = vec![];
        for h in &run {
            if number.match_at(&h.value, 0).is_some() && nonzero(&h.value) {
                let ci = match channels.iter().position(|(l, _)| *l == h.value) {
                    Some(p) => p,
                    None => {
                        channels.push((h.value.clone(), vec![]));
                        channels.len() - 1
                    }
                };
                let key = (h.field.clone(), h.elem.clone());
                let fields = &mut channels[ci].1;
                match fields.iter().position(|(k, _)| *k == key) {
                    Some(p) => fields[p].1.push(h),
                    None => fields.push((key, vec![h])),
                }
            }
        }
        for (literal, fields) in &channels {
            if fields.len() < 2 || fields.iter().any(|(_, hits)| hits.len() < 2) {
                continue;
            }
            let mut names: Vec<((Text, Option<Text>), Text)> = vec![];
            let mut broke = false;
            for ((field, index), _) in fields {
                let mut local = field.clone();
                if let Some(i) = index {
                    local.extend(i);
                }
                local.extend(cs("_k"));
                if re(&format!(r"\b{}\b", local.iter().collect::<String>())).search(clean, 0).is_some() {
                    broke = true;
                    break;
                }
                names.push(((field.clone(), index.clone()), local));
            }
            if broke {
                continue;
            }
            let Some((places, first)) = entry_places(clean, part.opening, part.end) else { continue };
            let name_of = |h: &Store| names.iter().find(|(k, _)| k.0 == h.field && k.1 == h.elem).map(|(_, l)| l.clone());
            let declarations: Text = names.iter().flat_map(|(_, l)| cs(&format!("    s32 {};\n", l.iter().collect::<String>()))).collect();
            let replace: Vec<Edit> = fields.iter().flat_map(|(_, hits)| hits.iter().map(|h| (h.vstart, h.vend, name_of(h).unwrap()))).collect();
            let mut order: Vec<Text> = vec![];
            for h in &run {
                if !order.contains(&h.field) {
                    order.push(h.field.clone());
                }
            }
            let mut keyed: Vec<(i128, usize, i128, &Store)> = vec![];
            for h in &run {
                let rec = py_int(&h.rec, 10)?;
                let elem = match &h.elem {
                    Some(e) => py_int(e, 10)?,
                    None => 0,
                };
                keyed.push((rec, order.iter().position(|f| *f == h.field).unwrap(), elem, h));
            }
            keyed.sort_by_key(|k| (k.0, k.1, k.2));
            let lines: Vec<Text> = keyed
                .iter()
                .map(|(_, _, _, h)| {
                    let mut t = h.indent.clone();
                    t.extend(&h.base);
                    t.push('[');
                    t.extend(&h.rec);
                    t.extend(cs("]."));
                    t.extend(&h.field);
                    if let Some(e) = &h.elem {
                        t.push('[');
                        t.extend(e);
                        t.push(']');
                    }
                    t.extend(cs(" = "));
                    match name_of(h) {
                        Some(l) if h.value == *literal => t.extend(l),
                        _ => t.extend(&h.value),
                    }
                    t.push(';');
                    t
                })
                .collect();
            let sorted_run: Vec<Edit> = vec![(run[0].start, run[run.len() - 1].end, lines.join(&'\n'))];
            for &place in &places {
                let assigns: Text = names.iter().flat_map(|(_, l)| cs(&format!("    {} = {};\n", l.iter().collect::<String>(), literal.iter().collect::<String>()))).collect();
                let mut head: Vec<Edit> = vec![(place, place, if place == first { [declarations.clone(), assigns.clone()].concat() } else { assigns.clone() })];
                if place != first {
                    head.push((first, first, declarations.clone()));
                }
                found.push((cs(FAMILY), edit(source, &[head.clone(), replace.clone()].concat())));
                found.push((cs(FAMILY), edit(source, &[head, sorted_run.clone()].concat())));
            }
        }
    }
    Some(found)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "constant_channel_locals.variants" => {
            Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(f), s(t)]))))
        }
        _ => None,
    }
}
