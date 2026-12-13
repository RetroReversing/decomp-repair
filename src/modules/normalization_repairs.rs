//! normalization_repairs.py: bounded normalization/lifetime hypotheses (`call_returns`, `split_lifetimes`, `frame_gap`, `frame_variants`,
//! `variants`, `definition_before`). Imports `halfword_store_repairs` and is imported by it (a cycle): `variants` calls
//! `halfword_store_repairs::variants`, which calls [`definition_before`]. `context` and `extend_frame` (which mutates the caller's
//! list and dict) are left to Python. Anything the Python would raise (a missing function in `definition_before`, an `int(..., 0)`
//! of a leading-zero decimal, a value beyond 128 bits) answers `ni`.
use super::csource::blank;
use super::halfword_store_repairs;
use super::integer_repair_support::{edit, integer, locals_for, refs, view, Decl, View, IDENT};
use super::pattern_repairs::{finditer, group, re, rstrip, slice};
use super::wave21a_util::*;
use super::wave3_m_util::{fullmatch, grp};
use super::cs;
use std::collections::BTreeSet;

const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*";
const NARROW: &str = r"(?:s16|short|signed short)";

pub const FAMILIES: [&str; 4] = ["call_return_normalization", "split_narrow_lifetime", "spill_normalization", "halfword_store_normalization"];

fn signed(t: &[char]) -> bool {
    ["int", "s32", "signed int"].iter().any(|k| t.iter().copied().eq(k.chars()))
}

/// `context(source, name)`: the view and its `{name: decl}` (last declaration wins, first-seen order), unless asm and friends.
fn context(source: &[char], name: &[char]) -> Option<(View, Vec<(Text, Decl)>)> {
    let part = view(source, name)?;
    if re(r"\b(?:asm|__asm__|sizeof|typeof|__typeof__)\b").search(&part.clean, 0).is_some() {
        return None;
    }
    let mut out: Vec<(Text, Decl)> = vec![];
    for d in locals_for(&part) {
        let key = d.name(&part).to_vec();
        match out.iter_mut().find(|(k, _)| *k == key) {
            Some(slot) => slot.1 = d,
            None => out.push((key, d)),
        }
    }
    Some((part, out))
}

fn lookup<'a, T>(d: &'a [(Text, T)], key: &[char]) -> Option<&'a T> {
    d.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

fn has(hay: &[char], needle: &str) -> bool {
    let n = cs(needle);
    hay.windows(n.len()).any(|w| w == n.as_slice())
}

/// `definition_before(source, name, definition)`: `None` where the Python raises (no such function).
pub fn definition_before(source: &[char], name: &[char], definition: &[char]) -> Option<Text> {
    let part = view(source, name)?;
    let pat = re(&format!(r"\b{}\s*\(", esc(name)));
    let before = &part.clean[..part.opening];
    let header = pat.find_all(before).pop()?;
    let at = header[0].unwrap();
    let start = ";{}".chars().map(|c| part.clean[..at].iter().rposition(|&x| x == c).map_or(-1isize, |p| p as isize)).max().unwrap() + 1;
    let start = start as usize;
    let mut out = source[..start].to_vec();
    out.push('\n');
    out.extend_from_slice(definition);
    out.extend_from_slice(&source[start..]);
    Some(out)
}

/// `call_returns(source, name, header='')`.
pub fn call_returns(source: &[char], name: &[char], header: &[char]) -> Result<Vec<Text>, Bail> {
    let Some((part, declarations)) = context(source, name) else { return Ok(vec![]) };
    let fresh = "__repair_call_return";
    if has(source, fresh) || has(header, fresh) {
        return Ok(vec![]);
    }
    // One ordinary normalization followed immediately by a void setter. The other arguments must be a local pointer and a literal.
    let pattern = re(&format!(
        r"\b({IDENT})\s*=\s*\(\s*({NARROW})\s*\)\s*({IDENT})\s*;\s*({IDENT})\s*\(\s*({IDENT})\s*,\s*\1\s*,\s*({NUMBER})\s*\)\s*;"
    ));
    let body = part.body();
    let mut result = vec![];
    for hit in pattern.find_all(body) {
        let g = |k: usize| grp(body, &hit, k).unwrap();
        let (dest, narrow, value, callee, pointer, constant) = (g(1), g(2), g(3), g(4), g(5), g(6));
        let prefix = rstrip(&body[..hit[0].unwrap()]);
        if let Some(last) = prefix.last() {
            if !";{}".contains(*last) {
                continue;
            }
        }
        let (Some(dd), Some(vd)) = (lookup(&declarations, dest), lookup(&declarations, value)) else { continue };
        let dtype = dd.type_(&part);
        if !signed(dtype) {
            continue;
        }
        let vtype = vd.type_(&part);
        if !(signed(vtype) || vtype == cs("short").as_slice() || vtype == cs("s16").as_slice()) {
            continue;
        }
        // Reject ambiguous prototypes and local/shadowed callees, and keep the original callee declaration.
        let (c, p) = (esc(callee), esc(pointer));
        let mut hay = blank(header);
        hay.push('\n');
        hay.extend_from_slice(&part.clean[..part.opening]);
        let prototypes = finditer(
            &re(&format!(r"\bvoid\s+{c}\s*\(\s*((?:void|char|s32|u32|int)\s*\*)\s*,\s*{NARROW}\s*,\s*(?:s32|int)\s*\)\s*;")),
            &hay,
            0,
            hay.len(),
        );
        let pointers = re(&format!(r"(?:^|(?<=[;{{}}]))\s*(?:void|char|s32|u32|int)\s*\*\s*{p}\s*;")).find_all(body).len();
        let pointer_declarations = re(&format!(r"\b(?:void|char|s32|u32|int)\s*\*\s*{p}\s*(?=[;=,\[])")).find_all(body).len();
        if prototypes.len() != 1 || pointers != 1 || pointer_declarations != 1 || callee == name {
            continue;
        }
        if re(&format!(r"\b{c}\s*(?:=|;)|\(\s*\*\s*{c}\b|(?&)\s*{p}\b")).search(body, 0).is_some() {
            continue;
        }
        let typ = st(dtype);
        let definition = cs(&format!(
            "static inline {typ} {fresh}({} p, {typ} h){{h=({})h;{}(p,h,{});return h;}}\n",
            st(group(&hay, &prototypes[0], 1)),
            st(narrow),
            st(callee),
            st(constant)
        ));
        let (a, b) = (part.opening + 1 + hit[0].unwrap(), part.opening + 1 + hit[1].unwrap());
        let candidate = edit(source, &[(a, b, cs(&format!("{}={fresh}({},{});", st(dest), st(pointer), st(value))))]);
        // Insert after declarations/includes and before this definition, not at the top of the translation unit.
        result.push(definition_before(&candidate, name, &definition).ok_or(Bail)?);
        if result.len() == 4 {
            break;
        }
    }
    Ok(result)
}

/// `split_lifetimes(source, name)`.
pub fn split_lifetimes(source: &[char], name: &[char]) -> Vec<Text> {
    let Some((part, declarations)) = context(source, name) else { return vec![] };
    let fresh = "__repair_saved_narrow";
    if has(source, fresh) {
        return vec![];
    }
    let body = part.body();
    let o1 = part.opening + 1;
    let mut result = vec![];
    for (key, decl) in &declarations {
        if !signed(decl.type_(&part)) {
            continue;
        }
        let uses = refs(&part, decl);
        let k = esc(key);
        let casts = re(&format!(r"\(\s*({NARROW})\s*\)\s*\b{k}\b")).find_all(body);
        if casts.is_empty() {
            continue;
        }
        let first_read = o1 + casts[0][0].unwrap();
        // Start a new phase after the last earlier read. All remaining accesses must be simple assignments or signed halfword reads.
        let assignments = re(&format!(r"\b{k}\s*=\s*({IDENT})\s*;")).find_all(body);
        for assignment in &assignments {
            let pivot = o1 + assignment[0].unwrap();
            if pivot >= first_read {
                continue;
            }
            let tail: Vec<&(usize, usize)> = uses.iter().filter(|u| u.0 >= pivot).collect();
            let writes: Vec<_> = assignments.iter().filter(|h| o1 + h[0].unwrap() >= pivot).collect();
            if writes.is_empty() || writes.len() > 4 || writes.iter().any(|h| lookup(&declarations, grp(body, h, 1).unwrap()).is_none()) {
                continue;
            }
            let mut allowed: BTreeSet<usize> = writes.iter().map(|h| o1 + h[0].unwrap()).collect();
            allowed.extend(casts.iter().map(|h| o1 + h[1].unwrap() - key.len()));
            if tail.iter().any(|u| !allowed.contains(&u.0)) {
                continue;
            }
            let before = slice(&part.clean, o1, pivot);
            if re(&format!(r"\b{k}\s*(?:[+*/%&|^-]=|\+\+|--)|(?:\+\+|--)\s*\b{k}\b")).search(before, 0).is_some() {
                continue;
            }
            let previous = re(&format!(r"\b{k}\s*=(?!=)\s*[^;{{}}]+;")).find_all(before);
            if previous.is_empty() || previous.len() > 8 {
                continue;
            }
            // Mirror every earlier write: braces preserve an unbraced conditional's scope.
            let count = |t: &[char], c: char| t.iter().filter(|&&x| x == c).count();
            if previous.iter().any(|h| count(&before[..h[0].unwrap()], '(') != count(&before[..h[0].unwrap()], ')')) {
                continue;
            }
            let narrow = grp(body, &casts[0], 1).unwrap();
            let mut edits = vec![(decl.end, decl.end, cs(&format!("\n{} {fresh};", st(narrow))))];
            for h in &previous {
                let (s, e) = (o1 + h[0].unwrap(), o1 + h[1].unwrap());
                edits.push((s, e, cs(&format!("{{{}{fresh}=({}){};}}", st(&source[s..e]), st(narrow), st(key)))));
            }
            edits.extend(tail.iter().map(|u| (u.0, u.1, cs(fresh))));
            result.push(edit(source, &edits));
            break;
        }
        if result.len() == 4 {
            break;
        }
    }
    result
}

/// `int(text, 0)` for the literals `frame_gap`'s patterns admit: `Err` where Python raises or the value is beyond 128 bits.
fn int0(t: &[char]) -> Result<i128, Bail> {
    let (neg, digits) = match t.first() {
        Some('-') => (true, &t[1..]),
        _ => (false, t),
    };
    let s = st(digits);
    let v: i128 = if s.len() > 2 && (s.starts_with("0x") || s.starts_with("0X")) {
        i128::from_str_radix(&s[2..], 16).map_err(|_| Bail)?
    } else {
        let v: i128 = s.parse().map_err(|_| Bail)?;
        if s.len() > 1 && s.starts_with('0') && v != 0 {
            return Err(Bail);
        }
        v
    };
    Ok(if neg { -v } else { v })
}

/// `frame_gap(rows)`: a partial MIPS frame gap (`None`: not one). `Err`: the Python raises.
pub fn frame_gap(rows: &[[Text; 3]]) -> Result<Option<i128>, Bail> {
    if rows.is_empty() {
        return Ok(None);
    }
    let mut delta: Option<i128> = None;
    let mut unchanged = false;
    let mut offsets: Vec<i128> = vec![];
    let addiu = cs(r"addiu \$sp, \$sp, (-?0x[\da-f]+|-?\d+)");
    let spill = cs(r"(.+), (-?0x[\da-f]+|-?\d+)\(\$sp\)");
    for [marker, left, right] in rows {
        if ["<", ">", "|", "o"].iter().any(|m| marker.iter().copied().eq(m.chars())) {
            return Ok(None);
        }
        let is = |k: &str| marker.iter().copied().eq(k.chars());
        if is(" ") && re(r"\b(?:lw|sw|lh|sh|lhu)\b.*\(\$sp\)").search(left, 0).is_some() {
            unchanged = true;
        }
        if !is("s") {
            continue;
        }
        let a = fullmatch(&[&addiu], 0, left);
        let b = fullmatch(&[&addiu], 0, right);
        if let (Some(a), Some(b)) = (&a, &b) {
            let gap = int0(grp(left, a, 1).unwrap())?.abs() - int0(grp(right, b, 1).unwrap())?.abs();
            if delta.is_some() && delta != Some(gap) {
                return Ok(None);
            }
            delta = Some(gap);
        } else {
            let a = fullmatch(&[&spill], 0, left);
            let b = fullmatch(&[&spill], 0, right);
            let (Some(a), Some(b)) = (a, b) else { return Ok(None) };
            if grp(left, &a, 1) != grp(right, &b, 1) {
                return Ok(None);
            }
            // Defer consistency until the prologue has supplied its gap.
            offsets.push(int0(grp(left, &a, 2).unwrap())? - int0(grp(right, &b, 2).unwrap())?);
        }
    }
    Ok(match delta {
        Some(d) if unchanged && 0 < d && d <= 64 && d % 8 == 0 && offsets.iter().all(|&o| o == 0 || o == d) => Some(d),
        _ => None,
    })
}

/// `frame_variants(source, name, rows)`.
pub fn frame_variants(source: &[char], name: &[char], rows: &[[Text; 3]]) -> Result<Vec<Text>, Bail> {
    let gap = frame_gap(rows)?;
    let ctx = context(source, name);
    let fresh = "__repair_spill_normalize";
    let (Some(gap), Some((part, declarations))) = (gap, ctx) else { return Ok(vec![]) };
    if has(source, fresh) {
        return Ok(vec![]);
    }
    let body = part.body();
    let o1 = part.opening + 1;
    let mut sites: Vec<(usize, usize, Text)> = vec![];
    // Narrow only values subsequently masked to low 15 bits: every bit the expression observes is preserved.
    // (`integer` is `None` beyond 128 bits: such a mask is over 0x7fff.)
    for hit in re(&format!(r"\b({IDENT})\s*&=\s*({NUMBER})\s*;")).find_all(body) {
        let v = grp(body, &hit, 1).unwrap();
        if lookup(&declarations, v).is_some_and(|d| signed(d.type_(&part)))
            && integer(grp(body, &hit, 2).unwrap()).is_some_and(|n| 0 < n && n <= 0x7fff)
        {
            let a = o1 + hit[0].unwrap();
            sites.push((a, a, cs(&format!("{}={fresh}({});", st(v), st(v)))));
        }
    }
    for hit in re(&format!(r"\(\s*({IDENT})\s*&\s*({NUMBER})\s*\)")).find_all(body) {
        let v = grp(body, &hit, 1).unwrap();
        if lookup(&declarations, v).is_some_and(|d| signed(d.type_(&part)))
            && integer(grp(body, &hit, 2).unwrap()).is_some_and(|n| 0 < n && n <= 0x7fff)
        {
            let a = o1 + hit[2].unwrap();
            sites.push((a, a + v.len(), cs(&format!("{fresh}({})", st(v)))));
        }
    }
    sites.sort();
    sites.dedup();
    let sites: Vec<_> = sites[sites.len().saturating_sub(12)..].to_vec();
    let needed = (gap / 8) as usize;
    if sites.len() < needed {
        return Ok(vec![]);
    }
    let definition = cs(&format!("static inline short {fresh}(int x){{x=(unsigned int)x<<16;x=(int)x>>16;return x;}}\n"));
    let mut result: Vec<Text> = vec![];
    let counts = dedup(vec![needed, 1, needed.min(2)]);
    let n = sites.len();
    for count in counts {
        let mid = (n / 2).saturating_sub(count / 2);
        let windows: [Vec<(usize, usize, Text)>; 3] = [
            sites[n.saturating_sub(count)..].to_vec(),
            sites[..count.min(n)].to_vec(),
            sites[mid.min(n)..].iter().take(count).cloned().collect(),
        ];
        for chosen in windows {
            if chosen.len() == count {
                result.push(definition_before(&edit(source, &chosen), name, &definition).ok_or(Bail)?);
            }
        }
    }
    let mut result = dedup(result);
    result.truncate(8);
    Ok(result)
}

/// `variants(source, name, header='', arch=None)`.
pub fn variants(source: &[char], name: &[char], header: &[char], arch: Option<&[char]>) -> Result<Vec<(&'static str, Text)>, Bail> {
    let mut out = halfword_store_repairs::variants(source, name, header, arch)?;
    out.extend(call_returns(source, name, header)?.into_iter().map(|c| ("call_return_normalization", c)));
    out.extend(split_lifetimes(source, name).into_iter().map(|c| ("split_narrow_lifetime", c)));
    Ok(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{i, items, list, s, text};
    let header = |k: usize| a.get(k).map_or(vec![], |h| if *h == "none" { vec![] } else { text(h) });
    let arch = |k: usize| a.get(k).and_then(|x| arch_of(x));
    if a.is_empty() || a.iter().take(2).any(|x| *x == "none") {
        return Some("ni".into());
    }
    let bail = |r: Result<String, Bail>| r.unwrap_or_else(|_| "ni".into());
    Some(match name {
        "normalization_repairs.variants" => bail(variants(&text(a[0]), &text(a[1]), &header(2), arch(3).as_deref()).map(|r| encode(&r))),
        "normalization_repairs.call_returns" => bail(call_returns(&text(a[0]), &text(a[1]), &header(2)).map(|r| list(&r, |t| s(t)))),
        "normalization_repairs.split_lifetimes" => list(&split_lifetimes(&text(a[0]), &text(a[1])), |t| s(t)),
        "normalization_repairs.definition_before" if a.len() == 3 => match definition_before(&text(a[0]), &text(a[1]), &text(a[2])) {
            Some(t) => s(&t),
            None => "ni".into(),
        },
        "normalization_repairs.frame_gap" | "normalization_repairs.frame_variants" => {
            let is_gap = name.ends_with("gap");
            let rows: Vec<[Text; 3]> = items(a[if is_gap { 0 } else { 2 }])
                .iter()
                .map(|r| {
                    let p = items(r);
                    [text(p[0]), text(p[1]), text(p[2])]
                })
                .collect();
            if is_gap {
                bail(frame_gap(&rows).map(|g| g.map_or("none".to_string(), i)))
            } else {
                bail(frame_variants(&text(a[0]), &text(a[1]), &rows).map(|r| list(&r, |t| s(t))))
            }
        }
        _ => "ni".into(),
    })
}
