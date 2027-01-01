//! narrow_value_shadows.py: narrow shadows of a loop's values (a 16-bit copy read where the code casts, a copy at the head
//! of an arm, a counter wide while its test narrows it, ...).
//! `None` (keep the Python): no `{` is not a case (Python answers `[]`); nothing else is out of domain.
use super::{cs, escape, rx};
use crate::modules::{c_scan, csource};
use crate::pyre::{Regex, MULTILINE};

type Text = Vec<char>;
const ID: &str = r"[A-Za-z_]\w*";
const MAX_CHILDREN: usize = 40;
const WIDE: [&str; 7] = ["s32", "u32", "int", "unsigned int", "signed int", "long", "unsigned long"];
const NARROW: [&str; 4] = ["u16", "s16", "u8", "s8"];

fn pat(p: &str, flags: u32) -> Regex {
    rx(&[&cs(p)], flags)
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn join(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}
fn sl(t: &[char], a: usize, b: usize) -> &[char] {
    csource::sl(t, a, b)
}
fn strip(t: &[char]) -> &[char] {
    csource::strip(t)
}
type Caps = Vec<Option<usize>>;
fn g<'a>(t: &'a [char], c: &[Option<usize>], n: usize) -> Option<&'a [char]> {
    match (c[2 * n], c[2 * n + 1]) {
        (Some(a), Some(b)) => Some(&t[a..b]),
        _ => None,
    }
}
fn is_wide(k: &str) -> bool {
    WIDE.contains(&k)
}
fn is_narrow(k: &str) -> bool {
    NARROW.contains(&k)
}

/// `re.finditer(text, lo, hi)`: matches in text[:hi] starting the search at lo (all patterns here match non-empty).
fn finditer(re: &Regex, t: &[char], lo: usize, hi: usize) -> Vec<Caps> {
    let limited = &t[..hi.min(t.len())];
    let mut out = vec![];
    let mut pos = lo;
    while let Some(m) = re.search(limited, pos) {
        pos = m[1].unwrap();
        out.push(m);
    }
    out
}

fn declaration() -> Regex {
    pat(r"^([ \t]*)((?:unsigned |signed |const |register )*[A-Za-z_]\w*)[ \t]+([^;(){}\n]+);", MULTILINE)
}

fn is_id(t: &[char]) -> bool {
    pat(&format!(r"{ID}\Z"), 0).match_at(t, 0).is_some()
}

fn split_commas(t: &[char]) -> Vec<Text> {
    t.split(|&c| c == ',').map(|p| strip(p).to_vec()).collect()
}

/// `{name: type}` (insertion ordered; a repeated name keeps its first position).
fn declared(clean: &[char], lo: usize, hi: usize) -> Vec<(Text, String)> {
    let mut out: Vec<(Text, String)> = vec![];
    for m in finditer(&declaration(), clean, lo, hi) {
        let kind = st(strip(g(clean, &m, 2).unwrap()));
        if !is_wide(&kind) && !is_narrow(&kind) {
            continue;
        }
        for ident in split_commas(g(clean, &m, 3).unwrap()) {
            if is_id(&ident) {
                match out.iter_mut().find(|(n, _)| *n == ident) {
                    Some(e) => e.1 = kind.clone(),
                    None => out.push((ident, kind.clone())),
                }
            }
        }
    }
    out
}

fn name_re(name: &[char]) -> String {
    st(&escape(name))
}

fn writes(text: &[char], name: &[char]) -> bool {
    let n = name_re(name);
    pat(&format!(r"(?<![\w.>]){n}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{n}\b|(?<![\w.>]){n}\s*(?:\+\+|--)|(?&)\s*{n}\b"), 0)
        .search(text, 0)
        .is_some()
}

fn reads(text: &[char], name: &[char]) -> Vec<usize> {
    let n = name_re(name);
    pat(&format!(r"(?<![\w.>]){n}\b(?!\s*\()"), 0).find_all(text).iter().map(|m| m[0].unwrap()).collect()
}

fn declare(source: &[char], opening: usize, line: &str) -> Text {
    join(&[sl(source, 0, opening + 1), &cs(&format!("\n  {line}")), sl(source, opening + 1, usize::MAX)])
}

fn unique(clean: &[char], base: &str) -> String {
    let mut n = base.to_string();
    while pat(&format!(r"\b{}\b", name_re(&cs(&n))), 0).search(clean, 0).is_some() {
        n.push('_');
    }
    n
}

fn assign_before(clean: &[char], name: &[char], lo: usize, hi: usize) -> Option<(usize, usize)> {
    let seg = sl(clean, lo, hi);
    let n = name_re(name);
    pat(&format!(r"(?<![\w.>]){n}\s*=(?!=)[^;{{}}]*;"), 0).find_all(seg).last().map(|m| (lo + m[0].unwrap(), lo + m[1].unwrap()))
}

fn subst(re: &Regex, t: &[char], with: &[char]) -> Text {
    let mut out = vec![];
    let mut at = 0;
    for m in re.find_all(t) {
        out.extend_from_slice(&t[at..m[0].unwrap()]);
        out.extend_from_slice(with);
        at = m[1].unwrap();
    }
    out.extend_from_slice(&t[at..]);
    out
}

fn close(clean: &[char], at: usize) -> isize {
    c_scan::close(clean, at as isize, &['{'], &['}']).unwrap_or(-1)
}

fn cast_children(source: &[char], clean: &[char], opening: usize, end: usize) -> Option<Vec<(Text, Text)>> {
    let decl = declared(clean, opening, end);
    let cast = pat(&format!(r"\(\s*(u16|s16|u8|s8)\s*\)\s*({ID})\b(?!\s*[\[(.]|->)"), 0);
    let mut groups: Vec<((String, Text), Vec<(usize, usize)>)> = vec![];
    for m in finditer(&cast, clean, opening, end) {
        let v = g(clean, &m, 2).unwrap().to_vec();
        let wide = decl.iter().find(|(n, _)| *n == v).map_or(false, |(_, k)| is_wide(k));
        if wide {
            let key = (st(g(clean, &m, 1).unwrap()), v);
            match groups.iter_mut().find(|(k, _)| *k == key) {
                Some((_, h)) => h.push((m[0].unwrap(), m[1].unwrap())),
                None => groups.push((key, vec![(m[0].unwrap(), m[1].unwrap())])),
            }
        }
    }
    let mut out = vec![];
    for ((kind, v), hits) in groups {
        if hits.len() < 2 {
            continue;
        }
        let (first, last) = (hits[0].0, hits[hits.len() - 1].1);
        let Some(found) = assign_before(clean, &v, opening, first) else { continue };
        let block = c_scan::enclosing_block(clean, found.0 as isize, opening as isize)?;
        if block < 0 || close(clean, block as usize) < last as isize || writes(sl(clean, found.1, last), &v) {
            continue;
        }
        let shadow = unique(clean, &format!("__repair_{}_{kind}", st(&v)));
        let mut edited = source.to_vec();
        for (s, e) in hits.iter().rev() {
            edited = join(&[sl(&edited, 0, *s), &cs(&shadow), sl(&edited, *e, usize::MAX)]);
        }
        edited = join(&[sl(&edited, 0, found.1), &cs(&format!(" {shadow} = {};", st(&v))), sl(&edited, found.1, usize::MAX)]);
        out.push((cs("narrow_cast_shadow"), declare(&edited, opening, &format!("{kind} {shadow};"))));
    }
    Some(out)
}

fn if_arms(clean: &[char], lo: usize, hi: usize) -> Vec<(usize, Vec<(usize, usize)>)> {
    let mut arms = vec![];
    let seg = sl(clean, lo, hi);
    let rest_re = pat(r"\s*\{", 0);
    let else_re = pat(r"\s*else\s*\{", 0);
    for m in pat(r"\bif\s*\(", 0).find_all(seg) {
        let at = lo + m[0].unwrap();
        let (mut depth, mut i) = (0i64, lo + m[1].unwrap() - 1);
        while i < hi {
            depth += (clean[i] == '(') as i64 - (clean[i] == ')') as i64;
            i += 1;
            if depth == 0 {
                break;
            }
        }
        let Some(rest) = rest_re.match_at(sl(clean, i, hi), 0) else { continue };
        let opening = i + rest[1].unwrap() - 1;
        let tail = close(clean, opening);
        if tail < 0 {
            continue;
        }
        let tail = tail as usize;
        let mut found = vec![(opening, tail)];
        if let Some(other) = else_re.match_at(sl(clean, tail + 1, hi), 0) {
            let second = tail + 1 + other[1].unwrap() - 1;
            let end = close(clean, second);
            if end > 0 {
                found.push((second, end as usize));
            }
        }
        arms.push((at, found));
    }
    arms
}

fn shadow_arm(source: &[char], v: &[char], shadow: &str, start: usize, stop: usize) -> Text {
    let re = pat(&format!(r"(?<![\w.>]){}\b(?!\s*\()", name_re(v)), 0);
    let inner = subst(&re, sl(source, start + 1, stop), &cs(shadow));
    join(&[sl(source, 0, start + 1), &cs(&format!("\n{shadow} = {};", st(v))), &inner, sl(source, stop, usize::MAX)])
}

fn arm_children(source: &[char], clean: &[char], opening: usize, end: usize) -> Option<Vec<(Text, Text)>> {
    let decl = declared(clean, opening, end);
    let mut out = vec![];
    for (at, arms) in if_arms(clean, opening, end) {
        let parent = c_scan::enclosing_block(clean, at as isize, opening as isize)?;
        if parent < 0 {
            continue;
        }
        for (start, stop) in arms {
            let body = sl(clean, start + 1, stop);
            for (v, kind) in &decl {
                if !is_wide(kind) || reads(body, v).len() < 2 || writes(body, v) {
                    continue;
                }
                if assign_before(clean, v, parent as usize, at).is_none() {
                    continue;
                }
                let shadow = unique(clean, &format!("__repair_{}_arm", st(v)));
                let edited = shadow_arm(source, v, &shadow, start, stop);
                out.push((cs("arm_head_copy"), declare(&edited, opening, &format!("{kind} {shadow};"))));
            }
        }
    }
    Some(out)
}

fn widen_children(source: &[char], clean: &[char], opening: usize, end: usize) -> Vec<(Text, Text)> {
    let decl = declared(clean, opening, end);
    let mut out = vec![];
    for (at, arms) in if_arms(clean, opening, end) {
        for (start, stop) in arms {
            let body = sl(clean, start + 1, stop);
            for (v, kind) in &decl {
                if !is_narrow(kind) || reads(body, v).len() < 2 || writes(body, v) {
                    continue;
                }
                if assign_before(clean, v, opening, at).is_none() {
                    continue;
                }
                let shadow = unique(clean, &format!("__repair_{}_wide", st(v)));
                let edited = shadow_arm(source, v, &shadow, start, stop);
                out.push((cs("arm_head_widen"), declare(&edited, opening, &format!("s32 {shadow};"))));
            }
        }
    }
    out
}

fn counter_children(source: &[char], clean: &[char], opening: usize, end: usize) -> Vec<(Text, Text)> {
    let decl_re = declaration();
    let mut narrow: Vec<(Text, Caps)> = vec![];
    for m in finditer(&decl_re, clean, opening, end) {
        let k = st(strip(g(clean, &m, 2).unwrap()));
        if k == "u16" || k == "s16" {
            for part in split_commas(g(clean, &m, 3).unwrap()) {
                if is_id(&part) {
                    match narrow.iter_mut().find(|(n, _)| *n == part) {
                        Some(e) => e.1 = m.clone(),
                        None => narrow.push((part, m.clone())),
                    }
                }
            }
        }
    }
    let for_re = pat(&format!(r"\bfor\s*\(\s*({ID})\s*=\s*[^;]+;\s*(\1\s*<)\s*([^;]+);\s*(?:\1\s*\+\+|\+\+\s*\1|\1\s*\+=\s*1)\s*\)"), 0);
    let limit_re = pat(r"\(?\s*(?:u16|s16)\b", 0);
    let mut loops: Vec<(Text, Caps)> = vec![];
    for m in finditer(&for_re, clean, opening, end) {
        let v = g(clean, &m, 1).unwrap().to_vec();
        if narrow.iter().any(|(n, _)| *n == v) && limit_re.match_at(g(clean, &m, 3).unwrap(), 0).is_none() && !loops.iter().any(|(n, _)| *n == v) {
            loops.push((v, m));
        }
    }
    let mut picks: Vec<Vec<Text>> = loops.iter().map(|(v, _)| vec![v.clone()]).collect();
    if loops.len() > 1 {
        picks.push(loops.iter().map(|(v, _)| v.clone()).collect());
    }
    let mut out = vec![];
    for names in picks {
        let mut edited = source.to_vec();
        let lp = |n: &Text| loops.iter().find(|(v, _)| v == n).unwrap().1.clone();
        let nr = |n: &Text| narrow.iter().find(|(v, _)| v == n).unwrap().1.clone();
        let mut order = names.clone();
        order.sort_by_key(|n| std::cmp::Reverse(lp(n)[4].unwrap()));
        for v in &order {
            let kind = st(strip(g(clean, &nr(v), 2).unwrap()));
            let (a, b) = (lp(v)[4].unwrap(), lp(v)[5].unwrap());
            edited = join(&[sl(&edited, 0, a), &cs(&format!("({kind}) {} <", st(v))), sl(&edited, b, usize::MAX)]);
        }
        let mut decls: Vec<Caps> = vec![];
        for v in &names {
            let m = nr(v);
            if !decls.iter().any(|d| d[0] == m[0]) {
                decls.push(m);
            }
        }
        decls.sort_by_key(|d| std::cmp::Reverse(d[0].unwrap()));
        for m in decls {
            let parts = split_commas(g(clean, &m, 3).unwrap());
            let wide: Vec<String> = parts.iter().filter(|p| names.contains(p)).map(|p| st(p)).collect();
            let keep: Vec<String> = parts.iter().filter(|p| !names.contains(p)).map(|p| st(p)).collect();
            let mut lines = vec![];
            if !keep.is_empty() {
                lines.push(format!("{}{} {};", st(g(clean, &m, 1).unwrap()), st(strip(g(clean, &m, 2).unwrap())), keep.join(", ")));
            }
            lines.push(format!("{}s32 {};", st(g(clean, &m, 1).unwrap()), wide.join(", ")));
            edited = join(&[sl(&edited, 0, m[0].unwrap()), &cs(&lines.join("\n")), sl(&edited, m[1].unwrap(), usize::MAX)]);
        }
        out.push((cs("counter_cast_test"), edited));
    }
    out
}

fn redeclare(text: &[char], clean: &[char], decl: &Caps, names: &[Text], kind: &str) -> Text {
    let parts = split_commas(g(clean, decl, 3).unwrap());
    let keep: Vec<String> = parts.iter().filter(|p| !names.contains(p)).map(|p| st(p)).collect();
    let moved: Vec<String> = parts.iter().filter(|p| names.contains(p)).map(|p| st(p)).collect();
    let mut lines = vec![];
    if !keep.is_empty() {
        lines.push(format!("{}{} {};", st(g(clean, decl, 1).unwrap()), st(strip(g(clean, decl, 2).unwrap())), keep.join(", ")));
    }
    lines.push(format!("{}{kind} {};", st(g(clean, decl, 1).unwrap()), moved.join(", ")));
    join(&[sl(text, 0, decl[0].unwrap()), &cs(&lines.join("\n")), sl(text, decl[1].unwrap(), usize::MAX)])
}

/// Whether the body uses the name as an address: cast to a pointer, dereferenced, subscripted or a member's base.
fn address_use(body: &[char], n: &str) -> bool {
    let cast = r"\(\s*(?:(?:const|volatile|unsigned|signed|struct|union)\s+)*[A-Za-z_]\w*[\s*]*\*\s*\)[\s(]*";
    let through = format!(r"{cast}{n}\b|(?<![\w.>]){n}\s*(?:\[|->)|\bM2C_FIELD\s*\(\s*{n}\b|(?:[(=;,{{}}&|!?:+\-]|\breturn)\s*\*\s*{n}\b");
    pat(&through, 0).search(body, 0).is_some()
}

/// The narrow types the target ever truncates a register to (`u16`, `s16`).
fn truncated_kinds(asm: &[char]) -> (bool, bool) {
    let has = |p: &str| pat(p, 0).search(asm, 0).is_some();
    let mask = has(r"\bandi\s+\$\w+,\s*\$\w+,\s*(?:0[xX][Ff]{4}|65535)\b");
    let extend = has(r"\bsll\s+\$\w+,\s*\$\w+,\s*(?:16|0x10)\b") && has(r"\bsra\s+\$\w+,\s*\$\w+,\s*(?:16|0x10)\b");
    (mask, extend)
}

/// Whether an assigned value shows it can be wider than 16 bits: read through a 32-bit integer pointer, shifted left, or
/// built with a constant above `0xFFFF`. A halfword holds such a value only where the program truncates it.
fn wider_than_a_halfword(value: &[char]) -> bool {
    let has = |p: &str| pat(p, 0).search(value, 0).is_some();
    let word_load = has(r"\bM2C_FIELD\s*\([^;]*?,\s*[su]32\s*\*\s*,|\*\s*\(\s*[su]32\s*\*\s*\)") && !has(r"\b[su](?:8|16)\s*\*");
    let constant = pat(r"\b(?:0[xX][0-9A-Fa-f]+|[1-9]\d*)", 0).find_all(value).iter().any(|m| {
        let number: String = value[m[0].unwrap()..m[1].unwrap()].iter().collect();
        let parsed = match number.strip_prefix("0x").or_else(|| number.strip_prefix("0X")) {
            Some(hex) => u64::from_str_radix(hex, 16),
            None => number.parse(),
        };
        parsed.map_or(true, |n| n > 0xFFFF)
    });
    word_load || constant || has(r"<<")
}

fn retype_children(source: &[char], clean: &[char], opening: usize, end: usize, asm: &[char]) -> Vec<(Text, Text)> {
    let (mask, extend) = truncated_kinds(asm);
    let mut decls: Vec<(Text, Caps)> = vec![];
    for m in finditer(&declaration(), clean, opening, end) {
        if is_wide(&st(strip(g(clean, &m, 2).unwrap()))) {
            for part in split_commas(g(clean, &m, 3).unwrap()) {
                if is_id(&part) {
                    match decls.iter_mut().find(|(n, _)| *n == part) {
                        Some(e) => e.1 = m.clone(),
                        None => decls.push((part, m.clone())),
                    }
                }
            }
        }
    }
    let mut out = vec![];
    for (v, d) in &decls {
        let body = sl(clean, d[1].unwrap(), end);
        let n = name_re(v);
        let assigned: Vec<Text> = pat(&format!(r"(?<![\w.>]){n}\s*=(?!=)([^;{{}}]*);"), 0)
            .find_all(body)
            .iter()
            .map(|m| g(body, m, 1).unwrap().to_vec())
            .collect();
        if assigned.is_empty() || reads(body, v).len() < assigned.len() + 2 {
            continue;
        }
        let arith = pat(r"[-+*]|<<", 0);
        let logic = pat(r"\?|==|!=|<=|>=|&&|\|\|", 0);
        if assigned.iter().any(|a| arith.search(a, 0).is_none() || logic.search(a, 0).is_some()) {
            continue;
        }
        if pat(&format!(r"(?&)\s*{n}\b|(?:\+\+|--)\s*{n}\b|(?<![\w.>]){n}\s*(?:\+\+|--|[-+*/%&|^]=|<<=|>>=)"), 0).search(body, 0).is_some() {
            continue;
        }
        // A local the code reads through (`*(s32 *)((s8 *)v + 4)`) holds an address: 16 bits of it is another program,
        // whatever it scores.
        if address_use(body, &n) {
            continue;
        }
        // Halving a value that is wider writes another program, unless the target truncates to that type somewhere.
        let wide = assigned.iter().any(|a| wider_than_a_halfword(a));
        let mut kinds = vec![];
        if mask || !wide {
            kinds.push("u16");
        }
        if (extend || !wide) && pat(r"\(\s*s16\s*\)", 0).search(body, 0).is_some() {
            kinds.push("s16");
        }
        for kind in kinds {
            out.push((cs("wide_local_to_halfword"), redeclare(source, clean, d, std::slice::from_ref(v), kind)));
        }
    }
    out
}

fn chain_children(source: &[char], clean: &[char], opening: usize, end: usize) -> Option<Vec<(Text, Text)>> {
    let decl = declared(clean, opening, end);
    let mut out = vec![];
    for (at, arms) in if_arms(clean, opening, end) {
        let parent = c_scan::enclosing_block(clean, at as isize, opening as isize)?;
        if parent < 0 {
            continue;
        }
        for (start, stop) in arms {
            let body = sl(clean, start + 1, stop);
            if pat(r"\bif\s*\(", 0).search(body, 0).is_none() {
                continue;
            }
            for (v, kind) in &decl {
                if !is_wide(kind) || reads(body, v).len() < 2 || writes(body, v) {
                    continue;
                }
                let Some(found) = assign_before(clean, v, parent as usize, at) else { continue };
                if writes(sl(clean, found.1, at), v) {
                    continue;
                }
                let first = unique(clean, &format!("__repair_{}_q", st(v)));
                let second = unique(&join(&[clean, &cs(&first)]), &format!("__repair_{}_arm", st(v)));
                let mut inner = sl(source, start + 1, stop).to_vec();
                let re = pat(&format!(r"(?<![\w.>]){}\b(?!\s*\()", name_re(v)), 0);
                let spots: Vec<usize> = re.find_all(&inner).iter().map(|m| m[0].unwrap()).collect();
                for (k, &offset) in spots.iter().enumerate().rev() {
                    let r = if k == 0 { &second } else { &first };
                    inner = join(&[sl(&inner, 0, offset), &cs(r), sl(&inner, offset + v.len(), usize::MAX)]);
                }
                let mut edited = join(&[sl(source, 0, start + 1), &cs(&format!("\n{second} = {first};")), &inner, sl(source, stop, usize::MAX)]);
                edited = join(&[sl(&edited, 0, found.1), &cs(&format!(" {first} = {};", st(v))), sl(&edited, found.1, usize::MAX)]);
                edited = declare(&edited, opening, &format!("{kind} {first}, {second};"));
                out.push((cs("arm_copy_chain"), edited));
            }
        }
    }
    Some(out)
}

/// `variants(source, name, asm)`.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(span) = csource::find(source, name) else { return Some(vec![]) };
    let clean = csource::blank(source);
    let Some(opening) = clean[span.0..span.1].iter().position(|&c| c == '{').map(|p| p + span.0) else { return Some(vec![]) };
    let end = span.1;
    let mut out = vec![];
    out.extend(cast_children(source, &clean, opening, end)?);
    out.extend(arm_children(source, &clean, opening, end)?);
    out.extend(counter_children(source, &clean, opening, end));
    out.extend(retype_children(source, &clean, opening, end, asm));
    out.extend(chain_children(source, &clean, opening, end)?);
    out.extend(widen_children(source, &clean, opening, end));
    out.truncate(MAX_CHILDREN);
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "narrow_value_shadows.variants" => {
            let asm = text(a.get(2).copied().unwrap_or("u:"));
            Some(variants(&text(a[0]), &text(a[1]), &asm).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(f), s(t)]))))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn retyped(source: &str) -> usize {
        let t: Vec<char> = source.chars().collect();
        let open = t.iter().position(|&c| c == '{').unwrap();
        retype_children(&t, &t, open, t.len(), &[]).len()
    }

    #[test]
    fn a_local_read_through_is_not_narrowed() {
        let body = |use_: &str| format!("void f(s32 a) {{\n    s32 v;\n    v = a + 4;\n    g(v);\n    g(v);\n    {use_}\n}}\n");
        assert_eq!(retyped(&body("h(v);")), 1);
        assert_eq!(retyped(&body("h(a * v);")), 1);
        for use_ in ["h(*(s32 *)((s8 *)v + 4));", "h(*(s32 *) v);", "h(v[1]);", "h(v->x);", "h(*v);", "x = *v;", "h(M2C_FIELD(v, s32 *, 4));"] {
            assert_eq!(retyped(&body(use_)), 0, "{use_}");
        }
    }

    #[test]
    fn a_wider_value_is_narrowed_only_where_the_target_truncates() {
        let kinds = |value: &str, asm: &str| {
            let t = cs(&format!("void f(s32 a, void *p) {{\n    s32 v;\n    v = {value};\n    g(v);\n    g((s16) v);\n}}\n"));
            let found = retype_children(&t, &t, t.iter().position(|&c| c == '{').unwrap(), t.len(), &cs(asm));
            found.iter().map(|(_, c)| c.iter().collect::<String>().split("    ").nth(1).unwrap_or("").trim_end().to_string()).collect::<Vec<_>>()
        };
        // nothing says the value is wide
        for value in ["a + 4", "M2C_FIELD(p, u16 *, 0x1A) + 1", "*(u16 *)((s8 *)p + 4) - 30"] {
            assert_eq!(kinds(value, ""), ["u16 v;", "s16 v;"], "{value}");
        }
        for value in ["M2C_FIELD(p, s32 *, 0x20) + 0", "*(u32 *)p + 1", "a << 12", "a + 0x10000"] {
            assert!(kinds(value, "").is_empty(), "{value}");
            assert!(kinds(value, "andi $v0, $v0, 0xFF\nsll $v0, $v0, 16\n").is_empty(), "{value}");
            assert_eq!(kinds(value, "/* 0 80001000 3042FFFF */  andi       $v0, $v0, 0xFFFF\n"), ["u16 v;"], "{value}");
            assert_eq!(kinds(value, "sll $v0, $a0, 16\nsra $v0, $v0, 16\n"), ["s16 v;"], "{value}");
        }
    }
}
