//! neighbour_globals_record.py: scalar globals the target reaches from one another's address, declared as members of one
//! record, or read and stored side by side: consecutive statements that each load or store one of three or more globals at
//! adjoining addresses, every one with its own `%hi`. GCC 2.7.2 lets such a load float above a store through a pointer
//! (and such a store sink below a load) while the global is a scalar, not while it is a record's member.
//! A byte array the target steps off (`extern char D_A[];`) takes the globals stored or read at those offsets, and the
//! `*(T *)((char *)D_A + k)` reads, as the members of one record.
//! A block that stores three or more such globals (words or pointers) also gives the record's stores in member order,
//! a search's own `__repair_hoisted` load put back where it is read: a load floats above a scalar's store until both the
//! record and the order are the game's, so each edit alone scored worse than the draft.
//! `variants(source, name, header, asm)` answers every case; `None` (`ni`) only where Python raises
//! (`int(offset, 0)` of a decimal with a leading zero, or a number beyond 128 bits).
use super::csource::splitlines;
use super::integer_repair_support::{edit, view, View};
use super::pattern_repairs::{finditer, group, re, re_m, slice, span, Edit};
use super::wave3_m_util::int0;
use super::cs;
use std::collections::BTreeSet;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;

const FAMILY: &str = "neighbour_globals_record";
const LIMIT: usize = 4;

fn size_of(kind: &str) -> Option<i128> {
    Some(match kind {
        "s8" | "u8" | "char" | "signed char" | "unsigned char" => 1,
        "s16" | "u16" | "short" | "unsigned short" => 2,
        "s32" | "u32" | "int" | "unsigned int" | "unsigned" | "f32" | "float" => 4,
        _ => return None,
    })
}

fn join_ws(t: &[char]) -> String {
    t.iter().collect::<String>().split(|c: char| crate::scan::py_isspace(c)).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ")
}

/// `int(text, 0)` for an optionally negative `0x..`/decimal literal; `None`: Python raises or the value is huge.
fn signed(t: &[char]) -> Option<i128> {
    let (neg, rest) = if t.first() == Some(&'-') { (true, &t[1..]) } else { (false, t) };
    let v = match int0(rest) { Ok(Some(v)) if v <= i128::MAX as u128 => v as i128, _ => return None };
    Some(if neg { -v } else { v })
}

/// `_links(asm)`: the `(address, address)` pairs the assembly reaches one from the other.
fn links(asm: &[char]) -> Option<BTreeSet<(i128, i128)>> {
    let base_re = re(r"\baddiu\s+(\$\w+),\s*\1,\s*%lo\(D_([0-9A-Fa-f]{8})\)");
    let access_re = re(r"\b(?:l[bh]u?|lw|lwc1|s[bhw]|swc1)\s+\$\w+,\s*(-?(?:0[xX][0-9a-fA-F]+|\d+))\((\$\w+)\)");
    let writes_re = re(r"^\s*(?:/\*.*?\*/)?\s*(?!s[bhwd]\b|swc1\b|sdc1\b|b|j|nop)[a-z][\w.]*\s+(\$\w+)\b");
    let mut held: Vec<(Text, i128)> = vec![];
    let mut found = BTreeSet::new();
    for line in splitlines(asm) {
        if let Some(b) = base_re.search(line, 0) {
            let reg = group(line, &b, 1).to_vec();
            let addr = i128::from_str_radix(&group(line, &b, 2).iter().collect::<String>(), 16).unwrap();
            if let Some(e) = held.iter_mut().find(|e| e.0 == reg) { e.1 = addr; } else { held.push((reg, addr)); }
            continue;
        }
        if let Some(a) = access_re.search(line, 0) {
            let reg = group(line, &a, 2);
            if let Some(h) = held.iter().find(|e| e.0 == reg) {
                let offset = signed(group(line, &a, 1))?;
                if offset != 0 { found.insert((h.1, h.1 + offset)); }
            }
        }
        if let Some(w) = writes_re.match_at(line, 0) {
            let reg = group(line, &w, 1);
            held.retain(|e| e.0 != reg);
        }
    }
    Some(found)
}

fn groups_of(links: &BTreeSet<(i128, i128)>, known: &[(i128, Caps)]) -> Vec<BTreeSet<i128>> {
    let mut groups: Vec<BTreeSet<i128>> = vec![];
    for pair in links {
        if !(known.iter().any(|k| k.0 == pair.0) && known.iter().any(|k| k.0 == pair.1)) { continue }
        let mut joined: BTreeSet<i128> = [pair.0, pair.1].into_iter().collect();
        let hit: Vec<BTreeSet<i128>> = groups.iter().filter(|g| g.iter().any(|x| joined.contains(x))).cloned().collect();
        for g in hit {
            joined.extend(g.iter().copied());
            let at = groups.iter().position(|x| *x == g).unwrap();
            groups.remove(at);
        }
        groups.push(joined);
    }
    groups.sort_by_key(|g| *g.iter().next().unwrap());
    groups
}

/// Groups of three or more same-sized scalars at adjoining addresses that a run of neighbouring statements each loads
/// (`x = D_A;`) or stores (`D_A = x;`), where the target takes every address by its own `%hi`.
fn runs(part: &View, asm: &[char], known: &[(i128, Caps)]) -> Vec<BTreeSet<i128>> {
    let clean = &part.clean;
    let load_re = re(r"^[ \t]*[^=;{}]+=\s*D_([0-9A-Fa-f]{8})\s*;[ \t\r]*$");
    let store_re = re(r"^[ \t]*D_([0-9A-Fa-f]{8})\s*=[^=;{}]+;[ \t\r]*$");
    let mut found: Vec<BTreeSet<i128>> = vec![];
    let mut run: BTreeSet<i128> = BTreeSet::new();
    let body = slice(clean, part.opening, part.end);
    for line in splitlines(body).into_iter().chain(std::iter::once(&[] as &[char])) {
        let hit = load_re.match_at(line, 0).or_else(|| store_re.match_at(line, 0));
        if let Some(h) = hit {
            let address = i128::from_str_radix(&group(line, &h, 1).iter().collect::<String>(), 16).unwrap();
            if known.iter().any(|k| k.0 == address) { run.insert(address); continue }
        }
        let mut block: Vec<i128> = vec![];
        let mut flush = |block: &mut Vec<i128>| {
            if block.len() >= 3 { found.push(block.iter().copied().collect()) }
            block.clear();
        };
        for &address in &run {
            let (_, hit) = known.iter().find(|k| k.0 == address).unwrap();
            let size = size_of(&join_ws(group(clean, hit, 1)));
            if let Some(&last) = block.last() {
                let before = &known.iter().find(|k| k.0 == last).unwrap().1;
                let width = size_of(&join_ws(group(clean, before, 1)));
                if width != size || width != Some(address - last) { flush(&mut block) }
            }
            let own = format!(r"%hi\(D_{address:08X}\)");
            if re(&own).search(asm, 0).is_none() { flush(&mut block); continue }
            block.push(address);
        }
        flush(&mut block);
        run.clear();
    }
    found
}

/// `_members(group, known)`: the record's body, `None` when a member's size runs into the next one.
fn members(group: &BTreeSet<i128>, hits: &dyn Fn(i128) -> (String, Text), ) -> Option<String> {
    let base = *group.iter().next().unwrap();
    let (mut lines, mut at) = (vec![], 0i128);
    for &address in group {
        let kind = hits(address).0;
        let size = size_of(&kind).unwrap();
        let offset = address - base;
        if offset < at || offset % size != 0 { return None }
        if offset > at { lines.push(format!("    u8 pad{at:X}[0x{:X}];", offset - at)); }
        lines.push(format!("    {kind} unk{offset:X};"));
        at = offset + size;
    }
    Some(lines.join("\n"))
}

pub fn variants(source: &[char], name: &[char], header: &[char], asm: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if asm.is_empty() { return Some(vec![]) }
    let clean = &part.clean;
    let extern_re = re_m(r"^[ \t]*extern[ \t]+((?:(?:un)?signed[ \t]+)?[A-Za-z_]\w*)[ \t]+(D_([0-9A-Fa-f]{8}))[ \t]*;[ \t]*\n?");
    let mut known: Vec<(i128, Caps)> = vec![];
    for hit in finditer(&extern_re, clean, 0, part.opening) {
        let glob: String = group(clean, &hit, 2).iter().collect();
        if size_of(&join_ws(group(clean, &hit, 1))).is_none() || re(&format!(r"\b{glob}\b")).search(header, 0).is_some() { continue }
        if finditer(&re_m(&format!(r"^[ \t]*extern\b[^;\n]*\b{glob}\b")), clean, 0, clean.len()).len() != 1 { continue }
        if re(&format!(r"\b(?:[su](?:8|16|32)|f32|int|char|short)\s+\**\s*{glob}\b")).search(slice(clean, part.opening, part.end), 0).is_some() { continue }
        let address = i128::from_str_radix(&group(clean, &hit, 3).iter().collect::<String>(), 16).unwrap();
        if let Some(e) = known.iter_mut().find(|e| e.0 == address) { e.1 = hit; } else { known.push((address, hit)); }
    }
    // (a use in another function of the same source would be left naming a member the record replaced)
    known = known.into_iter().filter(|(_, hit)| {
        let (s, e) = span(hit, 0);
        let mut outside = clean[..s].to_vec();
        outside.extend_from_slice(slice(clean, e, part.opening));
        outside.extend_from_slice(slice(clean, part.end, clean.len()));
        re(&format!(r"\b{}\b", group(clean, hit, 2).iter().collect::<String>())).search(&outside, 0).is_none()
    }).collect();
    let found = links(asm)?;
    let mut groups = groups_of(&found, &known);
    for run in runs(&part, asm, &known) {
        if !groups.iter().any(|g| !g.is_disjoint(&run)) { groups.push(run); }
    }
    groups.truncate(LIMIT);
    let mut chosen: Vec<Vec<Edit>> = vec![];
    for g in &groups {
        if let Some(edits) = group_edits(source, &part, g, &known) { if !edits.is_empty() { chosen.push(edits); } }
    }
    chosen.extend(cursor_record(source, &part, header));
    chosen.extend(byte_bases(source, &part, header, &found, &known).into_iter().take(LIMIT));
    let ordered: Vec<Vec<Edit>> = member_order(&part, header, asm).into_iter().take(LIMIT).collect();
    let mut out: Vec<(Text, Text)> = chosen.iter().map(|e| (cs(FAMILY), edit(source, e))).collect();
    if chosen.len() > 1 {
        let all: Vec<Edit> = chosen.iter().flatten().cloned().collect();
        out.push((cs(FAMILY), edit(source, &all)));
    }
    for edits in &ordered {
        let child = edit(source, edits);
        if out.iter().all(|(_, text)| *text != child) { out.push((cs(FAMILY), child)); }
    }
    Some(out)
}

/// One statement of a block that stores a global: where it stands, the address, and the value's text.
struct Store { start: usize, end: usize, address: i128, value: String }

/// The store at `at` (after its blanks): `D_A = v;`, `(&D_A)[k] = v;` or a search's `{ T *held = &D_A; (*held) = v; }`.
fn store_at(clean: &[char], at: usize, end: usize, known: &[(i128, Caps)]) -> Option<Store> {
    let from = at + clean[at..end].iter().position(|c| !c.is_whitespace())?;
    let text = |h: &Caps, k: usize| group(clean, h, k).iter().collect::<String>().trim().to_string();
    let of = |name: &str| known.iter().find(|(_, h)| text(h, 2) == name);
    let done = |h: &Caps, address: i128, value: usize| {
        let (start, end) = span(h, 0);
        Some(Store { start, end, address, value: text(h, value) })
    };
    if let Some(h) = re(r"([A-Za-z_]\w*)\s*=(?!=)\s*([^;{}]+);").match_at(clean, from) {
        return done(&h, of(&text(&h, 1))?.0, 2);
    }
    if let Some(h) = re(r"\(\s*&\s*([A-Za-z_]\w*)\s*\)\s*\[\s*(-?\s*(?:0[xX][0-9a-fA-F]+|\d+))\s*\]\s*=(?!=)\s*([^;{}]+);").match_at(clean, from) {
        let (address, declared) = of(&text(&h, 1))?;
        let step = signed(&cs(&text(&h, 2).replace(' ', "")))?;
        let to = address + step * width_of(&text(declared, 1))?;
        return known.iter().any(|k| k.0 == to).then(|| done(&h, to, 3)).flatten();
    }
    let h = re(r"\{\s*[A-Za-z_]\w*\s*\*\s*(\w+)\s*=\s*&\s*([A-Za-z_]\w*)\s*;\s*\(?\s*\*\s*\1\s*\)?\s*=(?!=)\s*([^;{}]+);\s*\}").match_at(clean, from)?;
    done(&h, of(&text(&h, 2))?.0, 3)
}

/// `size_of`, or a pointer's.
fn width_of(kind: &str) -> Option<i128> {
    if kind.ends_with('*') { Some(4) } else { size_of(&join_ws(&cs(kind))) }
}

/// Every block of stores to three or more adjoining globals, written as one record's members in member order.
fn member_order(part: &View, header: &[char], asm: &[char]) -> Vec<Vec<Edit>> {
    let clean = &part.clean;
    let end = part.end.min(clean.len());
    let extern_re = re_m(r"^[ \t]*extern[ \t]+((?:(?:un)?signed[ \t]+)?[A-Za-z_]\w*(?:[ \t]*\*)?)[ \t]*\b(D_([0-9A-Fa-f]{8}))[ \t]*;[ \t]*\n?");
    let text = |h: &Caps, k: usize| group(clean, h, k).iter().collect::<String>().trim().to_string();
    let mut known: Vec<(i128, Caps)> = vec![];
    for h in finditer(&extern_re, clean, 0, part.opening) {
        let name = text(&h, 2);
        let word = re(&format!(r"\b{name}\b"));
        let (from, to) = span(&h, 0);
        let elsewhere = [&clean[..from], slice(clean, to, part.opening), slice(clean, end, clean.len())];
        let address = i128::from_str_radix(&text(&h, 3), 16).unwrap();
        if width_of(&text(&h, 1)).is_none() || word.search(header, 0).is_some() || elsewhere.iter().any(|t| word.search(t, 0).is_some()) { continue }
        if re(&format!(r"%hi\(D_{address:08X}\)")).search(asm, 0).is_some() { known.push((address, h)); }
    }
    let mut out = vec![];
    let mut at = part.opening + 1;
    while at < end {
        let mut stores: Vec<Store> = vec![];
        let mut next = at;
        while let Some(s) = store_at(clean, next, end, &known) {
            next = s.end;
            stores.push(s);
        }
        if let Some(edits) = ordered_block(part, &known, &stores) { out.push(edits); }
        // on to the next statement's start
        at = match clean[next.max(at)..end].iter().position(|c| matches!(c, ';' | '{' | '}')) {
            Some(k) => next.max(at) + k + 1,
            None => break,
        };
    }
    out
}

fn ordered_block(part: &View, known: &[(i128, Caps)], stores: &[Store]) -> Option<Vec<Edit>> {
    let clean = &part.clean;
    let end = part.end.min(clean.len());
    let group_: BTreeSet<i128> = stores.iter().map(|s| s.address).collect();
    if group_.len() < 3 || group_.len() != stores.len() { return None }
    let text = |h: &Caps, k: usize| group(clean, h, k).iter().collect::<String>().trim().to_string();
    let find = |a: i128| known.iter().find(|k| k.0 == a).map(|k| &k.1).unwrap();
    let addresses: Vec<i128> = group_.iter().copied().collect();
    if addresses.windows(2).any(|w| w[1] - w[0] != width_of(&text(find(w[0]), 1)).unwrap_or(0)) { return None }
    let base = addresses[0];
    let first_name = text(find(base), 2);
    let record = format!("Record_{first_name}");
    if re(&format!(r"\b{record}\b")).search(clean, 0).is_some() { return None }
    let member = |a: i128| format!("{first_name}.unk{:X}", a - base);
    let names: Vec<String> = addresses.iter().map(|a| text(find(*a), 2)).collect();
    let word = re(&format!(r"(?<![\w.>])(?:{})\b", names.join("|")));
    // the values change places: none may call anything, set anything or read a member
    let quiet = |v: &str| word.search(&cs(v), 0).is_none() && re(r"\b(?!M2C_FIELD\b|sizeof\b)[A-Za-z_]\w*\s*\(|\+\+|--|[^=!<>]=(?!=)").search(&cs(v), 0).is_none();
    if !stores.iter().all(|s| quiet(&s.value)) { return None }
    let mut edits: Vec<Edit> = vec![];
    let fields: Vec<String> = addresses.iter().map(|a| {
        let kind = text(find(*a), 1);
        format!("    {kind}{}unk{:X};", if kind.ends_with('*') { "" } else { " " }, a - base)
    }).collect();
    let typed = format!("typedef struct {{\n{}\n}} {record};\nextern {record} {first_name};\n", fields.join("\n"));
    let top = addresses.iter().map(|a| span(find(*a), 0)).min().unwrap();
    for a in &addresses {
        let (s, e) = span(find(*a), 0);
        edits.push((s, e, if (s, e) == top { cs(&typed) } else { vec![] }));
    }
    let (from, to) = (stores.first()?.start, stores.last()?.end);
    let mut values: Vec<(i128, String)> = stores.iter().map(|s| (s.address, s.value.clone())).collect();
    // a load the search hoisted into a local of its own, read once, here: back where it is read
    for h in finditer(&re_m(r"^[ \t]*(__repair_hoisted\w*)[ \t]*=(?!=)[ \t]*([^;{}]+);[ \t]*\n?"), clean, part.opening, end) {
        let (local, load) = (text(&h, 1), text(&h, 2));
        let uses = finditer(&re(&format!(r"\b{local}\b")), clean, part.opening, end);
        let declared = finditer(&re_m(&format!(r"^[ \t]*[A-Za-z_]\w*[ \t*]*\b{local}[ \t]*;[ \t]*\n?")), clean, part.opening, end);
        let [declaration] = declared.as_slice() else { continue };
        if uses.len() != 3 || !quiet(&load) { continue }
        let own = re(&format!(r"\b{local}\b"));
        let Some(v) = values.iter_mut().find(|(_, v)| own.search(&cs(v), 0).is_some()) else { continue };
        let mut depth = 0i32;
        let loose = load.chars().any(|c| {
            depth += match c { '(' | '[' => 1, ')' | ']' => -1, _ => 0 };
            depth == 0 && "+-*/&|?^<".contains(c)
        });
        v.1 = v.1.replace(&local, &if loose { format!("({load})") } else { load });
        for hit in [&h, declaration] {
            let (s, e) = span(hit, 0);
            edits.push((s, e, vec![]));
        }
    }
    values.sort_by_key(|v| v.0);
    let line = clean[..from].iter().rposition(|c| *c == '\n').map_or(0, |k| k + 1);
    let indent: String = clean[line..from].iter().take_while(|c| c.is_whitespace()).collect();
    let block: Vec<String> = values.iter().map(|(a, v)| format!("{} = {v};", member(*a))).collect();
    edits.push((from, to, cs(&block.join(&format!("\n{indent}")))));
    for u in finditer(&word, clean, part.opening + 1, end) {
        let (s, e) = span(&u, 0);
        if s >= from && e <= to { continue }
        let name: String = clean[s..e].iter().collect();
        let a = addresses[names.iter().position(|n| *n == name)?];
        edits.push((s, e, cs(&member(a))));
    }
    edits.sort_by_key(|e| e.0);
    Some(edits)
}

/// One record per byte array the target reaches other globals from: `extern char X[];` becomes a record whose members
/// are the scalars and sized arrays declared at the reached offsets and the cast reads off `X`; a bare `X` is its address.
fn byte_bases(source: &[char], part: &View, header: &[char], links_: &BTreeSet<(i128, i128)>, known: &[(i128, Caps)]) -> Vec<Vec<Edit>> {
    let clean = &part.clean;
    let end = part.end.min(clean.len());
    let body = &clean[..end];
    let base_re = re_m(r"^[ \t]*extern[ \t]+(?:(?:un)?signed[ \t]+)?(?:char|s8|u8)[ \t]+(D_([0-9A-Fa-f]{8}))[ \t]*\[[ \t]*\][ \t]*;[ \t]*\n?");
    let array_re = re_m(r"^[ \t]*extern[ \t]+((?:(?:un)?signed[ \t]+)?[A-Za-z_]\w*)[ \t]+(D_([0-9A-Fa-f]{8}))[ \t]*\[[ \t]*(0x[0-9A-Fa-f]+|\d+)[ \t]*\][ \t]*;[ \t]*\n?");
    let arrays = finditer(&array_re, clean, 0, part.opening);
    let text = |h: &Caps, k: usize| group(clean, h, k).iter().collect::<String>();
    let hex = |h: &Caps, k: usize| i128::from_str_radix(&text(h, k), 16).unwrap();
    let mut out = vec![];
    for decl in finditer(&base_re, clean, 0, part.opening) {
        let (base, address) = (text(&decl, 1), hex(&decl, 2));
        if re(&format!(r"\b{base}\b")).search(header, 0).is_some() { continue }
        // offset -> (type, the sized array's length, the name the member replaces)
        let mut members: Vec<(i128, String, Option<i128>, Option<String>)> = vec![];
        let mut removed: Vec<(usize, usize)> = vec![];
        for &(from, to) in links_ {
            if from != address || to <= address { continue }
            if let Some((_, h)) = known.iter().find(|k| k.0 == to) {
                members.push((to - address, join_ws(group(clean, h, 1)), None, Some(text(h, 2))));
                removed.push(span(h, 0));
            } else if let Some(h) = arrays.iter().find(|h| hex(h, 3) == to) {
                let kind = join_ws(group(clean, h, 1));
                let Some(length) = signed(group(clean, h, 4)) else { continue };
                if size_of(&kind).is_none() || re(&format!(r"\b{}\b", text(h, 2))).search(header, 0).is_some() { continue }
                members.push((to - address, kind, Some(length), Some(text(h, 2))));
                removed.push(span(h, 0));
            }
        }
        if members.is_empty() { continue }
        let cast_re = re(&format!(r"\*\s*\(\s*([A-Za-z_]\w*)\s*\*\s*\)\s*\(\s*\(\s*(?:char|s8|u8)\s*\*\s*\)\s*{base}\s*\+\s*(0x[0-9A-Fa-f]+|\d+)\s*\)"));
        let mut casts: Vec<(usize, usize, i128)> = vec![];
        for h in finditer(&cast_re, body, part.opening, end) {
            let Some(offset) = signed(group(body, &h, 2)) else { continue };
            let kind = text(&h, 1);
            if size_of(&kind).is_none() { continue }
            match members.iter().find(|m| m.0 == offset) {
                Some(m) if m.1 != kind || m.2.is_some() => continue,
                Some(_) => {}
                None => members.push((offset, kind, None, None)),
            }
            let (a, b) = span(&h, 0);
            casts.push((a, b, offset));
        }
        members.sort_by_key(|m| m.0);
        let (mut lines, mut at, mut fits) = (vec![], 0i128, true);
        for (offset, kind, length, _) in &members {
            let size = size_of(kind).unwrap();
            if *offset < at || offset % size != 0 { fits = false; break }
            if *offset > at { lines.push(format!("    u8 pad{at:X}[0x{:X}];", offset - at)); }
            let dimension = length.map_or(String::new(), |n| format!("[{n}]"));
            lines.push(format!("    {kind} unk{offset:X}{dimension};"));
            at = offset + size * length.unwrap_or(1);
        }
        let record = format!("Record_{base}");
        if !fits || re(&format!(r"\b{record}\b")).search(source, 0).is_some() { continue }
        let (ds, de) = span(&decl, 0);
        // the record stands where the last of the replaced declarations stood, after every type it could need
        let last = removed.iter().copied().chain([(ds, de)]).max().unwrap();
        let typed = cs(&format!("typedef struct {{\n{}\n}} {record};\nextern {record} {base};\n", lines.join("\n")));
        let mut edits: Vec<Edit> = removed.iter().copied().chain([(ds, de)]).map(|(a, b)| (a, b, if (a, b) == last { typed.clone() } else { vec![] })).collect();
        for &(a, b, offset) in &casts { edits.push((a, b, cs(&format!("{base}.unk{offset:X}")))); }
        for (offset, _, _, name) in &members {
            let Some(name) = name else { continue };
            for u in finditer(&re(&format!(r"(?<![\w.>]){name}\b")), body, part.opening + 1, end) {
                let (a, b) = span(&u, 0);
                edits.push((a, b, cs(&format!("{base}.unk{offset:X}"))));
            }
        }
        let mut plain = true;
        for u in finditer(&re(&format!(r"(?<![\w.>]){base}\b")), body, part.opening + 1, end) {
            let (a, b) = span(&u, 0);
            if casts.iter().any(|c| c.0 <= a && b <= c.1) { continue }
            let before = body[..a].iter().rev().find(|c| !c.is_whitespace());
            let after = body[b..].iter().find(|c| !c.is_whitespace());
            if !matches!(before, Some('(' | ',' | '=')) || !matches!(after, Some(')' | ',' | ';')) { plain = false; break }
            edits.push((a, b, cs(&format!("(char *)&{base}"))));
        }
        if !plain { continue }
        edits.sort_by_key(|e| e.0);
        out.push(edits);
    }
    out
}

/// Byte cursors set once to a global's address (`q = (u8 *) &D_A; q2 = q + 0xC0;`) and read as `*(T *)(q + K)`: every
/// place they reach, and the globals declared among them, as the members of one record at the lowest address. With one
/// symbol GCC derives the addresses from each other; a cursor and separate symbols are unrelated values to it.
fn cursor_record(source: &[char], part: &View, header: &[char]) -> Option<Vec<Edit>> {
    let clean = &part.clean;
    let body = part.opening + 1;
    let end = part.end.min(clean.len());
    let whole = |m: &Caps, k: usize| group(clean, m, k).iter().collect::<String>();
    let set = re(r"(?<=[;{}])\s*([A-Za-z_]\w*)\s*=\s*(?:\((?:u8|s8|char|void)\s*\*\)\s*)?(?:&\s*D_([0-9A-Fa-f]{8})|([A-Za-z_]\w*)\s*([+-])\s*(0[xX][0-9a-fA-F]+|\d+))\s*;");
    let mut cursors: Vec<(String, i128)> = vec![];
    let mut edits: Vec<Edit> = vec![];
    for m in finditer(&set, clean, body, end) {
        let own = whole(&m, 1);
        let base = match (m[4].is_some(), m[6].is_some()) {
            (true, _) => i128::from_str_radix(&whole(&m, 2), 16).ok()?,
            _ => {
                let Some(from) = cursors.iter().find(|c| c.0 == whole(&m, 3)) else { continue };
                let by = signed(group(clean, &m, 5))?;
                from.1 + if whole(&m, 4) == "-" { -by } else { by }
            }
        };
        let declared = finditer(&re(&format!(r"(?<=[;{{}}])\s*(?:u8|s8|char|void)\s*\*\s*{own}\s*;")), clean, part.opening, end);
        let written = finditer(&re(&format!(r"(?<![\w.>]){own}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?<![\w.>]){own}\s*(?:\+\+|--)|(?:\+\+|--|(?&))\s*{own}\b")), clean, body, end);
        let [line] = &declared[..] else { continue };
        if written.len() != 1 || cursors.iter().any(|c| c.0 == own) {
            continue;
        }
        let (s, e) = span(line, 0);
        edits.push((s, e, vec![]));
        edits.push((span(&m, 0).0, span(&m, 0).1, vec!['\n']));
        cursors.push((own, base));
    }
    if cursors.is_empty() {
        return None;
    }
    // each place: its address, its type, and the text it replaces
    let mut places: Vec<(i128, String, usize, usize)> = vec![];
    let set_spans: Vec<(usize, usize)> = edits.iter().map(|e| (e.0, e.1)).collect();
    for (own, base) in &cursors {
        let read = re(&format!(r"\*\s*\(\s*((?:struct\s+)?[A-Za-z_]\w*)\s*(\*+)\s*\)\s*(?:\(\s*{own}\s*(?:([+-])\s*(0[xX][0-9a-fA-F]+|\d+)\s*)?\)|{own}\b)"));
        let mut covered = vec![];
        for m in finditer(&read, clean, body, end) {
            let by = if m[8].is_some() { signed(group(clean, &m, 4))? } else { 0 };
            let stars = whole(&m, 2).len() - 1;
            let kind = if stars == 0 { whole(&m, 1) } else { format!("{} {}", whole(&m, 1), "*".repeat(stars)) };
            let (s, e) = span(&m, 0);
            places.push((base + if m[6].is_some() && whole(&m, 3) == "-" { -by } else { by }, kind, s, e));
            covered.push((s, e));
        }
        for u in finditer(&re(&format!(r"(?<![\w.>]){own}\b")), clean, body, end) {
            let at = span(&u, 0).0;
            if !covered.iter().chain(&set_spans).any(|c| c.0 <= at && at < c.1) {
                return None; // used as an address
            }
        }
    }
    let (low, high) = (places.iter().map(|p| p.0).min()?, places.iter().map(|p| p.0).max()?);
    // the globals among them, and the ones the cursors start from
    let extern_re = re_m(r"^[ \t]*extern[ \t]+((?:struct[ \t]+)?[A-Za-z_]\w*)[ \t]*(\**)[ \t]*(D_([0-9A-Fa-f]{8}))[ \t]*(\[[^\]]*\])?[ \t]*;[ \t]*\n?");
    let mut first: Option<usize> = None;
    for hit in finditer(&extern_re, clean, 0, part.opening) {
        let address = i128::from_str_radix(&whole(&hit, 4), 16).ok()?;
        if address < low || address > high {
            continue;
        }
        let glob = whole(&hit, 3);
        let (s, e) = span(&hit, 0);
        let uses: Vec<(usize, usize)> = finditer(&re(&format!(r"(?<![\w.>]){glob}\b")), clean, 0, clean.len()).iter().map(|u| span(u, 0)).filter(|u| (u.0 < s || u.0 >= e) && !set_spans.iter().any(|c| c.0 <= u.0 && u.0 < c.1)).collect();
        if hit[10].is_some() || re(&format!(r"\b{glob}\b")).search(header, 0).is_some() || uses.iter().any(|u| u.0 < body || u.0 >= end) {
            return None;
        }
        let kind = if group(clean, &hit, 2).is_empty() { whole(&hit, 1) } else { format!("{} {}", whole(&hit, 1), whole(&hit, 2)) };
        places.extend(uses.iter().map(|u| (address, kind.clone(), u.0, u.1)));
        edits.push((s, e, vec![]));
        first = Some(first.map_or(s, |f| f.min(s)));
    }
    let mut members: Vec<(i128, String)> = vec![];
    places.sort();
    for (address, kind, ..) in &places {
        match members.last() {
            Some(last) if last.0 == *address => {
                if last.1 != *kind {
                    return None;
                }
            }
            _ => members.push((*address, kind.clone())),
        }
    }
    if members.len() < 2 {
        return None;
    }
    let base = format!("D_{low:08X}");
    let record = format!("Record_{base}");
    if re(&format!(r"\b{record}\b")).search(source, 0).is_some() {
        return None;
    }
    let (mut lines, mut at) = (String::new(), low);
    for (address, kind) in &members {
        let size = if kind.contains('*') { 4 } else { size_of(kind)? };
        if *address < at || address % size != 0 {
            return None;
        }
        if *address > at {
            lines += &format!("    u8 pad{:X}[0x{:X}];\n", at - low, address - at);
        }
        lines += &format!("    {kind}{}unk{:X};\n", if kind.ends_with('*') { "" } else { " " }, address - low);
        at = address + size;
    }
    // the symbol of the lowest place may be the one the cursor started from, declared and never named again
    let start = first?;
    edits.push((start, start, cs(&format!("typedef struct {{\n{lines}}} {record};\nextern {record} {base};\n"))));
    edits.extend(places.into_iter().map(|(address, _, s, e)| (s, e, cs(&format!("{base}.unk{:X}", address - low)))));
    Some(edits)
}

fn group_edits(source: &[char], part: &View, group_: &BTreeSet<i128>, known: &[(i128, Caps)]) -> Option<Vec<Edit>> {
    let clean = &part.clean;
    let find = |a: i128| known.iter().find(|k| k.0 == a).map(|k| &k.1).unwrap();
    let lowest = *group_.iter().next().unwrap();
    let base: String = group(clean, find(lowest), 2).iter().collect();
    let body = members(group_, &|a| (join_ws(group(clean, find(a), 1)), group(clean, find(a), 2).to_vec()))?;
    let record = format!("Record_{base}");
    if re(&format!(r"\b{record}\b")).search(source, 0).is_some() { return None }
    let first = group_.iter().min_by_key(|a| span(find(**a), 0).0).unwrap();
    let mut edits: Vec<Edit> = vec![];
    for &address in group_ {
        let hit = find(address);
        let text = if address == *first { cs(&format!("typedef struct {{\n{body}\n}} {record};\nextern {record} {base};\n")) } else { vec![] };
        let (hs, he) = span(hit, 0);
        edits.push((hs, he, text));
        let member = cs(&format!("{base}.unk{:X}", address - lowest));
        let name: String = group(clean, hit, 2).iter().collect();
        let region = &clean[..part.end.min(clean.len())];
        for u in finditer(&re(&format!(r"(?<![\w.>]){name}\b")), region, 0, region.len()) {
            let (us, ue) = span(&u, 0);
            if us > part.opening { edits.push((us, ue, member.clone())); }
        }
    }
    Some(edits)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "neighbour_globals_record.variants" => {
            let header = a.get(2).map_or(vec![], |x| text(x));
            let asm = a.get(3).map_or(vec![], |x| text(x));
            Some(match variants(&text(a[0]), &text(a[1]), &header, &asm) {
                Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
                None => "ni".into(),
            })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "extern s32 D_80001000;\nextern s32 D_80001004;\nextern s32 D_80001008;\nvoid f(s32 *t) {\n    t[4] = D_80001000;\n    t[5] = D_80001004;\n    t[6] = D_80001008;\n}\n";
    const ASM: &str = "lui $v0, %hi(D_80001000)\nlui $v0, %hi(D_80001004)\nlui $v0, %hi(D_80001008)\n";

    fn run(source: &str, asm: &str) -> Vec<(Text, Text)> {
        variants(&cs(source), &cs("f"), &[], &cs(asm)).unwrap()
    }

    #[test]
    fn loads_side_by_side_become_members() {
        let out = run(SOURCE, ASM);
        assert_eq!(out.len(), 1);
        let text: String = out[0].1.iter().collect();
        assert!(text.contains("extern Record_D_80001000 D_80001000;"));
        assert!(text.contains("t[6] = D_80001000.unk8;"));
        assert!(!text.contains("extern s32 D_80001004;"));
    }

    #[test]
    fn a_global_reached_off_another_has_no_run() {
        assert!(run(SOURCE, "lui $v0, %hi(D_80001000)\n").is_empty());
    }

    #[test]
    fn a_hole_or_two_globals_are_not_a_record() {
        assert!(run(&SOURCE.replace("D_80001008", "D_80001010"), &ASM.replace("D_80001008", "D_80001010")).is_empty());
    }

    #[test]
    fn a_blocks_stores_take_member_order_with_the_hoisted_load_put_back() {
        let source = "extern s32 *D_80001000;\nextern s32 D_80001004;\nextern s32 D_80001008;\nextern s32 D_8000100C;\nvoid f(s32 **t) {\n    s32 *__repair_hoisted;\n    __repair_hoisted = t[2];\n    if (t[1] == 0) {\n        D_80001000 = D_A;\n        (&D_8000100C)[-1] = 0x10;\n{\ns32 *held = &D_8000100C;\n(*held) = 0;\n}\n        D_80001004 = __repair_hoisted[6];\n        g();\n    }\n    h(D_80001008);\n}\n";
        let asm = "lui $at, %hi(D_80001000)\nlui $at, %hi(D_80001004)\nlui $at, %hi(D_80001008)\nlui $at, %hi(D_8000100C)\n";
        let out = run(source, asm);
        assert_eq!(out.len(), 1);
        let text: String = out[0].1.iter().collect();
        assert!(text.contains("typedef struct {\n    s32 *unk0;\n    s32 unk4;\n    s32 unk8;\n    s32 unkC;\n} Record_D_80001000;"), "{text}");
        assert!(text.contains("        D_80001000.unk0 = D_A;\n        D_80001000.unk4 = t[2][6];\n        D_80001000.unk8 = 0x10;\n        D_80001000.unkC = 0;\n        g();"), "{text}");
        assert!(!text.contains("__repair_hoisted") && text.contains("h(D_80001000.unk8);"), "{text}");
        // a value that calls something keeps its place
        assert!(run(&source.replace("= 0x10;", "= k(1);"), asm).is_empty());
    }

    #[test]
    fn a_byte_array_takes_the_globals_stored_off_it() {
        let source = "extern signed char D_8000000C;\nextern signed char D_8000000D;\nextern char D_80000000[];\nvoid f(void) {\n    g(D_80000000);\n    D_8000000C = 1;\n    D_8000000D = 2;\n}\n";
        let asm = "addiu $v0, $v0, %lo(D_80000000)\nsb $a0, 0xC($v0)\nsb $a1, 0xD($v0)\n";
        let out = run(source, asm);
        assert_eq!(out.len(), 1);
        let text: String = out[0].1.iter().collect();
        assert!(text.contains("u8 pad0[0xC];\n    signed char unkC;\n    signed char unkD;\n} Record_D_80000000;\nextern Record_D_80000000 D_80000000;"));
        assert!(text.contains("g((char *)&D_80000000);\n    D_80000000.unkC = 1;"));
    }

    #[test]
    fn byte_cursors_over_globals_are_one_record() {
        let source = "extern u8 D_80010010;\nextern f32 D_80010018;\nextern void *D_80010024;\n\nvoid f(void) {\n    u8 *q;\n    u8 *q2;\n\n    q = (u8 *) &D_80010010;\n    q2 = q + 0x10;\n    g(*(f32 *)(q + 0) - D_80010018, *(void **)(q2 + 8), D_80010024);\n    *(s8 *)(q - 4) = 1;\n}\n";
        let out = variants(&cs(source), &cs("f"), &[], &cs("nop")).unwrap();
        let text: String = out[0].1.iter().collect();
        assert!(text.contains("typedef struct {\n    s8 unk0;\n    u8 pad1[0x3];\n    f32 unk4;\n    u8 pad8[0x4];\n    f32 unkC;\n    u8 pad10[0x8];\n    void *unk18;\n    void *unk1C;\n} Record_D_8001000C;\nextern Record_D_8001000C D_8001000C;"), "{text}");
        assert!(text.contains("g(D_8001000C.unk4 - D_8001000C.unkC, D_8001000C.unk1C, D_8001000C.unk18);\n    D_8001000C.unk0 = 1;") && !text.contains("q2"), "{text}");
        // a cursor passed on is an address, not a member
        assert!(variants(&cs(&source.replace("*(s8 *)(q - 4) = 1", "h(q)")), &cs("f"), &[], &cs("nop")).unwrap().is_empty());
    }
}
