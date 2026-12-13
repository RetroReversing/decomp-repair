//! stack_header_buffer.py: restore a serialized stack buffer whose individual fields m2c declares as separate locals.
//! The outer `None` (`ni`): Python would raise (`abi_register_names`, an `IndexError` in `_written_word`, a number beyond `i128`).
use super::csource::splitlines;
use super::ido_mapped_poll::{normal_text, search, words, Named};
use super::integer_repair_support::{edit, integer, view, View, IDENT, NUMBER};
use super::large_stack_drafts::shape;
use super::pattern_repairs::{contains, finditer, re, re_m, slice, Edit};
use super::{cs, escape, rx};

type Text = Vec<char>;
/// (callee, symbol, dest, width in bytes, offset) of one field.
type Field = (String, String, i128, i128, i128);

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn match_at<'a>(pattern: &str, text: &'a [char], pos: usize) -> Option<Named<'a>> {
    let r = rx(&[&cs(pattern)], 0);
    let m = r.match_at(text, pos)?;
    Some(Named { text, m, names: r.names.clone() })
}

/// `pattern.fullmatch(text)` for a pattern without named groups: the start/end of the whole match and groups.
fn full(pattern: &str, text: &[char]) -> Option<Vec<Option<usize>>> {
    rx(&[&cs("(?:"), &cs(pattern), &cs(r")\Z")], 0).match_at(text, 0)
}

fn start_pattern() -> String {
    format!(r"addiu \$sp, \$sp, -(?P<frame>\d+)\naddiu \$a0, \$sp, (?P<base>\d+)\nsw \$ra, (?P<save>\d+)\(\$sp\)\njal (?P<read>{IDENT})\naddiu \$a1, \$zero, (?P<size>\d+)\n")
}

fn field_pattern() -> String {
    format!(
        r"jal (?P<call>{IDENT})\naddiu \$a0, \$sp, (?P<address>\d+)\nlui \$at, %hi\((?P<symbol>{IDENT}) \+ (?P<offset>\d+)\)\n(?P<store>sh|sw) \$v0, %lo\((?P=symbol) \+ (?P=offset)\)\(\$at\)\n"
    )
}

type Evidence = (String, i128, i128, Vec<Field>);

/// `_evidence(asm)`. Outer `None`: Python raises.
fn evidence(asm: &[char]) -> Option<Option<Evidence>> {
    if !contains(asm, "jal") || !contains(asm, "%hi") {
        return Some(None);
    }
    let lines = normal_text(asm)?;
    let from = cs("addu $v0, $zero, $zero");
    let to = cs("move $v0, $zero");
    let mut replaced: Text = vec![];
    let mut i = 0;
    while i < lines.len() {
        if lines[i..].starts_with(&from) {
            replaced.extend_from_slice(&to);
            i += from.len();
        } else {
            replaced.push(lines[i]);
            i += 1;
        }
    }
    let lines = replaced;
    let Some(start) = match_at(&start_pattern(), &lines, 0) else { return Some(None) };
    let n = |k: &str| start.s(k).parse::<i128>().ok();
    let (frame, base, size, save) = (n("frame")?, n("base")?, n("size")?, n("save")?);
    if base < 16 || base % 4 != 0 || size > 128 || base + size > save || save + 4 > frame || frame % 8 != 0 {
        return Some(None);
    }
    let mut fields = vec![];
    let mut previous_end = 1;
    let mut pos = start.whole().1;
    let fp = field_pattern();
    while let Some(field) = match_at(&fp, &lines, pos) {
        let width = if field.s("store") == "sh" { 2 } else { 4 };
        let offset = field.s("address").parse::<i128>().ok()? - base;
        if offset < previous_end || offset + width > size {
            return Some(None);
        }
        fields.push((field.s("call"), field.s("symbol"), field.s("offset").parse::<i128>().ok()?, width, offset));
        previous_end = offset + width;
        pos = field.whole().1;
    }
    if !(2..=8).contains(&fields.len()) {
        return Some(None);
    }
    let want = cs(&format!("lw $ra, {save}($sp)\nmove $v0, $zero\njr $ra\naddiu $sp, $sp, {frame}"));
    if lines[pos..] != want[..] {
        return Some(None);
    }
    Some(Some((start.s("read"), base, size, fields)))
}

fn writes_register(line: &[char], register: &str) -> bool {
    re(&format!(r"(?!s[bhwd](?:c1)? |mtc1 )\w+(?:\.\w+)? {},", st(&escape(&cs(register))))).match_at(line, 0).is_some()
}

/// `_written_word`: the (store, symbol, offset) bound to the returned word. Outer `None`: Python raises (`IndexError`).
fn written_word(lines: &[Text], previous: usize, start: usize, stop: usize) -> Option<Option<(String, String, i128)>> {
    let reloc = format!(r"(sh|sw) \$v0, %lo\((?P<symbol>{IDENT}) \+ (?P<offset>\d+)\)\((?P<reg>\$\w+)\)");
    let saved_re = r"(sh|sw) \$v0, (?P<offset>\d+)\(\$s0\)";
    for i in start..stop {
        let line = lines.get(i)?;
        let tail = |m: &Vec<Option<usize>>, k: usize| st(&line[m[2 * k].unwrap()..m[2 * k + 1].unwrap()]);
        if let Some(r) = full(&reloc, line) {
            let named: std::collections::HashMap<String, usize> = rx(&[&cs(&reloc)], 0).names.clone();
            let get = |n: &str| tail(&r, named[n]);
            let address = format!("%hi({} + {})", get("symbol"), get("offset"));
            if i > start && lines[i - 1] == cs(&format!("lui {}, {address}", get("reg"))) {
                return Some(Some((tail(&r, 1), get("symbol"), get("offset").parse().ok()?)));
            }
            return Some(None);
        }
        if let Some(sv) = full(saved_re, line) {
            let off = tail(&sv, 2);
            let mut j = i as isize - 1;
            while j >= previous as isize {
                let l = &lines[j as usize];
                if !writes_register(l, "$s0") {
                    j -= 1;
                    continue;
                }
                let base = full(&format!(r"addiu \$s0, \$s0, %lo\(({IDENT}) \+ (\d+)\)"), l);
                if let Some(b) = base {
                    let (sym, boff) = (tail_of(l, &b, 1), tail_of(l, &b, 2));
                    if j as usize > previous && lines[j as usize - 1] == cs(&format!("lui $s0, %hi({sym} + {boff})")) {
                        return Some(Some((tail(&sv, 1), sym, boff.parse::<i128>().ok()? + off.parse::<i128>().ok()?)));
                    }
                }
                break;
            }
            return Some(None);
        }
        if writes_register(line, "$v0") {
            return Some(None);
        }
    }
    Some(None)
}

fn tail_of(line: &[char], m: &[Option<usize>], k: usize) -> String {
    st(&line[m[2 * k].unwrap()..m[2 * k + 1].unwrap()])
}

/// `_prefaced_evidence(asm)`. Outer `None`: Python raises.
fn prefaced_evidence(asm: &[char]) -> Option<Option<Evidence>> {
    let jals = asm.windows(3).filter(|w| *w == ['j', 'a', 'l']).count();
    // `str.count` counts non-overlapping occurrences; "jal" cannot overlap itself
    if jals < 4 || !contains(asm, "%hi") {
        return Some(None);
    }
    let text = normal_text(asm)?;
    let prologue_pattern = format!(
        r"addiu \$sp, \$sp, -(?P<frame>\d+)\naddiu \$a0, \$sp, (?P<base>\d+)\naddiu \$a1, \$zero, (?P<size>\d+)\nsw \$ra, (?P<saved_ra>\d+)\(\$sp\)\njal (?P<read>{IDENT})\nsw \$s0, (?P<saved_s0>\d+)\(\$sp\)\n"
    );
    let Some(prologue) = match_at(&prologue_pattern, &text, 0) else { return Some(None) };
    let n = |k: &str| prologue.s(k).parse::<i128>().ok();
    let (frame, base, size, saved_s0, saved_ra) = (n("frame")?, n("base")?, n("size")?, n("saved_s0")?, n("saved_ra")?);
    if !(16 <= base && base < saved_s0 && saved_s0 < saved_ra && saved_ra < frame) || base % 4 != 0 || frame % 8 != 0 || size > 128 || base + size > saved_s0 {
        return Some(None);
    }
    let tail = &text[prologue.whole().1..];
    let cut = re_m(r"^(?:\.L\w+:|(?:b\w*|j|jr|jalr) )").search(tail, 0).map(|m| m[0].unwrap());
    let body = match cut {
        Some(c) => &tail[..c],
        None => tail,
    };
    let lines: Vec<Text> = splitlines(body).into_iter().map(|l| l.to_vec()).collect();
    let jal = re(&format!(r"jal ({IDENT})\Z"));
    let calls: Vec<(usize, String)> = lines
        .iter()
        .enumerate()
        .filter_map(|(i, l)| jal.match_at(l, 0).map(|m| (i, tail_of(l, &m, 1))))
        .collect();
    if !(2..=8).contains(&calls.len()) {
        return Some(None);
    }
    let argument = re(r"addiu \$a0, \$sp, (\d+)\Z");
    let mut fields: Vec<Field> = vec![];
    let (mut previous_end, mut last): (i128, isize) = (1, -2);
    for (k, (i, callee)) in calls.iter().enumerate() {
        let i = *i;
        if i + 1 == lines.len() {
            return Some(None);
        }
        let mut arg = argument.match_at(&lines[i + 1], 0).map(|m| tail_of(&lines[i + 1], &m, 1));
        if arg.is_none() && !writes_register(&lines[i + 1], "$a0") {
            let from = ((last + 2).max(0) as usize).min(i);
            for line in lines[from..i].iter().rev() {
                if writes_register(line, "$a0") {
                    arg = argument.match_at(line, 0).map(|m| tail_of(line, &m, 1));
                    break;
                }
            }
        }
        let Some(arg) = arg else { return Some(None) };
        let stop = if k + 1 < calls.len() { calls[k + 1].0 + 2 } else { lines.len() };
        let Some((store, symbol, dest)) = written_word(&lines, (last + 2) as usize, i + 2, stop)? else { return Some(None) };
        let width = if store == "sh" { 2 } else { 4 };
        let offset = arg.parse::<i128>().ok()? - base;
        if offset < previous_end || offset + width > size {
            return Some(None);
        }
        fields.push((callee.clone(), symbol, dest, width, offset));
        previous_end = offset + width;
        last = i as isize;
    }
    Some(Some((prologue.s("read"), base, size, fields)))
}

/// `_prototype_edits(part, header, names)`: replace only the placeholder pointer types on declarations m2c owns.
fn prototype_edits(part: &View, header: &[char], names: &std::collections::BTreeSet<String>) -> Option<Vec<Edit>> {
    let mut edits = vec![];
    let mut outside = part.clean[..part.opening + 1].to_vec();
    outside.extend_from_slice(&part.clean[part.end.min(part.clean.len())..]);
    for callee in names {
        if re(&format!(r"\b{callee}\b")).search(header, 0).is_some() {
            return None;
        }
        let first_arg = re_m(&format!(
            r"^[ \t]*(?:extern[ \t]+)?(?:M2C_UNK|[su]16|[su]32)[ \t]+{callee}\s*\(\s*(?P<ptr>M2C_UNK\s*\*)\s*(?:,\s*M2C_UNK\s*)?\);[ \t]*/\* extern \*/[ \t]*$"
        ));
        let protos = finditer(&first_arg, &part.source, 0, part.opening);
        if protos.len() != 1 || re(&format!(r"\b{callee}\b")).find_all(&outside).len() != 1 {
            return None;
        }
        let k = first_arg.names["ptr"];
        let (a, b) = (protos[0][2 * k].unwrap(), protos[0][2 * k + 1].unwrap());
        if part.clean[a..b].iter().all(|&c| crate::scan::py_isspace(c)) {
            return None;
        }
        edits.push((a, b, cs("void *")));
    }
    Some(edits)
}

fn count(text: &[char], pattern: &str) -> usize {
    re(pattern).find_all(text).len()
}

/// `_rewrite_prefaced(part, header, target, local)`. Outer `None`: Python raises.
fn rewrite_prefaced(part: &View, header: &[char], target: &Evidence, local: &str) -> Option<Option<Text>> {
    let (read, base, size, fields) = target;
    let mut slots = vec![format!("sp{base:X}")];
    slots.extend(fields.iter().map(|f| format!("sp{:X}", base + f.4)));
    let mut cursor = part.opening + 1;
    let mut edits: Vec<Edit> = vec![];
    let body = part.body();
    for (i, slot) in slots.iter().enumerate() {
        let Some(m) = match_at(&format!(r"\s*(?P<decl>M2C_UNK {slot};)"), &part.clean[cursor..], 0) else { return Some(None) };
        if count(body, &format!(r"\b{slot}\b")) != 2 {
            return Some(None);
        }
        let (a, b) = m.span("decl");
        edits.push((cursor + a, cursor + b, if i == 0 { cs(&format!("u8 {local}[{size}];")) } else { vec![] }));
        cursor += m.whole().1;
    }
    let scalar = re(&format!(r"\s*(?:s32|u32|s16|u16|void\s*\*)\s*{IDENT};"));
    while let Some(d) = scalar.match_at(&part.clean[cursor..], 0) {
        cursor += d[1].unwrap();
    }
    let Some(call) = match_at(&format!(r"\s*{read}\((?P<addr>(?&){}), (?P<size>{NUMBER})\);", slots[0]), &part.clean[cursor..], 0) else { return Some(None) };
    if integer(call.g("size"))? != *size {
        return Some(None);
    }
    let (a, b) = call.span("addr");
    edits.push((cursor + a, cursor + b, cs(local)));
    cursor += call.whole().1;
    for (slot, (callee, symbol, dest, width, offset)) in slots[1..].iter().zip(fields) {
        let pattern = format!(r"\s*M2C_FIELD\(&{symbol}, [su]{} \*, (?P<dest>{NUMBER})\) = {callee}\((?P<addr>(?&){slot})\);", width * 8);
        let Some(field) = match_at(&pattern, &part.clean[cursor..], 0) else { return Some(None) };
        if integer(field.g("dest"))? != *dest {
            return Some(None);
        }
        let (a, b) = field.span("addr");
        edits.push((cursor + a, cursor + b, cs(&format!("{local} + {offset}"))));
        cursor += field.whole().1;
    }
    let mut names: std::collections::BTreeSet<String> = fields.iter().map(|f| f.0.clone()).collect();
    names.insert(read.clone());
    let Some(protos) = prototype_edits(part, header, &names) else { return Some(None) };
    if protos.is_empty() {
        return Some(None);
    }
    edits.extend(protos);
    Some(Some(edit(&part.source, &edits)))
}

/// `applies(asm)`. `None`: Python raises.
pub fn applies(asm: &[char]) -> Option<bool> {
    if evidence(asm)?.is_some() {
        return Some(true);
    }
    Some(prefaced_evidence(asm)?.is_some())
}

/// `rewrite(source, name, asm, header='')`: combine the read destination and each observed field address into one byte array.
pub fn rewrite(source: &[char], name: &[char], asm: &[char], header: &[char]) -> Option<Option<Text>> {
    let local = "__repair_header_bytes";
    let mut both = source.to_vec();
    both.extend_from_slice(header);
    if !contains(source, "M2C_FIELD") || contains(&both, local) {
        return Some(None);
    }
    let Some(part) = view(source, name) else { return Some(None) };
    let Some((read, base, size, fields)) = evidence(asm)? else {
        return match prefaced_evidence(asm)? {
            Some(alt) => rewrite_prefaced(&part, header, &alt, local),
            None => Some(None),
        };
    };
    let mut declarations = vec![format!("M2C_UNK sp{base:X};")];
    let mut calls = vec![format!("{read}(&sp{base:X}, {size});")];
    let mut replacement = vec![format!("{read}({local}, {size});")];
    for (call, symbol, dest, width, offset) in &fields {
        let slot = format!("sp{:X}", base + offset);
        let field = format!("M2C_FIELD(&{symbol}, s{} *, {dest})", width * 8);
        declarations.push(format!("M2C_UNK {slot};"));
        calls.push(format!("{field} = {call}(&{slot});"));
        replacement.push(format!("{field} = {call}({local} + {offset});"));
    }
    let start = part.opening + 1;
    let end = part.clean[start..part.end].iter().rposition(|&c| c == '}').map(|p| p + start)?;
    let dec = super::ido_mapped_poll::decimal(&part.clean[start..end]);
    let body = words(&dec);
    let mut template: Vec<String> = declarations;
    template.extend(calls);
    template.push("return 0;".into());
    if shape(&template.join(" "), &[]).match_at(&body, 0).is_none() {
        return Some(None);
    }
    let mut names: std::collections::BTreeSet<String> = fields.iter().map(|f| f.0.clone()).collect();
    names.insert(read.clone());
    let Some(mut edits) = prototype_edits(&part, header, &names) else { return Some(None) };
    replacement.push("return 0;".into());
    edits.push((start, end, cs(&format!("\n    u8 {local}[{size}];\n\n    {}\n", replacement.join("\n    ")))));
    Some(Some(edit(source, &edits)))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let _ = (search, slice);
    match name {
        "stack_header_buffer.applies" => Some(if a[0] == "none" { "ni".into() } else { applies(&text(a[0])).map_or("ni".into(), b) }),
        "stack_header_buffer.rewrite" => {
            if a[..4].iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            Some(rewrite(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3])).map_or("ni".into(), |x| opt(x, |t| s(&t))))
        }
        _ => None,
    }
}
