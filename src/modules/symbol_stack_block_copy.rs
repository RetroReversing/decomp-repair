//! symbol_stack_block_copy.py: m2c's separate stack words/halves/bytes copied from one symbol, written as one
//! `__builtin_memcpy`. `variants` answers `None` ("keep the Python") only where Python raises: an offset spelled as a
//! decimal with a leading zero (`int(x, 0)`), or a slot/index too large for 128 bits.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, lstrip, re, re_m, slice, Edit};
use super::wave3_m_util::int0;
use super::{cs, escape};
use std::collections::BTreeMap;

type Text = Vec<char>;
const FAMILY: &str = "symbol_stack_block_copy";
const IDENT: &str = r"[A-Za-z_]\w*";
const NUMBER: &str = r"(?:0[xX][0-9A-Fa-f]+|\d+)";
const SIZES: [(&str, i128); 14] = [
    ("s8", 1), ("u8", 1), ("s16", 2), ("u16", 2), ("s32", 4), ("u32", 4), ("f32", 4), ("M2C_UNK", 4), ("M2C_UNK8", 1),
    ("M2C_UNK16", 2), ("M2C_UNK32", 4), ("char", 1), ("short", 2), ("int", 4),
];
const SIZES_LEN: usize = 14;

fn size_of(t: &[char]) -> i128 {
    let t: String = t.iter().collect();
    SIZES.iter().find(|(k, _)| *k == t).unwrap().1
}
fn type_alt() -> String {
    let mut names: Vec<&str> = SIZES.iter().map(|(k, _)| *k).collect();
    names.sort_by_key(|k| std::cmp::Reverse(k.chars().count()));
    names.join("|")
}

#[derive(Clone)]
struct M {
    s: usize,
    e: usize,
    caps: Vec<Option<usize>>,
}
impl M {
    fn g<'a>(&self, t: &'a [char], k: usize) -> Option<&'a [char]> {
        match (self.caps[2 * k], self.caps[2 * k + 1]) {
            (Some(a), Some(b)) => Some(&t[a..b]),
            _ => None,
        }
    }
}
fn ms(t: &[char], r: &crate::pyre::Regex, lo: usize, hi: usize) -> Vec<M> {
    finditer(r, t, lo, hi).into_iter().map(|c| M { s: c[0].unwrap(), e: c[1].unwrap(), caps: c }).collect()
}
fn hex(t: &[char]) -> Option<i128> {
    super::pattern_repairs::py_int(t, 16)
}

type Run = (i128, i128, Vec<M>);
type R<T> = Result<T, ()>;

fn runs(clean: &[char], copies: &[M], declared: &BTreeMap<i128, M>) -> R<Vec<Run>> {
    let mut out: Vec<Run> = vec![];
    let mut k = 0;
    while k < copies.len() {
        let (mut run, mut size, mut base): (Vec<M>, i128, i128) = (vec![], 0, 0);
        for copy in &copies[k..] {
            let slot = hex(copy.g(clean, 2).unwrap()).ok_or(())?;
            let Some(declaration) = declared.get(&slot) else { break };
            let width = size_of(copy.g(clean, 5).unwrap());
            let index = match copy.g(clean, 3) {
                Some(i) => super::pattern_repairs::py_int(i, 10).ok_or(())?,
                None => 0,
            };
            let at = slot + index * size_of(declaration.g(clean, 1).unwrap());
            if !run.is_empty() && (copy.s != run.last().unwrap().e || copy.g(clean, 4) != run[0].g(clean, 4)) {
                break;
            }
            if run.is_empty() {
                base = at;
            }
            let off = int0(copy.g(clean, 6).unwrap())?;
            if off != Some(size as u128) || at != base + size {
                break;
            }
            run.push(copy.clone());
            size += width;
        }
        if run.len() > 1 && (size > 4 || (size == 3 && run.len() == 3)) {
            k += run.len();
            out.push((base, size, run));
        } else {
            k += 1;
        }
    }
    Ok(out)
}

#[allow(clippy::too_many_arguments)]
fn buffer(source: &[char], clean: &[char], low: usize, high: usize, declared: &BTreeMap<i128, M>, base: i128, longest: i128, runs: &[&Run]) -> R<Option<Vec<Edit>>> {
    if !declared.contains_key(&base) || base % 4 != 0 || declared[&base].g(clean, 2) != Some(&['s', 'p'][..]) {
        return Ok(None);
    }
    let inside: Vec<i128> = declared.keys().copied().filter(|&s| base <= s && s < base + longest).collect();
    // One array already declared wide enough for every run: only the element copies change, and whatever else the body
    // does with the array stays (a transform whose copied vector is overwritten by element afterwards: 6220 -> 4618).
    let declaration = &declared[&base];
    let count = declaration.g(clean, 4).and_then(|c| super::pattern_repairs::py_int(c, 10));
    if inside.len() == 1 && count.is_some_and(|n| n * size_of(declaration.g(clean, 1).unwrap()) >= longest) {
        let local: String = declaration.g(clean, 2).unwrap().iter().chain(declaration.g(clean, 3).unwrap()).collect();
        let edits = runs
            .iter()
            .map(|r| {
                let (size, run) = (r.1, &r.2);
                let mut text = run[0].g(clean, 1).unwrap().to_vec();
                text.extend(cs(&format!("__builtin_memcpy({local}, &")));
                text.extend_from_slice(run[0].g(clean, 4).unwrap());
                text.extend(cs(&format!(", {size});\n")));
                (run[0].s, run.last().unwrap().e, text)
            })
            .collect();
        return Ok(Some(edits));
    }
    let copies: Vec<&M> = runs.iter().flat_map(|r| r.2.iter()).collect();
    let mut uses: Vec<Edit> = vec![];
    let region = slice(clean, low, high);
    for &slot in &inside {
        let mut local_chars = declared[&slot].g(clean, 2).unwrap().to_vec();
        local_chars.extend_from_slice(declared[&slot].g(clean, 3).unwrap());
        let local: String = local_chars.iter().collect();
        let pat = re(&format!(r"(?<![\w.>])(?P<amp>(?&)\s*)?{}\b", local));
        for u in ms(region, &pat, 0, region.len()) {
            let at = low + u.s;
            let d = &declared[&slot];
            if (d.s <= at && at < d.e) || copies.iter().any(|c| c.s <= at && at < c.e) {
                continue;
            }
            let rest = lstrip(slice(clean, low + u.e, clean.len()));
            let after = rest.first().copied();
            if slot != base || matches!(after, Some('[') | Some('=') | Some('.') | Some('+') | Some('-')) {
                return Ok(None);
            }
            uses.push((at, low + u.e, cs(&local)));
        }
    }
    let any_slot = re_m(r"^[ \t]*(?:struct[ \t]+)?\w+[ \t*]+(?:unk)?sp([0-9A-F]+)\b[^;\n(]*;");
    let mut later: Vec<i128> = vec![];
    for h in any_slot.find_all(region) {
        later.push(hex(&region[h[2].unwrap()..h[3].unwrap()]).ok_or(())?);
    }
    later.sort();
    later.dedup();
    let following: Vec<i128> = later.into_iter().filter(|&s| s >= base + longest).collect();
    let room = following.first().map_or((longest + 3) / 4 * 4, |f| f - base);
    let local = format!("sp{base:X}");
    let head = &declared[&base];
    let line = slice(source, head.s, head.e);
    let lead = line.len() - line.iter().skip_while(|&&c| c == ' ' || c == '\t').count();
    let mut t = line[..lead].to_vec();
    t.extend(cs(&format!("s32 {local}[{}];\n", (room + 3) / 4)));
    let mut edits: Vec<Edit> = vec![(head.s, head.e, t)];
    for &slot in &inside {
        if slot != base {
            edits.push((declared[&slot].s, declared[&slot].e, vec![]));
        }
    }
    for (_, size, run) in runs.iter().map(|r| (&r.0, &r.1, &r.2)) {
        let first = &run[0];
        let mut t = first.g(clean, 1).unwrap().to_vec();
        t.extend(cs(&format!("__builtin_memcpy({local}, &")));
        t.extend_from_slice(first.g(clean, 4).unwrap());
        t.extend(cs(&format!(", {size});\n")));
        edits.push((first.s, run.last().unwrap().e, t));
    }
    edits.extend(uses);
    Ok(Some(edits))
}

fn triple(clean: &[char], head: Option<&M>, runs: &[&Run]) -> R<Option<Vec<Edit>>> {
    let Some(head) = head else { return Ok(None) };
    let Some(count) = head.g(clean, 4) else { return Ok(None) };
    if int0(count)? != Some(3) || size_of(head.g(clean, 1).unwrap()) != 1 {
        return Ok(None);
    }
    let slot: String = head.g(clean, 3).unwrap().iter().collect();
    let local = format!("sp{slot}");
    let record = "__repair_bytes3";
    let mut edits = vec![];
    for (_, _, run) in runs.iter().map(|r| (&r.0, &r.1, &r.2)) {
        let first = &run[0];
        let indent: String = first.g(clean, 1).unwrap().iter().collect();
        let sym: String = first.g(clean, 4).unwrap().iter().collect();
        edits.push((first.s, run.last().unwrap().e, cs(&format!("{indent}*({record} *) {local} = *({record} *) &{sym};\n"))));
    }
    Ok(Some(edits))
}

/// Whether every path through `rest` sets `name` before it can read it: its first mention is an assignment in a block that
/// `rest` starts in, with no jump or label before it. (`never_read_after` refuses a function with any later `goto`.)
fn set_first(rest: &[char], name: &[char]) -> bool {
    let n: String = escape(name).iter().collect();
    let Some(m) = re(&format!(r"(?<![\w.>]){n}\b")).search(rest, 0) else { return false };
    let (a, b) = (m[0].unwrap(), m[1].unwrap());
    let before = &rest[..a];
    let (mut depth, mut least) = (0i64, 0i64);
    for &c in before {
        depth += i64::from(c == '{') - i64::from(c == '}');
        least = least.min(depth);
    }
    let value: Text = rest[b..].iter().copied().take_while(|&c| c != ';').collect();
    depth == least
        && before.iter().rev().find(|c| !c.is_whitespace()).is_some_and(|c| matches!(c, ';' | '{' | '}'))
        && re(r"\b(?:goto|break|continue|case|default)\b|[;{}]\s*[A-Za-z_]\w*\s*:").search(before, 0).is_none()
        && re(r"\s*=(?!=)").match_at(&value, 0).is_some()
        && re(&format!(r"(?<![\w.>]){n}\b")).search(&value, 0).is_none()
}

/// The function with each `t = M2C_FIELD(&S, T *, 0); sp18 = t;` as `sp18 = M2C_FIELD(&S, T *, 0);`, for a `t` not read again:
/// a search can have taken the copy's first word through a temporary, and joining it alone scores worse.
fn joined(source: &[char], name: &[char]) -> Option<Text> {
    let part = view(source, name)?;
    let ty = type_alt();
    let staged = re_m(&format!(
        r"^([ \t]*)({IDENT})\s*=\s*((?:\([^()\n]*\)\s*)?M2C_FIELD\(&{IDENT},\s*(?:{ty})\s*\*,\s*{NUMBER}\));[ \t]*\n[ \t]*((?:unk)?sp[0-9A-F]+(?:\[\d+\])?)\s*=\s*\2;[ \t]*\n"
    ));
    let mut edits: Vec<Edit> = vec![];
    for m in ms(&part.clean, &staged, part.opening, part.end) {
        let temporary = m.g(&part.clean, 2)?;
        if set_first(&part.clean[m.e..part.end], temporary) || super::rules::never_read_after(&part.clean, part.opening, part.end, m.e, temporary) {
            let t = |k: usize| m.g(source, k).unwrap().iter().collect::<String>();
            edits.push((m.s, m.e, cs(&format!("{}{} = {};\n", t(1), t(4), t(3)))));
        }
    }
    (!edits.is_empty()).then(|| edit(source, &edits))
}

/// `variants(source, name)`; `None`: Python raises here, keep it.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let found = block_copy(source, name)?;
    if !found.is_empty() {
        return Some(found);
    }
    match joined(source, name) {
        Some(text) => block_copy(&text, name),
        None => Some(found),
    }
}

fn block_copy(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let _ = (escape, SIZES_LEN);
    let part = view(source, name);
    let Some(part) = part else { return Some(vec![]) };
    if !super::pattern_repairs::contains(source, "M2C_FIELD(&") {
        return Some(vec![]);
    }
    let (clean, low, high) = (&part.clean, part.opening, part.end);
    let ty = type_alt();
    let decl = re_m(&format!(r"^[ \t]*(?P<type>{ty})[ \t]+(?P<name>(?:unk)?sp)(?P<slot>[0-9A-F]+)(?:\[(?P<count>{NUMBER})\])?;(?:[ \t]*/\*[^\n]*\*/)?[ \t]*\n"));
    let copy = re_m(&format!(
        r"^(?P<indent>[ \t]*)(?:unk)?sp(?P<slot>[0-9A-F]+)(?:\[(?P<index>\d+)\])?\s*=\s*(?:\([^()\n]*\)\s*)?M2C_FIELD\(&(?P<symbol>{IDENT}),\s*(?P<type>{ty})\s*\*,\s*(?P<off>{NUMBER})\);[ \t]*\n"
    ));
    let mut declared: BTreeMap<i128, M> = BTreeMap::new();
    for h in ms(clean, &decl, low, high) {
        declared.insert(hex(h.g(clean, 3).unwrap())?, h);
    }
    let copies = ms(clean, &copy, low, high);
    let found = runs(clean, &copies, &declared).ok()?;
    if found.is_empty() {
        return Some(vec![]);
    }
    let mut edits: Vec<Edit> = vec![];
    let mut bases: Vec<i128> = found.iter().map(|r| r.0).collect();
    bases.sort();
    bases.dedup();
    for (number, &base) in bases.iter().enumerate() {
        let own: Vec<&Run> = found.iter().filter(|r| r.0 == base).collect();
        let longest = own.iter().map(|r| r.1).max().unwrap();
        if number + 1 < bases.len() && base + longest > bases[number + 1] {
            return Some(vec![]);
        }
        let step = if longest == 3 {
            triple(clean, declared.get(&base), &own).ok()?
        } else {
            buffer(source, clean, low, high, &declared, base, longest, &own).ok()?
        };
        match step {
            None => return Some(vec![]),
            Some(e) => edits.extend(e),
        }
    }
    let mut child = edit(source, &edits);
    let typedef = "typedef struct { signed char b[3]; } __repair_bytes3;\n";
    if super::pattern_repairs::contains(&child, "__repair_bytes3 *)") && !super::pattern_repairs::contains(&child, typedef) {
        let f_start = super::csource::find(&child, name).unwrap().0;
        let at = child[..f_start].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let mut next = child[..at].to_vec();
        next.extend(cs(typedef));
        next.extend_from_slice(&child[at..]);
        child = next;
    }
    Some(vec![(cs(FAMILY), child)])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "symbol_stack_block_copy.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            None => "ni".to_string(),
            Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
        }),
        _ => None,
    }
}

#[cfg(test)]
mod joined_tests {
    use super::*;

    const SOURCE: &str = "void f(void) {\n    s32 t;\n    s32 sp18;\n    s32 sp1C;\n    s16 sp20;\n    t = M2C_FIELD(&gName, s32 *, 0);\n    sp18 = t;\n    sp1C = M2C_FIELD(&gName, s32 *, 4);\n    sp20 = M2C_FIELD(&gName, s16 *, 8);\n    t = g(&sp18);\n    h(t);\n}\n";

    #[test]
    fn a_first_word_through_a_temporary_is_part_of_the_copy() {
        let children = |x: &str| variants(&cs(x), &['f']).unwrap().into_iter().map(|(_, t)| t.iter().collect::<String>()).collect::<Vec<_>>();
        let out = children(SOURCE);
        assert!(out.len() == 1 && out[0].contains("    __builtin_memcpy(sp18, &gName, 10);\n    t = g(sp18);\n"), "{out:?}");
        assert!(children(&SOURCE.replace("t = g(&sp18)", "g(&sp18)")).is_empty(), "the temporary is read");
        // set again before a later jump, after the arm the copy stands in
        let arm = SOURCE.replace("    t = M2C", "    if (a) {\n    t = M2C").replace("    t = g", "    } else {\n        k();\n    }\n    t = g").replace("    h(t);", "    if (t) {\n        goto out;\n    }\n    h(t);\nout:\n    k();");
        assert_eq!(children(&arm).len(), 1);
        assert!(children(&arm.replace("        k();\n    }", "        goto out;\n    }")).is_empty(), "a path past the assignment");
    }
}
