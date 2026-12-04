//! prelude_pointer_inline_repairs.py: the locals m2c names for a function's first loads, written where they are used
//! (`variants(source, name)`). `ni` only where Python's `re.sub` would read a backslash in an expression as a template escape.
use super::csource::{blank, find};
use super::local_inline_repairs::plain;
use super::pattern_repairs::{close, finditer, find_text, group, re, re_m, slice, slice_from};
use super::wave21a_util::*;
use super::wave3_m_util::{fullmatch, strip, sub};
use super::cs;

const FAMILY: &str = "prelude_pointer_inline";
const IDENT: &str = r"[A-Za-z_]\w*";
const LIMIT: usize = 6;

fn statements(clean: &[char], start: usize, end: usize) -> Vec<(usize, usize)> {
    let (mut depth, mut begin, mut out) = (0i64, start, vec![]);
    for at in start..end.min(clean.len()) {
        match clean[at] {
            '(' | '{' | '[' => depth += 1,
            ')' | '}' | ']' => {
                depth -= 1;
                if depth < 0 {
                    return out;
                }
            }
            ';' if depth == 0 => {
                out.push((begin, at + 1));
                begin = at + 1;
            }
            _ => {}
        }
    }
    out
}

fn mention(name: &[char]) -> crate::pyre::Regex {
    re(&format!(r"(?<![\w.>]){}\b", esc(name)))
}

fn paren(t: &[char]) -> Text {
    let mut w = cs("(");
    w.extend_from_slice(t);
    w.push(')');
    w
}

type Prelude = (usize, usize, Text, usize, usize);

fn inline(text: &[char], prelude: &[Prelude], chosen: &[&Prelude]) -> Result<Text, Bail> {
    let mut replaced: Vec<(Text, Text)> = vec![];
    let mut drop: Vec<(usize, usize)> = vec![];
    let mut pieces: Vec<(usize, usize, Text)> = vec![];
    for (begin, stop, local, rhs_at, rhs_end) in prelude {
        let mut expr = strip(slice(text, *rhs_at, *rhs_end)).to_vec();
        for (other, tup) in &replaced {
            if tup.contains(&'\\') {
                return Err(Bail);
            }
            expr = sub(&mention(other), &paren(tup), &expr, 0);
        }
        if chosen.iter().any(|c| &c.2 == local) {
            match replaced.iter_mut().find(|(o, _)| o == local) {
                Some(slot) => slot.1 = expr.clone(),
                None => replaced.push((local.clone(), expr.clone())),
            }
            drop.push((*begin, *stop));
        }
        pieces.push((*begin, *stop, local.clone()));
    }
    let (mut out, mut last): (Text, usize) = (vec![], 0);
    for (begin, stop, local) in &pieces {
        if drop.contains(&(*begin, *stop)) {
            out.extend_from_slice(slice(text, last, *begin));
            last = *stop;
            if text.get(last) == Some(&'\n') {
                last += 1;
            }
            continue;
        }
        let mut statement = slice(text, *begin, *stop).to_vec();
        for (other, tup) in &replaced {
            if other == local {
                continue;
            }
            if tup.contains(&'\\') {
                return Err(Bail);
            }
            statement = sub(&mention(other), &paren(tup), &statement, 0);
        }
        out.extend_from_slice(slice(text, last, *begin));
        out.extend(statement);
        last = *stop;
    }
    out.extend_from_slice(slice_from(text, last));
    Ok(out)
}

pub fn variants(source: &[char], name: &[char]) -> Result<Vec<(&'static str, Text)>, Bail> {
    let Some(sp) = find(source, name) else { return Ok(vec![]) };
    let text = &source[sp.0..sp.1];
    let clean = blank(text);
    let Some(sig_end) = clean.iter().position(|&c| c == '{') else { return Ok(vec![]) };
    let Some(close_at) = close(&clean, sig_end, '{', '}') else { return Ok(vec![]) };
    if close_at == 0 {
        return Ok(vec![]);
    }
    let mut prelude: Vec<Prelude> = vec![];
    let decl = re_m(&format!(r"^[ \t]*(?:register\s+)?[A-Za-z_][\w \t*]*?[ \t*]({IDENT})[ \t]*;"));
    let head = &clean[..close_at];
    let declared: Vec<Text> = finditer(&decl, head, 0, head.len()).iter().map(|m| group(head, m, 1).to_vec()).collect();
    let mut end_of_prelude = sig_end + 1;
    let control = re(r"(?:return|goto|break|continue|case|default)\b");
    let simple = cs(&format!(r"({IDENT})\s*=(?!=)\s*([^;{{}}]*);"));
    for (begin, stop) in statements(&clean, sig_end + 1, close_at) {
        let statement = strip(&clean[begin..stop]).to_vec();
        if re(r"[=()]").search(&statement, 0).is_none() && control.match_at(&statement, 0).is_none() {
            end_of_prelude = stop;
            continue;
        }
        let Some(hit) = fullmatch(&[&simple], 0, &statement) else { break };
        let local = group(&statement, &hit, 1).to_vec();
        if !declared.contains(&local) || !plain(group(&statement, &hit, 2)) {
            break;
        }
        let at = begin + find_text(&clean[begin..stop], &local, 0).unwrap();
        let rhs_at = find_text(&clean, &['='], at).unwrap() + 1;
        prelude.push((begin, stop, local, rhs_at, stop - 1));
        end_of_prelude = stop;
    }
    if prelude.is_empty() {
        return Ok(vec![]);
    }
    let rest = &clean[end_of_prelude.min(close_at)..close_at];
    let mut names: Vec<&Text> = prelude.iter().map(|p| &p.2).collect();
    let all_names = names.clone();
    let mut distinct = names.clone();
    distinct.sort();
    distinct.dedup();
    if distinct.len() != names.len() {
        names = all_names.iter().copied().filter(|n| all_names.iter().filter(|m| m == &n).count() == 1).collect();
    }
    let write = re(r"\s*=(?!=)");
    let dead_after = |local: &Text| -> bool {
        let mut seen_write = false;
        for m in finditer(&mention(local), rest, 0, rest.len()) {
            if write.match_at(slice_from(rest, m[1].unwrap()), 0).is_some() {
                seen_write = true;
            } else if !seen_write {
                return false;
            }
        }
        true
    };
    let candidates: Vec<&Prelude> = prelude.iter().filter(|p| names.contains(&&p.2) && dead_after(&p.2)).collect();
    if candidates.is_empty() {
        return Ok(vec![]);
    }
    let used_by = |p: &Prelude| -> usize {
        let later = slice(&clean, p.1, end_of_prelude);
        finditer(&mention(&p.2), later, 0, later.len()).len()
    };
    let wrap = |mid: Text| -> Text {
        let mut t = source[..sp.0].to_vec();
        t.extend(mid);
        t.extend_from_slice(&source[sp.1..]);
        t
    };
    let mut result: Vec<Text> = vec![];
    for tup in &candidates {
        if used_by(tup) >= 2 {
            result.push(wrap(inline(text, &prelude, &[tup])?));
        }
    }
    let everything: Vec<&Prelude> = candidates.iter().copied().filter(|t| used_by(t) >= 1).collect();
    if everything.len() > 1 {
        result.push(wrap(inline(text, &prelude, &everything)?));
    }
    let mut unique: Vec<Text> = vec![];
    for fixed in result {
        if fixed != source && !unique.contains(&fixed) {
            unique.push(fixed);
        }
    }
    unique.truncate(LIMIT);
    Ok(unique.into_iter().map(|t| (FAMILY, t)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::text;
    match name {
        "prelude_pointer_inline_repairs.variants" => Some(variants(&text(a[0]), &text(a[1])).map_or("ni".to_string(), |r| encode(&r))),
        _ => None,
    }
}
