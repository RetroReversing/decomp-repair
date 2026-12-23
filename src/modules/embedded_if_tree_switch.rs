//! embedded_if_tree_switch.py: an `if` tree over one variable inside a function, read back as the `switch` it came from.
//! `variants` answers `None` (`ni`) where Python raises: a tested constant `int(text, 0)` rejects (or beyond 2^100) and
//! trees nested deeper than 200 `if`s.
use super::csource::{blank, find, strip, sub_with};
use super::escape;
use super::if_tree_switch_repairs::{compare, number, reindent, test, walk, Fail, Item, R};
use super::pattern_repairs::{close, close_paren, finditer, group, re, rstrip, slice, span};
use super::wave3_m_util::fullmatch;
use super::cs;
use std::collections::BTreeSet;

type Text = Vec<char>;

const FAMILY: &str = "embedded_if_tree_switch";
const LIMIT: usize = 12;
const MAX_CASE_VALUES: i128 = 8;
const IDENT: &str = r"[A-Za-z_]\w*";

fn t(x: &str) -> Text {
    x.chars().collect()
}

fn s(x: &[char]) -> String {
    x.iter().collect()
}

fn ws(c: char) -> bool {
    c == ' ' || c == '\t' || c == '\n'
}

fn tail(clean: &[char], a: usize, end: usize) -> &[char] {
    slice(clean, a, end)
}

/// `_block(source, clean, start, end)`.
fn block(source: &[char], clean: &[char], start: usize, end: usize, depth: usize) -> R<Vec<Item>> {
    if depth > 200 {
        return Err(Fail::Ni);
    }
    let mut items = vec![];
    let mut i = start;
    while i < end {
        while i < end && ws(clean[i]) {
            i += 1;
        }
        if i >= end {
            break;
        }
        if re(r"if\s*\(").match_at(tail(clean, i, end), 0).is_some() {
            let (item, next) = if_item(source, clean, i, end, depth + 1)?;
            items.push(item);
            i = next;
            continue;
        }
        let pat = format!(r"(?:for|while|do|switch|goto|case|default)\b|{IDENT}\s*:(?!:)");
        if re(&pat).match_at(tail(clean, i, end), 0).is_some() || clean[i] == '{' {
            return Err(Fail::Bail);
        }
        let mut stop = i;
        let mut level = 0i64;
        while stop < end {
            let ch = clean[stop];
            level += (ch == '(' || ch == '[') as i64 - (ch == ')' || ch == ']') as i64;
            if ch == '{' || ch == '}' {
                return Err(Fail::Bail);
            }
            if ch == ';' && level == 0 {
                break;
            }
            stop += 1;
        }
        if stop >= end {
            return Err(Fail::Bail);
        }
        items.push(Item::Plain(strip(&source[i..stop + 1]).to_vec()));
        i = stop + 1;
    }
    Ok(items)
}

/// `_if(source, clean, i, end)`: the statement at `i` (an `else if` chain included) and the position after it.
pub fn if_item(source: &[char], clean: &[char], i: usize, end: usize, depth: usize) -> R<(Item, usize)> {
    if depth > 200 {
        return Err(Fail::Ni);
    }
    let head = re(r"if\s*\(").match_at(tail(clean, i, end), 0).unwrap();
    let cond_open = i + head[1].unwrap() - 1;
    let cond_close = close_paren(clean, cond_open).ok_or(Fail::Bail)?;
    let then_open = clean[cond_close.min(clean.len())..].iter().position(|&c| c == '{').map(|p| p + cond_close).ok_or(Fail::Bail)?;
    if !strip(&clean[cond_close..then_open]).is_empty() {
        return Err(Fail::Bail);
    }
    let then_close = close(clean, then_open, '{', '}').ok_or(Fail::Bail)?;
    let mut j = then_close;
    while j < end && ws(clean[j]) {
        j += 1;
    }
    let mut other = None;
    let mut after = then_close;
    if re(r"else\b").match_at(tail(clean, j, end), 0).is_some() {
        let mut k = j + 4;
        while k < end && ws(clean[k]) {
            k += 1;
        }
        if clean.get(k) == Some(&'{') {
            let else_close = close(clean, k, '{', '}').ok_or(Fail::Bail)?;
            other = Some(block(source, clean, k + 1, else_close - 1, depth + 1)?);
            after = else_close;
        } else if re(r"if\s*\(").match_at(tail(clean, k, end), 0).is_some() {
            let (nested, a) = if_item(source, clean, k, end, depth + 1)?;
            other = Some(vec![nested]);
            after = a;
        } else {
            return Err(Fail::Bail);
        }
    }
    let then = block(source, clean, then_open + 1, then_close - 1, depth + 1)?;
    Ok((Item::If { cond: clean[cond_open + 1..cond_close - 1].to_vec(), then, other, src: strip(&source[i..after]).to_vec() }, after))
}

fn constant(x: &[char]) -> R<i128> {
    number(x)
}

/// `_boundaries(items, var, found, tests)`. A leaf may assign the tested variable, as a state machine's arms do:
/// `changed` says one has on this path, and a condition that reads the variable after that is no test of the switch.
fn boundaries(items: &[Item], var: &[char], found: &mut BTreeSet<i128>, tests: &mut Vec<Text>, changed: &mut bool) -> R<()> {
    let name = s(&escape(var));
    let changes = re(&format!(r"\b{name}\b\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{name}\b|\b{name}\s*(?:\+\+|--)|(?<!&)&\s*{name}\b"));
    let reads = re(&format!(r"\b{name}\b"));
    for item in items {
        match item {
            Item::Plain(text) => *changed |= changes.search(text, 0).is_some(),
            Item::If { cond, then, other, .. } => {
                if changes.search(cond, 0).is_some() || (*changed && reads.search(cond, 0).is_some()) {
                    return Err(Fail::Bail);
                }
                if let Some((v, op, k)) = test(cond) {
                    if v == var {
                        tests.push(cond.clone());
                        let c = constant(&k)?;
                        match s(&op).as_str() {
                            "==" | "!=" => {
                                found.insert(c);
                                found.insert(c + 1);
                            }
                            "<" | ">=" => {
                                found.insert(c);
                            }
                            _ => {
                                found.insert(c + 1);
                            }
                        }
                    }
                }
                let mut without = *changed;
                boundaries(then, var, found, tests, changed)?;
                boundaries(other.as_deref().unwrap_or(&[]), var, found, tests, &mut without)?;
                *changed |= without;
            }
        }
    }
    Ok(())
}

/// `_uncast(items, narrow)`; m2c's `(u32) v` (the target's `sltiu` on an `s32`) is a test of `v` too.
fn uncast(items: &[Item], narrow: &BTreeSet<Text>) -> Vec<Item> {
    let rx = re(&format!(r"\s*\(\s*(?:s32|u32)\s*\)\s*({IDENT})\s*(?=[=!<>])"));
    let unsigned = re(r"\s*\(\s*u32\b");
    items
        .iter()
        .map(|item| match item {
            Item::Plain(_) => item.clone(),
            Item::If { cond, then, other, src } => {
                let condition = match rx.match_at(cond, 0) {
                    Some(m) if narrow.contains(group(cond, &m, 1)) || unsigned.match_at(cond, 0).is_some() => cond[span(&m, 1).0..].to_vec(),
                    _ => cond.clone(),
                };
                Item::If { cond: condition, then: uncast(then, narrow), other: other.as_ref().map(|o| uncast(o, narrow)), src: src.clone() }
            }
        })
        .collect()
}

/// `walk` for a tree `boundaries` accepted: a leaf's own `if` may assign the variable, nothing tests it afterwards.
fn leaves(items: &[Item], value: i128, var: &[char], out: &mut Vec<Text>) -> R<bool> {
    for item in items {
        match item {
            Item::If { cond, src, .. } if test(cond).is_none_or(|t| t.0 != var) => {
                if re(r"\breturn\b").search(src, 0).is_some() {
                    return Err(Fail::Bail);
                }
                out.push(src.clone());
            }
            Item::If { cond, then, other, .. } => {
                let (_, op, k) = test(cond).ok_or(Fail::Bail)?;
                let branch: &[Item] = if compare(&op, value, number(&k)?) { then } else { other.as_deref().unwrap_or(&[]) };
                if leaves(branch, value, var, out)? {
                    return Ok(true);
                }
            }
            plain => {
                if walk(std::slice::from_ref(plain), value, var, out)? {
                    return Ok(true);
                }
            }
        }
    }
    Ok(false)
}

/// Which branches the tree takes for `value` (0 the `then`, 1 the `else`): sorted, the leaves are in the tree's own order.
fn turns(items: &[Item], value: i128, var: &[char], out: &mut Vec<u8>) -> R<()> {
    for item in items {
        let Item::If { cond, then, other, .. } = item else { continue };
        let Some((_, op, k)) = test(cond).filter(|t| t.0 == var) else { continue };
        let taken = compare(&op, value, number(&k)?);
        out.push(!taken as u8);
        turns(if taken { then } else { other.as_deref().unwrap_or(&[]) }, value, var, out)?;
    }
    Ok(())
}

type Interval = (i128, i128, Vec<Text>);

/// A tree read as a switch: where it ends, the variable, whether a test read it as `(u32)`, its cases ascending, the
/// same cases in the order of the tree's leaves, and the default.
struct Tree {
    end: usize,
    var: Text,
    unsigned: bool,
    ascending: Vec<Interval>,
    leaf_order: Vec<Interval>,
    default: Vec<Text>,
}

/// `_tree_switch(source, clean, start)`; outer `Err(Ni)` where Python raises.
fn tree_switch(source: &[char], clean: &[char], start: usize) -> R<Option<Tree>> {
    let (item, end) = match if_item(source, clean, start, clean.len(), 0) {
        Ok(x) => x,
        Err(Fail::Bail) => return Ok(None),
        Err(Fail::Ni) => return Err(Fail::Ni),
    };
    let narrow: BTreeSet<Text> = re(&format!(r"\b(?:u8|s8|u16|s16|s32)[ \t]+({IDENT})\b")).find_all(clean).iter().map(|m| group(clean, m, 1).to_vec()).collect();
    let item = uncast(&[item], &narrow).remove(0);
    let Item::If { cond, .. } = &item else { return Ok(None) };
    let Some((var, _, _)) = test(cond) else { return Ok(None) };
    let mut found = BTreeSet::new();
    let mut tests = vec![];
    let mut paths: Vec<Vec<Text>> = vec![];
    let mut starts: Vec<i128> = vec![];
    let mut assigned = false;
    match boundaries(std::slice::from_ref(&item), &var, &mut found, &mut tests, &mut assigned) {
        Ok(()) => {}
        Err(Fail::Bail) => return Ok(None),
        Err(Fail::Ni) => return Err(Fail::Ni),
    }
    if tests.len() < 2 {
        return Ok(None);
    }
    let Item::If { src, .. } = &item else { return Ok(None) };
    let unsigned = re(&format!(r"\(\s*u32\s*\)\s*{}\s*(?:[<>]|[!=]=)", s(&escape(&var)))).search(src, 0).is_some();
    let least = *found.iter().next().unwrap();
    if unsigned && least < 0 {
        return Ok(None);
    }
    // (below 0 an unsigned value is above every case)
    if !(unsigned && least == 0) {
        starts.push(least - 1);
    }
    starts.extend(found.iter().copied());
    for &value in &starts {
        let mut out = vec![];
        match leaves(std::slice::from_ref(&item), value, &var, &mut out) {
            Ok(true) => return Ok(None),
            Ok(false) => {}
            Err(Fail::Bail) => return Ok(None),
            Err(Fail::Ni) => return Err(Fail::Ni),
        }
        paths.push(out);
    }
    let default = paths.last().unwrap().clone();
    if starts[0] < least && paths[0] != default {
        return Ok(None);
    }
    let mut intervals = vec![];
    for (index, &value) in starts.iter().enumerate() {
        if paths[index] == default {
            continue;
        }
        let last = starts[index + 1] - 1;
        if last - value + 1 > MAX_CASE_VALUES {
            return Ok(None);
        }
        intervals.push((value, last, paths[index].clone()));
    }
    if intervals.is_empty() {
        return Ok(None);
    }
    let mut ranked = vec![];
    for interval in &intervals {
        let mut taken = vec![];
        turns(std::slice::from_ref(&item), interval.0, &var, &mut taken)?;
        ranked.push((taken, interval.clone()));
    }
    ranked.sort_by(|a, b| a.0.cmp(&b.0));
    // (only a state machine's tree is offered in its own order too: the others keep the children they were measured with)
    let leaf_order = if assigned || unsigned { ranked.into_iter().map(|(_, interval)| interval).collect() } else { vec![] };
    Ok(Some(Tree { end, var, unsigned, ascending: intervals, leaf_order, default }))
}

fn arm(statements: &[Text], inner: &[char]) -> Text {
    let mut out = vec![];
    let deeper: Text = inner.iter().copied().chain(t("    ")).collect();
    for st in statements {
        out.extend_from_slice(&deeper);
        out.extend(reindent(st, &deeper));
        out.push('\n');
    }
    out.extend_from_slice(inner);
    out.extend(t("    break;\n"));
    out
}

fn hex(value: i128) -> String {
    if value < 0 { format!("-0x{:x}", -value) } else { format!("0x{value:x}") }
}

/// `_unguarded(source, name)`.
fn unguarded(source: &[char], name: &[char]) -> R<Option<Text>> {
    let Some(sp) = find(source, name) else { return Ok(None) };
    let clean = blank(source);
    let Some(opening) = clean[sp.0..sp.1.min(clean.len())].iter().position(|&c| c == '{').map(|p| p + sp.0) else { return Ok(None) };
    let void = re(&format!(r"\bvoid[ \t\n]+{}\s*\(", s(&escape(name))));
    if void.search(&clean[sp.0..opening], 0).is_none() {
        return Ok(None);
    }
    let guard_re = re(&format!(r"\bif\s*\(\s*(?:\(s32\)\s*)?({IDENT})\s*!=\s*(-?(?:0[xX][0-9a-fA-F]+|\d+))[uUlL]*\s*\)\s*\{{\s*return\s*;\s*\}}"));
    let mut out = source.to_vec();
    let mut changed = false;
    for _ in 0..MAX_CASE_VALUES {
        let clean = blank(&out);
        let Some(f) = find(&out, name) else { return Ok(None) };
        let Some(opening) = clean[f.0.min(clean.len())..].iter().position(|&c| c == '{').map(|p| p + f.0) else { break };
        let end = close(&clean, opening, '{', '}');
        let guard = match end {
            Some(e) => guard_re.search(&clean[..e.min(clean.len())], opening),
            None => None,
        };
        let Some(guard) = guard else { break };
        let end = end.unwrap();
        let gs = guard[0].unwrap();
        let (mut depth, mut start) = (0i64, gs);
        while start > opening {
            start -= 1;
            if clean[start] == '}' {
                depth += 1;
            } else if clean[start] == '{' {
                if depth == 0 {
                    break;
                }
                depth -= 1;
            }
        }
        let stop = close(&clean, start, '{', '}');
        let prefix = slice(&clean, start + 1, gs);
        let prefix_ok = fullmatch(&[&cs(&format!(r"(?:\s*{IDENT}\s*=(?!=)[^;{{}}()]*;)*\s*"))], 0, prefix).is_some();
        let Some(stop) = stop else { return Ok(None) };
        if start <= opening || !prefix_ok {
            return Ok(None);
        }
        let Some(outer) = re(r"\bif\s*\(").search(&clean[opening..start], 0) else { return Ok(None) };
        let tree_end = match if_item(&out, &clean, opening + outer[0].unwrap(), end, 0) {
            Ok((_, e)) => Some(e),
            Err(Fail::Bail) => None,
            Err(Fail::Ni) => return Err(Fail::Ni),
        };
        if let Some(te) = tree_end {
            if !strip(slice(&clean, te, end.saturating_sub(1))).is_empty() {
                return Ok(None);
            }
        }
        let rest = slice(&out, guard[1].unwrap(), stop - 1);
        let mut next = out[..start + 1].to_vec();
        next.push(' ');
        next.extend(t("if ("));
        next.extend_from_slice(group(&clean, &guard, 1));
        next.extend(t(" == "));
        next.extend_from_slice(group(&clean, &guard, 2));
        next.extend(t(") {"));
        next.extend_from_slice(&out[start + 1..gs]);
        next.extend_from_slice(rstrip(rest));
        next.extend(t(" } "));
        next.extend_from_slice(&out[stop - 1..]);
        out = next;
        changed = true;
    }
    if !changed {
        return Ok(None);
    }
    let cast = re(&format!(r"(\bif\s*\(\s*)\(s32\)\s*(?={IDENT}\s*(?:==|!=|<=|>=|<|>))"));
    Ok(Some(sub_with(&cast, &out, |x, m| group(x, m, 1).to_vec())))
}

fn variants_inner(source: &[char], name: &[char]) -> R<Vec<(String, Text)>> {
    let Some(sp) = find(source, name) else { return Ok(vec![]) };
    let clean = blank(source);
    let Some(opening) = clean[sp.0..sp.1.min(clean.len())].iter().position(|&c| c == '{').map(|p| p + sp.0) else { return Ok(vec![]) };
    let Some(end) = close(&clean, opening, '{', '}') else { return Ok(vec![]) };
    let mut leaf_first: Vec<(String, Text)> = vec![];
    let mut forward: Vec<(String, Text)> = vec![];
    let mut backward: Vec<(String, Text)> = vec![];
    let mut covered = 0;
    let region = &clean[opening..end.min(clean.len())];
    for hit in finditer(&re(r"\bif\s*\("), region, 0, region.len()) {
        let start = opening + hit[0].unwrap();
        if start < covered {
            continue;
        }
        let before = rstrip(slice(&clean, opening + 1, start));
        match before.last() {
            Some(c) if ";{}".contains(*c) => {}
            _ => continue,
        }
        let Some(Tree { end: stop, var, unsigned, ascending, leaf_order, default }) = tree_switch(source, &clean, start)? else { continue };
        covered = stop;
        let ls = source[..start].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let indent: Text = source[ls..start].iter().copied().take_while(|&c| c == ' ' || c == '\t').collect();
        let inner: Text = indent.iter().copied().chain(t("    ")).collect();
        for (into, order) in [(0, leaf_order.iter().collect::<Vec<_>>()), (1, ascending.iter().collect()), (2, ascending.iter().rev().collect())] {
            if order.is_empty() {
                continue;
            }
            let mut groups: Vec<(Vec<Text>, Vec<(i128, i128)>)> = vec![];
            for (first, last, path) in order {
                match groups.iter_mut().find(|g| g.0 == *path) {
                    Some(g) => g.1.push((*first, *last)),
                    None => groups.push((path.clone(), vec![(*first, *last)])),
                }
            }
            let mut text = t(if unsigned { "switch ((u32) " } else { "switch (" });
            text.extend_from_slice(&var);
            text.extend(t(") {\n"));
            for (path, ranges) in &groups {
                for &(first, last) in ranges {
                    for value in first..=last {
                        text.extend_from_slice(&inner);
                        let label = if value.abs() > 9 { hex(value) } else { value.to_string() };
                        text.extend(t(&format!("case {label}:\n")));
                    }
                }
                text.extend(arm(path, &inner));
            }
            if !default.is_empty() {
                text.extend_from_slice(&inner);
                text.extend(t("default:\n"));
                text.extend(arm(&default, &inner));
            }
            text.extend_from_slice(&indent);
            text.push('}');
            let mut out = source[..start].to_vec();
            out.extend(text);
            out.extend_from_slice(&source[stop.min(source.len())..]);
            if leaf_first.iter().chain(&forward).chain(&backward).all(|(_, o)| *o != out) {
                [&mut leaf_first, &mut forward, &mut backward][into].push((FAMILY.to_string(), out));
            }
        }
        if leaf_first.len().max(forward.len()) >= LIMIT {
            break;
        }
    }
    let mut all = leaf_first;
    all.extend(forward);
    all.extend(backward);
    all.truncate(LIMIT);
    Ok(all)
}

fn variants_wrapped(source: &[char], name: &[char]) -> R<Vec<(String, Text)>> {
    let mut result = variants_inner(source, name)?;
    if result.is_empty() {
        if let Some(u) = unguarded(source, name)? {
            if !u.is_empty() {
                result = variants_inner(&u, name)?;
            }
        }
    }
    Ok(result)
}

/// `variants(source, name)`; `None` keeps the Python.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    variants_wrapped(source, name).ok()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s as fs, text, tuple};
    match name {
        "embedded_if_tree_switch.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            None => "ni".into(),
            Some(v) => list(&v, |(f, x)| tuple(&[fs(&t(f)), fs(x)])),
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn children(tree: &str) -> Vec<String> {
        let source = format!("void f(void) {{\n    if (g) {{\n{tree}    }}\n    h();\n}}\n");
        variants(&t(&source), &t("f")).unwrap().into_iter().map(|(_, x)| s(&x)).collect()
    }

    const STATES: &str = "        if (state != 0x11) {\n            if ((u32) state < 0x12U) {\n                if (state != 0xF) {\n                } else {\n                    state = 0x12U;\n                }\n            } else if (state != 0x12) {\n            } else {\n                start(10.0f);\n                state = 0x11U;\n            }\n        } else if (input() & 0xFF) {\n            send(0);\n            state = 0U;\n        }\n";

    #[test]
    fn a_state_machines_arms_assign_the_tested_variable() {
        let out = children(STATES);
        // the tree's own leaf order comes first, then ascending and descending
        let at = |c: &str, case: &str| c.find(case).unwrap();
        assert_eq!(out.len(), 3, "{out:?}");
        assert!(at(&out[0], "case 0xf:") < at(&out[0], "case 0x12:") && at(&out[0], "case 0x12:") < at(&out[0], "case 0x11:"), "{}", out[0]);
        assert!(out.iter().all(|c| c.contains("switch ((u32) state) {") && !c.contains("default:") && c.contains("    h();\n")), "{out:?}");
        assert!(at(&out[1], "case 0x11:") < at(&out[1], "case 0x12:") && at(&out[2], "case 0x12:") < at(&out[2], "case 0xf:"));
    }

    #[test]
    fn a_variable_tested_again_after_a_leaf_assigns_it_is_no_switch() {
        assert!(children(&STATES.replace("state = 0x12U;", "state = 0x12U;\n if (state == 0x12) { k(); }")).is_empty());
        // the same after the tree's inner arms join
        assert!(children("        if (v < 3) {\n            if (v == 1) {\n                v = 7;\n            }\n            if (v == 2) {\n                k();\n            }\n        }\n").is_empty());
        // (the tree inside the first test is still one)
        assert!(children(&STATES.replace("input() & 0xFF", "input(&state) & 0xFF")).iter().all(|c| !c.contains("case 0x11:")));
    }
}
