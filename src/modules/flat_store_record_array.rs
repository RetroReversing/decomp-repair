//! A long run of straight-line stores to address-named scalars whose offsets repeat at a fixed stride, written as the
//! record array the game declared: `D_80100044 = 2;` becomes `D_80100000[1].unk0 = 2;`, with the stores ordered by
//! record and then by member offset.
//!
//! Why: m2c names every member of every record as its own scalar and writes the stores in the target's scheduled order.
//! GCC 2.7.2 marks a member store `MEM_IN_STRUCT_P` and a plain global not, so the flat scalars schedule differently
//! even in the right order. Seen in two table initialisers of an N64 racing game (KMC GCC 2.7.2 `-O2 -g`).
//!
//! With the same edit: a read of a record member that the function sets to a constant becomes the constant (the
//! reordering would otherwise move the read above the store), `&D_x` inside the table becomes the element or member
//! address, and `M2C_FIELD(&D_x, s32 *, -0xC)` becomes a subscript of the lowest word it reaches.
use super::csource::find;
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "flat_store_record_array",
    families: &["flat_store_record_array"],
    needs: &["source", "name"],
    order: 182,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "flat_store_record_array";
const MIN_STORES: usize = 24;
const MIN_RECORDS: i64 = 3;
const MIN_MEMBERS: usize = 4;
const MAX_STRIDE: i64 = 0x1000;

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// The address a `D_XXXXXXXX` name spells.
fn address(name: &str) -> Option<i64> {
    let hex = name.strip_prefix("D_")?;
    if hex.len() != 8 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    i64::from_str_radix(hex, 16).ok()
}

/// (width, is floating) of a scalar or pointer type.
fn shape(ty: &str) -> Option<(i64, bool)> {
    if ty.ends_with('*') {
        return Some((4, false));
    }
    Some(match ty {
        "s8" | "u8" | "char" => (1, false),
        "s16" | "u16" | "short" => (2, false),
        "s32" | "u32" | "int" => (4, false),
        "f32" | "float" => (4, true),
        _ => return None,
    })
}

/// `extern T D_XXXXXXXX;` or `extern T *D_XXXXXXXX;` on a line of its own.
fn declaration(line: &str) -> Option<(String, String)> {
    let rest = line.trim().strip_prefix("extern ")?.strip_suffix(';')?.trim();
    let at = rest.rfind([' ', '*'])?;
    let (ty, name) = (rest[..at + 1].trim().to_string(), &rest[at + 1..]);
    address(name)?;
    shape(&ty)?;
    Some((ty, name.to_string()))
}

/// The identifiers of an expression, with their byte offsets.
fn words(text: &str) -> Vec<(usize, &str)> {
    let mut out = vec![];
    let mut start = None;
    for (i, c) in text.char_indices().chain([(text.len(), ' ')]) {
        match (start, is_ident(c)) {
            (None, true) => start = Some(i),
            (Some(s), false) => {
                out.push((s, &text[s..i]));
                start = None;
            }
            _ => {}
        }
    }
    out
}

fn literal(text: &str) -> bool {
    let t = text.strip_prefix('-').unwrap_or(text);
    match t.strip_prefix("0x") {
        Some(h) => !h.is_empty() && h.chars().all(|c| c.is_ascii_hexdigit()),
        None => !t.is_empty() && t.chars().all(|c| c.is_ascii_digit()),
    }
}

fn number(text: &str) -> Option<i64> {
    let (sign, t) = match text.strip_prefix('-') {
        Some(t) => (-1, t),
        None => (1, text),
    };
    let v = match t.strip_prefix("0x") {
        Some(h) => i64::from_str_radix(h, 16).ok()?,
        None => t.parse().ok()?,
    };
    Some(sign * v)
}

struct Store {
    at: i64,
    name: String,
    value: String,
}

struct Table {
    base: i64,
    stride: i64,
    records: i64,
}

/// Whether one more record fits the members seen so far (a record need not store them all, but half of what it stores
/// is already there, and nothing overlaps or changes width); adds its new ones.
fn joins(union: &mut BTreeMap<i64, (i64, bool)>, record: &[(i64, (i64, bool))]) -> bool {
    let known = record.iter().filter(|(o, _)| union.contains_key(o)).count();
    let clashes = record.iter().any(|(o, s)| match union.get(o) {
        Some(held) => held != s,
        None => union.iter().any(|(&p, held)| *o < p + held.0 && p < *o + s.0),
    });
    if known + 1 < MIN_MEMBERS || known * 2 < record.len() || clashes {
        return false;
    }
    union.extend(record.iter().copied());
    true
}

/// The base and stride under which the most stores form records of one layout.
fn table(stored: &BTreeMap<i64, (i64, bool)>) -> Option<Table> {
    let all: Vec<i64> = stored.keys().copied().collect();
    let record = |from: i64, stride: i64| -> Vec<(i64, (i64, bool))> {
        stored.range(from..from + stride).map(|(a, s)| (a - from, *s)).collect()
    };
    let mut best: Option<(usize, Table)> = None;
    for &base in all.iter().take(64) {
        let mut stride = 8;
        while stride <= MAX_STRIDE && base + stride * MIN_RECORDS <= all[all.len() - 1] + stride {
            let first = record(base, stride);
            if first.len() >= MIN_MEMBERS {
                let mut union: BTreeMap<i64, (i64, bool)> = first.iter().copied().collect();
                let (mut records, mut covered) = (1, first.len());
                loop {
                    let next = record(base + records * stride, stride);
                    if !joins(&mut union, &next) {
                        break;
                    }
                    covered += next.len();
                    records += 1;
                }
                let better = match &best {
                    None => true,
                    Some((c, t)) => covered > *c || (covered == *c && stride < t.stride),
                };
                if records >= MIN_RECORDS && better {
                    best = Some((covered, Table { base, stride, records }));
                }
            }
            stride += 4;
        }
    }
    let (covered, found) = best?;
    (covered >= MIN_STORES && covered * 4 >= all.len() * 3).then_some(found)
}

fn rewrite(source: &[char], name: &[char]) -> Option<String> {
    let (fs, fe) = find(source, name)?;
    let head: String = source[..fs].iter().collect();
    let function: String = source[fs..fe].iter().collect();
    let tail: String = source[fe..].iter().collect();
    let open = function.find('{')?;
    let close = function.rfind('}')?;
    let body = &function[open + 1..close];
    if body.contains(['{', '}', '"', '\'', ':']) || body.contains("/*") || body.contains("//") {
        return None;
    }

    let mut types: BTreeMap<String, String> = BTreeMap::new();
    for line in head.lines() {
        if let Some((ty, n)) = declaration(line) {
            types.insert(n, ty);
        }
    }

    let mut stores: Vec<Store> = vec![];
    let mut returns = false;
    for statement in body.split(';').map(str::trim).filter(|s| !s.is_empty()) {
        if statement == "return" {
            returns = true;
            continue;
        }
        if returns {
            return None;
        }
        let (target, value) = statement.split_once(" = ")?;
        let at = address(target.trim())?;
        types.get(target.trim())?;
        // no calls: they could read or write the table between the stores
        let calls = words(value).iter().any(|(i, w)| {
            *w != "M2C_FIELD" && !w.starts_with(|c: char| c.is_ascii_digit()) && value[i + w.len()..].starts_with('(')
        });
        if calls || value.contains("++") || value.contains("--") || value.contains(" = ") {
            return None;
        }
        stores.push(Store { at, name: target.trim().to_string(), value: value.trim().to_string() });
    }
    if stores.len() < MIN_STORES {
        return None;
    }
    let stored: BTreeMap<i64, (i64, bool)> = stores.iter().map(|s| Some((s.at, shape(&types[&s.name])?))).collect::<Option<_>>()?;
    if stored.len() != stores.len() {
        return None;
    }
    let found = table(&stored)?;
    let end = found.base + found.stride * found.records;
    let inside = |a: i64| a >= found.base && a < end;
    let array = format!("D_{:08X}", found.base);
    let covered: BTreeSet<String> = stores.iter().filter(|s| inside(s.at)).map(|s| s.name.clone()).collect();

    // the members: offset -> type, a pointer type of any record winning over an integer one
    let mut members: BTreeMap<i64, String> = BTreeMap::new();
    for s in stores.iter().filter(|s| inside(s.at)) {
        let offset = (s.at - found.base) % found.stride;
        let ty = types[&s.name].clone();
        let held = members.entry(offset).or_insert_with(|| ty.clone());
        if ty.ends_with('*') && !held.ends_with('*') {
            *held = ty;
        } else if ty.ends_with('*') && *held != ty {
            *held = "void *".into();
        }
    }
    let element = |a: i64| -> Option<String> {
        let (k, offset) = ((a - found.base) / found.stride, (a - found.base) % found.stride);
        members.contains_key(&offset).then(|| format!("{array}[{k}].unk{offset:X}"))
    };

    // every M2C_FIELD(&D_x, s32 *, K): the lowest word each symbol reaches
    const FIELD: &str = "M2C_FIELD(&";
    let field = |value: &str| -> Option<(i64, i64)> {
        let inner = value.strip_prefix(FIELD)?.strip_suffix(')')?;
        let mut parts = inner.split(',').map(str::trim);
        let at = address(parts.next()?)?;
        let ty = parts.next()?;
        let offset = number(parts.next()?)?;
        (matches!(ty, "s32 *" | "s32*") && offset % 4 == 0 && parts.next().is_none()).then_some((at, offset))
    };
    let mut lowest: BTreeMap<i64, i64> = BTreeMap::new();
    for s in &stores {
        if let Some((at, offset)) = field(&s.value) {
            let low = lowest.entry(at).or_insert(offset);
            *low = (*low).min(offset);
        }
    }
    let mut bases: BTreeSet<i64> = BTreeSet::new();

    let written: BTreeMap<&str, &str> = stores.iter().map(|s| (s.name.as_str(), s.value.as_str())).collect();
    let mut outside: Vec<String> = vec![];
    let mut records: BTreeMap<i64, String> = BTreeMap::new();
    for s in &stores {
        let mut value = s.value.clone();
        // a read of a member this function sets to a constant
        if let Some(constant) = written.get(value.as_str()).filter(|v| literal(v)) {
            value = constant.to_string();
        }
        if let Some((at, offset)) = field(&value) {
            let low = lowest[&at];
            if low != 0 && !inside(at + low) {
                bases.insert(at + low);
                value = format!("D_{:08X}[{}]", at + low, (offset - low) / 4);
            }
        }
        for (i, word) in words(&value).into_iter().rev().map(|(i, w)| (i, w.to_string())).collect::<Vec<_>>() {
            let Some(at) = address(&word) else { continue };
            let addressed = value[..i].ends_with('&');
            if !addressed && written.contains_key(word.as_str()) {
                return None;
            }
            if !inside(at) {
                continue;
            }
            if !addressed {
                return None;
            }
            let text = if (at - found.base) % found.stride == 0 {
                format!("{array}[{}]", (at - found.base) / found.stride)
            } else {
                element(at)?
            };
            value.replace_range(i..i + word.len(), &text);
        }
        if inside(s.at) {
            records.insert(s.at, format!("{} = {value};", element(s.at)?));
        } else {
            outside.push(format!("{} = {value};", s.name));
        }
    }

    // the rest of the source must not name a member the table swallows
    if words(&tail).iter().any(|(_, w)| covered.contains(*w)) {
        return None;
    }
    let mut kept: Vec<&str> = vec![];
    for line in head.lines() {
        match declaration(line) {
            Some((_, n)) if covered.contains(&n) => {}
            _ if words(line).iter().any(|(_, w)| covered.contains(*w)) => return None,
            _ => kept.push(line),
        }
    }

    let kind = format!("Record_{:08X}", found.base);
    let mut record = String::from("typedef struct {\n");
    let mut at = 0;
    for (&offset, ty) in &members {
        if offset < at {
            return None;
        }
        if offset > at {
            record.push_str(&format!("    u8 pad{at:X}[0x{:X}];\n", offset - at));
        }
        let space = if ty.ends_with('*') { "" } else { " " };
        record.push_str(&format!("    {ty}{space}unk{offset:X};\n"));
        at = offset + shape(ty)?.0;
    }
    if at > found.stride {
        return None;
    }
    if at < found.stride {
        record.push_str(&format!("    u8 pad{at:X}[0x{:X}];\n", found.stride - at));
    }
    record.push_str(&format!("}} {kind};\nextern {kind} {array}[];\n"));
    for base in &bases {
        let n = format!("D_{base:08X}");
        if !types.contains_key(&n) {
            record.push_str(&format!("extern s32 {n}[];\n"));
        } else {
            return None;
        }
    }

    let mut out = kept.join("\n");
    out.push('\n');
    out.push_str(&record);
    out.push_str(&function[..open + 1]);
    for line in outside.into_iter().chain(records.into_values()) {
        out.push_str("\n    ");
        out.push_str(&line);
    }
    if returns {
        out.push_str("\n    return;");
    }
    out.push_str("\n}");
    out.push_str(&function[close + 1..]);
    out.push_str(&tail);
    Some(out)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    rewrite(source, name).map(|t| (cs(FAMILY), cs(&t))).into_iter().collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "flat_store_record_array.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Option<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).next()
    }

    /// Eight records of 0x10 bytes at 0x80100000, stored member by member across the records, plus a pointer before.
    fn source(records: i64) -> String {
        let mut head = String::from("extern u8 *D_800FFF00;\n");
        let mut body = String::from("    D_800FFF00 = &D_80100020;\n");
        for (offset, ty, value) in [(8, "s32", "7"), (0, "s16", "3"), (2, "u8", "1"), (4, "f32", "2.0f")] {
            for k in 0..records {
                let name = format!("D_{:08X}", 0x80100000i64 + k * 0x10 + offset);
                head.push_str(&format!("extern {ty} {name};\n"));
                let value = if offset == 0 && k == 1 { "D_80100008" } else { value };
                body.push_str(&format!("    {name} = {value};\n"));
            }
        }
        format!("{head}void f(void) {{\n{body}}}\n")
    }

    #[test]
    fn repeating_stores_become_records_in_member_order() {
        let out = run(&source(8)).expect("a child");
        assert!(out.contains("    s16 unk0;\n    u8 unk2;\n    u8 pad3[0x1];\n    f32 unk4;\n    s32 unk8;\n    u8 padC[0x4];\n} Record_80100000;"), "{out}");
        assert!(out.contains("D_800FFF00 = &D_80100000[2];\n    D_80100000[0].unk0 = 3;\n    D_80100000[0].unk2 = 1;"), "{out}");
        // the read of a member set to a constant is the constant
        assert!(out.contains("D_80100000[1].unk0 = 7;"), "{out}");
        assert!(!out.contains("D_80100008") && !out.contains("D_80100070"), "{out}");
    }

    #[test]
    fn a_record_may_leave_members_unstored() {
        let src = source(8).replace("    D_80100058 = 7;\n", "").replace("extern s32 D_80100058;\n", "");
        let out = run(&src).expect("a child");
        assert!(out.contains("D_80100000[5].unk4 = 2.0f;") && !out.contains("D_80100000[5].unk8"), "{out}");
    }

    #[test]
    fn leaves_short_runs_and_calls_alone() {
        assert!(run(&source(4)).is_none());
        assert!(run(&source(8).replace("D_80100000 = 3;", "D_80100000 = g();")).is_none());
        assert!(run("void f(void) {\n    D_80100000 = 0;\n}\n").is_none());
    }
}
