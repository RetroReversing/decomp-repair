//! element_read_stage.py: a table element read in an `if` after a run of stores: its address in a pointer local ahead of
//! the fence, its value read after the first store. `variants(source, name)` returns `[(family, new_source)]`.
use super::integer_repair_support::{edit, view, View};
use super::pattern_repairs::{close, finditer, group, re, re_m, rstrip, slice, Edit};
use super::wave3_m_util::strip;
use super::{cs, escape};

type Text = Vec<char>;
const FAMILY: &str = "element_read_stage";
const LIMIT: usize = 6;
const IDENT: &str = r"[A-Za-z_]\w*";

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn esc(t: &[char]) -> String {
    st(&escape(t))
}

/// `_element_type(source, part, table)`: the type of the first declaration of `table` above the function.
fn element_type(source: &[char], part: &View, table: &[char]) -> Option<Text> {
    let r = re_m(&format!(
        r"^[ \t]*(?:extern\s+|static\s+)*([A-Za-z_][\w\s]*?)\s+{}\s*\[[^\]]*\]\s*(?:;|=)",
        esc(table)
    ));
    let head = &source[..part.opening.min(source.len())];
    let m = r.search(head, 0)?;
    let text = strip(group(head, &m, 1)).to_vec();
    if st(&text).contains("volatile") || text.is_empty() {
        return None;
    }
    Some(text)
}

/// `_python_enclosing(clean, part, position)`: the `{` enclosing `position`.
fn enclosing(clean: &[char], part: &View, position: usize) -> Option<usize> {
    let mut depth = 0;
    let mut index = position as isize - 1;
    while index >= part.opening as isize {
        match clean.get(index as usize) {
            Some('}') => depth += 1,
            Some('{') => {
                if depth == 0 {
                    return Some(index as usize);
                }
                depth -= 1;
            }
            _ => {}
        }
        index -= 1;
    }
    None
}

fn dedup(v: Vec<(String, Text)>) -> Vec<(String, Text)> {
    let mut out: Vec<(String, Text)> = vec![];
    for x in v {
        if !out.contains(&x) {
            out.push(x);
        }
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let condition = re(&format!(
        r"\bif\s*\(\s*(!\s*)?(({IDENT})\s*\[\s*({IDENT}|0[xX][0-9a-fA-F]+|\d+)\s*\])\s*((?:!=|==)\s*0)?\s*\)"
    ));
    let store_re = re(&format!(r"\s*({IDENT})\s*=(?!=)\s*([-+~\w\s.]+?)\s*;"));
    let mut out: Vec<(String, Text)> = vec![];
    for hit in finditer(&condition, clean, part.opening, part.end) {
        let hs = hit[0].unwrap();
        let table = group(clean, &hit, 3).to_vec();
        let index = group(clean, &hit, 4).to_vec();
        let Some(opening) = enclosing(clean, &part, hs) else { continue };
        if opening == part.opening {
            continue;
        }
        let Some(kind) = element_type(source, &part, &table) else { continue };
        if re(&format!(r"\bvolatile\b[^;]*\b{}\b", esc(&index))).search(&source[..part.opening.min(source.len())], 0).is_some() {
            continue;
        }
        let stretch = slice(clean, opening + 1, hs);
        if re(r"[{}:]|\bgoto\b|\breturn\b").search(stretch, 0).is_some() || strip(stretch).is_empty() {
            continue;
        }
        let mut stores: Vec<usize> = vec![];
        let mut position = 0;
        while position < stretch.len() {
            let Some(m) = store_re.match_at(stretch, position) else { break };
            let mname = group(stretch, &m, 1);
            let value = group(stretch, &m, 2);
            if mname == &table[..]
                || mname == &index[..]
                || re(&format!(r"\b{}\b|\b{}\b", esc(&index), esc(&table))).search(value, 0).is_some()
            {
                break;
            }
            stores.push(opening + 1 + m[1].unwrap());
            position = m[1].unwrap();
        }
        if stores.is_empty() || !strip(slice(stretch, position, stretch.len())).is_empty() {
            continue;
        }
        let head = rstrip(&clean[..opening]);
        let fence = re(r"\bdo$").search(head, 0);
        let (mut scope_start, mut scope_end) = (0, 0);
        if let Some(f) = &fence {
            let Some(block_end) = close(clean, opening, '{', '}') else { continue };
            let Some(tail) = re(r"\s*while\s*\(\s*0\s*\)\s*;").match_at(slice(clean, block_end, clean.len()), 0) else { continue };
            scope_start = f[0].unwrap();
            scope_end = block_end + tail[1].unwrap();
        }
        let (mut ptr, mut val) = ("elem_p".to_string(), "elem_v".to_string());
        while re(&format!(r"\b{ptr}\b")).search(clean, 0).is_some() {
            ptr.push('_');
        }
        while re(&format!(r"\b{val}\b")).search(clean, 0).is_some() {
            val.push('_');
        }
        let (kind_s, table_s, index_s) = (st(&kind), st(&table), st(&index));
        let declaration = format!("{kind_s} *{ptr} = &{table_s}[{index_s}];");
        let mut reads: Vec<Option<usize>> = vec![None];
        reads.extend(stores.iter().take(3).map(|&s| Some(s)));
        reads.push(Some(hs));
        for stage in reads {
            let mut edits: Vec<Edit> = vec![];
            let (replacement, extra, value) = match stage {
                None => (format!("*{ptr}"), String::new(), String::new()),
                Some(_) => (val.clone(), format!(" {val} = *{ptr};"), format!(" {kind_s} {val};")),
            };
            if fence.is_some() {
                edits.push((scope_start, scope_start, cs(&format!("{{ {declaration}{value} "))));
                edits.push((scope_end, scope_end, cs(" }")));
            } else {
                edits.push((opening + 1, opening + 1, cs(&format!(" {declaration}{value}"))));
            }
            if let Some(stage) = stage {
                let e = if stage != hs { extra.clone() } else { format!("{extra} ") };
                edits.push((stage, stage, cs(&e)));
            }
            edits.push((hit[4].unwrap(), hit[5].unwrap(), cs(&replacement)));
            out.push((FAMILY.to_string(), edit(source, &edits)));
            if out.len() >= LIMIT {
                return dedup(out);
            }
        }
    }
    dedup(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "element_read_stage.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}
