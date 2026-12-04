//! compare_before_step.py: a loaded value stepped in place, with the test on the stepped value taken into a flag first.
//!
//! `variants` returns `None` (`"ni"`) when `int(k.rstrip('uU'), 0)` raises `ValueError` on a decimal literal with a
//! leading zero (e.g. `010`, `08`).
use super::c_scan::normal;
use super::csource::{find_char, rfind_char, strip};
use super::integer_repair_support::{address_taken, edit, locals_for, view, Decl, View};
use super::pattern_repairs::{close, digit_value, finditer, group, lstrip, re, rstrip, Edit};
use super::wave10_p_util::gspan;
use super::wave3_m_util::rfind_ch;
use super::{cs, escape, rx};
use crate::pyre::Regex;
use std::collections::BTreeSet;
use std::sync::OnceLock;

type Text = Vec<char>;
const FAMILY: &str = "compare_before_step";
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|\d+)[uU]?";
const COMPARE: &str = r"(?:<=|>=|==|!=|<(?![<=])|>(?![>=]))";
const LIMIT: usize = 2;

fn re_narrow() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"(?:(?:(?:un)?signed\s+)?(?:char|short)|[su](?:8|16))\Z"))
}

fn re_word() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"(?:int|signed\s+int|unsigned\s+int|[su]32)\Z"))
}

fn re_if() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\bif\s*\("))
}

fn re_bad_stmt_start() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"(?:else|case|default)\b"))
}

fn re_ret_end() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\breturn$"))
}

fn re_compare() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(COMPARE))
}

fn re_bad_between() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\b(?:for|while|do|switch|goto)\b"))
}

fn in_if(clean: &[char], opening: usize, at: usize) -> bool {
    for hit in finditer(re_if(), clean, opening, at) {
        let paren = hit[1].unwrap() - 1;
        if let Some(stop) = close(clean, paren, '(', ')') {
            if stop > 0 && stop > at {
                return true;
            }
        }
    }
    false
}

fn statement_start(clean: &[char], opening: usize, at: usize) -> Option<usize> {
    let mut best: isize = -1;
    for ch in [';', '{', '}'] {
        if let Some(pos) = rfind_ch(clean, ch, opening, at) {
            best = best.max(pos as isize);
        }
    }
    let start = (best + 1) as usize;
    let trimmed = start + (clean[start..].len() - lstrip(&clean[start..]).len());
    if re_bad_stmt_start().match_at(clean, trimmed).is_some() {
        None
    } else {
        Some(trimmed)
    }
}

fn check_int0_is_one(k: &[char]) -> Result<bool, ()> {
    let mut s = k;
    while matches!(s.last(), Some('u' | 'U')) {
        s = &s[..s.len() - 1];
    }
    if s.len() >= 2 && s[0] == '0' && (s[1] == 'x' || s[1] == 'X') {
        let digits = &s[2..];
        let is_one = !digits.is_empty()
            && digits[..digits.len() - 1].iter().all(|&c| c == '0')
            && digits[digits.len() - 1] == '1';
        return Ok(is_one);
    }
    if s.len() > 1
        && digit_value(s[0]) == Some(0)
        && s.iter().any(|&c| digit_value(c) != Some(0))
    {
        return Err(());
    }
    let is_one = !s.is_empty()
        && s[..s.len() - 1].iter().all(|&c| digit_value(c) == Some(0))
        && digit_value(s[s.len() - 1]) == Some(1);
    Ok(is_one)
}

fn offer(source: &[char], part: &View, decl: &Decl) -> Result<Option<Text>, ()> {
    let clean = &part.clean;
    let local = decl.name(part);
    let kind = normal(decl.type_(part));
    let narrow = re_narrow().match_at(&kind, 0).is_some();
    if !(narrow || re_word().match_at(&kind, 0).is_some()) || address_taken(part.body(), local) {
        return Ok(None);
    }

    let esc_local = escape(local);
    let hits: Vec<usize> = rx(&[&cs(r"(?<![\w.>])\b"), &esc_local, &cs(r"\b")], 0)
        .find_all(&clean[part.opening..part.end])
        .into_iter()
        .map(|m| part.opening + m[0].unwrap())
        .collect();
    if hits.len() < 4 {
        return Ok(None);
    }
    let declared = hits[0];
    let assigned = hits[1];
    let uses = &hits[2..];

    let assign_re = rx(
        &[&esc_local, &cs(r"\s*=(?!=)\s*(?P<value>[^;{}]+);")],
        0,
    );
    let Some(assignment) = assign_re.match_at(clean, assigned) else {
        return Ok(None);
    };
    if !matches!(rstrip(&clean[..assigned]).last(), Some(';' | '{' | '}'))
        || uses.iter().any(|&at| at < assignment[1].unwrap())
    {
        return Ok(None);
    }

    let pattern = rx(
        &[
            &esc_local,
            &cs(r"\s*(?P<op>[-+])\s*(?P<k>"),
            &cs(NUMBER),
            &cs(r")(?![\w.])"),
        ],
        0,
    );
    let mut spans: Vec<(usize, usize)> = vec![];
    let mut found: BTreeSet<(Text, Text)> = BTreeSet::new();
    for &at in uses {
        let Some(hit) = pattern.match_at(clean, at) else {
            return Ok(None);
        };
        let before = rstrip(&clean[..at]);
        let after = lstrip(&clean[hit[1].unwrap()..]);
        if !(matches!(
            before.last(),
            Some('(' | ',' | '=' | ';' | '{' | '[' | '?' | ':')
        ) || re_ret_end().search(before, 0).is_some())
        {
            return Ok(None);
        }
        if !(matches!(after.first(), Some(')' | ';' | ',' | ']' | '?' | ':'))
            || re_compare().match_at(after, 0).is_some())
        {
            return Ok(None);
        }
        spans.push((at, hit[1].unwrap()));
        let (op_s, op_e) = gspan(&hit, &pattern, "op").unwrap();
        let (k_s, k_e) = gspan(&hit, &pattern, "k").unwrap();
        found.insert((clean[op_s..op_e].to_vec(), clean[k_s..k_e].to_vec()));
    }
    if found.len() != 1 {
        return Ok(None);
    }
    let (op, k) = found.into_iter().next().unwrap();

    let between = &clean[assignment[1].unwrap()..spans.last().unwrap().1];
    if re_bad_between().search(between, 0).is_some() {
        return Ok(None);
    }
    let mut depth = 0i64;
    for &ch in between {
        depth += (ch == '{') as i64 - (ch == '}') as i64;
        if depth < 0 {
            return Ok(None);
        }
    }

    let mut expr = esc_local.clone();
    expr.extend_from_slice(&cs(r"\s*"));
    expr.extend_from_slice(&escape(&op));
    expr.extend_from_slice(&cs(r"\s*"));
    expr.extend_from_slice(&k);
    let test = rx(
        &[
            &cs(r"(?:\(\s*"),
            &expr,
            &cs(r"\s*\)|(?<![\w])"),
            &expr,
            &cs(r")\s*"),
            &cs(COMPARE),
            &cs(r"\s*-?"),
            &cs(NUMBER),
            &cs(r"(?![\w.])(?=\s*(?:\)|&&|\|\|))"),
        ],
        0,
    );
    let compare = finditer(&test, clean, assignment[1].unwrap(), part.end)
        .into_iter()
        .find(|hit| {
            let b = rstrip(&clean[..hit[0].unwrap()]);
            (b.ends_with(&['(']) || b.ends_with(&['&', '&']) || b.ends_with(&['|', '|']))
                && in_if(clean, part.opening, hit[0].unwrap())
        });
    let Some(compare) = compare else {
        return Ok(None);
    };
    let cmp_s = compare[0].unwrap();
    let cmp_e = compare[1].unwrap();
    let rest: Vec<(usize, usize)> = spans
        .iter()
        .copied()
        .filter(|&(a, _)| !(cmp_s <= a && a < cmp_e))
        .collect();
    let start = statement_start(clean, part.opening, spans[0].0);
    let opened = match start {
        Some(s) if s > 0 => {
            let sl = &clean[assignment[1].unwrap()..s];
            let o = sl.iter().filter(|&&c| c == '{').count() as isize;
            let c = sl.iter().filter(|&&c| c == '}').count() as isize;
            o - c
        }
        _ => 1,
    };
    let mut flag = local.to_vec();
    flag.extend_from_slice(&cs("_before"));
    if rest.is_empty()
        || start.is_none()
        || opened != 0
        || rx(&[&cs(r"\b"), &escape(&flag), &cs(r"\b")], 0)
            .search(clean, 0)
            .is_some()
    {
        return Ok(None);
    }
    let start = start.unwrap();

    let is_one = check_int0_is_one(&k)?;
    let mut step = local.to_vec();
    if is_one {
        step.extend_from_slice(&op);
        step.extend_from_slice(&op);
        step.push(';');
    } else {
        step.push(' ');
        step.extend_from_slice(&op);
        step.extend_from_slice(&cs("= "));
        step.extend_from_slice(&k);
        step.push(';');
    }

    let line_s = (rfind_char(source, '\n', start) + 1) as usize;
    let raw_indent = &source[line_s..start];
    let indent: Text = if strip(raw_indent).is_empty() {
        raw_indent.to_vec()
    } else {
        cs("    ")
    };
    let taken = &source[cmp_s..cmp_e];
    let mut ins = flag.clone();
    ins.extend_from_slice(&cs(" = "));
    ins.extend_from_slice(taken);
    ins.extend_from_slice(&cs(";\n"));
    ins.extend_from_slice(&indent);
    ins.extend_from_slice(&step);
    ins.push('\n');
    ins.extend_from_slice(&indent);

    let mut changes: Vec<Edit> = vec![(start, start, ins), (cmp_s, cmp_e, flag.clone())];
    for (a, b) in rest {
        changes.push((a, b, local.to_vec()));
    }

    let mut begin_pos: isize = -1;
    for ch in [';', '{', '}'] {
        if let Some(p) = rfind_ch(clean, ch, part.opening, declared) {
            begin_pos = begin_pos.max(p as isize);
        }
    }
    let begin0 = (begin_pos + 1) as usize;
    let begin = begin0 + (clean[begin0..].len() - lstrip(&clean[begin0..]).len());
    let stop = (find_char(clean, ';', declared) + 1) as usize;

    if narrow {
        let mut decl_repl = cs("int ");
        decl_repl.extend_from_slice(local);
        decl_repl.extend_from_slice(&cs(";\n    int "));
        decl_repl.extend_from_slice(&flag);
        decl_repl.push(';');
        changes.push((begin, stop, decl_repl));
        let (vs, ve) = gspan(&assignment, &assign_re, "value").unwrap();
        let mut val_repl = cs("(");
        val_repl.extend_from_slice(&kind);
        val_repl.extend_from_slice(&cs(") ("));
        val_repl.extend_from_slice(&source[vs..ve]);
        val_repl.push(')');
        changes.push((vs, ve, val_repl));
    } else {
        let mut flag_decl = cs("\n    int ");
        flag_decl.extend_from_slice(&flag);
        flag_decl.push(';');
        changes.push((stop, stop, flag_decl));
    }

    let _ = group;
    Ok(Some(edit(source, &changes)))
}

pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else {
        return Some(vec![]);
    };
    let mut out = vec![];
    for decl in locals_for(&part) {
        if let Some(child) = offer(source, &part, &decl).ok()? {
            out.push((FAMILY.to_string(), child));
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    Some(out)
}

fn is_valid_wire_str(s: &str) -> bool {
    if super::fmt::s(&[]) == "u:" {
        return s.starts_with("u:");
    }
    if s == "-" || s.starts_with("u:") {
        return true;
    }
    if s == "none" || s.starts_with('[') || s.starts_with('(') {
        return false;
    }
    s.split('.')
        .all(|h| !h.is_empty() && u32::from_str_radix(h, 16).ok().and_then(char::from_u32).is_some())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "compare_before_step.variants" => {
            if a.len() < 2 || !is_valid_wire_str(a[0]) || !is_valid_wire_str(a[1]) {
                return Some("ni".to_string());
            }
            let Some(res) = variants(&text(a[0]), &text(a[1])) else {
                return Some("ni".to_string());
            };
            Some(list(&res, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
