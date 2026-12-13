//! stepped_counter_addend_split.py: a counter's step and shift done in its own temporary, with the other operand of
//! the sum loaded before them.
//!
//! `variants(source, name)` mirrors the Python module over `&[char]` code-point slices. Returns `None` (`"ni"`) when
//! wire arguments are missing/`"none"`, or when `int(offset, 0)` raises `ValueError` (leading-zero nonzero decimal) or
//! overflows `u128`.
use super::csource::{rfind_char, strip};
use super::integer_repair_support::{edit, view, View};
use super::pattern_repairs::{digit_value, finditer, group, lstrip, re, re_m, slice, slice_from, span};
use super::{cs, escape, rx};
use crate::pyre::{Regex, DOTALL};
use crate::scan::py_isspace;
use std::sync::OnceLock;

type Text = Vec<char>;

const FAMILY: &str = "stepped_counter_addend_split";
const LIMIT: usize = 3;
const WIDE: &str = r"(?:s32|u32|int|unsigned\s+int|long)";
const INTEGER: &str = r"(?:s32|u32|int|unsigned\s+int|long|s16|u16|short|s8|u8|char)";

fn statement_rx() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"([^;{}]+);"))
}

fn keyword_rx() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        re(r"\b(?:if|else|for|while|do|switch|case|default|goto|return|break|continue)\b|(?<![?\w])\w+\s*:(?!:)")
    })
}

fn load_rx() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        re(&format!(
            r"\*\(*({INTEGER}|f32|float)\*\)\(*(?:\((?:char|u8|s8)\*\))?\(?([A-Za-z_]\w*)\)?\)?\+(0x[0-9A-Fa-f]+|\d+)\)+\Z"
        ))
    })
}

fn member_rx() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"([A-Za-z_]\w*)(->|\.)([A-Za-z_]\w*)\Z"))
}

fn plain_num_rx() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"(?:\d+|0x[0-9A-Fa-f]+)\Z"))
}

fn plain_ident_rx() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"[A-Za-z_]\w*\Z"))
}

fn shift_sum_rx() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"([A-Za-z_]\w*)>>(\d+|0x[0-9A-Fa-f]+)\Z"))
}

fn union_rx() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\bunion\b"))
}

fn read_rx() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| rx(&[&cs(r"\s*([A-Za-z_]\w*)\s*=\s*(.+?)\s*\+\s*1\s*\Z")], DOTALL))
}

fn written_rx() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| rx(&[&cs(r"\s*([A-Za-z_]\w*)\s*=\s*(.+?)\s*\Z")], DOTALL))
}

fn volatile_rx() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\bvolatile\b"))
}

fn has_op_rx() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"=|\+\+|--|\("))
}

fn decl_start_rx() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        re(&format!(
            r"\s*(?:const\s+)?(?:{INTEGER}|f32|void|struct\s+\w+)\b[\s*]+\w"
        ))
    })
}

fn size_of_kind(kind: &[char]) -> Option<u128> {
    let s: String = kind.iter().collect();
    match s.as_str() {
        "s8" | "u8" | "char" => Some(1),
        "s16" | "u16" | "short" => Some(2),
        "s32" | "u32" | "int" | "long" => Some(4),
        _ => None,
    }
}

fn parse_int0(chars: &[char]) -> Option<u128> {
    if chars.len() >= 2 && chars[0] == '0' && chars[1] == 'x' {
        let mut val: u128 = 0;
        for &c in &chars[2..] {
            let d = c.to_digit(16)? as u128;
            val = val.checked_mul(16)?.checked_add(d)?;
        }
        return Some(val);
    }
    if chars.len() > 1
        && digit_value(chars[0]) == Some(0)
        && chars.iter().any(|&c| digit_value(c) != Some(0))
    {
        return None;
    }
    let mut val: u128 = 0;
    for &c in chars {
        let d = digit_value(c)? as u128;
        val = val.checked_mul(10)?.checked_add(d)?;
    }
    Some(val)
}

fn bare(text: &[char]) -> Text {
    let mut t = strip(text).to_vec();
    while t.first() == Some(&'(') && t.last() == Some(&')') {
        let mut depth = 0i64;
        let mut broke = false;
        for (at, &ch) in t.iter().enumerate() {
            depth += (ch == '(') as i64 - (ch == ')') as i64;
            if depth == 0 && at < t.len() - 1 {
                broke = true;
                break;
            }
        }
        if broke {
            return t;
        }
        t = strip(&t[1..t.len() - 1]).to_vec();
    }
    t
}

fn squeeze(text: &[char]) -> Text {
    bare(text)
        .into_iter()
        .filter(|&c| !py_isspace(c))
        .collect()
}

fn load(text: &[char]) -> Result<Option<(Text, u128, Option<u128>, Text)>, ()> {
    let sq = squeeze(text);
    let l_re = load_rx();
    let Some(found) = l_re.match_at(&sq, 0) else {
        return Ok(None);
    };
    let kind = group(&sq, &found, 1).to_vec();
    let base = group(&sq, &found, 2).to_vec();
    let offset = group(&sq, &found, 3);
    let off_val = parse_int0(offset).ok_or(())?;
    let sz = size_of_kind(&kind);
    Ok(Some((base, off_val, sz, kind)))
}

fn member(text: &[char]) -> Option<(Text, Text, Text)> {
    let sq = squeeze(text);
    let m_re = member_rx();
    let found = m_re.match_at(&sq, 0)?;
    Some((
        group(&sq, &found, 1).to_vec(),
        group(&sq, &found, 2).to_vec(),
        group(&sq, &found, 3).to_vec(),
    ))
}

fn apart(addend: &[char], place: &[char], source: &[char], body: &[char]) -> Result<bool, ()> {
    let plain = squeeze(addend);
    if plain_num_rx().match_at(&plain, 0).is_some() {
        return Ok(true);
    }
    if plain_ident_rx().match_at(&plain, 0).is_some() {
        let esc_p: String = escape(&plain).into_iter().collect();
        return Ok(
            re(&format!(r"\b{INTEGER}\s+{esc_p}\s*[;,)=]"))
                .search(source, 0)
                .is_some()
                && re(&format!(r"(?&)\s*{esc_p}\b")).search(body, 0).is_none(),
        );
    }
    let first = load(addend)?;
    let second = load(place)?;
    if let (Some((b1, o1, s1, k1)), Some((b2, o2, s2, _))) = (first, second) {
        if k1 == cs("f32") || k1 == cs("float") || b1 != b2 {
            return Ok(false);
        }
        let (Some(sz1), Some(sz2)) = (s1, s2) else {
            return Ok(false);
        };
        let end1 = o1.checked_add(sz1).ok_or(())?;
        let end2 = o2.checked_add(sz2).ok_or(())?;
        return Ok(end1 <= o2 || end2 <= o1);
    }
    if let (Some(m1), Some(m2)) = (member(addend), member(place)) {
        if m1.0 == m2.0 && m1.1 == m2.1 && m1.2 != m2.2 {
            let esc_f: String = escape(&m1.2).into_iter().collect();
            return Ok(
                re(&format!(r"\b{INTEGER}\s+{esc_f}\s*;"))
                    .search(source, 0)
                    .is_some()
                    && union_rx().search(source, 0).is_none(),
            );
        }
    }
    Ok(false)
}

fn sum(text: &[char]) -> Vec<(Text, Text, Text)> {
    let mut out = vec![];
    let mut depth = 0i64;
    let s_re = shift_sum_rx();
    for (at, &ch) in text.iter().enumerate() {
        depth += (ch == '(' || ch == '[') as i64 - (ch == ')' || ch == ']') as i64;
        if ch == '+'
            && depth == 0
            && text.get(at + 1).map_or(false, |&c| c != '+' && c != '=')
            && (at == 0 || text[at - 1] != '+')
        {
            for (addend, shifted) in [
                (slice(text, 0, at), slice_from(text, at + 1)),
                (slice_from(text, at + 1), slice(text, 0, at)),
            ] {
                let sq = squeeze(shifted);
                if let Some(found) = s_re.match_at(&sq, 0) {
                    out.push((
                        strip(addend).to_vec(),
                        group(&sq, &found, 1).to_vec(),
                        group(&sq, &found, 2).to_vec(),
                    ));
                }
            }
        }
    }
    out
}

fn dead_after(text: &[char], name: &[char]) -> bool {
    let esc_n: String = escape(name).into_iter().collect();
    let Some(found) = re(&format!(r"\b{esc_n}\b")).search(text, 0) else {
        return true;
    };
    let f_start = found[0].unwrap();
    re(&format!(r"{esc_n}\s*=(?!=)"))
        .match_at(slice_from(text, f_start), 0)
        .is_some()
        && re(r"[{}]|\bgoto\b")
            .search(&text[..f_start], 0)
            .is_none()
}

struct Site {
    before: Option<((usize, usize), (usize, usize))>,
    step_start: usize,
    step_g1: (usize, usize),
    store_g1: (usize, usize),
    total_end: usize,
    counter: Text,
    result: Text,
    addend: Text,
    amount: Text,
}

fn sites(source: &[char], part: &View) -> Result<Vec<Site>, ()> {
    let clean = &part.clean;
    let lo = part.opening + 1;
    let hi = part.end - 1;
    let body = slice(clean, lo, hi);
    let rows = finditer(statement_rx(), clean, lo, hi);
    let mut out = vec![];
    let r_re = read_rx();
    let w_re = written_rx();

    for index in 0..rows.len().saturating_sub(2) {
        let step = &rows[index];
        let store = &rows[index + 1];
        let total = &rows[index + 2];
        let step_end = step[1].unwrap();
        let store_start = store[0].unwrap();
        let store_end = store[1].unwrap();
        let total_start = total[0].unwrap();
        let total_end = total[1].unwrap();
        if !strip(slice(clean, step_end, store_start)).is_empty()
            || !strip(slice(clean, store_end, total_start)).is_empty()
        {
            continue;
        }
        let step_g1_span = span(step, 1);
        let step_g1 = slice(clean, step_g1_span.0, step_g1_span.1);
        let Some(read) = r_re.match_at(step_g1, 0) else {
            continue;
        };
        let counter = group(step_g1, &read, 1).to_vec();
        let place = group(step_g1, &read, 2);
        let esc_c: String = escape(&counter).into_iter().collect();

        let store_g1_span = span(store, 1);
        let store_g1 = slice(clean, store_g1_span.0, store_g1_span.1);
        let kept_re = rx(&[&cs(&format!(r"\s*(.+?)\s*=\s*{esc_c}\s*\Z"))], DOTALL);
        let Some(kept) = kept_re.match_at(store_g1, 0) else {
            continue;
        };
        if squeeze(group(store_g1, &kept, 1)) != squeeze(place)
            || re(&format!(r"\b{esc_c}\b")).search(place, 0).is_some()
        {
            continue;
        }

        let total_g1_span = span(total, 1);
        let total_g1 = slice(clean, total_g1_span.0, total_g1_span.1);
        let Some(written) = w_re.match_at(total_g1, 0) else {
            continue;
        };
        let result = group(total_g1, &written, 1).to_vec();
        if result == counter {
            continue;
        }
        let esc_r: String = escape(&result).into_iter().collect();

        if re_m(&format!(r"^[ \t]*{WIDE}\s+{esc_c}\s*;"))
            .search(body, 0)
            .is_none()
            || re_m(&format!(r"^[ \t]*{INTEGER}\s+{esc_r}\s*;"))
                .search(body, 0)
                .is_none()
            || re(&format!(r"(?&)\s*(?:{esc_c}|{esc_r})\b"))
                .search(body, 0)
                .is_some()
            || re(&format!(r"\b{esc_r}\b")).search(place, 0).is_some()
            || !dead_after(slice(clean, total_end, hi), &counter)
        {
            continue;
        }

        let bad_addend = re(&format!(r"\b(?:{esc_c}|{esc_r})\b|\+\+|--"));
        for (addend, shifted, amount) in sum(group(total_g1, &written, 2)) {
            if shifted == counter
                && bad_addend.search(&addend, 0).is_none()
                && apart(&addend, place, source, body)?
            {
                let before = if index > 0 {
                    Some(((rows[index - 1][0].unwrap(), rows[index - 1][1].unwrap()), span(&rows[index - 1], 1)))
                } else {
                    None
                };
                out.push(Site {
                    before,
                    step_start: step[0].unwrap(),
                    step_g1: step_g1_span,
                    store_g1: store_g1_span,
                    total_end,
                    counter,
                    result,
                    addend,
                    amount,
                });
                break;
            }
        }
    }
    Ok(out)
}

pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else {
        return Some(vec![]);
    };
    if volatile_rx()
        .search(slice(&part.clean, part.opening, part.end), 0)
        .is_some()
    {
        return Some(vec![]);
    }
    let mut all_sites = sites(source, &part).ok()?;
    all_sites.truncate(LIMIT);

    let kw_re = keyword_rx();
    let op_re = has_op_rx();
    let decl_re = decl_start_rx();
    let mut out: Vec<(String, Text)> = vec![];

    for site in all_sites {
        let store_raw = slice(source, site.store_g1.0, site.store_g1.1);
        let eq_pos = rfind_char(store_raw, '=', store_raw.len());
        let place = if eq_pos >= 0 {
            strip(&store_raw[..eq_pos as usize])
        } else {
            strip(store_raw)
        };
        let step_g1 = slice(&part.clean, site.step_g1.0, site.step_g1.1);
        let start = site.step_g1.0 + (step_g1.len() - lstrip(step_g1).len());
        let line_start = (rfind_char(source, '\n', start) + 1) as usize;
        let indent_slice = slice(source, line_start, start);
        let indent = if strip(indent_slice).is_empty() {
            indent_slice.to_vec()
        } else {
            cs("  ")
        };
        let loaded = bare(&site.addend);
        let mut previous: Option<((usize, usize), (usize, usize))> = None;
        if let Some((bef_full, bef_g1_span)) = site.before {
            let bef_g1 = slice(&part.clean, bef_g1_span.0, bef_g1_span.1);
            if strip(slice(&part.clean, bef_full.1, site.step_start)).is_empty()
                && kw_re.search(bef_g1, 0).is_none()
                && op_re.search(bef_g1, 0).is_some()
                && decl_re.match_at(bef_g1, 0).is_none()
            {
                previous = Some((bef_full, bef_g1_span));
            }
        }

        let mut read = site.counter.clone();
        read.extend(cs(" = "));
        read.extend_from_slice(place);
        read.push(';');

        let mut heads: Vec<(usize, Text)> = vec![];
        if let Some((bef_full, bef_g1_span)) = previous {
            let bef_g1 = slice(&part.clean, bef_g1_span.0, bef_g1_span.1);
            let at = bef_g1_span.0 + (bef_g1.len() - lstrip(bef_g1).len());
            let kept = slice(source, at, bef_full.1);
            let mut h1 = cs("do { ");
            h1.extend_from_slice(kept);
            h1.push(' ');
            h1.extend_from_slice(&read);
            h1.extend(cs(" } while (0);"));
            let mut h2 = kept.to_vec();
            h2.push('\n');
            h2.extend_from_slice(&indent);
            h2.extend_from_slice(&read);
            let mut h3 = cs("do { ");
            h3.extend_from_slice(&read);
            h3.extend(cs(" } while (0);"));
            heads.push((at, h1));
            heads.push((at, h2));
            heads.push((start, h3));
        } else {
            heads.push((start, read));
        }

        let mut steps = site.counter.clone();
        steps.extend(cs("++; "));
        steps.extend_from_slice(place);
        steps.extend(cs(" = "));
        steps.extend_from_slice(&site.counter);
        steps.extend(cs("; "));
        steps.extend_from_slice(&site.counter);
        steps.extend(cs(" >>= "));
        steps.extend_from_slice(&site.amount);
        steps.push(';');

        let mut res_load = site.result.clone();
        res_load.extend(cs(" = "));
        res_load.extend_from_slice(&loaded);
        res_load.push(';');

        let mut res_add = site.result.clone();
        res_add.extend(cs(" += "));
        res_add.extend_from_slice(&site.counter);
        res_add.push(';');

        for depth in [3usize, 1, 0] {
            let mut inner = steps.clone();
            for _ in 0..depth {
                let mut wrapped = cs("do { ");
                wrapped.extend(inner);
                wrapped.extend(cs(" } while (0);"));
                inner = wrapped;
            }
            for (at, head) in &heads {
                let mut joined = head.clone();
                for line in [&res_load, &inner, &res_add] {
                    joined.push('\n');
                    joined.extend_from_slice(&indent);
                    joined.extend_from_slice(line);
                }
                let child = edit(source, &[(*at, site.total_end, joined)]);
                if !out.iter().any(|(_, existing)| existing == &child) {
                    out.push((FAMILY.to_string(), child));
                }
            }
        }
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stepped_counter_addend_split.variants" => {
            if a.len() < 2 || a[0] == "none" || a[1] == "none" {
                return Some("ni".to_string());
            }
            Some(match variants(&text(a[0]), &text(a[1])) {
                None => "ni".to_string(),
                Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            })
        }
        _ => None,
    }
}
