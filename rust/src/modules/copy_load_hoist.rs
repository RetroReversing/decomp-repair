//! copy_load_hoist.py: a copy statement's load read early into a local, the statement storing the local where it stood.
//! `variants` answers `None` (`ni`) where Python raises: a cell offset `int(text, 0)` rejects (a decimal with a leading zero) or one
//! beyond `i128`, and blocks nested deeper than 150.
use super::escape;
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{finditer, group, re, rstrip, slice, span};
use super::wave3_m_util::{fullmatch, strip};
use super::cs;
use crate::scan::py_isspace;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;
pub type R<T> = Result<T, ()>;
type Cell = (Text, Text, i128);

const FAMILY: &str = "copy_load_hoist";
const POSITIONS: usize = 6;
const LIMIT: usize = 48;
const SIZES: [(&str, i128); 10] = [("s8", 1), ("u8", 1), ("s16", 2), ("u16", 2), ("s32", 4), ("u32", 4), ("f32", 4), ("s64", 8), ("u64", 8), ("f64", 8)];
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*";

fn t(x: &str) -> Text {
    x.chars().collect()
}

fn s(x: &[char]) -> String {
    x.iter().collect()
}

fn size_of(kind: &[char]) -> Option<i128> {
    let k = s(kind);
    SIZES.iter().find(|(n, _)| *n == k).map(|(_, w)| *w)
}

fn full(p: &str, x: &[char]) -> Option<Caps> {
    fullmatch(&[&cs(p)], 0, x)
}

fn full_s(p: &str, x: &[char]) -> Option<Caps> {
    fullmatch(&[&cs(p)], crate::pyre::DOTALL, x)
}

fn cell_pattern() -> String {
    let field = format!(r"M2C_FIELD\(\s*({IDENT})\s*,\s*({IDENT})\s*\*\s*,\s*({NUMBER})\s*\)");
    let deref = format!(r"\*\s*\(\s*({IDENT})\s*\*\s*\)\s*\(\s*\(\s*[su]8\s*\*\s*\)\s*({IDENT})\s*\+\s*({NUMBER})\s*\)");
    format!("(?:{field}|{deref})")
}

fn is_cell_full(x: &[char]) -> bool {
    full(&cell_pattern(), x).is_some()
}

/// `int(re.sub('[uUlL]+$', '', text), 0)`.
fn offset_of(text: &[char]) -> R<i128> {
    let mut end = text.len();
    while end > 0 && "uUlL".contains(text[end - 1]) {
        end -= 1;
    }
    let body = s(&text[..end]);
    let hex = body.len() >= 2 && (body.starts_with("0x") || body.starts_with("0X"));
    let digits = if hex { &body[2..] } else { &body[..] };
    if !hex && digits.len() > 1 && digits.starts_with('0') && digits.chars().any(|c| c != '0') {
        return Err(());
    }
    i128::from_str_radix(digits, if hex { 16 } else { 10 }).map_err(|_| ())
}

/// `_cell(text)`: (base, type, offset) for exactly one typed cell, `Ok(None)` otherwise.
fn cell(text: &[char]) -> R<Option<Cell>> {
    let mut text = strip(text).to_vec();
    while text.first() == Some(&'(') && text.last() == Some(&')') && is_cell_full(strip(&text[1..text.len() - 1])) {
        text = strip(&text[1..text.len() - 1]).to_vec();
    }
    let Some(f) = full(&cell_pattern(), &text) else { return Ok(None) };
    let (kind, base, off) = if f[2].is_some() {
        (group(&text, &f, 2), group(&text, &f, 1), group(&text, &f, 3))
    } else {
        (group(&text, &f, 4), group(&text, &f, 5), group(&text, &f, 6))
    };
    if size_of(kind).is_none() {
        return Ok(None);
    }
    Ok(Some((base.to_vec(), kind.to_vec(), offset_of(off)?)))
}

fn brace_groups(clean: &[char], start: usize, end: usize) -> Vec<(usize, usize)> {
    let (mut groups, mut depth, mut opening) = (vec![], 0i64, None);
    for i in start..end.min(clean.len()) {
        match clean[i] {
            '{' => {
                if depth == 0 {
                    opening = Some(i);
                }
                depth += 1;
            }
            '}' => {
                depth -= 1;
                if depth == 0 {
                    if let Some(o) = opening {
                        groups.push((o, i));
                    }
                }
            }
            _ => {}
        }
    }
    groups
}

pub fn statements(clean: &[char], low: usize, high: usize) -> Vec<(usize, usize)> {
    let (mut spans, mut depth, mut start, mut i) = (vec![], 0i64, None, low);
    let cont = re(r"\s*(?:else|while)\b");
    while i < high {
        let c = clean[i];
        if start.is_none() {
            if py_isspace(c) {
                i += 1;
                continue;
            }
            start = Some(i);
        }
        if "({[".contains(c) {
            depth += 1;
        } else if ")]".contains(c) {
            depth -= 1;
        } else if c == '}' {
            depth -= 1;
            if depth == 0 && cont.match_at(slice(clean, i + 1, high), 0).is_none() {
                spans.push((start.unwrap(), i + 1));
                start = None;
            }
        } else if c == ';' && depth == 0 {
            spans.push((start.unwrap(), i + 1));
            start = None;
        }
        i += 1;
    }
    spans
}

pub struct Plain {
    pub stores: Vec<Text>,
    pub ok: bool,
    call: bool,
}

const ASSIGN: &str = r"([^=;{}]+?)\s*([-+*/%&|^]|<<|>>)?=(?!=)\s*([^;{}]+?)\s*;";

fn plain_read(stores: &mut Vec<Text>, text: &[char]) -> bool {
    if let Some(w) = full_s(r"do\s*\{(.*)\}\s*while\s*\(\s*0\s*\)\s*;", text) {
        let inner = group(text, &w, 1);
        let spans = statements(inner, 0, inner.len());
        if spans.is_empty() {
            return false;
        }
        for (a, b) in spans {
            if !plain_read(stores, strip(&inner[a..b])) {
                return false;
            }
        }
        return true;
    }
    let Some(found) = full(ASSIGN, text) else { return false };
    if re(&format!(r"\b(?!M2C_FIELD\b|sizeof\b)({IDENT})\s*\(")).search(text, 0).is_some()
        || re(r"\+\+|--|\bvolatile\b|\b(?:goto|return|break)\b").search(text, 0).is_some()
    {
        return false;
    }
    stores.push(strip(group(text, &found, 1)).to_vec());
    true
}

pub fn plain(text: &[char]) -> Plain {
    let mut stores = vec![];
    let ok = plain_read(&mut stores, strip(text));
    let call = !ok && full(&format!(r"{IDENT}\s*\([^;{{}}]*\)\s*;"), strip(text)).is_some();
    Plain { stores, ok, call }
}

fn is_ident(x: &[char]) -> bool {
    full(IDENT, x).is_some()
}

fn blocked(plains: &[Plain], base: &[char], low: i128, high: i128) -> R<bool> {
    for p in plains {
        for lhs in &p.stores {
            if is_ident(lhs) {
                if lhs == base {
                    return Ok(true);
                }
                continue;
            }
            match cell(lhs)? {
                None => {
                    if re(&format!(r"\b{}\b", s(&escape(base)))).search(lhs, 0).is_some() {
                        return Ok(true);
                    }
                }
                Some(c) => {
                    if c.0 == base && c.2 < high && low < c.2 + size_of(&c.1).unwrap() {
                        return Ok(true);
                    }
                }
            }
        }
    }
    Ok(false)
}

pub fn fresh(clean: &[char]) -> Option<Text> {
    for number in 0..100 {
        let name = if number == 0 { "temp_copy".to_string() } else { format!("temp_copy{number}") };
        if re(&format!(r"\b{name}\b")).search(clean, 0).is_none() {
            return Some(t(&name));
        }
    }
    None
}

pub fn after_declarations(clean: &[char], part: &View) -> usize {
    let decl = re(&format!(r"\s*((?:(?:unsigned|signed|const|register)\s+)*{IDENT}(?:\s+{IDENT})?[\s*]*?)\b({IDENT})\s*;"));
    let mut end = part.opening + 1;
    for hit in finditer(&decl, clean, part.opening + 1, part.end) {
        if !strip(slice(clean, end, span(&hit, 1).0)).is_empty() {
            break;
        }
        end = hit[1].unwrap();
    }
    clean[end.min(clean.len())..].iter().position(|&c| c == '\n').map_or(0, |p| p + end + 1)
}

fn line_start(x: &[char], position: usize) -> usize {
    x[..position.min(x.len())].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1)
}

pub fn line_indent(source: &[char], position: usize) -> Text {
    source[line_start(source, position)..].iter().copied().take_while(|&c| c == ' ' || c == '\t').collect()
}

pub fn blocks(clean: &[char], low: usize, high: usize, depth: usize, out: &mut Vec<(usize, usize)>) -> R<()> {
    if depth > 150 {
        return Err(());
    }
    out.push((low, high));
    for (o, c) in brace_groups(clean, low, high) {
        blocks(clean, o + 1, c, depth + 1, out)?;
    }
    Ok(())
}

struct Site {
    core: (usize, usize),
    replacement: Text,
    assigned: Text,
    load: Cell,
    wrapped: bool,
    modify: bool,
}

fn replace_temp(x: &[char], temp: &[char]) -> Text {
    let mut out = vec![];
    let mut i = 0;
    let key = t("TEMP");
    while i < x.len() {
        if x[i..].starts_with(&key) {
            out.extend_from_slice(temp);
            i += 4;
        } else {
            out.push(x[i]);
            i += 1;
        }
    }
    out
}

fn site(clean: &[char], sp: (usize, usize)) -> R<Option<Site>> {
    let (mut core, mut wrapped) = (sp, false);
    if let Some(fence) = full_s(r"do\s*\{(.*)\}\s*while\s*\(\s*0\s*\)\s*;", slice(clean, sp.0, sp.1)) {
        let (i0, i1) = span(&fence, 1);
        let inner = statements(clean, sp.0 + i0, sp.0 + i1);
        if inner.len() != 1 {
            return Ok(None);
        }
        core = inner[0];
        wrapped = true;
    }
    let body = slice(clean, core.0, core.1);
    let Some(found) = full(ASSIGN, body) else { return Ok(None) };
    let Some(store) = cell(group(body, &found, 1))? else { return Ok(None) };
    let lhs = strip(group(body, &found, 1)).to_vec();
    let rhs = strip(group(body, &found, 3)).to_vec();
    if found[4].is_some() {
        let op = group(body, &found, 2);
        let simple = full(&format!(r"{NUMBER}|{IDENT}"), &rhs).is_some();
        let mut value = rhs.clone();
        if !simple {
            value = t("(");
            value.extend_from_slice(&rhs);
            value.push(')');
        }
        let mut replacement = lhs.clone();
        replacement.extend(t(" = TEMP "));
        replacement.extend_from_slice(op);
        replacement.push(' ');
        replacement.extend_from_slice(&value);
        replacement.push(';');
        return Ok(Some(Site { core, replacement, assigned: lhs, load: store, wrapped, modify: true }));
    }
    let cast = full_s(&format!(r"\(\s*({IDENT})\s*\)\s*(.+)"), &rhs);
    let cast_ok = cast.as_ref().filter(|c| group(&rhs, c, 1) == store.1.as_slice());
    let loaded = match cast_ok {
        Some(c) => cell(group(&rhs, c, 2))?,
        None => cell(&rhs)?,
    };
    if let Some(load) = loaded {
        if load.1 == store.1 {
            let mut replacement = lhs.clone();
            replacement.extend(t(" = TEMP;"));
            return Ok(Some(Site { core, replacement, assigned: rhs, load, wrapped, modify: false }));
        }
    }
    let body_text: Text = match cast_ok {
        Some(c) => group(&rhs, c, 2).to_vec(),
        None => rhs.clone(),
    };
    let cre = re(&cell_pattern());
    let Some(first) = cre.search(&body_text, 0) else { return Ok(None) };
    let (f0, f1) = (first[0].unwrap(), first[1].unwrap());
    if cell(&body_text[f0..f1])? != Some(store.clone()) {
        return Ok(None);
    }
    if body_text[..f0].iter().any(|&c| !"( \t".contains(c)) {
        return Ok(None);
    }
    if re(r"\s*(?:[-+*/&|^]|<<|>>)(?!=)").match_at(&body_text[f1..], 0).is_none() {
        return Ok(None);
    }
    let mut new = body_text[..f0].to_vec();
    new.extend(t("TEMP"));
    new.extend_from_slice(&body_text[f1..]);
    let mut replacement = lhs.clone();
    replacement.extend(t(" = "));
    replacement.extend_from_slice(&rhs[..rhs.len() - body_text.len()]);
    replacement.extend_from_slice(&new);
    replacement.push(';');
    Ok(Some(Site { core, replacement, assigned: body_text[f0..f1].to_vec(), load: store, wrapped, modify: true }))
}

fn swaps(source: &[char], clean: &[char], spans: &[(usize, usize)], plains: &[Plain], index: usize, st: &Site) -> R<Vec<(String, Text)>> {
    let core = st.core;
    let text = slice(clean, spans[index].0, spans[index].1);
    let body = slice(clean, core.0, core.1);
    let found = full(ASSIGN, body).unwrap();
    let store = cell(group(body, &found, 1))?.unwrap();
    let rhs_raw = group(body, &found, 3);
    let mut reads: Vec<Option<Cell>> = vec![];
    for hit in finditer(&re(&cell_pattern()), rhs_raw, 0, rhs_raw.len()) {
        reads.push(cell(&rhs_raw[hit[0].unwrap()..hit[1].unwrap()])?);
    }
    let words: Vec<Text> = re(IDENT).find_all(text).iter().map(|m| group(text, m, 0).to_vec()).collect();
    let begin = line_start(source, spans[index].0);
    if !strip(slice(source, begin, spans[index].0)).is_empty() {
        return Ok(vec![]);
    }
    let finish = spans[index].1 + if source.get(spans[index].1) == Some(&'\n') { 1 } else { 0 };
    let mut result = vec![];
    for position in (0..index).rev() {
        let crossed = &plains[position..index];
        if !crossed.iter().all(|p| p.ok) {
            break;
        }
        let stores: Vec<&Text> = crossed.iter().flat_map(|p| p.stores.iter()).collect();
        let mut stop = false;
        for lhs in &stores {
            let id = is_ident(lhs);
            if (id && words.contains(lhs)) || (!id && cell(lhs)?.is_none()) {
                stop = true;
                break;
            }
        }
        if stop {
            break;
        }
        for c in reads.iter().flatten() {
            if blocked(crossed, &c.0, c.2, c.2 + size_of(&c.1).unwrap())? {
                stop = true;
                break;
            }
        }
        if stop {
            break;
        }
        let mut mentioned: Vec<Option<Cell>> = vec![];
        for &(a, b) in &spans[position..index] {
            let seg = &clean[a..b];
            for hit in finditer(&re(&cell_pattern()), seg, 0, seg.len()) {
                mentioned.push(cell(&seg[hit[0].unwrap()..hit[1].unwrap()])?);
            }
        }
        if mentioned.iter().flatten().any(|c| c.0 == store.0 && c.2 < store.2 + size_of(&store.1).unwrap() && store.2 < c.2 + size_of(&c.1).unwrap()) {
            break;
        }
        let line = line_start(source, spans[position].0);
        if !strip(slice(source, line, spans[position].0)).is_empty() {
            break;
        }
        let mut moved = rstrip_newlines(slice(source, begin, finish));
        moved.push('\n');
        result.push((FAMILY.to_string(), edit(source, &[(begin, finish, vec![]), (line, line, moved)])));
        if result.len() >= POSITIONS {
            break;
        }
    }
    Ok(result)
}

fn rstrip_newlines(x: &[char]) -> Text {
    let mut e = x.len();
    while e > 0 && x[e - 1] == '\n' {
        e -= 1;
    }
    x[..e].to_vec()
}

fn variants_inner(source: &[char], name: &[char]) -> R<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    if re(r"\b(?:volatile|asm|__asm__)\b").search(slice(&part.clean, part.opening, part.end), 0).is_some() {
        return Ok(vec![]);
    }
    let clean = &part.clean;
    let Some(temp) = fresh(clean) else { return Ok(vec![]) };
    let at = after_declarations(clean, &part);
    let mut result: Vec<(String, Text)> = vec![];
    let mut all_blocks = vec![];
    blocks(clean, part.opening + 1, part.end.saturating_sub(1), 0, &mut all_blocks)?;
    for (low, high) in all_blocks {
        let spans = statements(clean, low, high);
        let plains: Vec<Plain> = spans.iter().map(|&(a, b)| plain(&clean[a..b])).collect();
        for index in (1..spans.len()).rev() {
            if !plains[index].ok {
                continue;
            }
            let Some(st) = site(clean, spans[index])? else { continue };
            let mut offered = 0;
            for anchor in (0..index.saturating_sub(1)).rev() {
                let crossed = &plains[anchor + 1..index];
                if !crossed.iter().all(|p| p.ok) || blocked(crossed, &st.load.0, st.load.2, st.load.2 + size_of(&st.load.1).unwrap())? {
                    break;
                }
                if !(plains[anchor].ok && !plains[anchor].stores.is_empty() || plains[anchor].call) {
                    continue;
                }
                let start = spans[anchor].1;
                let indent = line_indent(source, spans[anchor].0);
                let mut hold1 = vec!['\n'];
                hold1.extend_from_slice(&indent);
                hold1.extend_from_slice(&temp);
                hold1.extend(t(" = "));
                hold1.extend(replace_temp(&st.assigned, &temp));
                hold1.push(';');
                let mut hold2 = t("    ");
                hold2.extend_from_slice(&st.load.1);
                hold2.push(' ');
                hold2.extend_from_slice(&temp);
                hold2.extend(t(";\n"));
                let text = replace_temp(&st.replacement, &temp);
                let mut forms = vec![(st.core, text.clone())];
                if st.modify {
                    if st.wrapped {
                        forms.push((spans[index], text.clone()));
                    } else {
                        let mut f = t("do { ");
                        f.extend_from_slice(&text);
                        f.extend(t(" } while (0);"));
                        forms.push((spans[index], f));
                    }
                }
                for (sp, new) in forms {
                    result.push((FAMILY.to_string(), edit(source, &[(start, start, hold1.clone()), (at, at, hold2.clone()), (sp.0, sp.1, new)])));
                }
                offered += 1;
                if offered >= POSITIONS {
                    break;
                }
            }
            result.extend(swaps(source, clean, &spans, &plains, index, &st)?);
        }
    }
    result.truncate(LIMIT);
    Ok(result)
}

/// `variants(source, name)`; `None` keeps the Python.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    variants_inner(source, name).ok()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s as fs, text, tuple};
    match name {
        "copy_load_hoist.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            None => "ni".into(),
            Some(v) => list(&v, |(f, x)| tuple(&[fs(&f.chars().collect::<Vec<_>>()), fs(x)])),
        }),
        _ => None,
    }
}
