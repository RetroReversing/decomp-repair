//! loop_guard_storage_repairs.py: a byte loop guard's storage lifetime exposed to old register allocators.
//! `variants` answers `None` ("keep the Python") where Python raises: the corrected source no longer has a view of the
//! function (`current.clean` on `None`).
use super::integer_repair_support::{edit, locals_for, refs, view, View, IDENT, INTEGER};
use super::pattern_repairs::{close, group, re, re_m, rstrip, span, Edit};
use super::escape;

type Text = Vec<char>;

fn word(name: &[char]) -> String {
    name.iter().collect()
}

fn defined(macros: &[char], name: &[char]) -> bool {
    re_m(&format!(r"^\s*#\s*define\s+{}\b", word(name))).search(macros, 0).is_some()
}

fn has_word(text: &[char], name: &[char]) -> bool {
    re(&format!(r"\b{}\b", word(name))).search(text, 0).is_some()
}

/// The `(?P<dest>...)` span of `\(\s*(?P<dest>IDENT)\s*=\s*IDENT\s*==\s*index\s*\)` in `text`: `(end, dest span)`.
fn equality(text: &[char], index: &str) -> Option<(usize, (usize, usize))> {
    let m = re(&format!(r"\(\s*({IDENT})\s*=\s*{IDENT}\s*==\s*{index}\s*\)")).search(text, 0)?;
    Some((m[1].unwrap(), span(&m, 1)))
}

/// `variants(source, name, asm='', header='')`; `None`: keep the Python.
pub fn variants(source: &[char], name: &[char], asm: &[char], header: &[char]) -> Option<Vec<(String, Text)>> {
    let mut macros = source.to_vec();
    macros.push('\n');
    macros.extend_from_slice(header);
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if re(r"\b(?:volatile|asm|__asm__)\b").search(&part.clean, 0).is_some() {
        return Some(vec![]);
    }
    if re_m(r"^\s*#\s*(?:if|ifdef|ifndef|else|elif|endif)\b").search(source, 0).is_some() {
        return Some(vec![]);
    }
    if re(r"typedef[^;]*\bvolatile\b[^;]*\bu8\s*;").search(&macros, 0).is_some() {
        return Some(vec![]);
    }
    let locals = locals_for(&part);
    let local = |n: &[char]| locals.iter().rev().find(|d| d.name(&part) == n);
    let whole = &part.clean[part.opening..part.end];
    let mut groups: Vec<((Text, Text), Vec<Vec<Option<usize>>>)> = vec![];
    for guard in re(&format!(r"\bif\s*\(\s*({IDENT})\s*<\s*({IDENT})\s*\)\s*\{{")).find_all(whole) {
        let key = (group(whole, &guard, 1).to_vec(), group(whole, &guard, 2).to_vec());
        match groups.iter_mut().find(|g| g.0 == key) {
            Some(g) => g.1.push(guard),
            None => groups.push((key, vec![guard])),
        }
    }
    let mut result: Vec<(String, Text)> = vec![];
    for ((index, bound), hits) in &groups {
        let index_s = word(index);
        let Some(index_decl) = local(index) else { continue };
        let ty = word(index_decl.type_(&part));
        if hits.len() != 2 || (ty != "s8" && ty != "signed char") {
            continue;
        }
        if defined(&macros, index) || defined(&macros, bound) {
            continue;
        }
        if re(&format!(r"\b(?:{INTEGER}|void|float|double)\s*\**\s*{}\s*(?=[;=,\[])", word(bound)))
            .search(part.body(), 0)
            .is_some()
        {
            continue;
        }
        if local(bound).is_some()
            || re(&format!(r"\bextern\s+(?:u8|unsigned\s+char)\s+{}\s*;", word(bound)))
                .search(&part.clean[..part.opening], 0)
                .is_none()
        {
            continue;
        }
        let mut spans: Vec<(usize, usize, usize)> = vec![];
        for hit in hits {
            let start = part.opening + hit[0].unwrap();
            let opening = part.opening + hit[1].unwrap() - 1;
            let before = rstrip(&part.clean[part.opening + 1..start]);
            match before.last() {
                Some(c) if ";{}:".contains(*c) => {}
                _ => break,
            }
            let Some(end) = close(&part.clean, opening, '{', '}') else { break };
            spans.push((start, opening, end));
        }
        if spans.len() != 2 {
            continue;
        }
        let mut corrected = source.to_vec();
        let copies = re(&format!(r"\b({IDENT})\s*=\s*{index_s}\s*;")).find_all(&part.clean[part.opening..spans[0].0]);
        if let Some(last) = copies.last() {
            let alias = group(&part.clean[part.opening..spans[0].0], last, 1).to_vec();
            let body = &part.clean[spans[0].1..spans[0].2];
            let alias_local = local(&alias);
            if alias_local.is_none() && has_word(body, &alias) {
                continue;
            }
            if let (Some(alias_decl), true) = (alias_local, has_word(body, &alias)) {
                let Some(evidence) = re(r"addiu\s+(\$\w+),\s*\1,\s*(?:0x)?1\b").search(asm, 0) else { continue };
                let counter = word(&escape(group(asm, &evidence, 1)));
                let Some(mask) = re(&format!(r"andi\s+(\$\w+),\s*{counter},\s*0x[Ff][Ff]\b")).search(asm, 0) else { continue };
                if re(&format!(r"sll\s+\$\w+,\s*{counter},\s*(?:24|0x18)\b")).search(asm, 0).is_none() {
                    continue;
                }
                let mask_name = word(&escape(group(asm, &mask, 1)));
                if re(&format!(r"(?:addu|or|move)\s+\$a0,\s*{mask_name}[^\n]*\n(?:[^\n]*\n){{0,2}}[^\n]*\bjal\b"))
                    .search(asm, 0)
                    .is_none()
                {
                    continue;
                }
                let a = word(&alias);
                if re(&format!(r"\b{a}\s*(?:[+\-*/%&|^]?=|\+\+|--|\()|(?&)\s*{a}\b|(?:\.|->)\s*{a}\b")).search(body, 0).is_some() {
                    continue;
                }
                if defined(&macros, &alias) {
                    continue;
                }
                let (lo, hi) = (spans[0].1, spans[0].2);
                let uses: Vec<Edit> = refs(&part, alias_decl)
                    .into_iter()
                    .filter(|h| lo <= h.0 && h.0 < hi)
                    .map(|h| (h.0, h.1, index.clone()))
                    .collect();
                corrected = edit(source, &uses);
            }
        }
        if corrected != source {
            result.push(("loop_counter_copy".to_string(), corrected.clone()));
        }
        let current: View = view(&corrected, name)?;
        let current_whole = &current.clean[current.opening..current.end];
        let guard_re = re(&format!(r"\bif\s*\(\s*{index_s}\s*<\s*{}\s*\)\s*\{{", word(bound)));
        let matches = guard_re.find_all(current_whole);
        if matches.len() != 2 {
            continue;
        }
        let mut storage = "__repair_guard".to_string();
        while re(&format!(r"\b{storage}\b")).search(&current.clean, 0).is_some() {
            storage.push('_');
        }
        let bound_s = word(bound);
        for selected in [Some(1usize), None] {
            let mut edits: Vec<Edit> =
                vec![(index_decl.start, index_decl.start, format!("s32 {storage};\n  ").chars().collect())];
            let mut broke = false;
            for (ordinal, hit) in matches.iter().enumerate() {
                let start = current.opening + hit[0].unwrap();
                let opening = current.opening + hit[1].unwrap() - 1;
                let end = close(&current.clean, opening, '{', '}');
                edits.push((
                    start,
                    opening,
                    format!("{storage} = {bound_s};\n  if (({storage} = {index_s} < {storage}))\n  ").chars().collect(),
                ));
                if Some(ordinal) == selected {
                    let upto = end.unwrap_or(current.clean.len());
                    let region = &current.clean[opening..upto];
                    let eq = equality(region, &index_s);
                    let tail: &[char] = match &eq {
                        Some((e, _)) => &region[*e..],
                        None => &[],
                    };
                    let dest: Text = match &eq {
                        Some((_, (a, b))) => region[*a..*b].to_vec(),
                        None => vec![],
                    };
                    let overwritten = eq.is_some()
                        && re(&format!(r"[^;{{}}]*\{{\s*{}\s*=(?!=)", word(&escape(&dest)))).match_at(tail, 0).is_some();
                    let branch = if overwritten {
                        let brace = tail.iter().position(|&c| c == '{').unwrap();
                        Some(opening + eq.as_ref().unwrap().0 + brace)
                    } else {
                        None
                    };
                    let branch_end = branch.and_then(|b| close(&current.clean, b, '{', '}'));
                    if eq.is_some() {
                        let cut = match tail.iter().position(|&c| c == '{') {
                            Some(p) => p,
                            None => tail.len().saturating_sub(1),
                        };
                        let stop = word(&dest);
                        let word_re = re(&format!(r"\b{stop}\b"));
                        if word_re.search(&tail[..cut], 0).is_some()
                            || branch_end.is_none()
                            || word_re.search(&current.clean[branch_end.unwrap()..current.end], 0).is_some()
                            || defined(&macros, &dest)
                        {
                            broke = true;
                            break;
                        }
                    }
                    if !overwritten || local(&dest).is_none() {
                        broke = true;
                        break;
                    }
                    let (_, (a, b)) = eq.unwrap();
                    edits.push((opening + a, opening + b, storage.chars().collect()));
                }
            }
            if broke {
                continue;
            }
            let candidate = edit(&corrected, &edits);
            let item = ("loop_guard_storage".to_string(), candidate.clone());
            if candidate != source && !result.contains(&item) {
                result.push(item);
            }
        }
    }
    result.truncate(10);
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_guard_storage_repairs.variants" => match variants(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3])) {
            None => Some("ni".into()),
            Some(v) => Some(list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)]))),
        },
        _ => None,
    }
}
