//! bias_advance_in_place.py: advance a word local read as `v + K` in place, and optionally move an earlier read past it.
use super::cs;
use super::csource::{find_char, rfind_char, sl, strip};
use super::integer_repair_support::{edit, view, IDENT, NUMBER};
use super::pattern_repairs::{finditer, lstrip, re, slice, Edit};
use super::wave10_p_util::gn;
use super::wave3_m_util::{find_ch, rfind_ch};
use crate::pyre::Regex;
use std::sync::OnceLock;

type Text = Vec<char>;
const FAMILY: &str = "bias_advance_in_place";
const PAST_USE: &str = "bias_advance_past_use";
const LIMIT: usize = 8;

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn esc(t: &[char]) -> String {
    super::escape(t).iter().collect()
}

fn word_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        re(r"\b(?:u32|s32|int|unsigned(?:\s+int)?|long|unsigned\s+long)\s+(?P<name>[A-Za-z_]\w*)\s*;")
    })
}
fn before_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"(?:[(,={]|(?<!\+)\+|\breturn)\s*$"))
}
fn after_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\s*[),;+\-]"))
}
fn keyword_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\s*(?:if|else|for|while|do|switch|case|default|return|goto|break|continue)\b"))
}
fn body_bad_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\b(?:goto|asm|__asm__|volatile)\b"))
}
fn brace_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"[{}]"))
}
fn write_after_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\s*(?:[+\-*/%&|^]|<<|>>)?=(?!=)|\s*(?:\+\+|--)"))
}
fn write_before_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"(?:\+\+|--)\s*$"))
}
fn value_bad_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"->|\.\w|\[|\*\s*\(|\w\s*\("))
}
fn value_ident_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(&format!(r"(?<!\w){IDENT}")))
}
fn following_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(&format!(r"\s*(?={IDENT})")))
}

fn block(clean: &[char], opening: usize, end: usize, at: usize) -> Option<(usize, usize)> {
    let mut stack = vec![];
    for brace in finditer(brace_re(), clean, opening, end) {
        let pos = brace[0].unwrap();
        if clean[pos] == '{' {
            stack.push(pos);
            continue;
        }
        let start = stack.pop()?;
        if start < at && at < pos {
            return Some((start + 1, pos));
        }
    }
    None
}

fn statement(clean: &[char], low: usize, at: usize) -> Option<(usize, usize)> {
    let before = [';', '{', '}']
        .iter()
        .map(|&mark| rfind_ch(clean, mark, low, at).map_or(-1isize, |p| p as isize))
        .max()
        .unwrap();
    let mut start = (before + 1).max(low as isize) as usize;
    let stop_raw = find_char(clean, ';', at);
    if stop_raw < 0 {
        return None;
    }
    let stop = stop_raw as usize;
    let text = sl(clean, start, stop);
    start += text.len() - lstrip(text).len();
    let text = sl(clean, start, stop);
    if text.contains(&'{')
        || text.contains(&'}')
        || keyword_re().match_at(text, 0).is_some()
        || text.iter().filter(|&&c| c == '(').count() != text.iter().filter(|&&c| c == ')').count()
    {
        return None;
    }
    Some((start, stop + 1))
}

fn own_line(source: &[char], start: usize, stop: usize) -> Option<(usize, usize, Text)> {
    let line = (rfind_char(source, '\n', start) + 1) as usize;
    let newline = find_ch(source, '\n', stop, source.len())?;
    if !strip(&source[line..start]).is_empty() || !strip(&source[stop..newline]).is_empty() {
        return None;
    }
    Some((line, newline + 1, source[line..start].to_vec()))
}

fn top_level(clean: &[char], block_start: usize, at: usize) -> bool {
    let text = sl(clean, block_start, at);
    text.iter().filter(|&&c| c == '{').count() == text.iter().filter(|&&c| c == '}').count()
}

fn advance(
    source: &[char],
    line_end: usize,
    indent: &[char],
    name: &[char],
    constant: &[char],
    sums: &[(usize, usize)],
    moved: Option<(usize, usize, &[char])>,
) -> Text {
    let mut edits: Vec<Edit> = sums
        .iter()
        .map(|&(s, e)| (s, e, name.to_vec()))
        .collect();
    let step = cs(&format!("{}{} += {};\n", st(indent), st(name), st(constant)));
    if let Some((cut_start, cut_end, text)) = moved {
        let mut combined = text.to_vec();
        combined.extend_from_slice(&step);
        edits.push((cut_start, cut_end, vec![]));
        edits.push((line_end, line_end, combined));
    } else {
        edits.push((line_end, line_end, step));
    }
    edit(source, &edits)
}

fn past_use(
    source: &[char],
    clean: &[char],
    blk: (usize, usize),
    stmt: (usize, usize),
    line: &(usize, usize, Text),
    local: &[char],
    declared: &[(Text, (usize, usize))],
    body: &[char],
) -> Option<(usize, Text, Text)> {
    let stmt_text = slice(clean, stmt.0, stmt.1);
    let dest_re = re(&format!(r"(?P<dest>{IDENT})\s*=(?!=)"));
    let m = dest_re.match_at(stmt_text, 0)?;
    let dest = gn(stmt_text, &m, &dest_re, "dest");
    if dest == local {
        return None;
    }
    let value = &stmt_text[m[1].unwrap()..];
    let esc_dest = esc(&dest);
    if !declared.iter().any(|(nm, _)| nm == &dest)
        && re(&format!(
            r"\b(?:u8|s8|u16|s16|u32|s32|int|short|char)\s+{esc_dest}\b"
        ))
        .search(body, 0)
        .is_none()
    {
        return None;
    }
    if value_bad_re().search(value, 0).is_some()
        || value_ident_re().find_all(value).iter().any(|im| {
            let nm = &value[im[0].unwrap()..im[1].unwrap()];
            re(&format!(r"\b[A-Za-z_]\w*\s+{}\s*[;=,]", esc(nm)))
                .search(body, 0)
                .is_none()
        })
    {
        return None;
    }
    if re(&format!(r"(?<!&)&\s*{esc_dest}\b")).search(body, 0).is_some() {
        return None;
    }
    let following = following_re().match_at(clean, stmt.1)?;
    let nxt = statement(clean, stmt.1, following[1].unwrap())?;
    if nxt.1 > blk.1 {
        return None;
    }
    let nxt_text = slice(clean, nxt.0, nxt.1);
    if re(&format!(r"\b{esc_dest}\b")).search(nxt_text, 0).is_some()
        || re(&format!(r"\b{}\s*\+", esc(local))).search(nxt_text, 0).is_none()
    {
        return None;
    }
    let next_line = own_line(source, nxt.0, nxt.1)?;
    Some((next_line.1, line.2.clone(), source[line.0..line.1].to_vec()))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let opening = part.opening;
    let end = part.end;
    if body_bad_re().search(part.body(), 0).is_some() {
        return vec![];
    }
    let w_re = word_re();
    let mut declared: Vec<(Text, (usize, usize))> = vec![];
    for m in finditer(w_re, clean, opening, end) {
        let nm = gn(clean, &m, w_re, "name");
        let span = (m[0].unwrap(), m[1].unwrap());
        if let Some((_, prev)) = declared.iter_mut().find(|(k, _)| k == &nm) {
            *prev = span;
        } else {
            declared.push((nm, span));
        }
    }
    let b_re = before_re();
    let a_re = after_re();
    let wa_re = write_after_re();
    let wb_re = write_before_re();
    let mut out: Vec<(String, Text)> = vec![];
    for (local, decl_span) in &declared {
        let esc_word = esc(local);
        if re(&format!(r"(?<!&)&\s*{esc_word}\b"))
            .search(part.body(), 0)
            .is_some()
        {
            continue;
        }
        let uses: Vec<(usize, usize)> = finditer(&re(&format!(r"(?<![\w.])(?<!->){esc_word}\b")), clean, 0, end)
            .into_iter()
            .map(|m| (m[0].unwrap(), m[1].unwrap()))
            .filter(|&(ms, _)| ms > opening && !(decl_span.0 <= ms && ms < decl_span.1))
            .collect();
        let writes: Vec<(usize, usize)> = uses
            .iter()
            .copied()
            .filter(|&(us, ue)| {
                wa_re.match_at(clean, ue).is_some() || wb_re.search(&clean[..us], 0).is_some()
            })
            .collect();
        if writes.len() != 1 || uses.is_empty() || uses[0] != writes[0] {
            continue;
        }
        let Some(blk) = block(clean, opening, end, writes[0].0) else {
            continue;
        };
        if uses.last().unwrap().1 > blk.1 || !top_level(clean, blk.0, writes[0].0) {
            continue;
        }
        let Some(assigned) = statement(clean, blk.0, writes[0].0) else {
            continue;
        };
        if re(&format!(r"{esc_word}\s*=(?!=)"))
            .match_at(clean, assigned.0)
            .is_none()
        {
            continue;
        }
        let reads = &uses[1..];
        let sum_re = re(&format!(r"{esc_word}\s*\+\s*(?P<constant>{NUMBER})(?![\w.\[])"));
        let mut sums: Vec<(usize, (usize, usize, Text))> = vec![];
        let mut constants: Vec<Text> = vec![];
        for &(us, _) in reads {
            if let Some(m) = sum_re.match_at(clean, us) {
                let me = m[1].unwrap();
                if b_re.search(&clean[..us], opening).is_some() && a_re.match_at(clean, me).is_some() {
                    let c_val = gn(clean, &m, &sum_re, "constant");
                    if !constants.contains(&c_val) {
                        constants.push(c_val.clone());
                    }
                    sums.push((us, (m[0].unwrap(), me, c_val)));
                }
            }
        }
        for constant in constants {
            let mut last = writes[0];
            for &(us, ue) in reads {
                let is_matching_sum = sums
                    .iter()
                    .find(|&&(k, _)| k == us)
                    .is_some_and(|(_, (_, _, c))| c == &constant);
                if !is_matching_sum {
                    last = (us, ue);
                }
            }
            let Some(stmt) = statement(clean, blk.0, last.0) else {
                continue;
            };
            if !top_level(clean, blk.0, stmt.0) {
                continue;
            }
            let later: Vec<(usize, usize)> = reads
                .iter()
                .filter(|&&(us, _)| us >= stmt.1)
                .filter_map(|&(us, _)| sums.iter().find(|&&(k, _)| k == us).map(|(_, (s, e, _))| (*s, *e)))
                .collect();
            let Some(line) = own_line(source, stmt.0, stmt.1) else {
                continue;
            };
            if later.is_empty() {
                continue;
            }
            if later.len() > 1 {
                out.push((
                    FAMILY.to_string(),
                    advance(source, line.1, &line.2, local, &constant, &later, None),
                ));
            }
            if let Some((stop, indent, text)) = past_use(source, clean, blk, stmt, &line, local, &declared, part.body()) {
                let after: Vec<(usize, usize)> = reads
                    .iter()
                    .filter(|&&(us, _)| us >= stop)
                    .filter_map(|&(us, _)| sums.iter().find(|&&(k, _)| k == us).map(|(_, (s, e, _))| (*s, *e)))
                    .collect();
                if !after.is_empty() {
                    out.push((
                        PAST_USE.to_string(),
                        advance(
                            source,
                            stop,
                            &indent,
                            local,
                            &constant,
                            &after,
                            Some((line.0, line.1, &text)),
                        ),
                    ));
                }
            }
        }
    }
    let mut deduped: Vec<(String, Text)> = vec![];
    for item in out {
        if !deduped.contains(&item) {
            deduped.push(item);
            if deduped.len() >= LIMIT {
                break;
            }
        }
    }
    deduped
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "bias_advance_in_place.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
