//! captured_control_repairs.py: bounded pointer, scheduling and terminal-guard shapes from verified captures.
//! `variants(source, name)` returns `[(family, new_source)]`; `None`: Python raises for this input (`ni`).
use super::integer_repair_support::{edit, locals_for, member_or_goto_before, refs, view, Decl, View, IDENT, INTEGER, NUMBER};
use super::loop_liveness::final_reuse;
use super::pattern_repairs::{close, finditer, group, re, re_m, rstrip, slice, span, Edit};
use super::wave3_m_util::strip;
use super::{cs, escape};

type Text = Vec<char>;
const LIMIT: usize = 16;

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn esc(t: &[char]) -> String {
    st(&escape(t))
}
fn fullmatch(pattern: &str, text: &[char]) -> Option<Vec<Option<usize>>> {
    re(&format!(r"(?:{pattern})\Z")).match_at(text, 0)
}
/// `x.rstrip()[-1:] in {...}`: the last character after stripping, `None` when empty.
fn last_after_strip(t: &[char]) -> Option<char> {
    rstrip(t).last().copied()
}

/// What the dict `integer_locals` stores per name: the declaration's span (`Local`, or a `locals_for` match).
#[derive(Clone)]
struct Local {
    name: Text,
    start: usize,
    end: usize,
}

/// `refs(part, decl)` for a local whose name is given (a `Local` from a comma declaration is not a `DECL` match).
fn refs_named(part: &View, l: &Local) -> Vec<(usize, usize)> {
    let clean = &part.clean;
    let label = re(r"\s*:(?!:)");
    let word = re(&format!(r"\b{}\b", esc(&l.name)));
    word.find_all(clean)
        .into_iter()
        .map(|m| (m[0].unwrap(), m[1].unwrap()))
        .filter(|&(s, e)| {
            part.opening < s && s < part.end && !(l.start <= s && s < l.end) && !member_or_goto_before(clean, s) && label.match_at(clean, e).is_none()
        })
        .collect()
}

/// `integer_locals(part)`: name -> declaration.
fn integer_locals(part: &View) -> Vec<Local> {
    let mut result: Vec<Local> = vec![];
    let mut put = |l: Local| match result.iter_mut().find(|x| x.name == l.name) {
        Some(e) => *e = l,
        None => result.push(l),
    };
    for d in locals_for(part) {
        put(Local { name: d.name(part).to_vec(), start: d.start, end: d.end });
    }
    let comma = re(&format!(r"\b({INTEGER})\s+({IDENT}(?:\s*,\s*{IDENT})+)\s*;"));
    for decl in comma.find_all(&part.clean) {
        let (ds, de) = (decl[0].unwrap(), decl[1].unwrap());
        if !(part.opening < ds && ds < part.end) {
            continue;
        }
        let names = group(&part.clean, &decl, 2);
        for v in re(IDENT).find_all(names) {
            let variable = names[v[0].unwrap()..v[1].unwrap()].to_vec();
            if re(&format!(r"(?&)\s*{}\b", st(&variable))).search(part.body(), 0).is_none() {
                put(Local { name: variable, start: ds, end: de });
            }
        }
    }
    // A later shadow, including a pointer shadow, prevents using this declaration as evidence.
    let mut counts: Vec<usize> = vec![0; result.len()];
    let shadow = re(&format!(r"\b(?:{INTEGER}|void|float|double)\s+([^;{{}}()]+);"));
    let item = re(&format!(r"\s*\**\s*({IDENT})\b"));
    for g in shadow.find_all(part.body()) {
        let list = group(part.body(), &g, 1);
        for piece in list.split(|&c| c == ',') {
            if let Some(h) = item.match_at(piece, 0) {
                let n = group(piece, &h, 1);
                if let Some(i) = result.iter().position(|x| x.name == n) {
                    counts[i] += 1;
                }
            }
        }
    }
    result.into_iter().zip(counts).filter(|(_, c)| *c == 1).map(|(l, _)| l).collect()
}

fn lookup<'a>(v: &'a [Local], name: &[char]) -> Option<&'a Local> {
    v.iter().find(|l| l.name == name)
}

pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if re(r"\b(?:volatile|asm|__asm__|goto)\b").search(part.body(), 0).is_some() {
        return Some(vec![]);
    }
    let clean = &part.clean;
    let mut result: Vec<(String, Text)> = vec![];
    let mut add = |family: &str, edits: Vec<Edit>| {
        let text = edit(source, &edits);
        let item = (family.to_string(), text);
        if item.1 != source && !result.contains(&item) && result.len() < LIMIT {
            result.push(item);
        }
    };
    let integers = integer_locals(&part);
    // Swap independent scalar initializations.
    let scalar = format!(r"(?:-?\s*{NUMBER}|{IDENT})");
    let pair = re(&format!(r"\b({IDENT})\s*=\s*({scalar})\s*;(\s*)({IDENT})\s*=\s*({scalar})\s*;"));
    for hit in finditer(&pair, clean, part.opening + 1, part.end) {
        let (a, x, b, y) = (group(clean, &hit, 1), group(clean, &hit, 2), group(clean, &hit, 4), group(clean, &hit, 5));
        let hs = hit[0].unwrap();
        let (la, lb) = (lookup(&integers, a), lookup(&integers, b));
        if a == b || la.is_none() || lb.is_none() || [la.unwrap(), lb.unwrap()].iter().any(|l| l.end > hs) {
            continue;
        }
        if !matches!(last_after_strip(slice(clean, part.opening + 1, hs)), Some(';' | '{' | '}')) {
            continue;
        }
        if re(&format!(r"\b{}\b", st(a))).search(y, 0).is_some() || re(&format!(r"\b{}\b", st(b))).search(x, 0).is_some() {
            continue;
        }
        let number = format!(r"-?\s*{NUMBER}");
        if [x, y].iter().any(|v| fullmatch(&number, v).is_none() && lookup(&integers, strip(v)).is_none()) {
            continue;
        }
        let split = hs + clean[hs..].iter().position(|&c| c == ';').unwrap() + 1;
        let second = span(&hit, 4).0;
        let mut rep: Text = source[second..hit[1].unwrap()].to_vec();
        rep.extend_from_slice(&source[split..second]);
        rep.extend_from_slice(&source[hs..split]);
        add("independent_assignment_order", vec![(hs, hit[1].unwrap(), rep)]);
    }
    // A pointer chase may advance its existing cursor for the first load.
    let mut pointers: Vec<(Text, Decl)> = vec![];
    let pointer = re(&format!(r"\b((?:void|[su](?:8|16|32)|char|short|int)\s*\*+)\s*({IDENT})\s*;"));
    for m in finditer(&pointer, clean, part.opening + 1, part.end) {
        let d = Decl { start: m[0].unwrap(), end: m[1].unwrap(), type_span: span(&m, 1), name_span: span(&m, 2) };
        let n = d.name(&part).to_vec();
        match pointers.iter_mut().find(|(k, _)| *k == n) {
            Some(e) => e.1 = d,
            None => pointers.push((n, d)),
        }
    }
    for (chain, decl) in &pointers {
        for (cursor, other) in &pointers {
            if chain == cursor || re(&format!(r"(?&)\s*(?:{}|{})\b", st(chain), st(cursor))).search(part.body(), 0).is_some() {
                continue;
            }
            if [chain, cursor].iter().any(|n| re(&format!(r"\b(?:{INTEGER}|void)\s*\*+\s*{}\b", st(n))).find_all(part.body()).len() != 1) {
                continue;
            }
            let (c, k) = (st(chain), st(cursor));
            let chase = re(&format!(
                r"\b{c}\s*=\s*\*\(\s*[^();]+\*\s*\)\s*\(\(\s*(?:char|u8)\s*\*\s*\)\s*{k}\s*\+\s*{NUMBER}\s*\)\s*;\s*{c}\s*=\s*\*\(\s*[^();]+\*\s*\)\s*{c}\s*;"
            ));
            for hit in finditer(&chase, clean, decl.end.max(other.end), part.end) {
                let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
                if !matches!(last_after_strip(slice(clean, part.opening + 1, hs)), Some(';' | '{' | '}')) {
                    continue;
                }
                let uses = refs(&part, other);
                if uses.iter().any(|&(s, _)| s >= he) {
                    continue;
                }
                let Some(&(last_start, _)) = uses.last() else { continue };
                if !final_reuse(&part, other, cursor, false, last_start) {
                    continue;
                }
                let mut text: Text = source[hs..he].to_vec();
                if text.starts_with(chain) && text.get(chain.len()).map_or(true, |&ch| !(ch.is_alphanumeric() || ch == '_')) {
                    let mut t = cursor.clone();
                    t.extend_from_slice(&text[chain.len()..]);
                    text = t;
                }
                if let Some(m) = re(r"(?<=\*)\([^()]+\*\s*\)").search(&text, 0) {
                    let mut t = text[..m[0].unwrap()].to_vec();
                    t.extend(format!("({} *)", st(other.type_(&part))).chars());
                    t.extend_from_slice(&text[m[1].unwrap()..]);
                    text = t;
                }
                let found = re(&format!(r"\b{c}\b")).find_all(&text);
                let Some(last) = found.last() else { return None };
                let mut t = text[..last[0].unwrap()].to_vec();
                t.extend_from_slice(cursor);
                t.extend_from_slice(&text[last[1].unwrap()..]);
                add("pointer_chase_reuse", vec![(hs, he, t)]);
            }
        }
    }
    // Terminal negative guards can become an early return.
    for guard in re(r"\bif\s*\(").find_all(part.body()) {
        let start = part.opening + 1 + guard[0].unwrap();
        let condition_start = part.opening + 1 + guard[1].unwrap();
        if !matches!(last_after_strip(slice(clean, part.opening + 1, start)), Some(';' | '{' | '}')) {
            continue;
        }
        let Some(condition_end) = close(clean, condition_start - 1, '(', ')') else { continue };
        let Some(opening) = re(r"\s*\{").match_at(slice(clean, condition_end, clean.len()), 0) else { continue };
        let block = condition_end + opening[1].unwrap() - 1;
        let Some(end) = close(clean, block, '{', '}') else { continue };
        let Some(tail) = re(&format!(r"\s*return\s+({IDENT}|{NUMBER})\s*;")).match_at(slice(clean, end, clean.len()), 0) else { continue };
        let tail_end = tail[1].unwrap();
        let after = strip(slice(clean, end + tail_end, part.end));
        let after_t: Text = after.iter().copied().skip_while(|&c| c == '}').collect();
        let after_t: Text = {
            let mut v = after_t;
            while v.last() == Some(&'}') {
                v.pop();
            }
            v
        };
        if !strip(&after_t).is_empty() {
            continue;
        }
        let mut condition: Text = strip(slice(clean, condition_start, condition_end - 1)).to_vec();
        let mut old_start = start;
        if let Some(boolean) = fullmatch(&format!(r"({IDENT})\s*!=\s*0"), &condition) {
            let variable = group(&condition, &boolean, 1).to_vec();
            if let Some(l) = lookup(&integers, &variable) {
                let head = &clean[..start];
                let copy = re(&format!(r"\b{}\s*=\s*\(\s*({IDENT})\s*==\s*0\s*\)\s*;\s*$", st(&variable))).search(head, 0);
                if let Some(copy) = copy {
                    if refs_named(&part, l).len() == 2 {
                        condition = cs(&format!("!{}", st(group(head, &copy, 1))));
                        old_start = copy[0].unwrap();
                    }
                }
            }
        }
        let Some(negative) = fullmatch(&format!(r"!\s*({IDENT})|({IDENT})\s*==\s*0"), &condition) else { continue };
        let arm = slice(clean, block + 1, end - 1);
        if re(r"\b(?:goto|case|default|for|while|do|break|continue)\b|(?<!:):(?!:)").search(arm, 0).is_some() {
            continue;
        }
        let value = group(slice(clean, end, clean.len()), &tail, 1).to_vec();
        let mut returned = value.clone();
        let scope = (part.opening..old_start).rev().find(|&i| clean[i] == '{').map_or(0, |i| i + 1);
        let init = re(&format!(r"\b{INTEGER}\s+({IDENT})\s*=\s*{}\s*;", esc(&value)));
        let region = slice(clean, scope, old_start);
        for initialized in init.find_all(region) {
            let local = group(region, &initialized, 1);
            if re(&format!(r"\b{}\s*=(?!=)", st(local))).find_all(part.body()).len() == 1 {
                returned = local.to_vec();
                break;
            }
        }
        let which = if negative[2].is_some() { group(&condition, &negative, 1) } else { group(&condition, &negative, 2) };
        let mut rep: Text = cs(&format!("if ({}) return {};", st(which), st(&returned)));
        rep.extend_from_slice(slice(source, block + 1, end - 1));
        rep.extend_from_slice(slice(source, end, end + tail_end));
        add("terminal_early_return", vec![(old_start, end + tail_end, rep)]);
    }
    // A validated random capture repeated a later member assignment before adjacent stores.
    let store = re(&format!(r"({IDENT}|\(\s*&\s*{IDENT}\s*\))->({IDENT})\s*(\|=|&=|=)\s*({IDENT}|{NUMBER})\s*;"));
    let stores = finditer(&store, clean, part.opening + 1, part.end);
    let head = slice(clean, 0, part.opening);
    let sig = re(&format!(r"\b{}\s*\(([^()]*)\)\s*$", esc(name))).search(head, 0);
    let mut parameters: Vec<Text> = vec![];
    if let Some(sig) = sig {
        let args = group(head, &sig, 1);
        for m in re(&format!(r"\b{INTEGER}\s+({IDENT})\b")).find_all(args) {
            parameters.push(group(args, &m, 1).to_vec());
        }
    }
    for (index, original) in stores.iter().enumerate() {
        let (os, oe) = (original[0].unwrap(), original[1].unwrap());
        if group(clean, original, 3) != ['='] {
            continue;
        }
        let value = group(clean, original, 4);
        if fullmatch(IDENT, value).is_some() && !parameters.iter().any(|p| p == value) && lookup(&integers, value).is_none() {
            continue;
        }
        if !matches!(last_after_strip(slice(clean, part.opening + 1, os)), None | Some(';' | '{' | '}')) {
            continue;
        }
        let (obase, ofield) = (group(clean, original, 1), group(clean, original, 2));
        for following in stores.iter().skip(index + 1).take(4) {
            let fe = following[1].unwrap();
            let gap = slice(clean, oe, fe);
            if obase != group(clean, following, 1) || ofield == group(clean, following, 2) {
                continue;
            }
            let mut rest: Text = vec![];
            let mut at = 0;
            for m in store.find_all(gap) {
                rest.extend_from_slice(&gap[at..m[0].unwrap()]);
                at = m[1].unwrap();
            }
            rest.extend_from_slice(&gap[at..]);
            if !strip(&rest).is_empty()
                || store.find_all(gap).iter().any(|s| group(gap, s, 1) != obase || group(gap, s, 2) == ofield)
            {
                continue;
            }
            let mut rep: Text = vec!['\n'];
            rep.extend_from_slice(&source[os..oe]);
            add("member_store_replay", vec![(fe, fe, rep)]);
        }
    }
    let _ = re_m;
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "captured_control_repairs.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}
