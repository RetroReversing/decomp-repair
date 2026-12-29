//! m2c writes one object of the frame as loose `spXX` locals when its address is passed to a call: the callee fills
//! it, and the draft reads words nothing writes. The object is rebuilt from the call and the target: its base is a
//! passed `&spXX`, its size the literal length argument after it (else up to the next passed object, or the frame's
//! top), its members the `spYY`/`unkspYY` names inside that span, and their types the target's loads and stores.
//! Bytes only, with a given length, make a `u8` array indexed `YY - XX`; anything else makes a record, with a union
//! where a halfword is also read by the byte. A passed address nothing reads or writes, far below the next object, is
//! a byte array of the gap. All the objects go in one child, since each moves the others' homes.
//!
//! A JSON rule can't say it: offsets are hex differences of names, types come from the target's loads, and every use
//! of every name is rewritten.
use super::entry_parameter_copy_repairs::after_declarations;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re, re_m, span, Edit};
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "passed_frame_object",
    families: &["passed_frame_object"],
    needs: &["source", "name", "asm"],
    order: 90,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

/// The most an object's size may be: a bigger one is a misread length.
const MAX_SIZE: usize = 0x2000;
/// A passed address nothing touches is a buffer only when the next object is at least this far above it.
const MIN_BUFFER: usize = 0x10;

fn text(words: &[char]) -> String {
    words.iter().collect()
}

fn number(value: &str) -> Option<usize> {
    let value = value.trim();
    match value.strip_prefix("0x").or_else(|| value.strip_prefix("0X")) {
        Some(hex) => usize::from_str_radix(hex, 16).ok(),
        None => value.parse().ok(),
    }
}

#[derive(Default, Clone, Debug)]
struct Access {
    widths: BTreeSet<usize>,
    signed: bool,
    float: bool,
}

struct Target {
    frame: usize,
    accesses: BTreeMap<usize, Access>,
    /// `$sp` offsets loaded in a branch's delay slot, with the branch's index.
    slot_loads: Vec<usize>,
}

fn target(asm: &[char]) -> Target {
    let slot = re(r"^\$\w+,\s*(0[xX][0-9A-Fa-f]+|[0-9]+)\(\$sp\)$");
    let open = re(r"^\$sp,\s*\$sp,\s*-(0[xX][0-9A-Fa-f]+|[0-9]+)$");
    let code = super::target_call_arity_repairs::instructions(asm);
    let mut out = Target { frame: 0, accesses: BTreeMap::new(), slot_loads: vec![] };
    for (i, (op, args)) in code.iter().enumerate() {
        if op == "addiu" && out.frame == 0 {
            if let Some(hit) = open.match_at(args, 0) {
                out.frame = number(&text(group(args, &hit, 1))).unwrap_or(0);
            }
        }
        let (width, signed, float) = match op.as_str() {
            "lb" => (1, true, false),
            "lbu" | "sb" => (1, false, false),
            "lh" => (2, true, false),
            "lhu" | "sh" => (2, false, false),
            "lw" | "sw" => (4, false, false),
            "lwc1" | "swc1" => (4, false, true),
            _ => continue,
        };
        let Some(offset) = slot.match_at(args, 0).and_then(|hit| number(&text(group(args, &hit, 1)))) else { continue };
        // the saved registers' own stores and reloads are not the object's
        let register = text(args);
        if register.starts_with("$ra") || register.starts_with("$s") && !register.starts_with("$sp") {
            continue;
        }
        let access = out.accesses.entry(offset).or_default();
        access.widths.insert(width);
        access.signed |= signed;
        access.float |= float;
        if op.starts_with('l') && i > 0 && code[i - 1].0.starts_with('b') {
            out.slot_loads.push(offset);
        }
    }
    out
}

#[derive(Clone, Debug)]
struct Local {
    name: String,
    offset: usize,
    ty: String,
    start: usize,
    end: usize,
}

/// `s32 sp58, sp5C;` as one declaration a line, so each name can leave on its own.
fn one_a_line(source: &[char]) -> Vec<char> {
    let list = re_m(r"^([ \t]*)([A-Za-z_]\w*)[ \t]+((?:unk)?sp[0-9A-Fa-f]+(?:[ \t]*,[ \t]*(?:unk)?sp[0-9A-Fa-f]+)+)[ \t]*;");
    let edits: Vec<Edit> = finditer(&list, source, 0, source.len())
        .iter()
        .map(|hit| {
            let (indent, ty) = (text(group(source, hit, 1)), text(group(source, hit, 2)));
            let lines: Vec<String> = text(group(source, hit, 3)).split(',').map(|n| format!("{indent}{ty} {};", n.trim())).collect();
            let (start, end) = span(hit, 0);
            (start, end, cs(&lines.join("\n")))
        })
        .collect();
    if edits.is_empty() {
        source.to_vec()
    } else {
        edit(source, &edits)
    }
}

#[derive(Clone, Debug)]
struct Object {
    base: usize,
    size: usize,
    /// whether the size came from the call's length argument or the next object, not from the frame
    bounded: bool,
    literal: bool,
}

/// Each `&spXX` passed to a call, with the literal that follows it when one does.
fn passed(body: &[char]) -> BTreeMap<usize, Option<usize>> {
    let address = re(r"(?<=[(,)])\s*&\s*sp([0-9A-Fa-f]+)\b(?=\s*[,)])(?:\s*,\s*(0[xX][0-9A-Fa-f]+|[0-9]+)[Uu]?\s*(?=[,)]))?");
    let mut out: BTreeMap<usize, Option<usize>> = BTreeMap::new();
    for hit in finditer(&address, body, 0, body.len()) {
        let Ok(offset) = usize::from_str_radix(&text(group(body, &hit, 1)), 16) else { continue };
        let length = hit[4].and_then(|_| number(&text(group(body, &hit, 2)))).filter(|&n| n >= 2 && n <= MAX_SIZE);
        let entry = out.entry(offset).or_insert(None);
        *entry = entry.or(length);
    }
    out
}

/// One member of a record: where it starts in the object, how wide, and its declaration.
#[derive(Clone, Debug)]
struct Field {
    width: usize,
    ty: String,
    union: bool,
}

fn declared_width(ty: &str) -> usize {
    match ty {
        "s8" | "u8" | "char" | "M2C_UNK8" => 1,
        "s16" | "u16" | "short" | "M2C_UNK16" => 2,
        "f64" | "s64" | "u64" => 8,
        _ => 4,
    }
}

/// The record's fields by offset from the base, from the target's accesses and the names.
fn fields(object: &Object, names: &[&Local], target: &Target) -> Option<BTreeMap<usize, Field>> {
    let mut at: BTreeMap<usize, (BTreeSet<usize>, bool, bool, Option<String>)> = BTreeMap::new();
    for (offset, access) in target.accesses.range(object.base..object.base + object.size) {
        at.insert(offset - object.base, (access.widths.clone(), access.signed, access.float, None));
    }
    for local in names {
        let entry = at.entry(local.offset - object.base).or_default();
        entry.3 = Some(local.ty.clone());
    }
    let mut out: BTreeMap<usize, Field> = BTreeMap::new();
    let mut end = 0;
    for (&offset, (widths, signed, float, named)) in &at {
        if offset < end {
            // the low byte of a halfword union, or a byte inside a wider field
            let union = out.range(..offset).next_back().is_some_and(|(&o, f)| f.union && offset == o + 1);
            if union {
                continue;
            }
            return None;
        }
        let widest = widths.iter().max().copied();
        let low_byte = at.get(&(offset + 1)).is_some_and(|(w, ..)| w.contains(&1));
        let union = widest == Some(2) && (widths.contains(&1) || low_byte);
        let width = widest.unwrap_or_else(|| named.as_deref().map_or(4, declared_width));
        let ty = match (width, *signed, *float) {
            (_, _, true) => "f32",
            (1, true, _) => "s8",
            (1, ..) => "u8",
            (2, true, _) => "s16",
            (2, ..) => "u16",
            (8, ..) => "f64",
            _ => match named.as_deref() {
                Some("u32") => "u32",
                _ => "s32",
            },
        };
        out.insert(offset, Field { width, ty: ty.to_string(), union });
        end = offset + width;
    }
    (end <= object.size).then_some(out)
}

fn record_declaration(instance: &str, size: usize, fields: &BTreeMap<usize, Field>) -> String {
    let mut parts = vec![];
    let mut at = 0;
    for (&offset, field) in fields {
        if offset > at {
            parts.push(format!("u8 pad{at:X}[0x{:X}];", offset - at));
        }
        parts.push(if field.union {
            format!("union {{ u16 h; struct {{ u8 hi; u8 lo; }} b; }} unk{offset:X};")
        } else {
            format!("{} unk{offset:X};", field.ty)
        });
        at = offset + field.width;
    }
    if size > at {
        parts.push(format!("u8 pad{at:X}[0x{:X}];", size - at));
    }
    format!("struct {{ {} }} {instance};", parts.join(" "))
}

/// What one object rewrites: the edits of its uses and removed declarations, and its own declaration.
struct Built {
    base: usize,
    edits: Vec<Edit>,
    declaration: String,
}

fn build(
    object: &Object,
    locals: &BTreeMap<String, Local>,
    clean: &[char],
    top: usize,
    end: usize,
    target: &Target,
) -> Option<Built> {
    let instance = format!("sp{:X}", object.base);
    let inside: Vec<&Local> = locals.values().filter(|l| l.offset >= object.base && l.offset < object.base + object.size).collect();
    if !inside.iter().any(|l| l.name == instance) {
        return None;
    }
    let members: Vec<&&Local> = inside.iter().filter(|l| l.offset != object.base).collect();
    let touched = target.accesses.range(object.base..object.base + object.size).next().is_some();
    let buffer = members.is_empty() && !touched && object.bounded && !object.literal && object.size >= MIN_BUFFER;
    if members.is_empty() && !buffer {
        return None;
    }
    let bytes = buffer
        || object.literal
            && target.accesses.range(object.base..object.base + object.size).all(|(_, a)| a.widths.iter().all(|&w| w == 1));
    let body = &clean[top..end];
    let record = if bytes { None } else { Some(fields(object, &inside, target)?) };
    // an unsized object is only the callee's when the draft never sets a member itself before passing it
    if !object.literal && !buffer {
        let call = re(&format!(r"(?&)\s*{instance}\b")).search(body, 0).and_then(|m| m[0])?;
        for member in &members {
            let written = re(&format!(r"(?<![\w.>]){}\s*=(?!=)", member.name));
            if written.search(&body[..call], 0).is_some() {
                return None;
            }
        }
    }
    let mut edits: Vec<Edit> = vec![];
    let mut pointers: BTreeSet<String> = BTreeSet::new();
    for local in &inside {
        let offset = local.offset - object.base;
        let token = re(&format!(r"(?<![\w.>])((?:&\s*)?)((?:\(\s*u8\s*\)\s*)?){}\b", local.name));
        for hit in finditer(&token, body, 0, body.len()) {
            let (start, stop) = span(&hit, 0);
            let address = !group(body, &hit, 1).is_empty();
            // `a & spXX` is a mask, not an address
            let binary = address && body[..start].iter().rev().find(|c| !c.is_whitespace()).is_some_and(|&c| c.is_alphanumeric() || c == '_' || c == '&' || c == ']');
            let cast = !group(body, &hit, 2).is_empty();
            let (from, value) = if address && !binary {
                if bytes {
                    if offset == 0 {
                        (start, instance.clone())
                    } else {
                        (start, format!("({instance} + 0x{offset:X})"))
                    }
                } else if offset == 0 {
                    continue;
                } else {
                    (start, format!("&{instance}.{}", field_path(record.as_ref()?, offset, false)?))
                }
            } else {
                let from = span(&hit, 2).0;
                if bytes {
                    (from, format!("{}{instance}[0x{offset:X}]", text(group(body, &hit, 2))))
                } else {
                    let record = record.as_ref()?;
                    let union_byte = cast && record.get(&offset).is_some_and(|f| f.union);
                    let path = field_path(record, offset, union_byte)?;
                    let kept = if union_byte { String::new() } else { text(group(body, &hit, 2)) };
                    (from, format!("{kept}{instance}.{path}"))
                }
            };
            edits.push((top + from, top + stop, cs(&value)));
        }
        if bytes {
            let walk = re(&format!(r"\b([A-Za-z_]\w*)\s*(?:=|!=|==)\s*&\s*{}\b", local.name));
            for hit in finditer(&walk, body, 0, body.len()) {
                pointers.insert(text(group(body, &hit, 1)));
            }
        }
    }
    edits.extend(inside.iter().map(|l| (l.start, l.end, vec![])));
    // the walking pointer steps in bytes
    for pointer in pointers {
        let declared = re_m(&format!(r"^[ \t]*(M2C_UNK|M2C_UNK8|s32|s8|void)[ \t]*\*[ \t]*{pointer}[ \t]*;"));
        if let Some(hit) = declared.search(&clean[..top], 0) {
            let (start, stop) = span(&hit, 1);
            edits.push((start, stop, cs("u8")));
        }
    }
    let declaration = match &record {
        Some(record) => record_declaration(&instance, object.size, record),
        None => format!("u8 {instance}[0x{:X}];", object.size),
    };
    Some(Built { base: object.base, edits, declaration })
}

fn field_path(record: &BTreeMap<usize, Field>, offset: usize, high_byte: bool) -> Option<String> {
    if let Some(field) = record.get(&offset) {
        return Some(match (field.union, high_byte) {
            (true, true) => format!("unk{offset:X}.b.hi"),
            (true, false) => format!("unk{offset:X}.h"),
            _ => format!("unk{offset:X}"),
        });
    }
    let low = offset.checked_sub(1)?;
    record.get(&low).filter(|f| f.union).map(|_| format!("unk{low:X}.b.lo"))
}

/// `r = f(); if (r != 0) return r; if ((r == 0) || ..)`: the second test is constant, so m2c took the value loaded
/// in the first branch's delay slot for the call's result. The one such load inside an object that the draft never
/// names is what the test reads.
fn delay_slot_read(objects: &[Object], locals: &BTreeMap<String, Local>, clean: &[char], top: usize, end: usize, target: &Target) -> Option<Edit> {
    let unnamed: BTreeSet<(usize, usize)> = target
        .slot_loads
        .iter()
        .filter_map(|&offset| {
            let object = objects.iter().find(|o| offset > o.base && offset < o.base + o.size)?;
            (!locals.values().any(|l| l.offset == offset)).then_some((object.base, offset - object.base))
        })
        .collect();
    let &(base, offset) = unnamed.iter().next().filter(|_| unnamed.len() == 1)?;
    let body = &clean[top..end];
    let dead = re(r"if\s*\(\s*([A-Za-z_]\w*)\s*!=\s*0\s*\)\s*\{?\s*return\s+\1\s*;\s*\}?\s*if\s*\(\s*\(\s*(\1)\s*==\s*0\s*\)");
    let hit = dead.search(body, 0)?;
    let (start, stop) = span(&hit, 2);
    Some((top + start, top + stop, cs(&format!("sp{base:X}.unk{offset:X}"))))
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let source = one_a_line(source);
    let Some(part) = view(&source, name) else { return vec![] };
    let clean = &part.clean;
    let mut top = after_declarations(clean, part.opening + 1, part.end);
    // past the last declaration's newline, so its whole line is among the declarations
    if clean.get(top) == Some(&'\n') {
        top += 1;
    }
    let declaration = re_m(r"^[ \t]*([A-Za-z_]\w*)[ \t]+((?:unk)?sp([0-9A-Fa-f]+))[ \t]*;[ \t]*\n?");
    let mut locals: BTreeMap<String, Local> = BTreeMap::new();
    for hit in finditer(&declaration, clean, part.opening + 1, top) {
        let Ok(offset) = usize::from_str_radix(&text(group(clean, &hit, 3)), 16) else { continue };
        let (start, end) = span(&hit, 0);
        let name = text(group(clean, &hit, 2));
        locals.insert(name.clone(), Local { name, offset, ty: text(group(clean, &hit, 1)), start, end });
    }
    if locals.is_empty() {
        return vec![];
    }
    let bases = passed(&clean[top..part.end]);
    if bases.is_empty() {
        return vec![];
    }
    let target = target(asm);
    // An array the draft already declares (`f32 sp28[3]`, passed by its plain name) is an object of its own: none below
    // it reaches over it.
    let array = re_m(r"^[ \t]*[A-Za-z_]\w*[ \t]+sp([0-9A-Fa-f]+)[ \t]*\[[^\]\n]*\][ \t]*;");
    let arrays: BTreeSet<usize> = finditer(&array, clean, part.opening + 1, top)
        .iter()
        .filter_map(|hit| usize::from_str_radix(&text(group(clean, hit, 1)), 16).ok())
        .collect();
    let mut objects: Vec<Object> = vec![];
    for (&base, &length) in &bases {
        if objects.last().is_some_and(|o| base < o.base + o.size) {
            continue;
        }
        let next = bases.keys().copied().chain(arrays.iter().copied()).filter(|&b| b > base).min();
        let (size, bounded) = match (length, next) {
            (Some(length), _) => (length, true),
            (None, Some(next)) => (next - base, true),
            (None, None) if target.frame > base => (target.frame - base, false),
            _ => continue,
        };
        if size <= MAX_SIZE {
            objects.push(Object { base, size, bounded, literal: length.is_some() });
        }
    }
    if objects.is_empty() {
        return vec![];
    }
    // The top object's size is unknown when the frame bounds it: the words above it are other locals.
    let tops: Vec<usize> = match objects.last() {
        Some(o) if !o.bounded => (0..3).filter(|&k| o.size > 4 * k).collect(),
        _ => vec![0],
    };
    let mut children: Vec<Vec<char>> = vec![];
    for above in tops {
        let mut sized = objects.clone();
        if above > 0 {
            sized.last_mut().unwrap().size -= 4 * above;
        }
        let built: Vec<Built> = sized.iter().filter_map(|o| build(o, &locals, clean, top, part.end, &target)).collect();
        if built.is_empty() || built.iter().all(|b| b.declaration.starts_with("u8 ") && objects.iter().any(|o| o.base == b.base && !o.literal)) {
            continue;
        }
        let mut edits: Vec<Edit> = built.iter().flat_map(|b| b.edits.iter().cloned()).collect();
        if built.iter().any(|b| sized.iter().any(|o| o.base == b.base && !o.literal)) {
            edits.extend(delay_slot_read(&sized, &locals, clean, top, part.end, &target));
        }
        // homes go downwards in declaration order: the highest object first
        let mut ordered: Vec<&Built> = built.iter().collect();
        ordered.sort_by_key(|b| std::cmp::Reverse(b.base));
        let block: String = ordered.iter().map(|b| format!("    {}\n", b.declaration)).collect();
        let first_removed = edits.iter().filter(|(_, _, v)| v.is_empty()).map(|(s, _, _)| *s).filter(|&s| s < top).min();
        let line_start = |at: usize| clean[..at].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
        let after_brace = (part.opening + 1..top).find(|&i| clean[i] == '\n').map_or(part.opening + 1, |i| i + 1);
        let mut places = vec![];
        if above > 0 || sized.iter().any(|o| !o.bounded) {
            // `above` words stay over the top object: that many other word locals move in front of it
            let words = re_m(r"^[ \t]*(?:s32|u32)[ \t]+[A-Za-z_]\w*[ \t]*;[ \t]*\n");
            let fillers: Vec<(usize, usize)> = finditer(&words, clean, part.opening + 1, top)
                .iter()
                .map(|m| span(m, 0))
                .filter(|&(s, e)| !edits.iter().any(|(a, b, _)| *a < e && s < *b))
                .take(above)
                .collect();
            if fillers.len() < above {
                continue;
            }
            let mut front = String::new();
            for &(start, end) in &fillers {
                front.push_str(&text(&source[start..end]));
                edits.push((start, end, vec![]));
            }
            places.push((after_brace, format!("{front}{block}")));
        } else {
            places.extend(first_removed.map(|at| (line_start(at), block.clone())));
            let last = top;
            if last > after_brace {
                places.push((last, block.clone()));
            }
        }
        for (at, block) in places {
            let mut all = edits.clone();
            // an edit that starts where the block goes would swallow it: join them
            match all.iter_mut().find(|(s, e, _)| *s == at && *e > at) {
                Some(hit) => {
                    let mut joined = cs(&block);
                    joined.extend(hit.2.iter().copied());
                    hit.2 = joined;
                }
                None => all.push((at, at, cs(&block))),
            }
            let child = edit(&source, &all);
            if !children.contains(&child) {
                children.push(child);
            }
        }
    }
    // A filler array nothing names was holding the object's room before the object had its size.
    let filler = re_m(r"^[ \t]*(?:int|s32|u32|char|u8|s8)[ \t]+(pad\w*)[ \t]*\[[0-9A-Fa-fxX]+\][ \t]*;[ \t]*\n");
    let unpadded: Vec<Vec<char>> = children
        .iter()
        .filter_map(|child| {
            let dead: Vec<Edit> = finditer(&filler, child, 0, child.len())
                .iter()
                .filter(|hit| re(&format!(r"\b{}\b", text(group(child, hit, 1)))).find_all(child).len() == 1)
                .map(|hit| (span(hit, 0).0, span(hit, 0).1, vec![]))
                .collect();
            (!dead.is_empty()).then(|| edit(child, &dead))
        })
        .collect();
    for child in unpadded {
        if !children.contains(&child) {
            children.push(child);
        }
    }
    children.into_iter().map(|c| (cs(REPAIR_META.module), c)).collect()
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "passed_frame_object.variants" => {
            let children = variants(&text(args[0]), &text(args[1]), &text(args[2]));
            Some(list(&children, |(family, child)| tuple(&[s(family), s(child)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn children(source: &str, asm: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"), &cs(asm)).iter().map(|(_, c)| text(c)).collect()
    }

    #[test]
    fn a_length_argument_and_byte_reads_make_one_byte_array() {
        let src = "void f(void) {\n    s32 sp58;\n    M2C_UNK sp72;\n    M2C_UNK sp28;\n    M2C_UNK sp24;\n    M2C_UNK *var_v1;\n\n    read(&sp24, 0x60);\n    cmp(&D, &sp28, 0x30);\n    var_v1 = &sp28;\n    use(sp58);\n    while (var_v1 != &sp72) { var_v1 += 4; }\n}\n";
        let out = children(src, "addiu $a0, $sp, 0x24\nlbu $t0, 0x58($sp)");
        let child = &out[0];
        assert!(child.contains("u8 sp24[0x60];") && child.contains("u8 *var_v1;"), "{child}");
        assert!(child.contains("read(sp24, 0x60);") && child.contains("cmp(&D, (sp24 + 0x4), 0x30);"), "{child}");
        assert!(child.contains("use(sp24[0x34]);") && child.contains("var_v1 != (sp24 + 0x4E)"), "{child}");
    }

    #[test]
    fn halfword_and_word_reads_make_one_record() {
        let src = "void f(void) {\n    s32 sp50;\n    s32 sp4A;\n    s32 sp44;\n    s16 sp48;\n\n    read((s32) &sp48, 0x10);\n    use(sp48 * 4, sp50, (s32) sp4A, sp44);\n}\n";
        let out = children(src, "lh $t0, 0x48($sp)\nlh $t1, 0x4a($sp)\nlw $t2, 0x50($sp)");
        let child = &out[0];
        assert!(child.contains("struct { s16 unk0; s16 unk2; u8 pad4[0x4]; s32 unk8; u8 padC[0x4]; } sp48;"), "{child}");
        assert!(child.contains("use(sp48.unk0 * 4, sp48.unk8, (s32) sp48.unk2, sp44);"), "{child}");
        assert!(child.contains("read((s32) &sp48, 0x10);") && child.contains("s32 sp44;"), "{child}");
    }

    #[test]
    fn unsized_objects_take_the_gap_and_the_delay_slot_load() {
        let src = "void f(void) {\n    char sp152;\n    s32 unksp153;\n    s32 sp14C;\n    s32 sp4C;\n    s32 temp;\n\n    r = g(&sp14C);\n    if (r != 0) {\n        return r;\n    }\n    if ((r == 0) || (sp14C == 0)) {\n        return 5;\n    }\n    if ((u8) sp152 < unksp153) {\n        h(&sp4C, sp152);\n    }\n}\n";
        let asm = "addiu $sp, $sp, -0x170\njal g\naddiu $a0, $sp, 0x14C\nbeqz $t5, .L\nlhu $t5, 0x150($sp)\nlw $t0, 0x14C($sp)\nlhu $t1, 0x152($sp)\nlbu $t2, 0x153($sp)";
        let out = children(src, asm);
        let child = out.iter().find(|c| c.contains("u8 pad8[0x18]; } sp14C;")).expect("one word above");
        assert!(child.contains("union { u16 h; struct { u8 hi; u8 lo; } b; } unk6;"), "{child}");
        assert!(child.contains("u8 sp4C[0x100];") && child.contains("h(sp4C, sp14C.unk6.h);"), "{child}");
        assert!(child.contains("(sp14C.unk4 == 0) || (sp14C.unk0 == 0)"), "{child}");
        assert!(child.contains("sp14C.unk6.b.hi < sp14C.unk6.b.lo"), "{child}");
    }

    #[test]
    fn a_declared_array_ends_the_object_below_it() {
        let src = "void f(void) {
    s32 sp38;
    f32 sp28[3];
    f32 sp18;
    s32 sp20;

    g(&sp18, sp28, &sp38);
    use(sp20);
}
";
        let out = children(src, "addiu $sp, $sp, -0x50
lwc1 $f0, 0x18($sp)
lw $t0, 0x20($sp)");
        assert!(out.iter().any(|c| c.contains("u8 padC[0x4]; } sp18;")), "{out:?}");
    }

    #[test]
    fn an_unsigned_length_sizes_the_object_and_the_filler_goes() {
        let src = "void f(void) {\n    int pad[12];\n    s32 sp1C;\n    s32 sp10;\n\n    g(&sp10, 0x38U);\n    use(sp1C);\n}\n";
        let out = children(src, "addiu $sp, $sp, -0x60\nlw $t0, 0x1C($sp)");
        assert!(out.iter().any(|c| c.contains("u8 pad10[0x28]; } sp10;") && !c.contains("pad[12]")), "{out:?}");
    }

    #[test]
    fn a_member_the_draft_sets_first_is_not_the_callees() {
        let src = "void f(void) {\n    s32 sp20;\n    s32 sp24;\n\n    sp24 = 1;\n    g(&sp20);\n    use(sp24);\n}\n";
        assert!(children(src, "addiu $sp, $sp, -0x30").is_empty());
    }
}
