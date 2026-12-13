//! copy_sink_to_clobber.py: a copy `L = P;` moved down to just before the statement that overwrites `P`. `variants`
//! returns `None` (`ni`: keep the Python) only when `brace_pairs`/`statements` hand back (negative or past-the-end bounds),
//! which a view's own bounds never do.
use super::arm_block_support::{brace_pairs, statements};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{re, re_m, slice, slice_from, Edit};
use super::wave3_m_util::{find_ch, grp, rfind_ch, strip};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "copy_sink_to_clobber";
const LIMIT: usize = 16;

fn writes(text: &[char], variable: &[char]) -> bool {
    let v: String = escape(variable).iter().collect();
    re(&format!(r"(?<![\w.>])(?:\+\+|--)\s*{v}\b|(?<![\w.>]){v}\s*(?:\+\+|--|(?:[-+*/%&|^]|<<|>>)?=(?!=))")).search(text, 0).is_some()
}

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if strip(part.body()).is_empty() {
        return Some(vec![]);
    }
    let clean = &part.clean;
    let body = part.body();
    if re(r"\bgoto\b").search(body, 0).is_some()
        || re_m(r"^[ \t]*(?!case\b|default\b)[A-Za-z_]\w*[ \t]*:(?!:)").search(body, 0).is_some()
    {
        return Some(vec![]);
    }
    let pairs = brace_pairs(clean, part.opening as isize, part.end as isize)?;
    let mut inner: Vec<(usize, usize)> = pairs.unwrap_or_default().into_iter().filter(|p| p.0 != part.opening).collect();
    inner.sort();
    let mut blocks = vec![(part.opening, part.end - 1)];
    blocks.extend(inner);
    let copy_re = re(&format!(r"\A(?:\s*({IDENT})\s*=\s*({IDENT})\s*;\s*)\Z"));
    let mut out: Vec<(Text, Text)> = vec![];
    for (opening, closing) in blocks {
        let spans = statements(clean, opening as isize + 1, closing as isize)?;
        for (index, &(start, end)) in spans.iter().enumerate() {
            let Some(hit) = copy_re.match_at(slice(clean, start, end), 0) else { continue };
            let text0 = slice(clean, start, end);
            let (local, variable) = (grp(text0, &hit, 1).unwrap(), grp(text0, &hit, 2).unwrap());
            if local == variable {
                continue;
            }
            if re(&format!(r"(?&)\s*(?:{}|{})\b", esc(local), esc(variable))).search(body, 0).is_some() {
                continue;
            }
            let assign = re(&format!(r"\s*{}\s*(?:\+\+|--|(?:[-+*/%&|^]|<<|>>)?=(?!=))", esc(variable)));
            let local_re = re(&format!(r"\b{}\b", esc(local)));
            for later in index + 1..spans.len() {
                let text = slice(clean, spans[later].0, spans[later].1);
                if assign.match_at(text, 0).is_some() {
                    if later == index + 1 {
                        break;
                    }
                    let line = rfind_ch(source, '\n', 0, start).map_or(0, |p| p + 1);
                    let stop = find_ch(source, '\n', end, source.len()).map_or(source.len(), |p| p + 1);
                    let whole = strip(slice(source, line, start)).is_empty() && strip(slice(source, end, stop)).is_empty();
                    let removal: Edit = if whole { (line, stop, vec![]) } else { (start, end, vec![]) };
                    let target_line = rfind_ch(source, '\n', 0, spans[later].0).map_or(0, |p| p + 1);
                    let tail = slice_from(source, target_line);
                    let indent: Text = tail.iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect();
                    let mut copy: Text = strip(slice(source, start, end)).to_vec();
                    copy.push('\n');
                    copy.extend(indent);
                    let result = edit(source, &[removal, (spans[later].0, spans[later].0, copy)]);
                    if result != source && !out.iter().any(|(_, r)| *r == result) {
                        out.push((cs(FAMILY), result));
                    }
                    break;
                }
                if local_re.search(text, 0).is_some() || writes(text, variable) {
                    break;
                }
            }
            if out.len() >= LIMIT {
                return Some(out);
            }
        }
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "copy_sink_to_clobber.variants" => Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |v| list(&v, |(f, t)| tuple(&[s(f), s(t)])))),
        _ => None,
    }
}
