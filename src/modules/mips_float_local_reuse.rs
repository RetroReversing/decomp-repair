//! mips_float_local_reuse.py: coalesce disjoint m2c float locals named for the same saved MIPS register.
//! Public: [`variants`]`(source, name, asm)` (`asm` defaults to empty in Python), [`clamp_lifetimes`]`(source, name, asm)`.
//! Complete, except `None` (`ni`) where Python raises: an offset spelled with a leading zero (`int(.., 0)`), a value beyond 128 bits,
//! or a flow nested deeper than `local_flow::MAX_DEPTH`.
use super::allocator_call_guards::dominators;
use super::call_lifetime_repairs::block_path;
use super::csource::{blank, find};
use super::integer_repair_support::{edit, view, Decl, IDENT};
use super::local_flow::Flow;
use super::mips_returns::instructions;
use super::operand_lifetime_repairs::{escaped, local, typed_locals};
use super::pattern_repairs::{close, finditer, group, re, re_m, rstrip, slice, span, Edit};
use super::wave3_m_util::int0;
use super::cs;
use crate::pyre::Regex;
use std::collections::BTreeSet;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;

pub const FAMILY: &str = "mips_float_local_reuse";
pub const ACCUMULATOR_FAMILY: &str = "mips_float_accumulator_reuse";
pub const ACROSS_CALL_FAMILY: &str = "saved_float_across_call";
pub const CLAMP_FAMILY: &str = "split_float_clamp_lifetime";

#[derive(Clone)]
struct Dcl {
    start: usize,
    end: usize,
    ty: Text,
    name: Text,
    name_start: usize,
    reg: Option<Text>,
}

#[derive(Clone)]
struct Life {
    decl: Dcl,
    refs: Vec<(usize, usize)>,
}

type Bail = ();

fn esc(t: &[char]) -> String {
    super::escape(t).iter().collect()
}

fn label_re() -> Regex {
    re_m(r"(?:^|(?<=[;{}:]))\s*([A-Za-z_]\w*)\s*:(?!:)|\b(?:case\s+[^:{}]+|default\s*):")
}

fn scopes(clean: &[char], start: usize, end: usize) -> Vec<(usize, usize)> {
    let (mut opens, mut out) = (vec![], vec![]);
    for b in finditer(&re(r"[{}]"), clean, start, end) {
        let at = b[0].unwrap();
        if clean[at] == '{' {
            opens.push(at);
        } else if let Some(o) = opens.pop() {
            out.push((o, at));
        }
    }
    out
}

/// `gotos`: label -> the offsets of its `goto`s, in insertion order.
type Gotos = Vec<(Text, Vec<usize>)>;

fn labels_enter_after_initializer(clean: &[char], start: usize, stop: usize, gotos: &Gotos) -> bool {
    let cut = &clean[..stop.min(clean.len())];
    for label in finditer(&label_re(), cut, start, stop) {
        let Some(n) = label.get(2).copied().flatten().map(|_| group(cut, &label, 1)) else { return false };
        if n == &cs("default")[..] { return false; }
        let Some((_, origins)) = gotos.iter().find(|(k, _)| k == n) else { return false };
        if origins.is_empty() || !origins.iter().all(|&o| start <= o && o < stop) { return false; }
    }
    true
}

fn enclosing(scopes: &[(usize, usize)], at: usize) -> Option<(usize, usize)> {
    scopes.iter().copied().find(|&(s, e)| s < at && at < e)
}

fn lifetime(clean: &[char], decl: &Dcl, opening: usize, end: usize, scopes: &[(usize, usize)], gotos: Option<&Gotos>) -> Option<Life> {
    let word = re(&format!(r"\b{}\b", esc(&decl.name)));
    let refs: Vec<(usize, usize)> = finditer(&word, clean, opening, end).iter().map(|h| (h[0].unwrap(), h[1].unwrap())).filter(|h| h.0 != decl.name_start).collect();
    if refs.is_empty() { return None; }
    if re(&format!(r"(?&)\s*\(*\s*\b{}\b", esc(&decl.name))).search(slice(clean, opening, end), 0).is_some() { return None; }
    let (first, last) = (refs[0], *refs.last().unwrap());
    if first.0 < decl.end || !rstrip(slice(clean, opening, first.0)).last().is_some_and(|c| ";{}:".contains(*c)) { return None; }
    let tail = slice(clean, first.1, end);
    let init = re(r"\s*=(?!=)\s*([^;{}]+);").match_at(tail, 0)?;
    if word.search(group(tail, &init, 1), 0).is_some() { return None; }
    let block = enclosing(scopes, first.0)?;
    if last.0 >= block.1 { return None; }
    let cut = &clean[..last.0.min(clean.len())];
    if label_re().search(cut, first.1).is_some() {
        match gotos {
            Some(g) if labels_enter_after_initializer(clean, first.1, last.0, g) => {}
            _ => return None,
        }
    }
    for h in &refs {
        let before = rstrip(slice(clean, opening, h.0));
        if before.ends_with(&['.']) || before.ends_with(&['-', '>']) { return None; }
    }
    Some(Life { decl: decl.clone(), refs })
}

fn groups_of(lifetimes: &[Life]) -> Vec<Vec<Life>> {
    let mut sorted: Vec<&Life> = lifetimes.iter().collect();
    sorted.sort_by_key(|l| l.refs[0].0);
    let mut groups: Vec<Vec<Life>> = vec![];
    for l in sorted {
        match groups.iter_mut().find(|g| g.last().unwrap().refs.last().unwrap().1 < l.refs[0].0) {
            Some(g) => g.push(l.clone()),
            None => groups.push(vec![l.clone()]),
        }
    }
    groups.into_iter().filter(|g| g.len() >= 2).collect()
}

fn rewrite(source: &[char], groups: &[Vec<Life>]) -> Text {
    let mut edits: Vec<Edit> = vec![];
    for g in groups {
        if g.len() < 2 { continue; }
        let name = &g[0].decl.name;
        for l in &g[1..] {
            edits.push((l.decl.start, l.decl.end, vec![]));
            edits.extend(l.refs.iter().map(|&(a, b)| (a, b, name.clone())));
        }
    }
    edit(source, &edits)
}

fn accumulator_reuses(source: &[char], clean: &[char], opening: usize, end: usize, scopes: &[(usize, usize)], declarations: &[Dcl]) -> Vec<(&'static str, Text)> {
    let mut changes: Vec<(Text, Vec<Edit>)> = vec![];
    for decl in declarations {
        let Some(m) = super::wave3_m_util::fullmatch(&[&cs(r"temp_s([0-7])(?:_\d+)?")], 0, &decl.name) else { continue };
        let mut dest = cs("var_s");
        dest.extend_from_slice(group(&decl.name, &m, 1));
        let Some(target) = declarations.iter().find(|d| d.name == dest) else { continue };
        if target.ty != decl.ty { continue; }
        let Some(life) = lifetime(clean, decl, opening, end, scopes, None) else { continue };
        if life.refs.len() != 2 { continue; }
        let (first, usage) = (life.refs[0], life.refs[1]);
        let before = (first.1..usage.0).rev().find(|&i| matches!(clean[i], ';' | '{' | '}')).map_or(0, |i| i + 1);
        let d = esc(&dest);
        let tail = slice(clean, before, end);
        let Some(c) = re(&format!(r"\s*({d})\s*=(?!=)\s*[^;{{}}]+;")).match_at(tail, 0) else { continue };
        if !(before + c[2].unwrap() < usage.0 && usage.0 < before + c[1].unwrap()) { continue; }
        if re(r"\b(?:goto|break|continue|return)\b").search(slice(clean, first.1, before), 0).is_some() { continue; }
        let n = re(&format!(r"\b{d}\b")).find_all(slice(clean, first.1, before + c[1].unwrap())).len();
        if n != 1 || re(&format!(r"(?&)\s*\(*\s*{d}\b")).search(slice(clean, opening, end), 0).is_some() { continue; }
        if enclosing(scopes, first.0).map(|s| s.0) != enclosing(scopes, usage.0).map(|s| s.0) { continue; }
        changes.push((dest.clone(), vec![(decl.start, decl.end, vec![]), (first.0, first.1, dest.clone()), (usage.0, usage.1, dest.clone())]));
    }
    let mut choices: Vec<Text> = changes.iter().map(|(_, e)| edit(source, e)).collect();
    let distinct: BTreeSet<&Text> = changes.iter().map(|(d, _)| d).collect();
    if changes.len() > 1 && distinct.len() == changes.len() {
        let all: Vec<Edit> = changes.iter().flat_map(|(_, e)| e.iter().cloned()).collect();
        choices.insert(0, edit(source, &all));
    }
    choices.into_iter().take(4).map(|t| (ACCUMULATOR_FAMILY, t)).collect()
}

fn hex_or_dec(t: &[char]) -> Option<u128> {
    int0(t).ok()?
}

fn saved_difference(rows: &[Text], call: &[char], saved: usize, offsets: &BTreeSet<u128>) -> Option<bool> {
    let load = re(r"lwc1\s+\$f\w+,\s*(0[xX][0-9a-fA-F]+|[0-9]+)\(\$\w+\)");
    let sub = re(&format!(r"sub\.s\s+\$f{saved},"));
    let mut want = cs("jal ");
    want.extend_from_slice(call);
    for i in 0..rows.len().saturating_sub(1) {
        if rows[i] != want || sub.match_at(&rows[i + 1], 0).is_none() { continue; }
        let before = &rows[i.saturating_sub(14)..i];
        let mut loaded = BTreeSet::new();
        for t in before {
            if let Some(m) = super::wave3_m_util::fullmatch(&[&cs(r"lwc1\s+\$f\w+,\s*(0[xX][0-9a-fA-F]+|[0-9]+)\(\$\w+\)")], 0, t) {
                loaded.insert(hex_or_dec(group(t, &m, 1))?);
            }
        }
        let _ = &load;
        if offsets.is_subset(&loaded) && before.iter().any(|t| t.starts_with(&cs("mul.s "))) { return Some(true); }
    }
    Some(false)
}

fn across_call_reuse(source: &[char], clean: &[char], lifetimes: &[((Text, Text), Vec<Life>)], asm: &[char]) -> Option<Vec<(&'static str, Text)>> {
    let rows = if asm.is_empty() { vec![] } else { instructions(asm) };
    if rows.is_empty() { return Some(vec![]); }
    let lives: Vec<&Life> = lifetimes.iter().flat_map(|(_, b)| b.iter()).collect();
    let after = re(&format!(r"\s*=\s*([^;{{}}]+);\s*{IDENT}\s*=\s*({IDENT})\s*\("));
    let offset_re = re(r"\+\s*(0[xX][0-9a-fA-F]+|[0-9]+)\s*\)");
    let mut choices: Vec<(&'static str, Text)> = vec![];
    for life in &lives {
        let Some(init) = after.match_at(clean, life.refs[0].1) else { continue };
        let expression = group(clean, &init, 1);
        if !(expression.contains(&'-') && expression.contains(&'*')) { continue; }
        let mut offsets = BTreeSet::new();
        for m in offset_re.find_all(expression) {
            offsets.insert(hex_or_dec(group(expression, &m, 1))?);
        }
        let reg: usize = life.decl.reg.as_ref().unwrap().iter().collect::<String>().parse().ok()?;
        if offsets.len() != 2 || !saved_difference(&rows, group(clean, &init, 2), 20 + 2 * reg, &offsets)? { continue; }
        let mut earlier: Vec<&&Life> = lives.iter().filter(|o| o.decl.ty == life.decl.ty && o.decl.reg != life.decl.reg && o.refs.last().unwrap().1 < life.refs[0].0).collect();
        earlier.sort_by_key(|o| std::cmp::Reverse(o.refs.last().unwrap().1));
        for o in earlier.into_iter().take(4) {
            choices.push((ACROSS_CALL_FAMILY, rewrite(source, &[vec![(**o).clone(), (*life).clone()]])));
        }
    }
    choices.truncate(6);
    Some(choices)
}

/// `clamp_lifetimes(source, name, asm)`.
pub fn clamp_lifetimes(source: &[char], name: &[char], asm: &[char]) -> Result<Vec<(&'static str, Text)>, Bail> {
    if !super::pattern_repairs::contains(asm, "div.s") || re("c\\.lt\\.s").find_all(asm).len() < 2 { return Ok(vec![]); }
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    if re(r"\bvolatile\b").search(part.body(), 0).is_some() { return Ok(vec![]); }
    let typed = typed_locals(&part, r"(?:f32|float)");
    let pattern = re(&format!(
        r"\bif\s*\(\s*({IDENT})\s*<\s*-(\d+\.\d+[fF])\s*\)\s*\1\s*=\s*-\2\s*;\s*else\s+if\s*\(\s*\1\s*>\s*\2\s*\)\s*\1\s*=\s*\2\s*;"
    ));
    let clean = &part.clean;
    let mut out = vec![];
    for hit in finditer(&pattern, clean, part.opening + 1, part.end - 1) {
        let var = group(clean, &hit, 1);
        let word = format!(r"\b{}\b", esc(var));
        let Some((kind, at)) = local(&typed, var).cloned() else { continue };
        if escaped(part.body(), var) { continue; }
        if re_m(&format!(r"^\s*#\s*define[^\n]*{word}")).search(clean, 0).is_some() { continue; }
        let path = block_path(&part, hit[0].unwrap());
        if path.len() < 2 || block_path(&part, at) != [part.opening] { continue; }
        let opening = *path.last().unwrap();
        let Some(end) = close(clean, opening, '{', '}').filter(|&e| e != 0) else { continue };
        if re(&word).search(slice(clean, end, part.end), 0).is_none() { continue; }
        let Some(init) = re(&format!(r"\s*{word}\s*=(?!=)([^;{{}}]+);")).match_at(clean, opening + 1) else { continue };
        let expr = group(clean, &init, 1);
        if init[1].unwrap() > hit[0].unwrap() || !expr.contains(&'/') || re(&word).search(expr, 0).is_some() { continue; }
        let Some(decl_end) = clean[at..].iter().position(|&c| c == ';').map(|p| p + at) else { continue };
        let Some(d) = re(&format!("({word})")).search(&clean[..decl_end], at) else { continue };
        let decl = Decl { start: d[0].unwrap(), end: d[1].unwrap(), type_span: span(&d, 1), name_span: span(&d, 1) };
        let flow = match Flow::build(part.clone(), &[decl]) {
            Ok(Some(f)) => f,
            Ok(None) => continue,
            Err(_) => return Err(()),
        };
        let members: BTreeSet<usize> = flow.nodes.iter().enumerate().filter(|(_, n)| opening < n.start && n.start < end).map(|(i, _)| i).collect();
        let init_pos = init[1].unwrap() - 1;
        let Some(entry_index) = flow.nodes.iter().position(|n| n.start <= init_pos && init_pos < n.end) else { continue };
        if !flow.nodes[entry_index].defines.contains(var) { continue; }
        let dom = dominators(&flow);
        if members.iter().any(|i| flow.nodes[*i].uses.contains(var) && !dom.get(i).is_some_and(|s| s.contains(&entry_index))) { continue; }
        let exits: BTreeSet<usize> = members.iter().flat_map(|&i| flow.nodes[i].successors.difference(&members).copied().collect::<Vec<_>>()).collect();
        if exits.iter().any(|&i| flow.nodes[i].live.contains(var)) { continue; }
        let mut replacement = cs("__repair_clamped_float");
        while re(&format!(r"\b{}\b", esc(&replacement))).search(source, 0).is_some() { replacement.push('_'); }
        let reads: Vec<(usize, usize)> = finditer(&re(&word), clean, opening + 1, end - 1).iter().map(|h| (h[0].unwrap(), h[1].unwrap())).collect();
        let tail = re(r"(?:\.|->)\s*$");
        if reads.iter().any(|r| tail.search(slice(clean, opening + 1, r.0), 0).is_some()) { continue; }
        let mut changes: Vec<Edit> = reads.iter().map(|&(a, b)| (a, b, replacement.clone())).collect();
        let mut first = kind.clone();
        first.push(' ');
        first.extend_from_slice(&replacement);
        changes[0] = (reads[0].0, reads[0].1, first);
        out.push((CLAMP_FAMILY, edit(source, &changes)));
        if out.len() == 4 { break; }
    }
    Ok(out)
}

/// `variants(source, name, asm='')`.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Result<Vec<(&'static str, Text)>, Bail> {
    let Some(sp) = find(source, name) else { return Ok(vec![]) };
    let clean = blank(source);
    let Some(opening) = (sp.0..sp.1.min(clean.len())).find(|&i| clean[i] == '{') else { return Ok(vec![]) };
    let Some(end) = close(&clean, opening, '{', '}').filter(|&e| e != 0) else { return Ok(vec![]) };
    if re_m(r"^\s*#|\b(?:asm|__asm__|setjmp|longjmp)\b|\bgoto\s*\*").search(slice(&clean, opening, end), 0).is_some() { return Ok(vec![]); }
    let sc = scopes(&clean, opening, end);
    let decl_re = re_m(r"^[ \t]*(f32|float)[ \t]+((?:temp|var)_(?:fs([0-5])|s[0-7])(?:_\d+)?)[ \t]*;[ \t]*\n");
    let declared: Vec<Dcl> = finditer(&decl_re, &clean, opening, end).iter().map(|m| Dcl {
        start: m[0].unwrap(), end: m[1].unwrap(), ty: group(&clean, m, 1).to_vec(), name: group(&clean, m, 2).to_vec(), name_start: m[4].unwrap(),
        reg: m.get(6).copied().flatten().map(|_| group(&clean, m, 3).to_vec()),
    }).collect();
    let mut gotos: Gotos = vec![];
    for j in finditer(&re(r"\bgoto\s+([A-Za-z_]\w*)\s*;"), &clean, opening, end) {
        let n = group(&clean, &j, 1).to_vec();
        match gotos.iter_mut().find(|(k, _)| *k == n) {
            Some(e) => e.1.push(j[0].unwrap()),
            None => gotos.push((n, vec![j[0].unwrap()])),
        }
    }
    let mut declarations: Vec<Dcl> = vec![];
    let mut lifetimes: Vec<((Text, Text), Vec<Life>)> = vec![];
    let mut labelled: Vec<((Text, Text), Vec<Life>)> = vec![];
    fn push(bank: &mut Vec<((Text, Text), Vec<Life>)>, key: (Text, Text), life: Life) {
        match bank.iter_mut().find(|(k, _)| *k == key) {
            Some(e) => e.1.push(life),
            None => bank.push((key, vec![life])),
        }
    }
    for decl in &declared {
        if enclosing(&sc, decl.start).map(|s| s.0) != Some(opening) || declared.iter().filter(|d| d.name == decl.name).count() != 1 { continue; }
        match declarations.iter_mut().find(|d| d.name == decl.name) {
            Some(e) => *e = decl.clone(),
            None => declarations.push(decl.clone()),
        }
        let Some(reg) = decl.reg.clone() else { continue };
        let bank = (reg, decl.ty.clone());
        if let Some(life) = lifetime(&clean, decl, opening, end, &sc, None) {
            push(&mut lifetimes, bank, life);
        } else if let Some(life) = lifetime(&clean, decl, opening, end, &sc, Some(&gotos)) {
            push(&mut labelled, bank, life);
        }
    }
    let (mut label_choices, mut following_choices): (Vec<Text>, Vec<Text>) = (vec![], vec![]);
    for (bank, lab) in &labelled {
        let ordinary: Vec<Life> = lifetimes.iter().find(|(k, _)| k == bank).map(|e| e.1.clone()).unwrap_or_default();
        let pool: Vec<&Life> = ordinary.iter().chain(lab.iter()).collect();
        for life in lab {
            let earlier: Vec<&&Life> = pool.iter().filter(|o| o.refs.last().unwrap().1 < life.refs[0].0).collect();
            let mut best: Option<&&Life> = None;
            for e in earlier {
                if best.map_or(true, |b| e.refs.last().unwrap().1 > b.refs.last().unwrap().1) { best = Some(e); }
            }
            if let Some(p) = best {
                label_choices.push(rewrite(source, &[vec![(**p).clone(), life.clone()]]));
            }
            let following = ordinary.iter().filter(|o| life.refs.last().unwrap().1 < o.refs[0].0).min_by_key(|o| o.refs[0].0);
            if let Some(n) = following {
                following_choices.push(rewrite(source, &[vec![n.clone(), life.clone()]]));
            }
        }
    }
    let mut banks: Vec<Vec<Vec<Life>>> = lifetimes.iter().map(|(_, items)| groups_of(items)).collect();
    banks.sort_by_key(|b| std::cmp::Reverse(b.iter().map(|g| g.len()).sum::<usize>()));
    let mut choices: Vec<Text> = vec![];
    for bank in &banks {
        if bank.is_empty() { continue; }
        choices.push(rewrite(source, bank));
        let mut li = 0;
        for (k, g) in bank.iter().enumerate() {
            if g.len() > bank[li].len() { li = k; }
        }
        if bank[li].len() >= 3 {
            let reduced: Vec<Vec<Life>> = bank.iter().enumerate().map(|(k, g)| if k == li { let mut r = vec![g[0].clone()]; r.extend_from_slice(&g[2..]); r } else { g.clone() }).collect();
            choices.push(rewrite(source, &reduced));
        }
    }
    let accumulators = accumulator_reuses(source, &clean, opening, end, &sc, &declarations);
    let across = across_call_reuse(source, &clean, &lifetimes, asm).ok_or(())?;
    let mut options: Vec<Text> = vec![];
    for t in label_choices.into_iter().chain(choices).chain(following_choices) {
        if !options.contains(&t) { options.push(t); }
    }
    let mut out = clamp_lifetimes(source, name, asm)?;
    out.extend(across);
    out.extend(accumulators);
    out.extend(options.into_iter().filter(|t| t != source).take(12).map(|t| (FAMILY, t)));
    Ok(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::text;
    use super::wave21a_util::encode;
    let run = |f: &dyn Fn(&[char], &[char], &[char]) -> Result<Vec<(&'static str, Text)>, Bail>| -> String {
        if a.len() < 2 || a.len() > 3 || a.iter().any(|x| *x == "none") { return "ni".into(); }
        let asm = if a.len() == 3 { text(a[2]) } else { vec![] };
        match f(&text(a[0]), &text(a[1]), &asm) {
            Ok(r) => encode(&r),
            Err(_) => "ni".into(),
        }
    };
    match name {
        "mips_float_local_reuse.variants" => Some(run(&variants)),
        "mips_float_local_reuse.clamp_lifetimes" => Some(if a.len() == 3 { run(&clamp_lifetimes) } else { "ni".into() }),
        _ => None,
    }
}
