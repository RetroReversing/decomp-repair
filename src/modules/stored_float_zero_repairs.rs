//! stored_float_zero_repairs.py: recover a saved zero word reinterpreted as a float for a late update (`variants`), a word view of a
//! stack vector's positive-zero component (`stack_word_variants`) and a word view of a labeled zero store shared by merged branch
//! edges (`distinct_tail_variants`). Complete for every argument (`asm` may be `none`, read as empty); a literal beyond an `i128`,
//! a hex offset beyond 128 bits and a function nested too deeply for the flow analysis are handed back (`None`, `ni`).
use super::balanced_predicate_projection::{known_zero, Union};
use super::clamp_return_local::field;
use super::compiler_phase_repairs::fresh;
use super::goto_structure_repairs::{indent_of, paths, Arena, TI};
use super::integer_repair_support::{edit, integer, view, IDENT};
use super::local_flow::Flow;
use super::mips_returns::instructions;
use super::operand_lifetime_repairs::visible;
use super::pattern_repairs::{close, finditer, group, re, re_m, slice, span, Edit};
use super::wave21a_util::encode;
use super::wave3_m_util::{fullmatch, strip};
use super::{cs, escape};
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;

pub const FAMILY: &str = "stored_float_zero";
pub const STACK_WORD: &str = "stack_vector_zero_word";
pub const DISTINCT_TAIL: &str = "distinct_zero_store_tail";
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|0|[1-9]\d*)";
const FPR: &str = r"\$f[astv]?\d+";
const F32: &str = r"(?:f32|float)";

fn full(p: &str, t: &[char]) -> Option<Caps> {
    fullmatch(&[&cs(p)], 0, t)
}
fn st(t: &[char]) -> String { t.iter().collect() }
fn compact(t: &[char]) -> Text {
    t.iter().copied().filter(|&c| !(c == '(' || c == ')' || crate::scan::py_isspace(c))).collect()
}
fn macros_of(context: &[char]) -> BTreeSet<Text> {
    re_m(&format!(r"^[ \t]*#\s*(?:define|undef)\s+({IDENT})")).find_all(context).iter().map(|m| group(context, m, 1).to_vec()).collect()
}
fn idents(t: &[char]) -> Vec<Text> {
    re(IDENT).find_all(t).iter().map(|k| group(t, k, 0).to_vec()).collect()
}

/// `_target_fields(asm)`; `None` where Python raises (a literal beyond an `i128`).
fn target_fields(asm: &[char]) -> Option<BTreeSet<i128>> {
    let rows = instructions(asm);
    let incoming_p = r"(?:addu\s+(\$s[0-7]),\s*\$a0,\s*\$zero|move\s+(\$s[0-7]),\s*\$a0)";
    let mut incoming: BTreeSet<Text> = BTreeSet::new();
    for row in rows.iter().take(24) {
        if let Some(h) = full(incoming_p, row) {
            let pick = if h[2].is_some() { 1 } else { 2 };
            incoming.insert(group(row, &h, pick).to_vec());
        }
    }
    if incoming.len() != 1 { return Some(BTreeSet::new()); }
    let base = incoming.into_iter().next().unwrap();
    let (use_p, branch_p) = (re(r"(\w+)\s+(\$s[0-7])(?:,|$)"), re(r"(?:b\w*|j\w*)\b"));
    let reads = ["sw", "sb", "sh", "sd", "swl", "swr", "mtc1", "dmtc1", "ctc1"].map(cs);
    let (mtc_p, add_p) = (format!(r"mtc1\s+(\$s[0-7]),\s*({FPR})"), format!(r"add\.s\s+({FPR}),\s*({FPR}),\s*({FPR})"));
    let store_p = format!(r"swc1\s+({FPR}),\s*({NUMBER})\((\$s[0-7])\)");
    let zero_p = r"(?:addu\s+\$s[0-7],\s*\$zero,\s*\$zero|move\s+\$s[0-7],\s*\$zero)";
    let mut writes: BTreeMap<Text, Vec<&Text>> = BTreeMap::new();
    let mut offsets = BTreeSet::new();
    for (index, row) in rows.iter().enumerate() {
        if let Some(u) = use_p.match_at(row, 0) {
            if !reads.iter().any(|r| r == group(row, &u, 1)) && branch_p.match_at(row, 0).is_none() {
                writes.entry(group(row, &u, 2).to_vec()).or_default().push(row);
            }
        }
        let Some(transfer) = full(&mtc_p, row) else { continue };
        let known = writes.get(group(row, &transfer, 1)).cloned().unwrap_or_default();
        if known.len() != 2 || !known.iter().all(|m| full(zero_p, m).is_some()) { continue; }
        for i in index + 1..(index + 7).min(rows.len()) {
            let Some(addition) = full(&add_p, &rows[i]) else { continue };
            let t2 = group(row, &transfer, 2);
            if t2 != group(&rows[i], &addition, 2) && t2 != group(&rows[i], &addition, 3) { continue; }
            for following in rows.iter().skip(i + 1).take(6) {
                if let Some(store) = full(&store_p, following) {
                    if group(following, &store, 1) == group(&rows[i], &addition, 1) && group(following, &store, 3) == &base[..] {
                        offsets.insert(integer(group(following, &store, 2))?);
                        break;
                    }
                }
            }
        }
    }
    Some(offsets)
}

type Site = (usize, Vec<TI>, (usize, usize));

/// `_field_sites(part, paths, offset)`: the reset and update sites when each occurs exactly once.
fn field_sites(clean: &[char], a: &Arena, all: &[(usize, Vec<TI>)], offset: i128) -> Option<Option<(Site, Site)>> {
    let (mut reset, mut update): (Vec<Site>, Vec<Site>) = (vec![], vec![]);
    let field_p = format!(r"\*{F32}\*char\*arg0\+({NUMBER})");
    let zero = re(r"\b0\.0[fF]\b");
    for (s, trail) in all {
        let state = &a.sts[*s];
        if state.kind != "simple" { continue; }
        let line = slice(clean, state.start, state.end);
        let Some(eq) = line.iter().position(|&c| c == '=') else { continue };
        let (left, right) = (&line[..eq], &line[eq + 1..]);
        let cl = compact(left);
        let Some(f) = full(&field_p, &cl) else { continue };
        if integer(group(&cl, &f, 1))? != offset { continue; }
        let literals = zero.find_all(right);
        if literals.len() != 1 { continue; }
        let position = state.start + left.len() + 1;
        let site: Site = (*s, trail.clone(), (position + literals[0][0].unwrap(), position + literals[0][1].unwrap()));
        let cr = compact(right);
        if cr == cs("0.0f;") || cr == cs("0.0F;") {
            reset.push(site);
        } else if full(&format!(r"{F32}?{}\+0\.0[fF];", st(&escape(&cl))), &cr).is_some() {
            update.push(site);
        }
    }
    if reset.len() == 1 && update.len() == 1 { Some(Some((reset.remove(0), update.remove(0))))} else { Some(None) }
}

/// `variants(source, name, asm)`.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<(String, Text)>> {
    if asm.is_empty() || re(r"\bmtc1\s+\$s[0-7]\b").search(asm, 0).is_none() { return Some(vec![]); }
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if re(r"\barg0\s*=(?!=)|\bgoto\s*\*|&&\s*\w+\s*;").search(part.body(), 0).is_some() { return Some(vec![]); }
    let sig = format!(r"\b{}\s*\(\s*[^,;{{}}()]*\barg0\s*(?:,|\))", st(&escape(name)));
    if re(&sig).search(slice(&part.clean, 0, part.opening), 0).is_none() { return Some(vec![]); }
    let offsets = target_fields(asm)?;
    if offsets.is_empty() { return Some(vec![]); }
    let Some(body_end) = close(&part.clean, part.opening, '{', '}').filter(|&e| e != 0) else { return Some(vec![]) };
    let mut arena = Arena::empty();
    let Ok(list) = arena.parse(&part.clean, part.opening + 1, body_end - 1) else { return Some(vec![]) };
    let mut all = vec![];
    paths(&arena, list, &[], &mut all);
    for offset in offsets {
        let Some(((reset, reset_path, reset_zero), (update, update_path, update_zero))) = field_sites(&part.clean, &arena, &all, offset)? else { continue };
        let owner = if reset_path.len() >= 2 { reset_path[reset_path.len() - 2].owner } else { None };
        let Some(owner) = owner else { continue };
        let last_list = reset_path.last().unwrap().list;
        if !arena.children(owner).iter().any(|b| b.block && b.list == last_list) { continue; }
        let (parent, update_index) = { let t = update_path.last().unwrap(); (t.list, t.idx) };
        let Some(switch_index) = reset_path.iter().find(|t| t.list == parent && t.owner.is_some_and(|o| arena.sts[o].kind == "switch")).map(|t| t.idx) else { continue };
        if switch_index >= update_index { continue; }
        let stmts = &arena.lists[parent];
        let anchor = stmts[switch_index.saturating_sub(20)..switch_index].iter().rev().find(|&&s| {
            arena.sts[s].kind == "simple" && full(r"sp[0-9a-fA-F]+=0\.0[fF];", &compact(slice(&part.clean, arena.sts[s].start, arena.sts[s].end))).is_some()
        });
        let Some(&anchor) = anchor else { continue };
        let (astart, ustart) = (arena.sts[anchor].start, arena.sts[update].start);
        if stmts.iter().any(|&s| arena.sts[s].kind == "case" && astart < arena.sts[s].start && arena.sts[s].start < ustart) { continue; }
        let labels: BTreeSet<&[char]> = all.iter().filter(|(s, _)| arena.sts[*s].kind == "label" && astart < arena.sts[*s].start && arena.sts[*s].start <= ustart)
            .map(|(s, _)| arena.name(*s)).collect();
        if all.iter().any(|(s, _)| arena.sts[*s].kind == "goto" && arena.sts[*s].target.as_deref().is_some_and(|t| labels.contains(t))
            && !(astart < arena.sts[*s].start && arena.sts[*s].start < ustart)) { continue; }
        let mut carrier = "repair_saved_zero".to_string();
        while re(&format!(r"\b{carrier}\b")).search(&part.clean, 0).is_some() { carrier.push('_'); }
        let rstart = arena.sts[reset].start;
        let edits: Vec<Edit> = vec![
            (part.opening + 1, part.opening + 1, cs(&format!("\n    union {{ unsigned int bits; float number; }} {carrier};"))),
            (astart, astart, cs(&format!("{carrier}.bits = 0;\n{}", st(&indent_of(source, astart))))),
            (rstart, rstart, cs(&format!("{carrier}.bits = 0;\n{}", st(&indent_of(source, rstart))))),
            (reset_zero.0, reset_zero.1, cs(&format!("{carrier}.number"))),
            (update_zero.0, update_zero.1, cs(&format!("{carrier}.number"))),
        ];
        return Some(vec![(FAMILY.to_string(), edit(source, &edits))]);
    }
    Some(vec![])
}

/// `_stack_word_sites(rows)`: `(callee, word)`; `None` where Python raises.
fn stack_word_sites(rows: &[[Text; 3]]) -> Option<BTreeSet<(Text, i128)>> {
    let aligned: Vec<(&Text, &Text)> = rows.iter().filter(|r| !r[1].is_empty()).map(|r| (&r[1], &r[2])).collect();
    let store_p = format!(r"sw (\$zero|\$fp|\$s[0-7]), ({NUMBER})\(\$sp\)");
    let addr_p = format!(r"addiu (\$\w+), \$sp, ({NUMBER})");
    let call_p = format!(r"jal ({IDENT})");
    let mut sites = BTreeSet::new();
    for i in 2..aligned.len() {
        let (Some(target), Some(candidate)) = (full(&store_p, aligned[i].0), full(&store_p, aligned[i].1)) else { continue };
        let (tl, cl) = (aligned[i].0, aligned[i].1);
        if group(tl, &target, 1) != cs("$zero").as_slice() || group(cl, &candidate, 1) == cs("$zero").as_slice() { continue; }
        let toff = integer(group(tl, &target, 2))?;
        if toff != integer(group(cl, &candidate, 2))? { continue; }
        let (call, actual) = aligned[i - 1];
        let Some(m) = full(&call_p, call) else { continue };
        if call != actual { continue; }
        let (setup, actual) = aligned[i - 2];
        let moved = full(r"move \$a0, (\$\w+)", setup);
        if setup != actual { continue; }
        let Some(moved) = moved else { continue };
        let reg = group(setup, &moved, 1);
        let user = re(&format!(r"\w+ {}(?:,|$)", st(&escape(reg))));
        for (op, actual) in aligned[i.saturating_sub(22)..i - 2].iter().rev() {
            if let Some(address) = full(&addr_p, op) {
                if group(op, &address, 1) == reg && op == actual {
                    let offset = toff - integer(group(op, &address, 2))?;
                    if [0, 4, 8].contains(&offset) { sites.insert((group(call, &m, 1).to_vec(), offset / 4)); }
                    break;
                }
            }
            if user.match_at(op, 0).is_some() { break; }
        }
    }
    Some(sites)
}

/// `_stack_vector_layout(part, context, reset)`: `(start, end, type, component)`; outer `None` where Python raises.
fn stack_vector_layout(part: &super::integer_repair_support::View, context: &[char], reset: &Caps) -> Option<Option<(usize, usize, Text, usize)>> {
    let c = &part.clean;
    let (record_name, slot, first, field_name) = (group(c, reset, 3), group(c, reset, 4), group(c, reset, 8), group(c, reset, 5));
    let body = part.body();
    let record_re = re(&format!(r"\bstruct\s*\{{([^{{}}]*)\}}\s*({IDENT})\s*;"));
    let records: Vec<Caps> = record_re.find_all(body).into_iter().filter(|m| group(body, m, 2) == record_name).collect();
    if records.len() != 1 { return Some(None); }
    let record = &records[0];
    let rbody = group(body, record, 1);
    let members = re(&format!(r"\b({IDENT})\s+{}\s*;", st(slot))).find_all(rbody);
    if members.len() != 1 { return Some(None); }
    let member = &members[0];
    let mtype = group(rbody, member, 1).to_vec();
    let triple = format!(r"(?:(?:{F32})\s+{IDENT}\s*;\s*){{3}}");
    let found = re(&format!(r"\btypedef\s+struct\s*{{\s*({triple})}}\s*{}\s*;", st(&mtype))).find_all(context);
    if found.len() != 1 { return Some(None); }
    let comps_text = group(context, &found[0], 1);
    let components: Vec<Text> = re(&format!(r"{F32}\s+({IDENT})\s*;")).find_all(comps_text).iter().map(|m| group(comps_text, m, 1).to_vec()).collect();
    if components.is_empty() { return None; }
    let distinct: BTreeSet<&Text> = components.iter().collect();
    if components[0] != first || distinct.len() != 3 || !components.iter().any(|x| x == field_name) { return Some(None); }
    let start = part.opening + 1 + span(record, 1).0 + member[2].unwrap();
    let end = part.opening + 1 + span(record, 1).0 + member[3].unwrap();
    let idx = components.iter().position(|x| x == field_name).unwrap();
    Some(Some((start, end, mtype, idx)))
}

fn utf8_len(t: &[char]) -> usize { t.iter().map(|c| c.len_utf8()).sum() }

/// `stack_word_variants(source, name, rows, *, header='', max_bytes=65536)`.
pub fn stack_word_variants(source: &[char], name: &[char], rows: &[[Text; 3]], header: &[char], max_bytes: i128) -> Option<Vec<(String, Text)>> {
    let sites = stack_word_sites(rows)?;
    let vis = if sites.is_empty() { None } else { visible(source, name, header) };
    let Some((part, context)) = vis else { return Some(vec![]) };
    if re(r"\btypedef\s+(?!float\s+f32\b)[^;{}]+\bf32\s*;").search(&context, 0).is_some() { return Some(vec![]); }
    let macros = macros_of(&context);
    let c = &part.clean;
    // groups: 1 lhs, 2 path, 3 record, 4 slot, 5 field, 6 value, 7 call, 8 first
    let reset_re = re_m(&format!(
        r"^[ \t]*((({IDENT})\.({IDENT}))\.({IDENT}))\s*=\s*(0\.0[fF]|{IDENT}\s*\.\s*{IDENT})\s*;\s*(?:if\s*\(\s*)?({IDENT})\(\s*&\s*\2\.({IDENT})\s*[,)]"
    ));
    let mut choices: Vec<(Caps, (usize, usize, Text, usize))> = vec![];
    for reset in finditer(&reset_re, c, part.opening + 1, part.end) {
        let Some(layout) = stack_vector_layout(&part, &context, &reset)? else { continue };
        let call = group(c, &reset, 7).to_vec();
        let mut banned: BTreeSet<Text> = idents(slice(c, reset[0].unwrap(), reset[1].unwrap())).into_iter().collect();
        banned.extend(["f32", "u32", "value", "words"].map(cs));
        banned.insert(layout.2.clone());
        if sites.contains(&(call, layout.3 as i128)) && macros.is_disjoint(&banned) {
            choices.push((reset, layout));
        }
    }
    if choices.len() != 1 { return Some(vec![]); }
    let (reset, (start, end, record_type, component)) = choices.remove(0);
    let flow = match Flow::build(part.clone(), &[]) {
        Ok(Some(f)) => f,
        Ok(None) => return Some(vec![]),
        Err(_) => return None,
    };
    let mut parents: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); flow.nodes.len()];
    for (index, node) in flow.nodes.iter().enumerate() {
        for child in &node.successors { parents[*child].insert(index); }
    }
    let mut unions: Vec<(Text, Union)> = vec![];
    let union_re = re(&format!(
        r"\bunion\s*\{{\s*(?:u32|unsigned\s+int)\s+({IDENT})\s*;\s*(?:f32|float)\s+({IDENT})\s*;\s*\}}\s*({IDENT})\s*;"
    ));
    for m in finditer(&union_re, c, part.opening + 1, part.end) {
        let u = Union { start: m[0].unwrap(), bits: group(c, &m, 1).to_vec(), number: group(c, &m, 2).to_vec(), name: group(c, &m, 3).to_vec() };
        match unions.iter_mut().find(|(k, _)| *k == u.name) { Some(slot) => slot.1 = u, None => unions.push((u.name.clone(), u)) }
    }
    let prefix = slice(c, 0, part.opening);
    let signature = match prefix.iter().rposition(|&ch| ch == '(') { Some(p) => &prefix[p + 1..], None => prefix };
    let pointers: BTreeSet<Text> = re(&format!(r"(?:void|char)\s*\*\s*({IDENT})"))
        .find_all(signature).iter().map(|m| group(signature, m, 1).to_vec()).filter(|n| !macros.contains(n)).collect();
    let lhs = span(&reset, 1);
    let Some(position) = flow.nodes.iter().position(|n| n.start <= lhs.0 && lhs.0 < n.end) else { return Some(vec![]) };
    if !known_zero(&flow, &parents, position, group(c, &reset, 6), &unions, &pointers) { return Some(vec![]); }
    let (path, value) = (st(group(c, &reset, 2)), span(&reset, 6));
    let mut edits: Vec<Edit> = vec![
        (start, end, cs(&format!("union {{ {} value; unsigned int words[3]; }}", st(&record_type)))),
        (lhs.0, value.1, cs(&format!("{path}.words[{component}] = 0"))),
    ];
    let reference = re(&format!(r"\b{}\s*\.\s*{}\b", st(group(c, &reset, 3)), st(group(c, &reset, 4))));
    for u in finditer(&reference, c, end, part.end) {
        if u[0].unwrap() != lhs.0 { edits.push((u[1].unwrap(), u[1].unwrap(), cs(".value"))); }
    }
    let candidate = edit(source, &edits);
    Some(if (utf8_len(&candidate) as i128) <= max_bytes { vec![(STACK_WORD.to_string(), candidate)] } else { vec![] })
}

/// `_merged_zero_offsets(rows, name)`; `None` where Python raises or a hex offset exceeds 128 bits.
fn merged_zero_offsets(rows: &[[Text; 3]], name: &[char]) -> Option<BTreeSet<i128>> {
    let target: Vec<&Text> = rows.iter().filter(|r| !r[1].is_empty()).map(|r| &r[1]).collect();
    let actual: Vec<&Text> = rows.iter().filter(|r| !r[2].is_empty()).map(|r| &r[2]).collect();
    if target.len() != actual.len() { return Some(BTreeSet::new()); }
    let branch = format!(r"((?:j\s+|bc1[ft]\s+|b(?:eq|ne)z\s+\$\w+,\s+))(?:(?:({IDENT})\+)?0x|\.L)([0-9a-fA-F]+)");
    let mut edges: BTreeMap<(u128, u128), BTreeSet<Text>> = BTreeMap::new();
    for r in rows {
        let (Some(d), Some(e)) = (full(&branch, &r[1]), full(&branch, &r[2])) else { continue };
        let sym = |t: &[char], m: &Caps| m[4].map(|_| group(t, m, 2).to_vec());
        let (ds, es) = (sym(&r[1], &d), sym(&r[2], &e));
        if group(&r[1], &d, 1) != group(&r[2], &e, 1) || ds != es || ds.as_ref().is_some_and(|s| !s.is_empty() && s != name) { continue; }
        let hex = |t: &[char], m: &Caps| u128::from_str_radix(&st(group(t, m, 3)), 16).ok();
        let (new, old) = (hex(&r[1], &d)?, hex(&r[2], &e)?);
        if old < new && new % 4 == 0 && old % 4 == 0 {
            edges.entry((new / 4, old / 4)).or_default().insert(group(&r[1], &d, 1).to_vec());
        }
    }
    let mut offsets = BTreeSet::new();
    let zero_p = format!(r"sw \$zero, ({NUMBER})\(\$\w+\)");
    for ((new, old), prefixes) in edges {
        if new >= target.len().saturating_sub(1) as u128 || !prefixes.iter().any(|p| p.starts_with(&cs("j "))) || !prefixes.iter().any(|p| p.starts_with(&cs("bc1"))) { continue; }
        let (new, old) = (new as usize, old as usize);
        let block = &target[new..new + 2];
        if block != &target[old..old + 2] || block != &actual[new..new + 2] || block != &actual[old..old + 2] { continue; }
        if let Some(store) = full(&zero_p, block[1]) {
            if block[0].starts_with(&cs("j ")) {
                let offset = integer(group(block[1], &store, 1))?;
                if 0 < offset && offset <= 0x7fff && offset % 4 == 0 { offsets.insert(offset); }
            }
        }
    }
    Some(offsets)
}

/// `distinct_tail_variants(source, name, rows, *, header='', max_bytes=65536)`.
pub fn distinct_tail_variants(source: &[char], name: &[char], rows: &[[Text; 3]], header: &[char], max_bytes: i128) -> Option<Vec<(String, Text)>> {
    let offsets = merged_zero_offsets(rows, name)?;
    let vis = if offsets.is_empty() { None } else { visible(source, name, header) };
    let Some((part, context)) = vis else { return Some(vec![]) };
    let macros = macros_of(&context);
    for m in re(r"\btypedef\s+([^;{}]+?)\s+f32\s*;").find_all(&context) {
        if strip(group(&context, &m, 1)) != cs("float").as_slice() { return Some(vec![]); }
    }
    let c = &part.clean;
    let prefix = slice(c, 0, part.opening);
    let label_re = re_m(&format!(r"^[ \t]*({IDENT}):\s*(\*([^;={{}}\n]+)\s*=\s*0\.0[fF]\s*;)"));
    let same_slot = re_m(r"^[ \t]*(\*[^;={}\n]+)\s*=\s*0\.0[fF]\s*;");
    let mut choices: Vec<(Caps, (Text, i128))> = vec![];
    for site in finditer(&label_re, c, part.opening + 1, part.end) {
        let mut star = cs("*");
        star.extend_from_slice(group(c, &site, 3));
        let Some(fld) = field(&star, prefix)? else { continue };
        let label = group(c, &site, 1);
        if !offsets.contains(&fld.1) || macros.contains(&fld.0) || macros.contains(label) || macros.contains(&cs("f32")) { continue; }
        let jumps = re(&format!(r"\bgoto\s+{}\s*;", st(label))).find_all(part.body());
        if jumps.len() < 2 { continue; }
        let earlier = slice(c, part.opening + 1, site[0].unwrap());
        let mut hit = false;
        for mt in same_slot.find_all(earlier) {
            if field(group(earlier, &mt, 1), prefix)? == Some(fld.clone()) { hit = true; break; }
        }
        if hit { choices.push((site, fld)); }
    }
    if choices.len() != 1 { return Some(vec![]); }
    let (site, (base, offset)) = choices.remove(0);
    let record = fresh(&context, &[], "RepairZeroRecord");
    let data = fresh(&context, &[], "repair_zero_field");
    let bits = fresh(&context, &[], "repair_zero_bits");
    let padding = fresh(&context, &[], "repair_zero_padding");
    let number = fresh(&context, &[], "repair_zero_number");
    let decl = format!(
        "\n    typedef struct {{ unsigned char {padding}[0x{offset:x}]; union {{ float {number}; unsigned int {bits}; }} {data}; }} {record};"
    );
    let insertion = part.opening + 1;
    let clear = span(&site, 2);
    let result = edit(source, &[
        (insertion, insertion, cs(&decl)),
        (clear.0, clear.1, cs(&format!("(({record} *) {})->{data}.{bits} = 0;", st(&base)))),
    ]);
    Some(if (utf8_len(&result) as i128) <= max_bytes { vec![(DISTINCT_TAIL.to_string(), result)] } else { vec![] })
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{int, items, text};
    let rows_of = |x: &str| -> Option<Vec<[Text; 3]>> {
        if !x.starts_with('[') { return None; }
        let mut rows = vec![];
        for item in items(x) {
            if !item.starts_with('[') { return None; }
            let parts = items(item);
            if parts.len() != 3 || parts.iter().any(|p| p.starts_with('[')) { return None; }
            rows.push([text(parts[0]), text(parts[1]), text(parts[2])]);
        }
        Some(rows)
    };
    let answer = |r: Option<Vec<(String, Text)>>| -> String {
        match r {
            Some(r) => encode(&r.iter().map(|(f, t)| (f.as_str(), t.clone())).collect::<Vec<_>>()),
            None => "ni".into(),
        }
    };
    match name {
        "stored_float_zero_repairs.variants" => {
            if a.len() != 3 || a[0] == "none" || a[1] == "none" { return Some("ni".into()); }
            let asm = if a[2] == "none" { vec![] } else { text(a[2]) };
            Some(answer(variants(&text(a[0]), &text(a[1]), &asm)))
        }
        "stored_float_zero_repairs.stack_word_variants" | "stored_float_zero_repairs.distinct_tail_variants" => {
            if a.len() < 3 || a.len() > 5 || a[..3].iter().any(|x| *x == "none") { return Some("ni".into()); }
            let Some(rows) = rows_of(a[2]) else { return Some("ni".into()) };
            let header = if a.len() >= 4 && a[3] != "none" { text(a[3]) } else if a.len() >= 4 { return Some("ni".into()) } else { vec![] };
            let max = if a.len() == 5 { int(a[4]) as i128 } else { 65536 };
            let (s, n) = (text(a[0]), text(a[1]));
            Some(answer(if name.ends_with("stack_word_variants") { stack_word_variants(&s, &n, &rows, &header, max) } else { distinct_tail_variants(&s, &n, &rows, &header, max) }))
        }
        _ => None,
    }
}
