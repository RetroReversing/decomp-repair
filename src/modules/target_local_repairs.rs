//! target_local_repairs.py: bounded, candidate-local hypotheses from call/alias and scheduling evidence (`call_arguments`, `aliases`,
//! `records`, `masks`, `split_results`, `value_lifetimes`, `variants`, `call_result_pass`; `_part` is [`part`]).
//! `field_load_repairs` and `target_local_repairs` import each other: `variants` here calls `field_load_repairs::variants`, which
//! reads [`part`]. Complete for every argument; what the Python would raise (a candidate that loses its function, an offset beyond
//! 128 bits, a flow nested beyond `local_flow::MAX_DEPTH`) is handed back (`ni`).
use super::csource::find;
use super::field_load_repairs::{self, instructions};
use super::inferred_layout_repairs::accesses;
use super::integer_repair_support::{edit, integer, locals_for, view, View, IDENT};
use super::local_flow::analyze_checked;
use super::pattern_repairs::{close_paren, re};
use super::phase_lifetime_repairs::{python_set_order, reaching};
use super::wave21a_util::*;
use super::wave3_m_util::{fullmatch, grp, strip, sub};
use super::{cs, rx};
use crate::pyre::{Regex, IGNORECASE};
use std::collections::{BTreeMap, BTreeSet};

pub const FAMILIES: [&str; 10] = [
    "target_call_argument",
    "known_address_alias",
    "single_field_record",
    "record_access_shape",
    "direct_mask_condition",
    "split_call_result",
    "call_result_reuse",
    "field_value_lifetime",
    "target_field_load_order",
    "target_local_bundle",
];
pub const LIMIT: usize = 32;

type Out = Vec<(&'static str, Text)>;

fn rei(p: &str) -> Regex {
    rx(&[&cs(p)], IGNORECASE)
}

/// `_part(source, name)`: the view, with its opening at the one signature of `name` (a local typedef before the function can
/// otherwise be inside `find`'s span).
pub fn part(source: &[char], name: &[char]) -> Option<View> {
    let mut part = view(source, name)?;
    let signatures = re(&format!(r"\b{}\s*\([^;{{}}]*\)\s*\{{", esc(name))).find_all(&part.clean);
    if signatures.len() != 1 {
        return None;
    }
    part.opening = signatures[0][1].unwrap() - 1;
    Some(part)
}

fn has_forbidden(part: &View) -> bool {
    re(r"\b(?:volatile|restrict|asm|__asm__)\b").search(&part.clean, 0).is_some()
}

/// `{decl['name']: decl}` as `(name, type)` in first-seen order, last declaration winning.
fn local_types(part: &View) -> Vec<(Text, Text)> {
    let mut out: Vec<(Text, Text)> = vec![];
    for d in locals_for(part) {
        let key = d.name(part).to_vec();
        match out.iter_mut().find(|(k, _)| *k == key) {
            Some(slot) => slot.1 = d.type_(part).to_vec(),
            None => out.push((key, d.type_(part).to_vec())),
        }
    }
    out
}

fn type_of<'a>(d: &'a [(Text, Text)], key: &[char]) -> Option<&'a Text> {
    d.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

/// `call_arguments(source, name, asm, header='')`: a MIPS delay-slot load into a0 explicitly supplies the first argument.
pub fn call_arguments(source: &[char], name: &[char], asm: &[char], header: &[char]) -> Out {
    let Some(part) = part(source, name) else { return vec![] };
    let insns = instructions(asm);
    let body = part.body();
    let mut result: Out = vec![];
    let mut previous: Option<Text> = None;
    let load = cs(r"\$a0,\s*(0x[\dA-Fa-f]+|\d+)\(\$v0\)");
    let strip_casts = re(r"\([^()]*\*[^()]*\)");
    for (index, (op, operands)) in insns.iter().enumerate() {
        if *op != cs("jal") {
            continue;
        }
        let callee = strip(operands).to_vec();
        let Some(prior) = previous.replace(callee.clone()) else { continue };
        if index + 1 >= insns.len() {
            continue;
        }
        let (lw, args) = &insns[index + 1];
        let args = strip(args);
        let Some(hit) = fullmatch(&[&load], 0, args) else { continue };
        if *lw != cs("lw") {
            continue;
        }
        let Some(offset) = integer(grp(args, &hit, 1).unwrap()).filter(|&n| n <= 1024 && n % 4 == 0) else { continue };
        let c = esc(&callee);
        let proto = re(&format!(r"\b(?:extern\s+)?void\s+{c}\s*\(\s*void\s*\)\s*;")).find_all(&part.clean[..part.opening]);
        let calls = re(&format!(r"\b{c}\s*\(\s*\)")).find_all(body);
        if proto.len() != 1 || calls.len() != 1 || find(source, &callee).is_some() || re(&format!(r"\b{c}\s*\(")).search(header, 0).is_some() {
            continue;
        }
        let call = &calls[0];
        let head = &body[..call[0].unwrap()];
        let captures = re(&format!(r"\b({IDENT})\s*=\s*{}\s*\([^;{{}}]*\)\s*;", esc(&prior))).find_all(head);
        let Some(capture) = captures.last() else { continue };
        let var = grp(head, capture, 1).unwrap();
        let tail = &body[capture[1].unwrap()..call[0].unwrap()];
        let mut padded = tail.to_vec();
        padded.push(' ');
        if re(&format!(r"\b{}\s*(?:=(?!=)|\+=|-=|\+\+|--)", esc(var))).search(&padded, 0).is_some() {
            continue;
        }
        // No intervening C calls: target/candidate call correspondence would be ambiguous.
        let flat = sub(&strip_casts, &[], tail, 0);
        let names = re(&format!(r"\b({IDENT})\s*\(")).find_all(&flat);
        if names.iter().any(|m| !["if", "while", "switch", "sizeof"].iter().any(|k| grp(&flat, m, 1).unwrap().iter().copied().eq(k.chars()))) {
            continue;
        }
        let o1 = part.opening + 1;
        let replacement = cs(&format!("{}(*((int *)((char *){} + {offset})))", st(&callee), st(var)));
        result.push((
            "target_call_argument",
            edit(
                source,
                &[
                    (proto[0][0].unwrap(), proto[0][1].unwrap(), cs(&format!("void {}(int);", st(&callee)))),
                    (o1 + call[0].unwrap(), o1 + call[1].unwrap(), replacement),
                ],
            ),
        ));
    }
    result.truncate(4);
    result
}

/// `aliases(source, name)`: resolve address-bearing auto names and unscaled byte-array pointer assignments.
pub fn aliases(source: &[char], name: &[char]) -> Result<Out, Bail> {
    let Some(part) = part(source, name) else { return Ok(vec![]) };
    let body = part.body();
    let mut result: Out = vec![];
    let pattern = re(&format!(r"\b({IDENT})\s*=\s*(D_([\dA-Fa-f]{{8}}))\s*\+\s*(0x[\dA-Fa-f]+|\d+)\s*;"));
    for hit in pattern.find_all(body) {
        let pointer = grp(body, &hit, 1).unwrap();
        let base = grp(body, &hit, 2).unwrap();
        if re(&format!(r"\bextern\s+(?:u8|unsigned char|char)\s+{}\s*\[\s*\]\s*;", st(base))).search(&part.clean, 0).is_none() {
            continue;
        }
        if re(&format!(r"\b{}\s*=(?!=)", esc(pointer))).find_all(body).len() != 1 {
            continue;
        }
        let base_value = u128::from_str_radix(&st(grp(body, &hit, 3).unwrap()), 16).map_err(|_| Bail)?;
        let address = base_value + integer(grp(body, &hit, 4).unwrap()).ok_or(Bail)? as u128;
        let glob = format!("D_{address:08X}");
        if re(&format!(r"\bextern\s+(?:u32|unsigned int)\s+{glob}\s*;")).search(&part.clean, 0).is_none() {
            continue;
        }
        let tail = &body[hit[1].unwrap()..];
        let occurrences = re(&format!(r"\b{glob}\b")).find_all(tail);
        if occurrences.is_empty() || re(&format!(r"\b{glob}\s*(?:=(?!=)|\+=|-=|\+\+|--)|(?&)\s*{glob}\b")).search(tail, 0).is_some() {
            continue;
        }
        let offset = part.opening + 1 + hit[1].unwrap();
        let replacement = cs(&format!("(*((unsigned int *){}))", st(pointer)));
        let changes: Vec<_> = occurrences.iter().map(|m| (offset + m[0].unwrap(), offset + m[1].unwrap(), replacement.clone())).collect();
        let mut candidate = edit(source, &changes);
        // Explicit identity helpers can hide the same memory expression from old compilers.
        let identity_re = re(&format!(
            r"\b(?:u32|unsigned int)\s+({IDENT})\s*\(\s*(?:u32|unsigned int)\s+({IDENT})\s*\)\s*\{{\s*return\s*(?:\(\s*(?:u32|unsigned int)\s*\)\s*)?\2\s*;\s*\}}"
        ));
        let before = &part.clean[..part.opening];
        for identity in identity_re.find_all(before) {
            let candidate_part = self::part(&candidate, name).ok_or(Bail)?;
            let cbody = candidate_part.body();
            let mut changes = vec![];
            for call in re(&format!(r"\b{}\s*\(", esc(grp(before, &identity, 1).unwrap()))).find_all(cbody) {
                let opening = candidate_part.opening + call[1].unwrap();
                if let Some(end) = close_paren(&candidate, opening) {
                    let mut text = cs("((unsigned int)(");
                    text.extend_from_slice(&candidate[opening + 1..end - 1]);
                    text.extend(cs("))"));
                    changes.push((candidate_part.opening + 1 + call[0].unwrap(), end, text));
                }
            }
            candidate = edit(&candidate, &changes);
        }
        result.push(("known_address_alias", candidate));
    }
    result.truncate(4);
    Ok(result)
}

/// `records(source, name, arch)`.
pub fn records(source: &[char], name: &[char], arch: Option<&[char]>) -> Result<Out, Bail> {
    let Some(part) = part(source, name) else { return Ok(vec![]) };
    if !arch.is_some_and(|a| ["mips", "ppc", "x86", "arm", "thumb"].contains(&st(a).as_str())) {
        return Ok(vec![]);
    }
    let hits = accesses(part.body(), &[]);
    // groups by offset, in first-seen order
    let mut groups: Vec<(u128, Vec<(usize, usize, Text, String)>)> = vec![];
    for (a, b, base, typ, offset) in hits {
        if offset > 1024 || offset % 4 != 0 || !["int", "unsigned int", "void *"].contains(&typ.as_str()) {
            continue;
        }
        match groups.iter_mut().find(|g| g.0 == offset) {
            Some(g) => g.1.push((a, b, base, typ)),
            None => groups.push((offset, vec![(a, b, base, typ)])),
        }
    }
    let o1 = part.opening + 1;
    let mut result: Out = vec![];
    for (offset, items) in &groups {
        // One layout for repeated equal fields, even if separate call results use separate locals.
        if items.len() < 2 {
            continue;
        }
        let typ = if items.iter().all(|x| x.3 == "void *") { "void *" } else { "int" };
        let fresh = format!("__repair_field_{offset:X}");
        if re(&format!(r"\b{fresh}\b")).search(&part.clean, 0).is_some() {
            continue;
        }
        let pad = if *offset != 0 { format!("unsigned char pad[{offset}]; ") } else { String::new() };
        let decl = cs(&format!("typedef struct {{ {pad}{typ} value; }} {fresh};\n"));
        let mut changes: Vec<_> =
            items.iter().map(|(a, b, base, _)| (o1 + a, o1 + b, cs(&format!("(({fresh} *){})->value", st(base))))).collect();
        let at = find(source, name).unwrap().0;
        changes.push((at, at, decl));
        result.push(("single_field_record", edit(source, &changes)));
    }
    // The inverse shape is useful when a typed record permits unwanted store motion.
    let pad_re = cs(&format!(r"unsigned char\s+{IDENT}\[(\d+)\]"));
    let field_re = cs(r"(unsigned short|unsigned char|int|unsigned int)\s+(field_([\dA-Fa-f]+))");
    let before = &part.clean[..part.opening];
    for record in re(&format!(r"typedef\s+struct\s*\{{([^{{}}]+)\}}\s*({IDENT})\s*;")).find_all(before) {
        let items = grp(before, &record, 1).unwrap();
        let rname = grp(before, &record, 2).unwrap();
        let mut cursor: u128 = 0;
        let mut fields: Vec<(Text, Text, u128)> = vec![];
        let mut broke = false;
        for item in items.split(|&c| c == ';') {
            let item = strip(item);
            if item.is_empty() {
                continue;
            }
            if let Some(pad) = fullmatch(&[&pad_re], 0, item) {
                let n: u128 = st(grp(item, &pad, 1).unwrap()).parse().map_err(|_| Bail)?;
                cursor = cursor.checked_add(n).ok_or(Bail)?;
                continue;
            }
            let Some(field) = fullmatch(&[&field_re], 0, item) else {
                broke = true;
                break;
            };
            let ftype = grp(item, &field, 1).unwrap();
            let size: u128 = match st(ftype).as_str() {
                "unsigned short" => 2,
                "unsigned char" => 1,
                _ => 4,
            };
            cursor = (cursor + size - 1) / size * size;
            let want = u128::from_str_radix(&st(grp(item, &field, 3).unwrap()), 16).map_err(|_| Bail)?;
            if cursor != want {
                broke = true;
                break;
            }
            fields.push((ftype.to_vec(), grp(item, &field, 2).unwrap().to_vec(), cursor));
            cursor += size;
        }
        if broke {
            continue;
        }
        for (typ, field, offset) in fields {
            let pattern = re(&format!(r"\(\({}\s*\*\)\s*({IDENT})\)->{}\b", esc(rname), st(&field)));
            let body = part.body();
            let selected = pattern.find_all(body);
            if !selected.is_empty() {
                let changes: Vec<_> = selected
                    .iter()
                    .map(|m| (o1 + m[0].unwrap(), o1 + m[1].unwrap(), cs(&format!("*(({} *)((char *){} + {offset}))", st(&typ), st(grp(body, m, 1).unwrap())))))
                    .collect();
                result.push(("record_access_shape", edit(source, &changes)));
            }
        }
    }
    result.truncate(10);
    Ok(result)
}

/// `masks(source, name)`.
pub fn masks(source: &[char], name: &[char]) -> Out {
    let Some(part) = part(source, name) else { return vec![] };
    let locals = local_types(&part);
    let body = part.body();
    let mut result: Out = vec![];
    for hit in rei(&format!(r"\b({IDENT})\s*=\s*({IDENT})\s*&\s*(0xFF|255)\s*;")).find_all(body) {
        let dest = grp(body, &hit, 1).unwrap();
        let value = grp(body, &hit, 2).unwrap();
        let (Some(_), Some(vt)) = (type_of(&locals, dest), type_of(&locals, value)) else { continue };
        if !(vt.iter().copied().eq("u8".chars()) || vt.iter().copied().eq("unsigned char".chars())) || dest == value {
            continue;
        }
        let (d, v) = (st(dest), st(value));
        // All definitions in this region must be the same mask. Stop at the next other definition.
        let tail = &body[hit[0].unwrap()..];
        let stop = re(&format!(r"\b{d}\s*=(?!=)(?!\s*{v}\s*&\s*(?:0xFF|255)\s*;)")).search(tail, 0);
        let region = match &stop {
            Some(s) => &tail[..s[0].unwrap()],
            None => tail,
        };
        let definition = rei(&format!(r"\b{d}\s*=\s*{v}\s*&\s*(?:0xFF|255)\s*;"));
        let definitions = definition.find_all(region);
        let clean = sub(&definition, &[], region, 0);
        // Boolean uses only; do not rewrite arithmetic, address-taking or other lifetime semantics.
        let uses = re(&format!(r"\b{d}\b")).find_all(&clean).len();
        let cond = re(&format!(r"\b{d}\s*!=\s*0"));
        let conditions = cond.find_all(&clean).len();
        if uses == 0 || uses != conditions {
            continue;
        }
        let offset = part.opening + 1 + hit[0].unwrap();
        let mut changes: Vec<_> = definitions.iter().map(|m| (offset + m[0].unwrap(), offset + m[1].unwrap(), vec![])).collect();
        for m in cond.find_all(region) {
            changes.push((offset + m[0].unwrap(), offset + m[1].unwrap(), cs(&format!("{v} != 0"))));
        }
        result.push(("direct_mask_condition", edit(source, &changes)));
    }
    let mut result = dedup(result);
    result.truncate(4);
    result
}

/// `split_results(source, name)`.
pub fn split_results(source: &[char], name: &[char]) -> Result<Out, Bail> {
    let Some(part) = part(source, name) else { return Ok(vec![]) };
    let body = part.body();
    let mut result: Out = vec![];
    // The flow is built when first needed: (flow, set-iteration order, set).
    let mut flow = None;
    for decl in locals_for(&part) {
        let var = decl.name(&part).to_vec();
        let v = esc(&var);
        let assignments = re(&format!(r"\b{v}\s*=\s*{IDENT}\([^;{{}}]*\)\s*;")).find_all(body);
        let definitions = re(&format!(r"\b{v}\s*=(?!=)")).find_all(body);
        if assignments.is_empty() || definitions.len() < 2 {
            continue;
        }
        for hit in &assignments[assignments.len().saturating_sub(2)..] {
            let later = definitions.iter().find(|x| x[0].unwrap() > hit[0].unwrap());
            let end = later.map_or(body.len(), |x| x[0].unwrap());
            let region = &body[hit[0].unwrap()..end];
            let word = re(&format!(r"\b{v}\b"));
            let uses = word.find_all(region);
            let region = &region[..uses.last().ok_or(Bail)?[1].unwrap()];
            if uses.len() < 2 || re(&format!(r"\b(?:goto|case|default)\b|\b{v}\s*(?:\+\+|--|\+=|-=)")).search(region, 0).is_some() {
                continue;
            }
            let fresh = format!("__repair_result_{}", st(&var));
            if re(&format!(r"\b{fresh}\b")).search(&part.clean, 0).is_some() {
                continue;
            }
            let offset = part.opening + 1 + hit[0].unwrap();
            if flow.is_none() {
                let Some(f) = analyze_checked(source, name, None, false)? else { return Ok(vec![]) };
                let (order, _) = f.reachability();
                let order: Vec<usize> = if f.entry.is_none() { vec![] } else { order };
                let reachable: BTreeSet<usize> = order.iter().copied().collect();
                let visiting = python_set_order(&order);
                flow = Some((f, visiting, reachable));
            }
            let (f, visiting, reachable) = flow.as_ref().unwrap();
            let initial = visiting.iter().copied().find(|&i| {
                let n = &f.nodes[i];
                n.start <= offset && offset < n.end && n.defines.contains(&var) && !n.uses.contains(&var)
            });
            let Some(initial) = initial else { continue };
            let incoming: BTreeMap<usize, BTreeSet<i64>> = reaching(f, &var, reachable);
            let stop = offset + region.len();
            let initial = initial as i64;
            let bad = reachable.iter().any(|&i| {
                let n = &f.nodes[i];
                if !n.uses.contains(&var) {
                    return false;
                }
                let inc = incoming.get(&i).cloned().unwrap_or_default();
                if offset <= n.start && n.start < stop {
                    inc != BTreeSet::from([initial])
                } else {
                    inc.contains(&initial)
                }
            });
            if bad {
                continue;
            }
            let mut changes: Vec<_> = word.find_all(region).iter().map(|m| (offset + m[0].unwrap(), offset + m[1].unwrap(), cs(&fresh))).collect();
            changes.push((decl.end, decl.end, cs(&format!("\n{} {fresh};", st(decl.type_(&part))))));
            result.push(("split_call_result", edit(source, &changes)));
        }
    }
    result.truncate(8);
    Ok(result)
}

/// `value_lifetimes(source, name)`.
pub fn value_lifetimes(source: &[char], name: &[char]) -> Out {
    let Some(part) = part(source, name) else { return vec![] };
    let declarations = local_types(&part);
    let body = part.body();
    let o1 = part.opening + 1;
    let mut result: Out = vec![];
    // Reusing an earlier result slot is the complementary hypothesis to splitting one.
    let captures = re(&format!(r"\b({IDENT})\s*=\s*({IDENT})\([^;{{}}]*\)\s*;")).find_all(body);
    for (index, current) in captures.iter().enumerate() {
        let var = grp(body, current, 1).unwrap();
        let callee = grp(body, current, 2).unwrap();
        let Some(vtype) = type_of(&declarations, var) else { continue };
        let later = &body[current[1].unwrap()..];
        let v = esc(var);
        if re(&format!(r"\b{v}\s*(?:=(?!=)|\+=|-=|\+\+|--)")).search(later, 0).is_some() {
            continue;
        }
        let uses = re(&format!(r"\b{v}\b")).find_all(later);
        let Some(last) = uses.last() else { continue };
        let region = &body[current[0].unwrap()..current[1].unwrap() + last[1].unwrap()];
        if re(r"\b(?:goto|case|default)\b").search(region, 0).is_some() {
            continue;
        }
        for previous in captures[..index].iter().rev() {
            let old = grp(body, previous, 1).unwrap();
            if grp(body, previous, 2).unwrap() != callee || old == var {
                continue;
            }
            let Some(otype) = type_of(&declarations, old) else { continue };
            if otype != vtype {
                continue;
            }
            if re(&format!(r"\b{}\b", esc(old))).search(&body[current[0].unwrap()..], 0).is_some() {
                continue;
            }
            let offset = o1 + current[0].unwrap();
            let changes: Vec<_> = re(&format!(r"\b{v}\b")).find_all(region).iter().map(|m| (offset + m[0].unwrap(), offset + m[1].unwrap(), old.to_vec())).collect();
            result.push(("call_result_reuse", edit(source, &changes)));
            break;
        }
    }
    // Split a pointer-typed staging value when a newly inferred field is scalar.
    let staged = re(&format!(
        r"\b({IDENT})\s*=\s*\(\(({IDENT})\s*\*\)({IDENT})\)->value\s*;\s*({IDENT})\s*=\s*\(void\s*\*\)\s*\1\s*;"
    ));
    for hit in staged.find_all(body) {
        let first = grp(body, &hit, 1).unwrap();
        let record = grp(body, &hit, 2).unwrap();
        if re(&format!(r"\bvoid\s*\*\s*{}\s*;", esc(first))).search(&part.clean[part.opening..], 0).is_none() {
            continue;
        }
        if re(&format!(r"int value;\s*\}}\s*{}\s*;", esc(record))).search(&part.clean[..part.opening], 0).is_none() {
            continue;
        }
        let fresh = format!("__repair_value_{}", st(first));
        if re(&format!(r"\b{fresh}\b")).search(&part.clean, 0).is_some() {
            continue;
        }
        let (s, e) = (o1 + hit[0].unwrap(), o1 + hit[1].unwrap());
        let block = sub(&re(&format!(r"\b{}\b", esc(first))), &cs(&fresh), &source[s..e], 0);
        result.push(("field_value_lifetime", edit(source, &[(s, e, block), (o1, o1, cs(&format!("\nint {fresh};")))])));
    }
    result.truncate(6);
    result
}

fn variants_inner(source: &[char], name: &[char], arch: Option<&[char]>, asm: &[char], header: &[char], bundle: bool) -> Result<Out, Bail> {
    let Some(part) = part(source, name) else { return Ok(vec![]) };
    if has_forbidden(&part) {
        return Ok(vec![]);
    }
    let mut result: Out = field_load_repairs::variants(source, name, arch, asm)?;
    if arch == Some(&cs("mips")[..]) {
        result.extend(call_arguments(source, name, asm, header));
    }
    result.extend(aliases(source, name)?);
    result.extend(records(source, name, arch)?);
    result.extend(masks(source, name));
    result.extend(split_results(source, name)?);
    result.extend(value_lifetimes(source, name));
    if bundle {
        // Bounded two-family combinations retain interactions without a Cartesian explosion.
        let firsts: Vec<_> = result.iter().take(6).cloned().collect();
        for (family, candidate) in firsts {
            let other = variants_inner(&candidate, name, arch, asm, header, false)?.into_iter().find(|(f, _)| *f != family).map(|(_, s)| s);
            if let Some(o) = other {
                if !o.is_empty() && o != source {
                    result.push(("target_local_bundle", o));
                }
            }
        }
    }
    let mut groups: Vec<(&'static str, std::collections::VecDeque<Text>)> = vec![];
    for (family, candidate) in dedup(result) {
        match groups.iter_mut().find(|g| g.0 == family) {
            Some(g) => g.1.push_back(candidate),
            None => groups.push((family, std::collections::VecDeque::from([candidate]))),
        }
    }
    let mut ordered: Out = vec![];
    while ordered.len() < LIMIT && groups.iter().any(|g| !g.1.is_empty()) {
        for g in groups.iter_mut() {
            if !g.1.is_empty() && ordered.len() < LIMIT {
                ordered.push((g.0, g.1.pop_front().unwrap()));
            }
        }
    }
    Ok(ordered)
}

/// `variants(source, name, arch, asm='', header='', *, bundle=True)`.
pub fn variants(source: &[char], name: &[char], arch: Option<&[char]>, asm: &[char], header: &[char]) -> Result<Out, Bail> {
    variants_inner(source, name, arch, asm, header, true)
}

/// `call_result_pass(source, name)`: cheap first probes for repeated assignments from the same callee.
pub fn call_result_pass(source: &[char], name: &[char]) -> Result<Out, Bail> {
    let Some(part) = part(source, name) else { return Ok(vec![]) };
    if has_forbidden(&part) {
        return Ok(vec![]);
    }
    let body = part.body();
    let callees: Vec<Text> = re(&format!(r"\b\w+\s*=\s*({IDENT})\s*\(")).find_all(body).iter().map(|m| grp(body, m, 1).unwrap().to_vec()).collect();
    let unique: BTreeSet<&Text> = callees.iter().collect();
    if unique.len() == callees.len() {
        return Ok(vec![]);
    }
    let mut all = value_lifetimes(source, name);
    all.extend(split_results(source, name)?);
    Ok(all.into_iter().filter(|(f, _)| *f == "call_result_reuse" || *f == "split_call_result").collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::text;
    if a.len() < 2 || a[0] == "none" || a[1] == "none" {
        return Some("ni".into());
    }
    let opt = |k: usize| a.get(k).map_or(vec![], |h| if *h == "none" { vec![] } else { text(h) });
    let (source, n) = (text(a[0]), text(a[1]));
    let bail = |r: Result<Out, Bail>| r.map(|r| encode(&r)).unwrap_or_else(|_| "ni".into());
    Some(match name {
        "target_local_repairs.call_arguments" => encode(&call_arguments(&source, &n, &opt(2), &opt(3))),
        "target_local_repairs.aliases" => bail(aliases(&source, &n)),
        "target_local_repairs.records" => bail(records(&source, &n, arch_of(a.get(2).copied().unwrap_or("none")).as_deref())),
        "target_local_repairs.masks" => encode(&masks(&source, &n)),
        "target_local_repairs.split_results" => bail(split_results(&source, &n)),
        "target_local_repairs.value_lifetimes" => encode(&value_lifetimes(&source, &n)),
        "target_local_repairs.call_result_pass" => bail(call_result_pass(&source, &n)),
        "target_local_repairs.variants" => {
            // the keyword-only `bundle` (default true) is the sixth argument: the Python calls itself with `bundle=False`
            // to build each bundle's second half, and a bundle of bundles is not wanted.
            let bundle = a.get(5).map_or(true, |b| *b != "0" && *b != "none");
            bail(variants_inner(&source, &n, arch_of(a.get(2).copied().unwrap_or("none")).as_deref(), &opt(3), &opt(4), bundle))
        }
        _ => "ni".into(),
    })
}

#[cfg(test)]
mod dispatch_tests {
    use super::super::fmt::wire;
    use super::*;

    #[test]
    fn bundle_false_never_offers_a_bundle() {
        let src = "int f(int x) {\n    int a;\n    int b;\n    a = g(x);\n    b = g(x);\n    return a + b;\n}\n";
        let (s, n, arch, asm, h) = (wire(src), wire("f"), wire("mips"), wire(""), wire(""));
        let plain = dispatch("target_local_repairs.variants", &[&s, &n, &arch, &asm, &h, "0"]).unwrap();
        assert!(!plain.contains("target_local_bundle"), "{plain}");
        let default = dispatch("target_local_repairs.variants", &[&s, &n, &arch, &asm, &h]).unwrap();
        let explicit = dispatch("target_local_repairs.variants", &[&s, &n, &arch, &asm, &h, "1"]).unwrap();
        assert_eq!(default, explicit);
    }
}
