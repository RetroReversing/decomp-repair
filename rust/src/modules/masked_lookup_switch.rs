//! masked_lookup_switch.py: recover a masked lookup switch with shared table and fallback tails.
//!
//! `candidate` answers `None` (outer, keep the Python) where Python raises: a tree nested more than 200 `if`s, a tested
//! constant `int(text, 0)` rejects (or that holds whitespace / is 2^100 or more), or a number that does not fit an `i128`.
use super::csource::sub_with;
use super::escape;
use super::if_tree_switch_repairs::{number, statements, test, Fail, Item, R};
use super::integer_repair_support::{integer, view, IDENT, NUMBER};
use super::pattern_repairs::{close, group, re, re_m, span};
use super::wave3_m_util::fullmatch;
use super::cs;
use crate::scan::py_isspace;

type Text = Vec<char>;

fn t(s: &str) -> Text {
    s.chars().collect()
}

fn s(x: &[char]) -> String {
    x.iter().collect()
}

/// `' '.join(text.split())`.
fn squeeze(x: &[char]) -> Text {
    let mut out: Text = vec![];
    for w in x.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.extend_from_slice(w);
    }
    out
}

fn replace(x: &[char], old: &str, new: &str) -> Text {
    let (o, n) = (t(old), t(new));
    if o.is_empty() {
        return x.to_vec();
    }
    let mut out = vec![];
    let mut i = 0;
    while i < x.len() {
        if x[i..].starts_with(&o) {
            out.extend_from_slice(&n);
            i += o.len();
        } else {
            out.push(x[i]);
            i += 1;
        }
    }
    out
}

/// `int(text, 0)` of a TEST constant: whitespace inside makes Python raise.
fn constant(x: &[char]) -> R<i128> {
    if x.iter().any(|&c| py_isspace(c)) {
        return Err(Fail::Ni);
    }
    number(x)
}

/// `_trace(items, key, value)`.
fn trace(items: &[Item], key: &[char], value: i128, out: &mut Vec<Text>) -> R<()> {
    for item in items {
        match item {
            Item::If { cond, then, other, src } => {
                if let Some((var, op, k)) = test(cond) {
                    if var == key {
                        let k = constant(&k)?;
                        let holds = match s(&op).as_str() {
                            "==" => value == k,
                            "!=" => value != k,
                            "<" => value < k,
                            "<=" => value <= k,
                            ">" => value > k,
                            _ => value >= k,
                        };
                        let branch: &[Item] = if holds { then } else { other.as_deref().unwrap_or(&[]) };
                        trace(branch, key, value, out)?;
                        continue;
                    }
                }
                out.push(src.clone());
            }
            Item::Plain(x) => out.push(x.clone()),
        }
    }
    Ok(())
}

struct Prefix {
    end: usize,
    table_reg: Text,
    unused: Text,
    index: Text,
    arg: Text,
    key: Text,
}

struct Shared {
    whole: Text,
    table_label: Text,
    table: Text,
    entry: Text,
    slot: Text,
    entry_label: Text,
    base: Text,
    fail: Text,
}

struct Fallback {
    label: Text,
    name: Text,
    id: Text,
    table: Text,
}

/// (kind is fixed, limit, table or base, stride)
type Case = (bool, i128, Text, Option<Text>);

fn case(path: Vec<Text>, prefix: &Prefix, shared: &Shared, fallback: &Fallback) -> R<Option<Case>> {
    let jump = t(&format!("jump_{};", s(&fallback.label)));
    let mut path = path;
    match path.iter().position(|p| p.starts_with(&['j', 'u', 'm', 'p', '_'])) {
        Some(terminal) => {
            if path[terminal] != jump {
                return Err(Fail::Bail);
            }
            path.truncate(terminal);
        }
        None => {
            let n = path.len();
            let want = [
                t(&format!("label_{};", s(&fallback.label))),
                t(&format!("return {}({}, {});", s(&fallback.name), s(&fallback.id), s(&fallback.table))),
            ];
            if n >= 2 && path[n - 2] == want[0] && path[n - 1] == want[1] {
                path.truncate(n - 2);
            } else {
                return Err(Fail::Bail);
            }
        }
    }
    if path.is_empty() {
        return Ok(None);
    }
    let index = s(&prefix.index);
    let pat = format!(r"({IDENT}) = {index} & 0xFFFF;");
    let load = fullmatch(&[&cs(&pat)], 0, &path[0]);
    let Some(load) = load.filter(|_| path.len() == 1 || path.len() == 2) else { return Err(Fail::Bail) };
    if path.len() == 1 {
        return Ok(None);
    }
    let slot = s(group(&path[0], &load, 1));
    let guard = squeeze(&path[1]);
    let limit = format!("({NUMBER})");
    let num = |x: &[char]| integer(x).ok_or(Fail::Ni);
    let direct = format!(
        r"if \(\({slot} < {limit}\) && \(({IDENT}) != 0\)\) \{{ {} = \({slot} \* 4\) \+ \2; jump_{}; \}}",
        s(&shared.entry),
        s(&shared.entry_label)
    );
    if let Some(m) = fullmatch(&[&cs(&direct)], 0, &guard) {
        return Ok(Some((false, num(group(&guard, &m, 1))?, group(&guard, &m, 2).to_vec(), None)));
    }
    let fixed = format!(r"if \({slot} < {limit}\) \{{ return \({slot} \* ({NUMBER})\) \+ &({IDENT}); \}}");
    if let Some(m) = fullmatch(&[&cs(&fixed)], 0, &guard) {
        return Ok(Some((true, num(group(&guard, &m, 1))?, group(&guard, &m, 3).to_vec(), Some(group(&guard, &m, 2).to_vec()))));
    }
    if t(&slot) != shared.slot {
        return Err(Fail::Bail);
    }
    let tail = format!(r"if \({slot} < {limit}\) \{{ {} = ({IDENT}); (.+) \}}", s(&shared.table));
    let Some(m) = fullmatch(&[&cs(&tail)], 0, &guard) else { return Err(Fail::Bail) };
    let mut embedded = squeeze(&shared.whole);
    embedded = replace(&embedded, &format!("{}:", s(&shared.table_label)), &format!("label_{};", s(&shared.table_label)));
    embedded = replace(&embedded, &format!("{}:", s(&shared.entry_label)), &format!("label_{};", s(&shared.entry_label)));
    embedded = replace(&embedded, &format!("goto {};", s(&shared.fail)), &s(&jump));
    let tl = group(&guard, &m, 3);
    if tl != t(&format!("jump_{};", s(&shared.table_label))).as_slice() && tl != embedded.as_slice() {
        return Err(Fail::Bail);
    }
    Ok(Some((false, num(group(&guard, &m, 1))?, group(&guard, &m, 2).to_vec(), None)))
}

fn candidate_inner(source: &[char], name: &[char], header: &[char], rows: &[(Text, Text, Text)]) -> R<Option<Text>> {
    if !(120..=230).contains(&rows.len()) || !rows.iter().any(|(m, _, _)| m.as_slice() != [' ']) {
        return Ok(None);
    }
    let target: Vec<&Text> = rows.iter().filter(|(_, l, _)| !l.is_empty()).map(|(_, l, _)| l).collect();
    if target.len() < 3 || *target[1] != t("andi $v1, $a0, 0xfff") || *target[2] != t("andi $a0, $a0, 0xf000") {
        return Ok(None);
    }
    let Some(mut part) = view(source, name) else { return Ok(None) };
    let Some(end) = close(&part.clean, part.opening, '{', '}') else { return Ok(None) };
    part.end = end;
    let body = part.body().to_vec();
    let prefix_re = re(&format!(
        r"\s*(?:(?:s32\s*\*?|u32)\s*{IDENT};\s*)+({IDENT}) = ({IDENT});\s*({IDENT}) = ({IDENT}) & 0xFFF;\s*({IDENT}) = \4 & 0xF000;\s*(?=if\s*\()"
    ));
    let shared_re = re(&format!(
        r"({IDENT}):\s*if \(({IDENT}) != 0\) \{{\s*({IDENT}) = \(({IDENT}) \* 4\) \+ \2;\s*({IDENT}):\s*return ({IDENT}) \+ \*\3;\s*\}}\s*goto ({IDENT});"
    ));
    let fallback_re = re_m(&format!(r"^\s*({IDENT}):\s*return ({IDENT})\(({NUMBER}), ({IDENT})\);\s*$"));
    let (Some(pm), Some(sm), Some(fm)) = (prefix_re.match_at(&body, 0), shared_re.search(&body, 0), fallback_re.search(&body, 0)) else {
        return Ok(None);
    };
    let g = |m: &[Option<usize>], k: usize| group(&body, m, k).to_vec();
    let prefix = Prefix { end: pm[1].unwrap(), table_reg: g(&pm, 1), unused: g(&pm, 2), index: g(&pm, 3), arg: g(&pm, 4), key: g(&pm, 5) };
    let shared = Shared {
        whole: g(&sm, 0),
        table_label: g(&sm, 1),
        table: g(&sm, 2),
        entry: g(&sm, 3),
        slot: g(&sm, 4),
        entry_label: g(&sm, 5),
        base: g(&sm, 6),
        fail: g(&sm, 7),
    };
    let fallback = Fallback { label: g(&fm, 1), name: g(&fm, 2), id: g(&fm, 3), table: g(&fm, 4) };
    if fallback.name != name {
        return Ok(None);
    }
    let (arg, unused) = (s(&prefix.arg), s(&prefix.unused));
    let esc = s(&escape(name));
    let sig_re = re(&format!(r"\bvoid \*{esc}\(s32 {arg}, s32 {unused}\)\s*$"));
    let head = &part.clean[..part.opening.min(part.clean.len())];
    let Some(sig) = sig_re.search(head, 0) else { return Ok(None) };
    let word = re(&format!(r"\b{esc}\b"));
    let id = integer(&fallback.id).ok_or(Fail::Ni)?;
    if word.search(header, 0).is_some()
        || word.find_all(&part.clean).len() != 2
        || re(&format!(r"\b{unused}\b")).find_all(&body).len() != 1
        || fallback.table != prefix.table_reg
        || shared.table != fallback.table
        || shared.fail != fallback.label
        || id >= 0x1000
        || body.windows(6).any(|w| w == t("label_").as_slice())
        || body.windows(5).any(|w| w == t("jump_").as_slice())
    {
        return Ok(None);
    }
    let inner = &source[(part.opening + 1).min(source.len())..end.saturating_sub(1).max((part.opening + 1).min(source.len()))];
    if re(r"/[*/]").search(inner, 0).is_some() {
        return Ok(None);
    }
    let mut decision = body[prefix.end..].to_vec();
    decision = sub_with(&re_m(&format!(r"^\s*({IDENT}):")), &decision, |x, m| {
        let mut o = t("label_");
        o.extend_from_slice(group(x, m, 1));
        o.push(';');
        o
    });
    decision = sub_with(&re(&format!(r"\bgoto ({IDENT});")), &decision, |x, m| {
        let mut o = t("jump_");
        o.extend_from_slice(group(x, m, 1));
        o.push(';');
        o
    });
    let items = match statements(&decision, &decision, 0, decision.len(), 0) {
        Ok(i) => i,
        Err(Fail::Bail) => return Ok(None),
        Err(Fail::Ni) => return Err(Fail::Ni),
    };
    let mut cases: Vec<(i128, Case)> = vec![];
    for value in (0..0x10000).step_by(0x1000) {
        let mut path = vec![];
        match trace(&items, &prefix.key, value, &mut path) {
            Ok(()) => {}
            Err(Fail::Bail) => return Ok(None),
            Err(e) => return Err(e),
        }
        match case(path, &prefix, &shared, &fallback) {
            Ok(Some(c)) => cases.push((value, c)),
            Ok(None) => {}
            Err(Fail::Bail) => return Ok(None),
            Err(e) => return Err(e),
        }
    }
    let first = cases.iter().find(|(v, _)| *v == 0).map_or(0, |(_, c)| c.1);
    if cases.len() < 3 || id >= first {
        return Ok(None);
    }
    let idx = s(&prefix.index);
    let mut lines = vec![
        format!("void *{}({}) {{", s(name), format!("s32 {arg}")),
        format!("    u16 {idx} = {arg} & 0xfff;"),
        format!("    switch ({arg} & 0xf000) {{"),
    ];
    for (value, (fixed, limit, table, stride)) in &cases {
        let table = s(table);
        lines.push(format!("    case {value:#x}:"));
        if *fixed {
            let stride = s(stride.as_ref().unwrap());
            lines.push(format!("        if ({idx} < {limit:#x}U) return (void *)(({idx} * {stride}) + (u32)&{table});"));
        } else {
            lines.push(format!("        if ({idx} < {limit:#x}U && {table} != 0)"));
            lines.push(format!("            return (void *)({} + ((s32 *){table})[{idx}]);", s(&shared.base)));
        }
        lines.push("        break;".to_string());
    }
    lines.push("    }".to_string());
    lines.push(format!("    return {}({});", s(name), s(&fallback.id)));
    lines.push("}".to_string());
    let mut out = source[..span(&sig, 0).0].to_vec();
    out.extend(t(&lines.join("\n")));
    out.extend_from_slice(&source[end.min(source.len())..]);
    Ok(Some(out))
}

/// `candidate(source, name, header, rows)` with `rows` the `(mark, left, right)` triples; outer `None`: keep the Python.
pub fn candidate(source: &[char], name: &[char], header: &[char], rows: &[(Text, Text, Text)]) -> Option<Option<Text>> {
    candidate_inner(source, name, header, rows).ok()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{items, opt, s, text};
    match name {
        "masked_lookup_switch.candidate" => {
            let rows: Vec<(Text, Text, Text)> = items(a[3])
                .into_iter()
                .map(|r| {
                    let p = items(r);
                    (text(p[0]), text(p[1]), text(p[2]))
                })
                .collect();
            Some(match candidate(&text(a[0]), &text(a[1]), &text(a[2]), &rows) {
                None => "ni".into(),
                Some(v) => opt(v, |x| s(&x)),
            })
        }
        _ => None,
    }
}
