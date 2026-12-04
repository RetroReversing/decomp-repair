//! gbi_loop_cursor.py: a display-list cursor read from a pointer parameter, written through a second pointer the loop pass kept
//! apart, written back as the SDK's macros on one cursor. Complete (`variants`). `Err` (answered `ni`) where the Python raises
//! (`int(x, 0)` of a zero-padded number, a name nothing can be made fresh from, `closes[block]` of a block that never closes) or
//! gbi_macro_commands' helpers raise.
use super::csource::find;
use super::display_cursor_record_repairs::statements;
use super::gbi_macro_commands::{cstrip, macros, masked_for, ors, prelude, whole_line, Cmd};
use super::hoisted_invariant_inline::variants as invariants;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, re, re_m, rstrip, slice};
use super::wave3_m_util::{grp, int0, strip};
use super::{cs, escape, rx};
use crate::pyre::Regex;
use std::collections::{BTreeMap, BTreeSet, HashMap};

type Text = Vec<char>;
type R<T> = Result<T, ()>;
type Words = BTreeMap<usize, (usize, Text)>;
type Commands = BTreeMap<usize, Words>;

const FAMILY: &str = "gbi_loop_cursor";
const INVARIANT_FAMILY: &str = "gbi_loop_cursor_invariants";
const NUMBER: &str = r"0[xX][0-9a-fA-F]+|\d+";
const LOCAL: &str = "gfx";
const MARK: &str = "__f2i";
const INTEGER_CAST: &str = r"\(\s*(?:s32|u32|int|unsigned(?:\s+int)?|long)\s*\)\s*";

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}
fn sx(t: &[char]) -> String {
    t.iter().collect()
}
/// `X.match(text)` for a pattern ending in `\Z`.
fn mt(p: &str, t: &[char]) -> Option<(Regex, Vec<Option<usize>>)> {
    let r = rx(&[&cs("(?:"), &cs(p), &cs(r")\Z")], 0);
    let m = r.match_at(t, 0)?;
    Some((r, m))
}
fn store_p() -> String {
    format!(r"M2C_FIELD\s*\(\s*({IDENT})\s*,\s*(?:s32|u32)\s*\*\s*,\s*(-?\s*(?:{NUMBER}))\s*\)\s*=(?!=)\s*([^;]+?)\s*;")
}
fn chain_p() -> String {
    format!(r"({IDENT})\s*=\s*({IDENT})\s*(?:([-+])\s*({NUMBER}))?\s*;")
}
fn read_p() -> String {
    format!(r"({IDENT})\s*=\s*\*\s*({IDENT})\s*;")
}
fn write_p() -> String {
    format!(r"\*\s*({IDENT})\s*=(?!=)\s*({IDENT})\s*;")
}
fn alias_p() -> String {
    format!(r"({IDENT})\s*=\s*({IDENT})\s*;")
}
fn decl_p() -> String {
    format!(r"(?:{IDENT}\s+)+\**\s*({IDENT})\s*;")
}
fn plain_p() -> String {
    format!(r"({IDENT})\s*=(?!=)\s*([^;]+);")
}
fn decl(t: &[char]) -> Option<Text> {
    let (_, m) = mt(&decl_p(), t)?;
    Some(grp(t, &m, 1).unwrap().to_vec())
}
fn plain(t: &[char]) -> Option<(Text, Text)> {
    let (_, m) = mt(&plain_p(), t)?;
    Some((grp(t, &m, 1).unwrap().to_vec(), grp(t, &m, 2).unwrap().to_vec()))
}

/// `_num(text)`: `int(text.replace(' ', ''), 0)`.
fn num(t: &[char]) -> R<i128> {
    let t: Text = t.iter().copied().filter(|&c| c != ' ').collect();
    let (neg, rest) = match t.first() {
        Some('-') => (true, &t[1..]),
        Some('+') => (false, &t[1..]),
        _ => (false, &t[..]),
    };
    let v = int0(rest)?.ok_or(())? as i128;
    Ok(if neg { -v } else { v })
}

fn pure(value: &[char]) -> bool {
    let call = re(&format!(r"\b(?!(?:if|while|sizeof)\b){IDENT}\s*\("));
    let eq: Text = {
        let s = sx(value).replace("==", "");
        s.chars().collect()
    };
    call.search(value, 0).is_none() && !sx(value).contains("++") && !sx(value).contains("--") && !eq.contains(&'=')
}

struct Blocks {
    start: usize,
    owner: Vec<usize>,
    parent: HashMap<usize, usize>,
    close: HashMap<usize, usize>,
}
fn blocks_of(clean: &[char], start: usize, end: usize) -> Blocks {
    let (mut owner, mut parent, mut close, mut stack) = (vec![], HashMap::new(), HashMap::new(), vec![start - 1]);
    for i in start..end {
        if clean[i] == '{' {
            parent.insert(i, *stack.last().unwrap());
            stack.push(i);
        } else if clean[i] == '}' && stack.len() > 1 {
            close.insert(stack.pop().unwrap(), i);
        }
        owner.push(*stack.last().unwrap());
    }
    Blocks { start, owner, parent, close }
}
impl Blocks {
    fn owner_of(&self, at: usize) -> usize {
        self.owner[at - self.start]
    }
    fn closes(&self, block: usize) -> R<usize> {
        self.close.get(&block).copied().ok_or(())
    }
}

fn offsets(chain: &[(Text, Text, i128)], root: &[char]) -> Option<BTreeMap<Text, i128>> {
    let mut known: BTreeMap<Text, i128> = BTreeMap::new();
    known.insert(root.to_vec(), 0);
    for _ in 0..chain.len() + 1 {
        let mut changed = false;
        for (a, b, k) in chain {
            if a == root || !known.contains_key(b) {
                continue;
            }
            if let Some(&ka) = known.get(a) {
                if ka != known[b] + k {
                    return None;
                }
                continue;
            }
            let v = known[b] + k;
            known.insert(a.clone(), v);
            changed = true;
        }
        if !changed {
            break;
        }
    }
    Some(known)
}

struct Facts {
    placed: Vec<(usize, i128, i128, Text)>,
    pointer: Text,
    alias: BTreeSet<Text>,
    read_at: usize,
    write_at: usize,
    names: BTreeSet<Text>,
    count: i128,
    advance_at: usize,
}

fn facts(clean: &[char], part_opening: usize, name: &[char], text: &[Text]) -> R<Option<Facts>> {
    let sig = re(&format!(r"\b{}\s*\(([^)]*)\)", esc(name)));
    let head = &clean[..part_opening + 1];
    let Some(params) = sig.search(head, 0) else { return Ok(None) };
    let p = grp(head, &params, 1).unwrap().to_vec();
    let mut parameters: BTreeSet<Text> = BTreeSet::new();
    for m in re(&format!(r"[^,]*?\*\s*({IDENT})\s*(?:,|\Z)")).find_all(&p) {
        parameters.insert(grp(&p, &m, 1).unwrap().to_vec());
    }
    let mut reads = vec![];
    let mut writes = vec![];
    for (i, t) in text.iter().enumerate() {
        if let Some((_, m)) = mt(&read_p(), t) {
            reads.push((i, (grp(t, &m, 1).unwrap().to_vec(), grp(t, &m, 2).unwrap().to_vec())));
        }
        if let Some((_, m)) = mt(&write_p(), t) {
            writes.push((i, (grp(t, &m, 1).unwrap().to_vec(), grp(t, &m, 2).unwrap().to_vec())));
        }
    }
    if reads.len() != 1 || writes.len() != 1 {
        return Ok(None);
    }
    let (read_at, (cursor, read_p_name)) = reads.remove(0);
    let (write_at, (write_p_name, write_x)) = writes.remove(0);
    let mut alias: BTreeMap<Text, Text> = BTreeMap::new();
    for t in text {
        if let Some((_, m)) = mt(&alias_p(), t) {
            let (a, b) = (grp(t, &m, 1).unwrap().to_vec(), grp(t, &m, 2).unwrap().to_vec());
            if parameters.contains(&b) {
                alias.insert(a, b);
            }
        }
    }
    let pointer = alias.get(&read_p_name).cloned().unwrap_or(read_p_name);
    if !parameters.contains(&pointer) || alias.get(&write_p_name).cloned().unwrap_or(write_p_name) != pointer || write_x != cursor {
        return Ok(None);
    }
    let mut chain: Vec<(Text, Text, i128)> = vec![];
    for t in text {
        if let Some((_, m)) = mt(&chain_p(), t) {
            let (a, b) = (grp(t, &m, 1).unwrap().to_vec(), grp(t, &m, 2).unwrap().to_vec());
            if a != b && mt(&read_p(), t).is_none() {
                let k = match grp(t, &m, 4) {
                    Some(k) => num(k)?,
                    None => 0,
                };
                let sign = if grp(t, &m, 3).is_some_and(|s| s == ['-']) { -1 } else { 1 };
                chain.push((a, b, sign * k));
            }
        }
    }
    let mut stores: Vec<(usize, Text, i128, Text)> = vec![];
    for (i, t) in text.iter().enumerate() {
        if let Some((_, m)) = mt(&store_p(), t) {
            stores.push((i, grp(t, &m, 1).unwrap().to_vec(), num(grp(t, &m, 2).unwrap())?, strip(grp(t, &m, 3).unwrap()).to_vec()));
        }
    }
    if stores.len() < 4 {
        return Ok(None);
    }
    let root = stores[0].1.clone();
    let Some(known) = offsets(&chain, &root) else { return Ok(None) };
    if stores.iter().any(|s| !known.contains_key(&s.1)) {
        return Ok(None);
    }
    let setups: BTreeSet<&(Text, Text, i128)> = chain.iter().filter(|(a, b, _)| *a == root && !known.contains_key(b)).collect();
    let advance: BTreeSet<&(Text, Text, i128)> = chain.iter().filter(|(a, b, _)| *a == root && known.contains_key(b)).collect();
    if setups.len() != 1 || advance.len() != 1 || (setups.iter().next().unwrap().2 + 4).rem_euclid(8) != 0 {
        return Ok(None);
    }
    let parent = setups.iter().next().unwrap().1.clone();
    let adv = advance.iter().next().unwrap();
    let step_root = known[&adv.1] + adv.2;
    let rest: Vec<(Text, Text, i128)> = chain.iter().filter(|c| c.0 != root).cloned().collect();
    let Some(walk) = offsets(&rest, &parent) else { return Ok(None) };
    let back: BTreeSet<&(Text, Text, i128)> = chain.iter().filter(|(a, b, _)| *a == parent && walk.contains_key(b)).collect();
    if back.len() != 1 {
        return Ok(None);
    }
    let b0 = back.iter().next().unwrap();
    if walk[&b0.1] + b0.2 != step_root || step_root.rem_euclid(8) != 0 || step_root <= 0 {
        return Ok(None);
    }
    let mut moved_at: Option<usize> = None;
    for (i, t) in text.iter().enumerate() {
        if let Some((_, m)) = mt(&chain_p(), t) {
            if grp(t, &m, 1).unwrap() == &root[..] && known.contains_key(grp(t, &m, 2).unwrap()) {
                moved_at = Some(moved_at.map_or(i, |x| x.min(i)));
            }
        }
    }
    let moved_at = moved_at.ok_or(())?;
    let mut placed = vec![];
    for (index, pointer_name, off, value) in &stores {
        let base = if *pointer_name == root && *index > moved_at { step_root } else { known[pointer_name] };
        let rel = base + off - 4;
        if rel.rem_euclid(4) != 0 || rel < 0 || rel.div_euclid(8) >= step_root.div_euclid(8) {
            return Ok(None);
        }
        placed.push((*index, rel.div_euclid(8), rel.rem_euclid(8).div_euclid(4), value.clone()));
    }
    let mut names: BTreeSet<Text> = known.keys().cloned().collect();
    names.extend(walk.keys().cloned());
    names.extend([cursor.clone(), parent, root.clone()]);
    Ok(Some(Facts { placed, pointer, alias: alias.keys().cloned().collect(), read_at, write_at, names, count: step_root / 8, advance_at: moved_at }))
}

type BlockMap = Vec<(usize, Commands)>;

fn get<'a>(blocks: &'a BlockMap, key: usize) -> Option<&'a Commands> {
    blocks.iter().find(|b| b.0 == key).map(|b| &b.1)
}

fn joins_of(clean: &[char], spans: &[(usize, usize)], bl: &Blocks, blocks: &BlockMap) -> R<Option<Vec<(usize, Vec<usize>)>>> {
    let mut joins: Vec<(usize, Vec<usize>)> = vec![];
    for (block, commands) in blocks {
        let Some(&up) = bl.parent.get(block) else { continue };
        let Some(upc) = get(blocks, up) else { continue };
        let mx = *commands.keys().max().unwrap();
        if *upc.keys().min().unwrap() == mx + 1 {
            let mut ok = true;
            for words in upc.values() {
                for (i, _) in words.values() {
                    if spans[*i].0 <= bl.closes(*block)? {
                        ok = false;
                    }
                }
            }
            if ok {
                match joins.iter_mut().find(|j| j.0 == up) {
                    Some(j) => j.1.push(*block),
                    None => joins.push((up, vec![*block])),
                }
            }
        }
    }
    for (join, arms) in joins.iter_mut() {
        arms.sort();
        let jc = get(blocks, *join).unwrap();
        let first = jc.values().flat_map(|w| w.values().map(|(i, _)| spans[*i].0)).min().unwrap();
        if arms.len() != 2 {
            return Ok(None);
        }
        let jmin = *jc.keys().min().unwrap() as i128;
        if arms.iter().any(|a| *get(blocks, *a).unwrap().keys().max().unwrap() as i128 != jmin - 1) {
            return Ok(None);
        }
        let between = strip(&clean[bl.closes(arms[0])? + 1..arms[1]]);
        if between != &cs("else")[..] || !strip(&clean[bl.closes(arms[1])? + 1..first]).is_empty() {
            return Ok(None);
        }
    }
    Ok(Some(joins))
}

fn covered(clean: &[char], spans: &[(usize, usize)], bl: &Blocks, blocks: &BlockMap, f: &Facts) -> R<bool> {
    let lp = bl.owner_of(spans[f.advance_at].0);
    let mut groups: BTreeMap<(usize, usize), Vec<usize>> = BTreeMap::new();
    for (block, commands) in blocks {
        groups.entry((*commands.keys().min().unwrap(), *commands.keys().max().unwrap())).or_default().push(*block);
    }
    let mut expect = 0usize;
    for ((first, last), group) in groups.iter_mut() {
        if *first != expect {
            return Ok(false);
        }
        group.sort();
        if group.len() == 2 {
            if strip(&clean[bl.closes(group[0])? + 1..group[1]]) != &cs("else")[..] {
                return Ok(false);
            }
        } else if group.len() != 1 || group[0] != lp {
            return Ok(false);
        }
        expect = *last + 1;
    }
    Ok(expect as i128 == f.count)
}

fn simple(arg: &[char]) -> Text {
    let r = rx(&[&cs(r"(?:\((.+) - 1\) \+ 1)\Z")], 0);
    if let Some(m) = r.match_at(arg, 0) {
        let inner = grp(arg, &m, 1).unwrap();
        if inner.iter().filter(|&&c| c == '(').count() == inner.iter().filter(|&&c| c == ')').count() {
            return inner.to_vec();
        }
    }
    arg.to_vec()
}

fn replace_all_lit(t: &[char], r: &Regex, f: impl Fn(&[Option<usize>]) -> Text) -> Text {
    let (mut out, mut last) = (vec![], 0);
    for m in r.find_all(t) {
        out.extend_from_slice(&t[last..m[0].unwrap()]);
        out.extend(f(&m));
        last = m[1].unwrap();
    }
    out.extend_from_slice(&t[last..]);
    out
}

fn tidy(source: &[char], name: &[char], gone: &BTreeSet<Text>) -> R<Option<Text>> {
    let mut source = source.to_vec();
    let ident = re(IDENT);
    for _ in 0..60 {
        let Some(part) = view(&source, name) else { return Ok(None) };
        let clean = &part.clean;
        let spans = statements(clean, part.opening + 1, part.end - 1);
        let body = slice(clean, part.opening + 1, part.end - 1);
        let mut count: BTreeMap<Text, usize> = BTreeMap::new();
        for m in ident.find_all(body) {
            let n = body[m[0].unwrap()..m[1].unwrap()].to_vec();
            if !count.contains_key(&n) {
                let c = re(&format!(r"(?<![\w.>]){}\b", esc(&n))).find_all(body).len();
                count.insert(n, c);
            }
        }
        let (mut writes, mut declared): (BTreeMap<Text, usize>, BTreeMap<Text, usize>) = (BTreeMap::new(), BTreeMap::new());
        for &(a, b) in &spans {
            if let Some(n) = decl(&clean[a..b]) {
                *declared.entry(n).or_default() += 1;
            } else if let Some((n, _)) = plain(&clean[a..b]) {
                *writes.entry(n).or_default() += 1;
            }
        }
        let mut dead = None;
        for &(a, b) in &spans {
            let t = &clean[a..b];
            if let Some((n, v)) = plain(t) {
                if decl(t).is_none() && pure(&v) && n != cs(LOCAL) {
                    let c = *count.get(&n).ok_or(())?;
                    if c == *writes.get(&n).ok_or(())? + declared.get(&n).copied().unwrap_or(0) {
                        dead = Some((a, b));
                        break;
                    }
                }
            }
            if let Some(n) = decl(t) {
                if count.get(&n).copied().unwrap_or(0) == 1 {
                    dead = Some((a, b));
                    break;
                }
            }
        }
        let Some((a, b)) = dead else { break };
        let (wa, wb) = whole_line(&source, a, b);
        source = edit(&source, &[(wa, wb, vec![])]);
    }
    let Some(part) = view(&source, name) else { return Ok(None) };
    let body = slice(&part.clean, part.opening + 1, part.end - 1);
    for n in gone {
        if re(&format!(r"(?<![\w.>]){}\b", esc(n))).search(body, 0).is_some() {
            return Ok(None);
        }
    }
    Ok(Some(source))
}

/// `variants(source, name, header='')`: `[(family, new_source)]`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> R<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let clean = &part.clean;
    let (start, end) = (part.opening + 1, part.end - 1);
    if re(r"\b(?:for|while)\s*\([^)]*;|\bvolatile\b|\basm\b|\bgoto\b").search(slice(clean, part.opening, part.end), 0).is_some() {
        return Ok(vec![]);
    }
    let spans = statements(clean, start, end);
    let text: Vec<Text> = spans.iter().map(|&(a, b)| clean[a..b].to_vec()).collect();
    let bl = blocks_of(clean, start, end);
    let Some(f) = facts(clean, part.opening, name, &text)? else { return Ok(vec![]) };
    let mut blocks: BlockMap = vec![];
    for (index, command, word, value) in &f.placed {
        let key = bl.owner_of(spans[*index].0);
        let pos = match blocks.iter().position(|b| b.0 == key) {
            Some(p) => p,
            None => {
                blocks.push((key, Commands::new()));
                blocks.len() - 1
            }
        };
        blocks[pos].1.entry(*command as usize).or_default().insert(*word as usize, (*index, value.clone()));
    }
    for (_, commands) in &blocks {
        let ordered: Vec<usize> = commands.keys().copied().collect();
        let (lo, hi) = (ordered[0], *ordered.last().unwrap());
        if ordered != (lo..=hi).collect::<Vec<_>>() || commands.values().any(|w| w.keys().copied().collect::<Vec<_>>() != vec![0, 1]) {
            return Ok(vec![]);
        }
    }
    let Some(joins) = joins_of(clean, &spans, &bl, &blocks)? else { return Ok(vec![]) };
    if !covered(clean, &spans, &bl, &blocks, &f)? {
        return Ok(vec![]);
    }
    emit(source, name, header, &part, &spans, &text, &bl, &blocks, &joins, &f)
}

#[allow(clippy::too_many_arguments)]
fn emit(
    source: &[char],
    name: &[char],
    header: &[char],
    part: &super::integer_repair_support::View,
    spans: &[(usize, usize)],
    text: &[Text],
    bl: &Blocks,
    blocks: &BlockMap,
    joins: &[(usize, Vec<usize>)],
    f: &Facts,
) -> R<Vec<(String, Text)>> {
    let clean = &part.clean;
    let (start, end) = (part.opening + 1, part.end - 1);
    let masked = masked_for(slice(clean, start, end));
    let (pointer, names) = (&f.pointer, &f.names);
    let floats: BTreeSet<Text> = re(&format!(r"\b(?:f32|f64|float|double)\s+({IDENT})\s*[;,)]"))
        .find_all(&clean[..end])
        .iter()
        .map(|m| grp(clean, m, 1).unwrap().to_vec())
        .collect();
    let arm_of = |b: usize| joins.iter().find(|j| j.1.contains(&b)).map(|j| j.0);
    let mut assigns: BTreeMap<Text, Vec<(usize, Text)>> = BTreeMap::new();
    for (i, t) in text.iter().enumerate() {
        if let Some((n, v)) = plain(t) {
            if decl(t).is_none() {
                assigns.entry(n).or_default().push((i, strip(&v).to_vec()));
            }
        }
    }
    let idents = re(IDENT);
    let definition = |ident: &[char], block: usize, position: usize| -> Option<Text> {
        if names.contains(ident) {
            return None;
        }
        let all = assigns.get(ident).cloned().unwrap_or_default();
        let here: Vec<(usize, Text)> = all.iter().filter(|(i, _)| bl.owner_of(spans[*i].0) == block && spans[*i].1 <= position).cloned().collect();
        let seen: Vec<(usize, Text)> = if !here.is_empty() { here.clone() } else { all.iter().filter(|(i, _)| spans[*i].1 <= position).cloned().collect() };
        if seen.len() != 1 || (here.is_empty() && all.len() != 1) || !pure(&seen[0].1) {
            return None;
        }
        let (i, value) = seen[0].clone();
        let others: BTreeSet<Text> = idents.find_all(&value).iter().map(|m| value[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
        for other in others {
            if assigns.get(&other).is_some_and(|l| l.iter().any(|(j, _)| spans[i].1 <= spans[*j].0 && spans[*j].0 < position)) {
                return None;
            }
        }
        Some(value)
    };
    let words_of = |commands: &Commands, block: usize, position: usize| -> Vec<(Text, Text)> {
        let mut out = vec![];
        for words in commands.values() {
            let mut row: Vec<Text> = vec![];
            for word in 0..2usize {
                let mut value = words[&word].1.clone();
                for fl in &floats {
                    let r = re(&format!(r"{INTEGER_CAST}(?<![\w.>]){}\b", esc(fl)));
                    let repl = cs(&format!("{MARK}({})", sx(fl)));
                    value = replace_all_lit(&value, &r, |_| repl.clone());
                }
                for _ in 0..8 {
                    let mut parts = ors(&value);
                    let mut changed = false;
                    for part in parts.iter_mut() {
                        let id = cstrip(part);
                        if re(&format!(r"(?:{IDENT})\Z")).match_at(&id, 0).is_some() {
                            if let Some(inner) = definition(&id, block, position) {
                                let mut p = vec!['('];
                                p.extend(inner);
                                p.push(')');
                                *part = p;
                                changed = true;
                            }
                        }
                    }
                    value = parts.join(&[' ', '|', ' '][..]);
                    if !changed {
                        break;
                    }
                }
                row.push(value);
            }
            out.push((row[0].clone(), row[1].clone()));
        }
        out
    };

    let local = [LOCAL, "gdl", "dl", "_gfx"].iter().find(|n| re(&format!(r"\b{n}\b")).search(clean, 0).is_none()).ok_or(())?;
    let local: Text = cs(local);
    let mut edits: Vec<((usize, usize), Option<usize>, Text)> = vec![];
    let mut used: BTreeSet<&'static str> = BTreeSet::new();
    let mut delete: BTreeSet<usize> = BTreeSet::new();
    let join_keys: Vec<usize> = joins.iter().map(|j| j.0).collect();
    let f2i = re(&format!(r"{MARK}\((\w+)\)"));
    for (block, commands) in blocks {
        let member: Vec<usize> = {
            let mut m: Vec<usize> = commands.values().flat_map(|w| w.values().map(|(i, _)| *i)).collect();
            m.sort();
            m
        };
        delete.extend(member.iter().copied());
        if join_keys.contains(block) {
            continue;
        }
        let (sequence, site) = if let Some(j) = arm_of(*block) {
            let c = bl.closes(*block)?;
            let mut s = words_of(commands, *block, c);
            s.extend(words_of(get(blocks, j).unwrap(), *block, c));
            (s, Some(c))
        } else {
            (words_of(commands, *block, 1 << 30), None)
        };
        let cmds: Vec<Cmd> = macros(&sequence, &masked, false)?;
        let mut lines: Vec<Text> = vec![];
        for (m, args) in &cmds {
            used.insert(m);
            let args: Vec<Text> = args.iter().map(|a| replace_all_lit(a, &f2i, |mm| {
                let mut o = cs("(s32) ");
                o.extend_from_slice(&a[mm[2].unwrap()..mm[3].unwrap()]);
                o
            })).collect();
            let mut line = cs(m);
            line.push('(');
            let mut first = local.clone();
            first.extend(cs("++"));
            let mut all = vec![first];
            all.extend(args.iter().map(|a| simple(a)));
            line.extend(all.join(&[',', ' '][..]));
            line.extend(cs(");"));
            lines.push(line);
        }
        let first_line = clean[..spans[member[0]].0].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let indent: Text = clean[first_line..].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect();
        let mut sep = vec!['\n'];
        sep.extend_from_slice(&indent);
        let body: Text = lines.join(&sep[..]);
        match site {
            None => edits.push((spans[*member.last().unwrap()], Some(*member.last().unwrap()), body)),
            Some(site) => {
                let line = clean[..site].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
                if !strip(&clean[line..site]).is_empty() {
                    let mut b = vec![' '];
                    b.extend(body);
                    b.push(' ');
                    edits.push(((site, site), None, b));
                } else {
                    let mut b = indent.clone();
                    b.extend(body);
                    b.push('\n');
                    edits.push(((line, line), None, b));
                }
            }
        }
    }
    for (i, t) in text.iter().enumerate() {
        let hit = plain(t).filter(|(n, _)| names.contains(n) && i != f.read_at && i != f.write_at);
        if hit.is_some() {
            delete.insert(i);
        } else if decl(t).is_some_and(|n| names.contains(&n)) {
            delete.insert(i);
        }
    }
    let mut plan: Vec<(usize, usize, Text)> = vec![];
    for ((a, b), keep, body) in edits {
        if let Some(k) = keep {
            delete.remove(&k);
        }
        plan.push((a, b, body));
    }
    for i in &delete {
        let (a, b) = whole_line(source, spans[*i].0, spans[*i].1);
        plan.push((a, b, vec![]));
    }
    let mk = |parts: &[&[char]]| -> Text { parts.iter().flat_map(|p| p.iter().copied()).collect() };
    let (a, b) = spans[f.read_at];
    plan.push((a, b, mk(&[&local, &cs(" = (Gfx *) *"), pointer, &cs(";")])));
    let (a, b) = spans[f.write_at];
    plan.push((a, b, mk(&[&cs("*"), pointer, &cs(" = "), &local, &cs(";")])));
    let sig = re(&format!(r"\b{}\s*\(([^)]*)\)", esc(name)));
    let head = &clean[..part.opening + 1];
    let signature = sig.search(head, 0).ok_or(())?;
    let (ps, pe) = (signature[2].unwrap(), signature[3].unwrap());
    let ptext = &head[ps..pe];
    let Some(argument) = re(&format!(r"(?:\b\w+\s+)*\*\s*\b{}\b", esc(pointer))).search(ptext, 0) else { return Ok(vec![]) };
    plan.push((ps + argument[0].unwrap(), ps + argument[1].unwrap(), mk(&[&cs("Gfx **"), pointer])));
    plan.push((part.opening + 1, part.opening + 1, mk(&[&cs("\n    Gfx *"), &local, &cs(";")])));
    let begin = find(source, name).ok_or(())?.0;
    let used_sorted: Vec<&'static str> = used.iter().copied().collect();
    let hc: Text = mk(&[header, &clean[..part.opening]]);
    let mut pre = prelude(&used_sorted, header, &clean[..part.opening]);
    if re(r"\bwords\b").search(&hc, 0).is_none() && re(r"\bGfx\b").search(&hc, 0).is_some() {
        let from = cs("->words.");
        let (mut o, mut i) = (vec![], 0);
        while i < pre.len() {
            if pre[i..].starts_with(&from) {
                o.extend(cs("->"));
                i += from.len();
            } else {
                o.push(pre[i]);
                i += 1;
            }
        }
        pre = o;
    }
    plan.push((begin, begin, pre));
    let mut gone: BTreeSet<Text> = names.clone();
    gone.extend(f.alias.iter().cloned());
    let Some(out) = tidy(&edit(source, &plan), name, &gone)?.filter(|t| !t.is_empty()) else { return Ok(vec![]) };
    let both = invariants(&out, name);
    let mut result = vec![(FAMILY.to_string(), out)];
    if let Some(b) = both.first() {
        result.push((INVARIANT_FAMILY.to_string(), b.1.clone()));
    }
    Ok(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "gbi_loop_cursor.variants" => Some(variants(&text(a[0]), &text(a[1]), &text(a[2])).map_or("ni".into(), |v| list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))),
        _ => None,
    }
}
