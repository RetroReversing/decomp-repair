//! lifetime_repairs.py: bounded index, scalar-lifetime and alias-load hypotheses.
use super::csource::{blank, find, find_char, sub};
use super::{cs, escape, rx};
use crate::pyre::Regex;
use crate::scan::py_isspace;

type Text = Vec<char>;

const ID: &str = r"[A-Za-z_]\w*";
const NUM: &str = r"(?:0x[0-9A-Fa-f]+|[0-9]+)";

fn g<'a>(t: &'a [char], c: &[Option<usize>], n: usize) -> &'a [char] {
    &t[c[2 * n].unwrap()..c[2 * n + 1].unwrap()]
}

fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

fn contains(t: &[char], sub: &[char]) -> bool {
    sub.is_empty() || t.windows(sub.len()).any(|w| w == sub)
}

type Edit = (usize, usize, Text);

/// Does `seg` close a block it did not open?
fn leaves_block(seg: &[char]) -> bool {
    let mut depth = 0i64;
    for &c in seg {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth < 0 {
                    return true;
                }
            }
            _ => {}
        }
    }
    false
}

/// Whether m2c's frame slot `sp44` lies above one whose address is taken: it may be a member of that object, read
/// through the pointer, and a split of its lifetime would drop the store.
fn in_escaped_object(var: &[char], body: &[char]) -> bool {
    let slot = |n: &[char]| n.strip_prefix(&['s', 'p']).and_then(|hex| i64::from_str_radix(&hex.iter().collect::<String>(), 16).ok());
    let Some(at) = slot(var) else { return false };
    rx(&[&cs(r"(?<![\w\)\]]\s)(?<![\w\)\]&])(?&)\s*(sp[0-9A-F]+)\b")], 0)
        .find_all(body)
        .iter()
        .any(|m| slot(g(body, m, 1)).map_or(false, |low| low < at))
}

/// Whether every value `index` can hold fits `u8` or `u16`: each time it is set, it is masked to that, cast to it,
/// read through such a pointer or a small constant (and `++`/`--` never touch it), so the cast drops nothing.
fn fits(clean: &[char], index: &[char], typ: &str) -> bool {
    let word: String = escape(index).iter().collect();
    let written = rx(&[&cs(&format!(r"(?<![\w.>]){word}\s*=(?!=)\s*([^;{{}}]*);"))], 0);
    let other = rx(&[&cs(&format!(r"(?<![\w.>]){word}\s*(?:\+\+|--|(?:<<|>>|[-+*/%&|^])=)|(?:\+\+|--)\s*{word}\b|(?&)\s*{word}\b\s*[),;]"))], 0);
    let (top, mask, types) = if typ == "u8" { (0xFF, "0xFF", "u8") } else { (0xFFFF, "0xFFFF|0xFF", "u8|u16") };
    let narrow = rx(&[&cs(&format!(
        r"\A(?:\((?:{types})\)\s*[\w.>-]+|\*\s*\(\s*(?:{types})\s*\*\s*\)[^;]*|M2C_FIELD\([^;]*,\s*(?:{types})\s*\*\s*,[^;]*\)|[^;?]*&\s*(?:{mask})U?|\(\s*[^;?]*&\s*(?:{mask})U?\s*\))\s*\Z"
    ))], 0);
    let sets = written.find_all(clean);
    !sets.is_empty()
        && other.search(clean, 0).is_none()
        && sets.iter().all(|m| {
            let value = g(clean, m, 1);
            let text: String = value.iter().collect();
            text.trim().parse::<i64>().is_ok_and(|n| (0..=top).contains(&n)) || narrow.search(value, 0).is_some() && !text.contains('|') && !text.contains('+')
        })
}

/// Whether no store in `prefix` can write the field `load` reads: each sets a local of the function's own, or a field
/// of the same `base` eight bytes or more away.
fn apart(prefix: &[char], load: &[char], base: &[char], clean: &[char]) -> bool {
    let number = |t: &str| t.strip_prefix("0x").map_or_else(|| t.parse::<i64>().ok(), |h| i64::from_str_radix(h, 16).ok());
    let base: String = base.iter().collect();
    let load: String = load.iter().collect();
    let Some(mine) = load.trim_end().trim_end_matches(')').rsplit('+').next().and_then(|n| number(n.trim())) else { return false };
    let stores = rx(&[&cs(r"([^;{}]*?)(?<![=!<>])(?:(?:<<|>>|[-+*/%&|^])?=(?!=)|\+\+|--)")], 0);
    let field = rx(&[&cs(&format!(
        r"\A\s*(?:M2C_FIELD\(\s*({ID})\s*,[^,]+,\s*({NUM})\s*\)|\*\s*\([\w ]+\*+\)\s*\(\s*\(\s*(?:char|s8|u8)\s*\*\s*\)\s*({ID})\s*\+\s*({NUM})\s*\))\s*\Z"
    ))], 0);
    let local = rx(&[&cs(&format!(r"\A\s*({ID})\s*\Z"))], 0);
    stores.find_all(prefix).iter().all(|m| {
        let place = g(prefix, m, 1);
        if let Some(found) = local.match_at(place, 0) {
            let name: String = g(place, &found, 1).iter().collect();
            let declared = rx(&[&cs(&format!(r"(?<!extern\s)\b(?!return\b|extern\b)[A-Za-z_]\w*[\s*]+{name}\s*;"))], 0);
            return name != base && declared.search(clean, 0).is_some();
        }
        field.match_at(place, 0).is_some_and(|found| {
            let (at, offset) = if found[2].is_some() { (1, 2) } else { (3, 4) };
            let same: String = g(place, &found, at).iter().collect();
            let other: String = g(place, &found, offset).iter().collect();
            same == base && number(&other).is_some_and(|o| (o - mine).abs() >= 8)
        })
    })
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let hi = span.1.min(clean.len());
    let o = find_char(&clean[..hi], '{', span.0);
    if o < 0 {
        return vec![];
    }
    let opening = o as usize;
    let body = &clean[opening..hi.max(opening)];
    if contains(body, &['#']) || rx(&[&cs(r"\bvolatile\b")], 0).search(&clean, 0).is_some() {
        return vec![];
    }
    let mut out: Vec<(Text, Text)> = vec![];
    let mut emit = |family: &str, mut edits: Vec<Edit>, out: &mut Vec<(Text, Text)>| {
        edits.sort();
        let mut text = source.to_vec();
        for (a, b, value) in edits.iter().rev() {
            text = cat(&[&text[..opening + a], value, &text[(opening + b).min(text.len())..]]);
        }
        let fam = cs(family);
        if text != source && !out.iter().any(|(f, t)| *f == fam && *t == text) {
            out.push((fam, text));
        }
    };
    let pre = &clean[..opening];
    let arrays: Vec<Text> = rx(&[&cs(&format!(r"\bextern\s+(?:[A-Za-z_]\w*\s+)+({ID})\s*\[\s*\]\s*;"))], 0)
        .find_all(pre)
        .iter()
        .map(|m| g(pre, m, 1).to_vec())
        .collect();
    let mut indices: Vec<((Text, Text), Vec<Vec<Option<usize>>>)> = vec![];
    for hit in rx(&[&cs(&format!(r"\b({ID})\s*\[\s*({ID})\s*\]"))], 0).find_all(body) {
        let key = (g(body, &hit, 1).to_vec(), g(body, &hit, 2).to_vec());
        if arrays.contains(&key.0) {
            match indices.iter_mut().find(|(k, _)| *k == key) {
                Some((_, v)) => v.push(hit),
                None => indices.push((key, vec![hit])),
            }
        }
    }
    for ((_, index), hits) in indices.iter().take(2) {
        for (typ, builtin) in [("u16", "unsigned short"), ("u8", "unsigned char")] {
            // a cast that drops bits reads another element
            if !fits(&clean, index, typ) {
                continue;
            }
            let edits = hits
                .iter()
                .map(|h| (h[4].unwrap(), h[5].unwrap(), cat(&[&cs("("), &cs(builtin), &cs(")"), index])))
                .collect();
            emit("array_index_width", edits, &mut out);
        }
    }
    // Split a simple scalar's later definition and uses until its next independent definition.
    let decl = rx(&[&cs(&format!(r"\b(f32|f64|float|double)\s+({ID})\s*;"))], 0);
    let split_count = |out: &Vec<(Text, Text)>| out.iter().filter(|(f, _)| *f == cs("split_scalar_lifetime")).count();
    for d in decl.find_all(body) {
        let var = g(body, &d, 2).to_vec();
        let de = d[1].unwrap();
        let esc = escape(&var);
        if rx(&[&cs(r"(?&)\s*"), &esc, &cs(r"\b")], 0).search(body, 0).is_some() || in_escaped_object(&var, body) {
            continue;
        }
        let word = rx(&[&cs(r"\b"), &esc, &cs(r"\b")], 0);
        let after = &body[de..];
        let defre = rx(&[&cs(r"\b"), &esc, &cs(r"\s*=(?!=)([^;{}]*);")], 0);
        let defs: Vec<_> = defre.find_all(after).into_iter().filter(|m| word.search(g(after, m, 1), 0).is_none()).collect();
        for i in 1..3usize {
            if i >= defs.len() {
                break;
            }
            let m = &defs[i];
            let start = de + m[0].unwrap();
            let end = if i + 1 < defs.len() { de + defs[i + 1][0].unwrap() } else { body.len() };
            let seg = &body[start..end];
            // a segment that runs out of the block its definition is in reaches reads that another definition (the other
            // arm of an `if`, an earlier set) also reaches: renaming them leaves that value unread
            if leaves_block(seg) {
                continue;
            }
            // the definition that ends it must run wherever this one did, or a read past it may still need this value
            let plain = |at: usize| matches!(body[..at].iter().rev().find(|c| !c.is_whitespace()), Some(';' | '{' | '}'));
            let level: i64 = seg.iter().map(|&c| i64::from(c == '{') - i64::from(c == '}')).sum();
            if level != 0 || !plain(start) || !plain(end) {
                continue;
            }
            if rx(&[&cs(r"\b(?:for|while|goto|switch)\b")], 0).search(seg, 0).is_some() {
                continue;
            }
            let fresh = cat(&[&cs("__repair_"), &var, &cs(&format!("_{i}"))]);
            if rx(&[&cs(r"\b"), &escape(&fresh), &cs(r"\b")], 0).search(&clean, 0).is_some() {
                continue;
            }
            let hits = word.find_all(seg);
            let mut edits: Vec<Edit> = vec![(de, de, cat(&[&cs("\n"), g(body, &d, 1), &cs(" "), &fresh, &cs(";")]))];
            edits.extend(hits.iter().map(|h| (start + h[0].unwrap(), start + h[1].unwrap(), fresh.clone())));
            emit("split_scalar_lifetime", edits, &mut out);
        }
        if split_count(&out) >= 4 {
            break;
        }
    }
    // Capture a repeated pointer field at an enclosing block's start, before stores in that block.
    let load = rx(
        &[&cs(&format!(
            r"\*\s*\(\s*void\s*\*\s*\*\s*\)\s*\(\s*\(\s*(?:char|s8|u8)\s*\*\s*\)\s*({ID})\s*\+\s*{NUM}\s*\)"
        ))],
        0,
    );
    let mut groups: Vec<((Text, usize), Vec<Vec<Option<usize>>>)> = vec![];
    for hit in load.find_all(body) {
        let mut stack: Vec<usize> = vec![];
        for (pos, &ch) in body[..hit[0].unwrap()].iter().enumerate() {
            if ch == '{' {
                stack.push(pos);
            } else if ch == '}' && !stack.is_empty() {
                stack.pop();
            }
        }
        if let Some(&blk) = stack.last() {
            let whole: Text = body[hit[0].unwrap()..hit[1].unwrap()].iter().copied().filter(|&c| !py_isspace(c)).collect();
            let key = (whole, blk);
            match groups.iter_mut().find(|(k, _)| *k == key) {
                Some((_, v)) => v.push(hit),
                None => groups.push((key, vec![hit])),
            }
        }
    }
    let fresh = cs("__repair_early_ptr");
    for ((_, block), hits) in groups.iter() {
        if hits.len() < 2 {
            continue;
        }
        let first = &hits[0];
        let prefix = &body[block + 1..first[0].unwrap()];
        let prefix = sub(&rx(&[&cs(r"\bM2C_FIELD\s*\(\s*$")], 0), prefix, &[]);
        if !apart(&prefix, &body[first[0].unwrap()..first[1].unwrap()], g(body, first, 1), &clean)
            || prefix.iter().filter(|&&c| c == '=').count() < 2
            || rx(&[&cs(r"\b"), &escape(g(body, first, 1)), &cs(r"\b")], 0).search(&prefix, 0).is_none()
        {
            continue;
        }
        if rx(&[&cs(&format!(r"\b{ID}\s*\(|\b(?:for|while|goto|return)\b"))], 0).search(&prefix, 0).is_some() {
            continue;
        }
        if contains(&clean, &fresh) {
            continue;
        }
        let expr = source[opening + first[0].unwrap()..opening + first[1].unwrap()].to_vec();
        let last = hits.last().unwrap();
        let sets: [Vec<&Vec<Option<usize>>>; 2] = [vec![last], hits.iter().collect()];
        for reps in sets {
            let mut edits: Vec<Edit> = vec![(block + 1, block + 1, cat(&[&cs("\nvoid *"), &fresh, &cs(" = "), &expr, &cs(";\n")]))];
            edits.extend(reps.iter().map(|h| (h[0].unwrap(), h[1].unwrap(), fresh.clone())));
            emit("pointer_before_store", edits, &mut out);
        }
        if out.iter().filter(|(f, _)| *f == cs("pointer_before_store")).count() >= 6 {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "lifetime_repairs.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
#[allow(dead_code)]
fn _r(_: &Regex) {}

#[cfg(test)]
mod tests {
    use super::*;

    fn splits(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().filter(|(f, _)| *f == cs("split_scalar_lifetime")).map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn a_definition_in_one_arm_does_not_rename_a_read_in_the_other() {
        let src = "f32 f(f32 a, f32 b, s32 c) {\n    f32 s;\n    s = a;\n    if (c) {\n        s = 0.0f;\n        b = a;\n    } else {\n        b = s * 2.0f;\n        s = b;\n    }\n    return b + s;\n}\n";
        for v in splits(src) {
            // no child may read the fresh name where nothing sets it
            assert!(!(v.contains("__repair_s_1 = 0.0f") && v.contains("b = __repair_s_1 * 2.0f")), "{v}");
        }
    }

    #[test]
    fn a_definition_and_its_reads_in_straight_line_are_still_split() {
        let src = "f32 f(f32 a, f32 b) {\n    f32 s;\n    s = a;\n    b = s * 2.0f;\n    s = b;\n    b = s + a;\n    s = a * 3.0f;\n    return b + s;\n}\n";
        let got = splits(src);
        assert!(got.iter().any(|v| v.contains("__repair_s_1 = b;") && v.contains("b = __repair_s_1 + a;")), "{got:#?}");
    }
}

#[cfg(test)]
mod frame_tests {
    use super::*;

    const BODY: &str = "void put(void *);\nvoid func_1(f32 a) {\n    f32 sp38;\n    f32 sp40;\n    sp40 = a;\n    sink(sp40);\n    sp40 = a + 1.0f;\n    put(TAKEN);\n    sp40 = a;\n    sink(sp40);\n}\n";

    fn splits(taken: &str) -> usize {
        let source = BODY.replace("TAKEN", taken);
        variants(&cs(&source), &cs("func_1")).iter().filter(|v| v.0 == cs("split_scalar_lifetime")).count()
    }

    #[test]
    fn a_slot_above_an_escaped_one_keeps_its_stores() {
        assert_eq!(splits("&sp38"), 0);
        assert_eq!(splits("0"), 1);
    }
}

#[cfg(test)]
mod audit14_tests {
    use super::*;

    #[test]
    fn a_definition_that_may_not_run_does_not_end_a_lifetime() {
        let src = "void f(f32 a, s32 c) {\n    f32 s;\n    s = a;\n    g(s);\n    s = a * 2.0f;\n    if (c) {\n        s = a * 3.0f;\n    }\n    g(s);\n}\n";
        assert!(variants(&cs(src), &cs("f")).iter().all(|(k, _)| *k != cs("split_scalar_lifetime")));
    }
}

#[cfg(test)]
mod dec30_tests {
    use super::*;

    #[test]
    fn an_index_is_narrowed_or_a_load_hoisted_only_where_it_changes_nothing() {
        let made = |src: &str, family: &str| variants(&cs(src), &cs("f")).iter().filter(|(f, _)| *f == cs(family)).count();
        let indexed = "extern s32 D_1[];\nvoid f(s32 a) {\n    s32 i;\n    i = a & 0xFF;\n    g(D_1[i]);\n}\n";
        assert_eq!(made(indexed, "array_index_width"), 2);
        assert_eq!(made(&indexed.replace("0xFF", "0xFFFF"), "array_index_width"), 1);
        assert_eq!(made(&indexed.replace("a & 0xFF", "a"), "array_index_width"), 0);
        assert_eq!(made(&indexed.replace("    g(", "    i++;\n    g("), "array_index_width"), 0);
        let load = "*(void **)((u8 *)p + 0x40)";
        let hoisted = format!("void f(u8 *p, u8 *q) {{\n    void *y;\n    void *z;\n    if (q) {{\n        *(s32 *)((u8 *)p + 0x10) = 0;\n        *(s32 *)((u8 *)p + 0x14) = 0;\n        y = {load};\n        z = {load};\n    }}\n}}\n");
        assert!(made(&hoisted, "pointer_before_store") > 0);
        assert_eq!(made(&hoisted.replace("p + 0x14) = 0", "p + 0x40) = 0"), "pointer_before_store"), 0);
        assert_eq!(made(&hoisted.replace("(u8 *)p + 0x14) = 0", "(u8 *)q + 0x14) = 0"), "pointer_before_store"), 0);
    }
}
