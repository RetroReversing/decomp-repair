//! dead_scratch_reuse.py: a scratch local written into a dead local of the same type. `None` (keep the Python) only
//! where a c_scan walker would raise in Python; the module is otherwise complete.
use super::c_scan::{close, enclosing_block, header_before};
use super::guarded_loop_for::written_before_read;
use super::integer_repair_support::{decl_regex, edit, view};
use super::pattern_repairs::{finditer, group, re, rstrip, slice, slice_from, span, Edit};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "dead_scratch_reuse";
const LIMIT: usize = 12;
const PER_LOCAL: usize = 3;

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `_occurrences(clean, name, low, high)`: absolute spans of `name` in `clean[low:high]` that are no member access.
fn occurrences(clean: &[char], name: &[char], low: usize, high: usize) -> Vec<(usize, usize)> {
    let member = re(r"(?:->|\.)\s*$");
    let region = slice(clean, low, high);
    re(&format!(r"\b{}\b", esc(name)))
        .find_all(region)
        .into_iter()
        .map(|m| (low + m[0].unwrap(), low + m[1].unwrap()))
        .filter(|&(s, _)| member.search(slice(clean, low, s), 0).is_none())
        .collect()
}

fn ws_norm(t: &[char]) -> String {
    let mut out = String::new();
    let mut in_ws = false;
    for &c in t {
        if crate::scan::py_isspace(c) {
            if !in_ws {
                out.push(' ');
            }
            in_ws = true;
        } else {
            out.push(c);
            in_ws = false;
        }
    }
    out
}

/// `_valid`: X's stretch `[first, last)` can hold Y.
pub fn valid(clean: &[char], low: usize, high: usize, y: &[char], first: usize, last: usize) -> Option<bool> {
    if !occurrences(clean, y, first, last).is_empty() {
        return Some(false);
    }
    if !written_before_read(clean, last, low, high, y) {
        return Some(false);
    }
    let loop_header = re(r"^(?:for|while|do)\b");
    let mut block = enclosing_block(clean, first as isize, low as isize)?;
    while block >= 0 {
        if loop_header.match_at(&header_before(clean, block)?, 0).is_some() {
            let stop = close(clean, block, &['{'], &['}'])?;
            if stop < 0 || !written_before_read(clean, block as usize + 1, block as usize + 1, stop as usize, y) {
                return Some(false);
            }
        }
        block = enclosing_block(clean, block, low as isize)?;
    }
    Some(true)
}

type Found = (Text, Text, Vec<(usize, usize)>, (usize, usize));

fn children(clean: &[char], opening: usize, end: usize) -> Option<(Vec<Found>, Vec<(Text, (usize, usize))>)> {
    let low = opening + 1;
    // _plan
    let mut locals_: Vec<(Text, String, (usize, usize))> = vec![];
    for decl in finditer(&decl_regex(), clean, low, end) {
        if enclosing_block(clean, decl[0].unwrap() as isize, low as isize)? >= 0 {
            continue;
        }
        locals_.push((group(clean, &decl, 2).to_vec(), ws_norm(group(clean, &decl, 1)), (decl[0].unwrap(), decl[1].unwrap())));
    }
    // dict(name -> kind) and dict(name -> span): first insertion order, last value wins
    let mut declared: Vec<(Text, String)> = vec![];
    let mut spans: Vec<(Text, (usize, usize))> = vec![];
    for (n, k, sp) in &locals_ {
        match declared.iter_mut().find(|(d, _)| d == n) {
            Some(e) => e.1 = k.clone(),
            None => declared.push((n.clone(), k.clone())),
        }
        match spans.iter_mut().find(|(d, _)| d == n) {
            Some(e) => e.1 = *sp,
            None => spans.push((n.clone(), *sp)),
        }
    }
    let mut found: Vec<Found> = vec![];
    for (x, kind, declaration) in &locals_ {
        let body = occurrences(clean, x, declaration.1, end);
        if body.len() < 2 || re(&format!(r"(?&)\s*{}\b", esc(x))).search(slice(clean, low, end), 0).is_some() {
            continue;
        }
        let (first, last) = (body[0].0, body[body.len() - 1].1);
        if re(&format!(r"{}\s*=(?!=)", esc(x))).match_at(slice_from(clean, first), 0).is_none() {
            continue;
        }
        let owner = enclosing_block(clean, first as isize, low as isize)?;
        let owner_close = if owner >= 0 { close(clean, owner, &['{'], &['}'])? } else { end as isize };
        if owner_close < last as isize {
            continue;
        }
        let mut candidates: Vec<(usize, Text)> = vec![];
        for (y, other) in &declared {
            if y == x || other != kind || !valid(clean, low, end, y, first, last)? {
                continue;
            }
            let before: Vec<usize> = occurrences(clean, y, low, first).iter().map(|&(_, s)| s).collect();
            candidates.push((before.iter().max().map_or(clean.len(), |m| first - m), y.clone()));
        }
        candidates.sort();
        for (_, y) in candidates.into_iter().take(PER_LOCAL) {
            found.push((x.clone(), y, body.clone(), (first, last)));
        }
    }
    Some((found, spans))
}

/// m2c's name for a local read off its stack home: `sp3C`.
fn home_name(name: &[char]) -> bool {
    name.len() > 2 && name.starts_with(&['s', 'p']) && name[2..].iter().all(char::is_ascii_hexdigit)
}

/// `_drop(source, span)`.
fn drop_decl(source: &[char], sp: (usize, usize)) -> Option<Edit> {
    let (start, stop) = sp;
    let first = source[..start].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    let last = source[stop..].iter().position(|&c| c == '\n').map(|p| p + stop)?;
    if rstrip(slice(source, first, start)).is_empty() && rstrip(slice(source, stop, last)).is_empty() && super::pattern_repairs::lstrip(slice(source, first, start)).is_empty() && super::pattern_repairs::lstrip(slice(source, stop, last)).is_empty() {
        return Some((first, last + 1, vec![]));
    }
    None
}

/// `variants(source, name, header='')`: `None` to keep the Python.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let (mut found, spans) = children(&part.clean, part.opening, part.end)?;
    found.sort_by_key(|item| item.3 .1 - item.3 .0);
    found.truncate(LIMIT);
    let edits = |items: &[&Found]| -> Text {
        let mut changes: Vec<Edit> = vec![];
        for (_, y, body, _) in items {
            for &(a, b) in body {
                changes.push((a, b, y.clone()));
            }
        }
        for (x, _, _, _) in items {
            let sp = spans.iter().find(|(n, _)| n == x).unwrap().1;
            if let Some(d) = drop_decl(source, sp) {
                changes.push(d);
            }
        }
        edit(source, &changes)
    };
    // The same merge with the other name left: m2c names a local for its stack home (`sp3C`), and IDO -O1 gives homes
    // downwards in declaration order, so where only the one merged away is so named, keeping it instead is offered first.
    let mut result: Vec<(String, Text)> = found
        .iter()
        .filter(|(x, y, _, _)| home_name(x) && !home_name(y))
        .filter_map(|(x, y, _, _)| {
            let declaration = spans.iter().find(|(n, _)| n == y)?.1;
            let mut changes: Vec<Edit> = occurrences(&part.clean, y, declaration.1, part.end).into_iter().map(|(a, b)| (a, b, x.clone())).collect();
            changes.push(drop_decl(source, declaration)?);
            changes.sort_by_key(|c| c.0);
            Some((FAMILY.to_string(), edit(source, &changes)))
        })
        .collect();
    result.extend(found.iter().map(|it| (FAMILY.to_string(), edits(&[it]))));
    let mut ys: Vec<&Text> = vec![];
    for it in &found {
        if !ys.contains(&&it.1) {
            ys.push(&it.1);
        }
    }
    for y in ys {
        let (mut group_, mut taken): (Vec<&Found>, Vec<(usize, usize)>) = (vec![], vec![]);
        for it in &found {
            if &it.1 != y
                || taken.iter().any(|&(a, b)| !(it.3 .1 <= a || b <= it.3 .0))
                || group_.iter().any(|o| o.0 == it.0)
            {
                continue;
            }
            group_.push(it);
            taken.push(it.3);
        }
        if group_.len() > 1 {
            result.push((FAMILY.to_string(), edits(&group_)));
        }
    }
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "dead_scratch_reuse.variants" => {
            Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)]))))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_home_named_local_too() {
        let src = "void f(void) {\n    s32 sp3C;\n    s32 i;\n\n    for (i = 0; i < 4; i++) {\n        use(i);\n    }\n    sp3C = count();\n    use(sp3C);\n    for (i = 0; i < 4; i++) {\n        use(i);\n    }\n}\n";
        let out = variants(&cs(src), &cs("f")).unwrap();
        let first: String = out[0].1.iter().collect();
        assert!(!first.contains("s32 i;") && first.contains("s32 sp3C;") && first.contains("for (sp3C = 0; sp3C < 4; sp3C++)"), "{first}");
    }
}
