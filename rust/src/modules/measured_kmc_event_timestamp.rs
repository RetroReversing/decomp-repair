//! measured_kmc_event_timestamp.py: a target-led event initialization order for KMC-generated MIPS.
use super::csource::{rfind_char, strip};
use super::integer_repair_support::{edit, integer, view, IDENT, NUMBER};
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{close, group, py_int, re, slice};
use super::{cs, escape};
use crate::pyre::Regex;

const FAMILY: &str = "measured_kmc_event_timestamp";

fn target_re() -> Regex {
    re(concat!(
        r"lw \$v0, 8\(\$s0\)\nlw \$v1, 28\(\$s1\)\nlw \$a0, 216\(\$v0\)\n",
        r"addiu \$v0, \$zero, (?P<code>\d+)\nsh \$v0, 8\(\$a2\)\n",
        r"(?:andi \$v0, \$s2, 255\nsw \$v0, 12\(\$a2\)|swc1 \$f20, 12\(\$a2\))\n",
        r"sw \$zero, \(\$a2\)\naddu \$v1, \$v1, \$a0\nsw \$v1, 4\(\$a2\)"
    ))
}

/// `_pattern(order)`.
fn pattern(order: &[&str]) -> Regex {
    let field = |f: &str| -> String {
        match f {
            "type" => format!(r"M2C_FIELD\(@, s16 \*, 8\)\s*=\s*(?P<code>{NUMBER})\s*;"),
            "next" => r"M2C_FIELD\(@, s32 \*, 0\)\s*=\s*0\s*;".to_string(),
            "payload" => format!(
                r"M2C_FIELD\(@, (?P<kind>s32|f32) \*, (?:0x[Cc]|12)\)\s*=\s*(?P<value>\(s32\)\s*\((?P<intarg>{IDENT})\s*&\s*0xFF\)|(?P<floatarg>{IDENT}))\s*;"
            ),
            _ => format!(
                r"M2C_FIELD\(@, s32 \*, 4\)\s*=\s*(?P<expr>\(s32\)\s*\(M2C_FIELD\((?P<clock>{IDENT}), s32 \*, 0x1[Cc]\)\s*\+\s*M2C_FIELD\(M2C_FIELD\((?P<voice>{IDENT}), void \*\*, 8\), s32 \*, 0x[Dd]8\)\))\s*;"
            ),
        }
    };
    let mut event = format!("(?P<event>{IDENT})");
    let mut parts = vec![];
    for f in order {
        parts.push(format!("(?P<{f}>{})", field(f).replace('@', &event)));
        event = "(?P=event)".to_string();
    }
    re(&parts.join(r"\s*"))
}

fn contains_any(t: &[char], needles: &[&str]) -> bool {
    needles.iter().any(|n| super::pattern_repairs::contains(t, n))
}

/// `variants(source, name, header, rows)`: `rows` are the `(_, left, right)` rows' left and right texts (the first
/// element is never read). `None`: a literal Python's `int` handles differently or that overflows (keep the Python),
/// or a non-ASCII hexadecimal digit in an instruction line.
pub fn variants(source: &[char], name: &[char], rows: &[(Vec<char>, Vec<char>)]) -> Option<Vec<(Vec<char>, Vec<char>)>> {
    if !(30..=45).contains(&rows.len()) {
        return Some(vec![]);
    }
    let left: Vec<Vec<char>> = rows.iter().filter(|r| !r.0.is_empty()).map(|r| r.0.clone()).collect();
    let target: Vec<char> = normalized_integer_lines(&left)?.join(&'\n');
    let Some(hit) = target_re().search(&target, 0) else { return Some(vec![]) };
    let hit_code = py_int(group(&target, &hit, 1), 10)?;
    let right: Vec<Vec<char>> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.1.clone()).collect();
    let candidate = normalized_integer_lines(&right)?;
    let Some(call) = candidate.iter().position(|l| l.starts_with(&['j', 'a', 'l', ' '])) else { return Some(vec![]) };
    let store = re(r"(?:sh \$v0, 8|sw \$v0, 12)\(\$a2\)\Z");
    let window = &candidate[call..(call + 8).min(candidate.len())];
    if !window.iter().any(|l| store.match_at(l, 0).is_some()) {
        return Some(vec![]);
    }
    let Some(mut part) = view(source, name) else { return Some(vec![]) };
    let Some(end) = close(&part.clean, part.opening, '{', '}') else { return Some(vec![]) };
    if end == 0 || re(r"\b(?:volatile|__repair_time)\b").search(&part.clean, 0).is_some() {
        return Some(vec![]);
    }
    part.end = end;
    let body = part.body().to_vec();
    let patterns = [pattern(&["payload", "time", "type", "next"]), pattern(&["type", "next", "time", "payload"])];
    let Some((draft, pat)) = patterns.iter().find_map(|p| p.search(&body, 0).map(|m| (m, p))) else { return Some(vec![]) };
    let n = &pat.names;
    let has = |k: &str| draft[2 * n[k]].is_some();
    let g = |k: &str| group(&body, &draft, n[k]).to_vec();
    if integer(&g("code"))? != hit_code {
        return Some(vec![]);
    }
    let (arg, kind) = if has("intarg") { (g("intarg"), "s32") } else { (g("floatarg"), "f32") };
    if g("kind") != kind.chars().collect::<Vec<_>>() {
        return Some(vec![]);
    }
    let sig_pat = format!(
        r"\bvoid {}\(void \*({IDENT}), void \*({IDENT}), {kind} ({IDENT})\)\s*$",
        escape(name).iter().collect::<String>()
    );
    let head = slice(&part.clean, 0, part.opening);
    let Some(sig) = re(&sig_pat).search(head, 0) else { return Some(vec![]) };
    let (c, v, a3) = (group(head, &sig, 1), group(head, &sig, 2), group(head, &sig, 3));
    if c != &g("clock")[..] || v != &g("voice")[..] || a3 != &arg[..] {
        return Some(vec![]);
    }
    let mut distinct = vec![g("clock"), g("voice"), arg.clone(), g("event")];
    distinct.sort();
    distinct.dedup();
    if distinct.len() != 4 {
        return Some(vec![]);
    }
    let start = part.opening + 1;
    let (ds, de) = (draft[0].unwrap(), draft[1].unwrap());
    let original = slice(source, start + ds, start + de);
    if contains_any(original, &["/*", "//", "#"]) {
        return Some(vec![]);
    }
    let at = start + ds;
    let line_start = (rfind_char(source, '\n', at) + 1) as usize;
    let whitespace = slice(source, line_start, at);
    if !strip(whitespace).is_empty() {
        return Some(vec![]);
    }
    let sep: String = std::iter::once('\n').chain(whitespace.iter().copied()).collect();
    let s = |k: &str| g(k).iter().collect::<String>();
    let replacement = format!(
        "__repair_time = {};{sep}{}{sep}{}{sep}{}{sep}M2C_FIELD({}, s32 *, 4) = __repair_time;",
        s("expr"), s("type"), s("payload"), s("next"), s("event")
    );
    let fixed = edit(source, &[(start, start, "\n    s32 __repair_time;".chars().collect()), (at, start + de, replacement.chars().collect())]);
    Some(vec![(cs(FAMILY), fixed)])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_kmc_event_timestamp.variants" => {
            let rows: Vec<(Vec<char>, Vec<char>)> = items(a[3])
                .iter()
                .map(|r| {
                    let it = items(r);
                    (text(it[1]), text(it[2]))
                })
                .collect();
            Some(match variants(&text(a[0]), &text(a[1]), &rows) {
                None => "ni".to_string(),
                Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
            })
        }
        _ => None,
    }
}
