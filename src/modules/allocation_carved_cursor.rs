//! One allocation carved into objects, written by a draft as one address computed from the previous one
//! (`b = a + 0x80; c = b + 0x100; ..`): the source sums the size from 0, takes the block in one cursor and steps it
//! past each object. IDO folds a local per object into offsets from the allocation; the stepped cursor keeps every
//! address computed from the previous one. Case: a 199-instruction N64 scene allocator of ten objects (ido-5.3 -O2),
//! 15652 -> 10518, needed for its match.
//!
//! ```c
//! a = f(0x150C); b = a + 0x80; if (a == NULL) { return NULL; } c = b + 0x100; .. sp48 = a; sp44 = c;
//! ```
//! becomes `size = 0; size += 0x80U; .. cursor = f(size); .. sp48 = cursor; cursor += 0x80; b = cursor; ..`, the last
//! object's size being what the total leaves. A field of one object at the next one's offset moves to the next; a copy
//! of an object that only spills it goes, its reads taking the object; trailing arguments that repeat the next objects
//! of a call made elsewhere with one go; the declarations follow the spill homes, highest first, the cursor last.
//!
//! Why not a JSON rule: the number of objects is free, each link needs its own statements, and the last size is the
//! total less the sum of the others; a template can neither repeat nor subtract.
use super::integer_repair_support::view;
use super::{cs, RustRepairMeta};
use crate::pyre::Regex;
use std::collections::BTreeMap;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "allocation_carved_cursor",
    families: &["allocation_carved_cursor"],
    needs: &["source", "name"],
    order: 98,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "allocation_carved_cursor";

fn captures(pattern: &str, text: &str) -> Option<Vec<String>> {
    let chars = cs(text);
    let m = Regex::new(&cs(pattern), 0).ok()?.search(&chars, 0)?;
    Some(
        (1..m.len() / 2)
            .map(|i| match (m[2 * i], m[2 * i + 1]) {
                (Some(a), Some(b)) => chars[a..b].iter().collect(),
                _ => String::new(),
            })
            .collect(),
    )
}

fn number(text: &str) -> Option<i64> {
    match text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        Some(hex) => i64::from_str_radix(hex, 16).ok(),
        None => text.parse().ok(),
    }
}

fn hex(value: i64) -> String {
    if value < 10 {
        value.to_string()
    } else {
        format!("0x{value:X}")
    }
}

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// The places `word` stands as an identifier of its own.
fn uses(text: &str, word: &str) -> usize {
    text.match_indices(word)
        .filter(|(at, _)| {
            !text[..*at].ends_with(is_word) && !text[..*at].ends_with('.') && !text[at + word.len()..].starts_with(is_word)
        })
        .count()
}

fn replace_word(text: &str, word: &str, with: &str) -> String {
    let (mut out, mut at) = (String::new(), 0);
    for (i, _) in text.match_indices(word) {
        if !text[..i].ends_with(is_word) && !text[..i].ends_with('.') && !text[i + word.len()..].starts_with(is_word) {
            out.push_str(&text[at..i]);
            out.push_str(with);
            at = i + word.len();
        }
    }
    out.push_str(&text[at..]);
    out
}

fn indent(line: &str) -> &str {
    &line[..line.len() - line.trim_start().len()]
}

/// The body rewritten; `taken` is a name the file already uses.
fn carve(body: &str, taken: &dyn Fn(&str) -> bool) -> Option<String> {
    let mut lines: Vec<String> = body.lines().map(str::to_string).collect();
    let (at, base, call, total) = lines.iter().enumerate().find_map(|(i, l)| {
        let m = captures(r"^(\w+) = (\w+)\((0[xX][0-9A-Fa-f]+|\d+)\);$", l.trim())?;
        Some((i, m[0].clone(), m[1].clone(), number(&m[2])?))
    })?;
    // the chain: each link from the one before, anywhere after the allocation
    let mut chain: Vec<(String, i64, usize)> = vec![];
    loop {
        let previous = chain.last().map_or(base.clone(), |l| l.0.clone());
        let link = lines.iter().enumerate().skip(at + 1).find_map(|(i, l)| {
            let m = captures(&format!(r"^(\w+) = {previous} \+ (0[xX][0-9A-Fa-f]+|\d+);$"), l.trim())?;
            Some((m[0].clone(), number(&m[1])?, i))
        });
        // an object is a pointer, or a value that has a home on the stack; other sums of the last one are its uses
        let Some(link) = link.filter(|(name, _, _)| {
            name.starts_with("sp")
                || lines.iter().any(|l| {
                    captures(&format!(r"^sp[0-9A-F]+ = {name};$"), l.trim()).is_some()
                        || captures(&format!(r"^[\w ]+ \*+{name};$"), l.trim()).is_some()
                })
        }) else {
            break;
        };
        if link.0 == base || chain.iter().any(|l| l.0 == link.0) {
            return None;
        }
        // an object is computed once
        if lines.iter().filter(|l| l.trim_start().starts_with(&format!("{} = ", link.0))).count() != 1 {
            return None;
        }
        chain.push(link);
    }
    let last = total - chain.iter().map(|l| l.1).sum::<i64>();
    if chain.len() < 4 || last <= 0 {
        return None;
    }
    // `if (base == NULL) { .. }` after it
    let check = (at + 1..lines.len()).find(|&i| lines[i].trim() == format!("if ({base} == NULL) {{"))?;
    let closed = (check + 1..lines.len()).find(|&i| lines[i].trim() == "}" && indent(&lines[i]) == indent(&lines[check]))?;
    // the base is otherwise only copied
    let copies: Vec<usize> = (at + 1..lines.len())
        .filter(|&i| captures(&format!(r"^(\w+) = {base};$"), lines[i].trim()).is_some())
        .collect();
    let head_uses: usize = 1 + usize::from(chain[0].2 > at) + 1; // the allocation, the first link, the check
    let all: usize = uses(body, &base);
    if all != head_uses + copies.len() + 1 || taken("cursor") || taken("size") {
        return None; // + 1: the declaration
    }

    let pad = indent(&lines[at]).to_string();
    let mut start = vec![format!("{pad}size = 0;")];
    for size in chain.iter().map(|l| l.1).chain([last]) {
        start.push(format!("{pad}size += {}U;", hex(size)));
    }
    start.push(format!("{pad}cursor = {call}(size);"));
    let mut steps = vec![];
    for (object, step, _) in &chain {
        steps.push(format!("{pad}cursor += {};", hex(*step)));
        steps.push(format!("{pad}{object} = cursor;"));
    }
    steps.push(format!("{pad}cursor += {};", hex(last)));
    let null_check: Vec<String> = lines[check..=closed].iter().map(|l| replace_word(l, &base, "cursor")).collect();
    let moved: Vec<String> = copies.iter().map(|&i| replace_word(&lines[i], &base, "cursor")).collect();

    let mut skip: Vec<usize> = chain.iter().map(|l| l.2).chain(copies.iter().copied()).chain([at]).chain(check..=closed).collect();
    skip.sort_unstable();
    let mut homes: BTreeMap<String, i64> = BTreeMap::new();
    let home_of = |name: &str| captures(r"^sp([0-9A-F]+)$", name).and_then(|m| i64::from_str_radix(&m[0], 16).ok());
    for &i in &copies {
        let name = lines[i].trim().split(' ').next().unwrap_or("").to_string();
        if let Some(home) = home_of(&name) {
            homes.insert(name, home);
        }
    }
    for (object, _, _) in &chain {
        if let Some(home) = home_of(object) {
            homes.insert(object.clone(), home);
        }
    }
    // spill copies of an object: read where they are read as the object itself
    let mut renames = vec![];
    for (i, line) in lines.iter().enumerate() {
        let Some(m) = captures(r"^(sp[0-9A-F]+) = (\w+);$", line.trim()) else { continue };
        if !chain.iter().any(|l| l.0 == m[1]) || chain.iter().any(|l| l.0 == m[0]) {
            continue;
        }
        if lines.iter().filter(|l| l.trim_start().starts_with(&format!("{} = ", m[0]))).count() != 1
            || body.contains(&format!("&{}", m[0]))
        {
            return None;
        }
        homes.insert(m[1].clone(), home_of(&m[0])?);
        renames.push((m[0].clone(), m[1].clone()));
        skip.push(i);
    }

    let mut out: Vec<String> = vec![];
    for (i, line) in lines.iter().enumerate() {
        if i == at {
            out.extend(start.clone());
            out.extend(null_check.clone());
            out.extend(moved.clone());
            out.extend(steps.clone());
        }
        if !skip.contains(&i) {
            out.push(line.clone());
        }
    }
    lines = out;
    let mut text = lines.join("\n");
    for (spill, object) in &renames {
        // the declaration first, so it is not renamed into a second one
        text = text.lines().filter(|l| captures(&format!(r"^[\w ]+[ *]\**{spill};$"), l.trim()).is_none()).collect::<Vec<_>>().join("\n");
        text = replace_word(&text, spill, object);
    }
    // a field at the next object's offset is its first field
    let mut previous = chain[0].0.clone();
    for (object, step, _) in chain.iter().skip(1) {
        let written = hex(*step);
        text = text.replace(&format!("M2C_FIELD({previous}, s32 *, {written})"), &format!("M2C_FIELD({object}, s32 *, 0)"));
        for kind in ["s8", "u8", "s16", "u16", "u32", "f32"] {
            text = text.replace(&format!("M2C_FIELD({previous}, {kind} *, {written})"), &format!("M2C_FIELD({object}, {kind} *, 0)"));
        }
        previous = object.clone();
    }
    // stale arguments: the next objects, on a call also made with one
    let mut fixed: Vec<String> = text.lines().map(str::to_string).collect();
    for i in 0..fixed.len() {
        let Some(m) = captures(r"^(\w+)\(([^(),]+), ([\w, ]+)\);$", fixed[i].trim()) else { continue };
        let objects = m[2].split(", ").all(|a| chain.iter().any(|l| l.0 == a));
        let alone = fixed.iter().any(|l| captures(&format!(r"^{}\([^(),]+\);$", m[0]), l.trim()).is_some());
        if objects && alone {
            fixed[i] = format!("{}{}({});", indent(&fixed[i]), m[0], m[1]);
        }
    }

    // the declarations: the objects and their spill homes, highest home first; the cursor last
    let declaration = |line: &str| captures(r"^(?:\w+ )*\w+ \**(\w+);$", line.trim()).map(|m| m[0].clone());
    let first_statement = fixed.iter().position(|l| l.trim().contains(" = ") || l.trim().ends_with(");"))?;
    let base_line = (0..first_statement).find(|&i| declaration(&fixed[i]).as_deref() == Some(base.as_str()))?;
    fixed.remove(base_line);
    let first_statement = first_statement - 1;
    let mut sorted: Vec<(i64, String)> = vec![];
    let mut place = None;
    let mut i = 0;
    let mut end = first_statement;
    while i < end {
        match declaration(&fixed[i]).and_then(|n| homes.get(&n).copied()) {
            Some(home) => {
                sorted.push((home, fixed.remove(i)));
                place.get_or_insert(i);
                end -= 1;
            }
            None => i += 1,
        }
    }
    sorted.sort_by_key(|d| std::cmp::Reverse(d.0));
    let place = place.unwrap_or(end);
    let pad = indent(&fixed[place.min(end.saturating_sub(1))]).to_string();
    let count = sorted.len();
    for (offset, (_, line)) in sorted.into_iter().enumerate() {
        fixed.insert(place + offset, line);
    }
    let end = end + count;
    let last_declaration = (0..end).rev().find(|&i| declaration(&fixed[i]).is_some())?;
    fixed.insert(last_declaration + 1, format!("{pad}u8 *cursor;"));
    let first_declaration = (0..end).find(|&i| declaration(&fixed[i]).is_some())?;
    fixed.insert(first_declaration, format!("{pad}s32 size;"));
    let mut text = fixed.join("\n");
    if body.ends_with('\n') {
        text.push('\n');
    }
    Some(text)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let body: String = part.source[part.opening..part.end].iter().collect();
    let clean: String = part.clean[part.opening..part.end].iter().collect();
    // comments and strings would be rewritten with the code
    if body != clean {
        return vec![];
    }
    let Some(carved) = carve(&body, &|n| uses(&body, n) > 0) else { return vec![] };
    let mut child = part.source[..part.opening].to_vec();
    child.extend(carved.chars());
    child.extend_from_slice(&part.source[part.end..]);
    vec![(cs(FAMILY), child)]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "allocation_carved_cursor.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "void *f(void) {
    void *sp48;
    void *sp2C;
    s32 sp20;
    u8 *temp_a1;
    u8 *temp_t3;
    u8 *temp_t5;
    u8 *temp_v0;
    u8 *temp_v1;

    temp_v0 = alloc(0x400);
    temp_t3 = temp_v0 + 0x80;
    if (temp_v0 == NULL) {
        return NULL;
    }
    temp_v1 = temp_t3 + 0x100;
    temp_t5 = temp_v1 + 0x20;
    sp48 = temp_v0;
    sp2C = temp_v1;
    M2C_FIELD(temp_v1, s32 *, 0x20) = 1;
    temp_a1 = temp_t5 + 0x40;
    sp20 = temp_a1 + 0x10;
    g(temp_t5 + 0xC, temp_a1);
    g(temp_t5 + 0x4C);
    h(sp2C, sp48, sp20);
    return sp48;
}
";

    #[test]
    fn the_chain_becomes_a_summed_size_and_a_stepped_cursor() {
        let got = variants(&cs(SOURCE), &cs("f"));
        assert_eq!(got.len(), 1);
        let expected = "void *f(void) {
    s32 size;
    void *sp48;
    u8 *temp_v1;
    s32 sp20;
    u8 *temp_a1;
    u8 *temp_t3;
    u8 *temp_t5;
    u8 *cursor;

    size = 0;
    size += 0x80U;
    size += 0x100U;
    size += 0x20U;
    size += 0x40U;
    size += 0x10U;
    size += 0x210U;
    cursor = alloc(size);
    if (cursor == NULL) {
        return NULL;
    }
    sp48 = cursor;
    cursor += 0x80;
    temp_t3 = cursor;
    cursor += 0x100;
    temp_v1 = cursor;
    cursor += 0x20;
    temp_t5 = cursor;
    cursor += 0x40;
    temp_a1 = cursor;
    cursor += 0x10;
    sp20 = cursor;
    cursor += 0x210;
    M2C_FIELD(temp_t5, s32 *, 0) = 1;
    g(temp_t5 + 0xC);
    g(temp_t5 + 0x4C);
    h(temp_v1, sp48, sp20);
    return sp48;
}
";
        assert_eq!(got[0].1.iter().collect::<String>(), expected);
    }

    #[test]
    fn a_base_used_otherwise_or_a_short_chain_gives_nothing() {
        assert!(variants(&cs(&SOURCE.replace("return sp48;", "return temp_v0;")), &cs("f")).is_empty());
        assert!(variants(&cs(&SOURCE.replace("temp_v0 = alloc(0x400);", "temp_v0 = alloc(0x100);")), &cs("f")).is_empty());
    }
}
