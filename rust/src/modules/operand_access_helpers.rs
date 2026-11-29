//! operand_access_helpers.py: a script-op handler's operand reads and its destination write as private inline helpers.
//! `variants(source, name)` answers `None` (keep the Python) where the Python raises: a `clean[...]` index past the text,
//! `.text` read from a statement that is not a simple one, `int(x, 0)` of a literal it rejects, `rindex` of a `)` that is not there.
use super::csource::find;
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{close, close_paren, slice};
use super::wave3_m_util::{int0, strip};
use super::{cs, escape, rx};
use crate::pyre::{Regex, DOTALL};
use crate::scan::py_isspace;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;
type R<T> = Result<T, ()>;
type Edits = Vec<(usize, usize, Text)>;

const FAMILY: &str = "operand_access_helpers";
const BUNDLE: &str = "operand_access_bundle";
const READ: &str = "read_operand";
const WRITE: &str = "write_operand";
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*";
const FF: &str = r"0[xX][fF][fF]";

fn pt(p: &str) -> String {
    p.replace("@I@", IDENT).replace("@N@", NUMBER).replace("@F@", FF)
}
fn rgf(p: &str, flags: u32) -> Regex {
    rx(&[&cs(&pt(p))], flags)
}
fn rg(p: &str) -> Regex {
    rgf(p, 0)
}
fn fmf(p: &str, flags: u32, t: &[char]) -> Option<Caps> {
    rx(&[&cs("(?:"), &cs(&pt(p)), &cs(r")\Z")], flags).match_at(t, 0)
}
fn fm(p: &str, t: &[char]) -> Option<Caps> {
    fmf(p, 0, t)
}
fn fm_s(p: &str, t: &[char]) -> Option<Caps> {
    fmf(p, DOTALL, t)
}
fn has(t: &[char], p: &str) -> bool {
    rg(p).search(t, 0).is_some()
}
fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}
fn txt(t: &[char]) -> String {
    t.iter().collect()
}
fn gr<'a>(t: &'a [char], c: &[Option<usize>], k: usize) -> &'a [char] {
    &t[c[2 * k].unwrap()..c[2 * k + 1].unwrap()]
}
fn gro<'a>(t: &'a [char], c: &[Option<usize>], k: usize) -> Option<&'a [char]> {
    match (c.get(2 * k).copied().flatten(), c.get(2 * k + 1).copied().flatten()) {
        (Some(a), Some(b)) => Some(&t[a..b]),
        _ => None,
    }
}
fn sl(t: &[char], a: usize, b: usize) -> &[char] {
    slice(t, a, b)
}
fn contains(t: &[char], needle: &str) -> bool {
    let n = cs(needle);
    t.windows(n.len()).any(|w| w == &n[..])
}
fn startswith(t: &[char], p: &str) -> bool {
    t.len() >= p.chars().count() && t.iter().copied().zip(p.chars()).all(|(a, b)| a == b)
}
fn re_sub(p: &str, repl: &str, t: &[char]) -> Text {
    super::wave3_m_util::sub(&rg(p), &cs(repl), t, 0)
}
fn find_ident(t: &[char]) -> Vec<Text> {
    rg("@I@").find_all(t).iter().map(|m| t[m[0].unwrap()..m[1].unwrap()].to_vec()).collect()
}
fn int_lit(t: &[char]) -> R<i128> {
    let mut e = t.len();
    while e > 0 && "uUlL".contains(t[e - 1]) {
        e -= 1;
    }
    match int0(&t[..e]) {
        Ok(Some(v)) if v < (1u128 << 100) => Ok(v as i128),
        _ => Err(()),
    }
}
fn integer_of(t: &[char]) -> R<i128> {
    int_lit(t)
}

// ---------------------------------------------------------------------------------------------------------------- nodes

#[derive(Clone, Copy, PartialEq, Debug)]
enum K {
    Simple,
    Block,
    If,
    Opaque,
}

#[derive(Clone, Debug)]
struct Node {
    kind: K,
    start: usize,
    end: usize,
    text: Text,
    items: Vec<Node>,
    cond: Text,
    then: Option<Box<Node>>,
    els: Option<Box<Node>>,
}

impl Node {
    fn new(kind: K, start: usize, end: usize) -> Node {
        Node { kind, start, end, text: vec![], items: vec![], cond: vec![], then: None, els: None }
    }
}

fn skip(clean: &[char], mut i: usize) -> usize {
    while i < clean.len() && py_isspace(clean[i]) {
        i += 1;
    }
    i
}

fn simple_end(clean: &[char], mut i: usize, end: usize) -> Option<usize> {
    let mut depth = 0i64;
    while i < end {
        let ch = clean[i];
        depth += "([{".contains(ch) as i64;
        depth -= ")]}".contains(ch) as i64;
        if ch == ';' && depth <= 0 {
            return Some(i + 1);
        }
        i += 1;
    }
    None
}

/// `_statement(clean, i, end)`: `Err` is a Python exception, `Ok(None)` the plain `None`.
fn statement(clean: &[char], i: usize, end: usize) -> R<Option<(Node, usize)>> {
    let i = skip(clean, i);
    if i >= end {
        return Ok(None);
    }
    if clean[i] == '{' {
        let Some(stop) = close(clean, i, '{', '}') else { return Ok(None) };
        if stop > end {
            return Ok(None);
        }
        let Some(items) = list(clean, i + 1, stop - 1)? else { return Ok(None) };
        let mut node = Node::new(K::Block, i, stop);
        node.items = items;
        return Ok(Some((node, stop)));
    }
    let word_r = rg(r"(if|switch|while|for)\b\s*\(");
    if let Some(word) = word_r.match_at(&clean[i..end], 0) {
        let paren = i + word[1].unwrap() - 1;
        let stop = close_paren(clean, paren);
        let w = txt(gr(&clean[i..end], &word, 1));
        if w != "if" {
            if let Some(s) = stop {
                let at = skip(clean, s);
                if at >= clean.len() {
                    return Err(());
                }
                if clean[at] == '{' {
                    let after = close(clean, at, '{', '}');
                    return Ok(after.map(|a| (Node::new(K::Opaque, i, a), a)));
                }
            }
        }
        let body = match stop {
            Some(s) => statement(clean, s, end)?,
            None => None,
        };
        let Some((child, after)) = body else { return Ok(None) };
        let stop = stop.unwrap();
        if w != "if" {
            return Ok(Some((Node::new(K::Opaque, i, after), after)));
        }
        let mut other = None;
        let mut ahead = after;
        let probe = skip(clean, after);
        if rg(r"else\b").match_at(&clean[probe.min(end)..end], 0).is_some() {
            let Some((chained, a2)) = statement(clean, probe + 4, end)? else { return Ok(None) };
            other = Some(Box::new(chained));
            ahead = a2;
        }
        let mut node = Node::new(K::If, i, ahead);
        node.cond = strip(&clean[paren + 1..stop - 1]).to_vec();
        node.then = Some(Box::new(child));
        node.els = other;
        return Ok(Some((node, ahead)));
    }
    if rg(r"do\b").match_at(&clean[i..end], 0).is_some() {
        let Some((_, bafter)) = statement(clean, i + 2, end)? else { return Ok(None) };
        let tail = rg(r"\s*while\s*\(").match_at(&clean[..end.min(clean.len())], bafter);
        let stop = tail.and_then(|t| close_paren(clean, t[1].unwrap() - 1));
        let after = stop.and_then(|s| simple_end(clean, s, end));
        return Ok(after.map(|a| (Node::new(K::Opaque, i, a), a)));
    }
    match simple_end(clean, i, end) {
        Some(stop) => {
            let mut node = Node::new(K::Simple, i, stop);
            node.text = clean[i..stop].to_vec();
            Ok(Some((node, stop)))
        }
        None => Ok(None),
    }
}

fn list(clean: &[char], mut i: usize, end: usize) -> R<Option<Vec<Node>>> {
    let mut items = vec![];
    loop {
        i = skip(clean, i);
        if i >= end {
            return Ok(Some(items));
        }
        let Some((node, next)) = statement(clean, i, end)? else { return Ok(None) };
        items.push(node);
        i = next;
    }
}

fn flat(node: Option<&Node>) -> Vec<&Node> {
    match node {
        None => vec![],
        Some(n) if n.kind == K::Block => n.items.iter().flat_map(|c| flat(Some(c))).collect(),
        Some(n) => vec![n],
    }
}

fn assign(node: &Node) -> Option<(Text, Text)> {
    if node.kind != K::Simple {
        return None;
    }
    let m = fm_s(r"\s*(@I@)\s*=\s*([^=].*?)\s*;", &node.text)?;
    Some((gr(&node.text, &m, 1).to_vec(), gr(&node.text, &m, 2).to_vec()))
}

fn norm(text: &[char]) -> Text {
    let t = re_sub(r"\(\s*(?:s32|u32|int|unsigned\s+int)\s*\)", "", text);
    re_sub(r"[\s()]", "", &t)
}

fn words(text: &[char], mapping: &[(Text, Text)]) -> Text {
    super::csource::sub_with(&rg(r"\b@I@\b"), text, |t, m| {
        let w = &t[m[0].unwrap()..m[1].unwrap()];
        match mapping.iter().find(|(k, _)| k == w) {
            Some((_, v)) => v.clone(),
            None => w.to_vec(),
        }
    })
}

fn unwrap(text: &[char]) -> Text {
    let mut t = strip(text).to_vec();
    while t.first() == Some(&'(') && close_paren(&t, 0) == Some(t.len()) {
        t = strip(&t[1..t.len() - 1]).to_vec();
    }
    t
}

fn strip_cast(text: &[char]) -> Text {
    let s = strip(text);
    if let Some(found) = fm_s(r"\(\s*(?:s32|u32|int|unsigned\s+int)\s*\)\s*(\(.*\))", s) {
        let g1 = gr(s, &found, 1);
        if close_paren(g1, 0) == Some(g1.len()) {
            return unwrap(g1);
        }
    }
    unwrap(text)
}

/// `_limit(cond, index)`: (limit as a C number, limit as an integer).
fn limit(cond: &[char], index: &[char]) -> R<Option<(Text, i128)>> {
    let text = re_sub(r"[\s()]", "", cond);
    let Some(found) = fm(&format!(r"{}(?:\+1-1)?(<=?)(@N@)(-1)?", esc(index)), &text) else { return Ok(None) };
    let (op, num) = (gr(&text, &found, 1), gr(&text, &found, 2));
    let minus = gro(&text, &found, 3).is_some();
    let value = int_lit(num)? - minus as i128 + (op == &cs("<=")[..]) as i128;
    let shown = if op == &cs("<")[..] && !minus {
        num.to_vec()
    } else if value < 0 {
        cs(&format!("0x-{:X}U", -value))
    } else {
        cs(&format!("0x{:X}U", value))
    };
    Ok(Some((shown, value)))
}

fn put(map: &mut Vec<(Text, Text)>, k: Text, v: Text) {
    match map.iter_mut().find(|(key, _)| *key == k) {
        Some(e) => e.1 = v,
        None => map.push((k, v)),
    }
}

/// `_prelude(items, at, wanted)`: ({name: expanded expression}, {name: node}) of the plain assignments before `items[at]`.
fn prelude(items: &[Node], at: usize) -> (Vec<(Text, Text)>, Vec<(Text, Node)>) {
    let mut defs: Vec<(Text, Text)> = vec![];
    let mut nodes: Vec<(Text, Node)> = vec![];
    let mut run: Vec<&Node> = vec![];
    let mut index = at as isize - 1;
    while index >= 0 && assign(&items[index as usize]).is_some() {
        run.push(&items[index as usize]);
        index -= 1;
    }
    for node in run.iter().rev() {
        let (name, rhs) = assign(node).unwrap();
        let mapping: Vec<(Text, Text)> = defs.iter().map(|(k, v)| (k.clone(), wrap(v))).collect();
        put(&mut defs, name.clone(), words(&rhs, &mapping));
        match nodes.iter_mut().find(|(k, _)| *k == name) {
            Some(e) => e.1 = (*node).clone(),
            None => nodes.push((name, (*node).clone())),
        }
    }
    (defs, nodes)
}

fn wrap(v: &[char]) -> Text {
    let mut o = vec!['('];
    o.extend_from_slice(v);
    o.push(')');
    o
}

fn dead_after(clean: &[char], name: &[char], position: usize, end: usize) -> bool {
    let r = rg(&format!(r"\b{}\b", esc(name)));
    match r.search(&clean[..end.min(clean.len())], position) {
        None => true,
        Some(hit) => rg(r"\s*=(?!=)").match_at(sl(clean, hit[1].unwrap(), hit[1].unwrap() + 4), 0).is_some(),
    }
}

struct Site {
    node: Node,
    result: Text,
    callee: Text,
    pointer: Text,
    mask: Text,
    limit: Text,
    loads: Vec<Text>,
    select: Text,
    index: Text,
    dead: Vec<Node>,
    key: Vec<Text>,
}

fn read_site(clean: &[char], items: &[Node], at: usize, end: usize) -> R<Option<Site>> {
    let node = &items[at];
    if node.kind != K::If || node.els.is_none() {
        return Ok(None);
    }
    let then = flat(node.then.as_deref());
    let call = if then.len() == 1 { assign(then[0]) } else { None };
    let called = match &call {
        Some(c) => fm_s(r"(@I@)\s*\(\s*(@I@)\s*,\s*(.+?)\s*&\s*@F@\s*\)", &c.1),
        None => None,
    };
    let (Some(call), Some(called)) = (call, called) else { return Ok(None) };
    let other_all = flat(node.els.as_deref());
    let mut other = other_all.clone();
    let mut steps: Option<Vec<Option<(Text, Text)>>> = if !other.is_empty() && other.last().unwrap().kind == K::If {
        Some(other[..other.len() - 1].iter().map(|l| assign(l)).collect())
    } else {
        None
    };
    let result = call.0.clone();
    let mut copied = false;
    if !other.is_empty() && other.last().unwrap().kind == K::Simple && other.len() >= 2 && other[other.len() - 2].kind == K::If {
        copied = true;
        let copy = assign(other.last().unwrap());
        match copy {
            Some(c) if c.0 == result => {}
            _ => return Ok(None),
        }
        steps = Some(other[..other.len() - 2].iter().map(|l| assign(l)).collect());
        other.pop();
    }
    let Some(steps) = steps else { return Ok(None) };
    if steps.is_empty() || other.is_empty() || other.last().unwrap().kind != K::If || steps.len() > 2 || steps.iter().any(|s| s.is_none()) {
        return Ok(None);
    }
    let steps: Vec<(Text, Text)> = steps.into_iter().map(|s| s.unwrap()).collect();
    let called_arg = gr(&call.1, &called, 3);
    let Some(masked) = fm_s(r"(.+?)\s*&\s*(@N@)", &steps[0].1) else { return Ok(None) };
    if norm(gr(&steps[0].1, &masked, 1)) != norm(called_arg) {
        return Ok(None);
    }
    let mut scale: Option<Text> = None;
    if steps.len() == 2 {
        if fm(&format!(r"{}\s*\*\s*2", esc(&steps[0].0)), strip(&steps[1].1)).is_none() {
            return Ok(None);
        }
        scale = Some(steps[1].0.clone());
    }
    let ladder = *other.last().unwrap();
    let arms = [flat(ladder.then.as_deref()), flat(ladder.els.as_deref())];
    let loads: Vec<Option<(Text, Text)>> = arms.iter().map(|a| if a.len() == 1 { assign(a[0]) } else { None }).collect();
    if loads.iter().any(|l| l.is_none()) {
        return Ok(None);
    }
    let loads: Vec<(Text, Text)> = loads.into_iter().map(|l| l.unwrap()).collect();
    if loads[0].0 != loads[1].0 {
        return Ok(None);
    }
    if loads[0].0 != result && !copied {
        return Ok(None);
    }
    let Some(lim) = limit(&ladder.cond, &steps[0].0)? else { return Ok(None) };
    let mut index: Vec<(Text, Text)> = vec![(steps[0].0.clone(), cs("idx"))];
    if let Some(s) = &scale {
        put(&mut index, s.clone(), cs("(idx * 2)"));
    }
    let pointer = gr(&call.1, &called, 2).to_vec();
    let mut mapping = index.clone();
    put(&mut mapping, pointer.clone(), cs("p"));
    let texts: Vec<Text> = loads.iter().map(|l| strip_cast(&words(&l.1, &mapping))).collect();
    let (defs, nodes) = prelude(items, at);
    let expand: Vec<(Text, Text)> = defs.iter().map(|(k, v)| (k.clone(), wrap(v))).collect();
    let selector = re_sub(r"\s*!=\s*0\s*$", "", strip(&node.cond));
    let mut both = selector.clone();
    both.push(' ');
    both.extend_from_slice(called_arg);
    let wanted: Vec<Text> = find_ident(&both);
    let prelude_nodes: Vec<Node> = nodes.iter().filter(|(n, _)| wanted.contains(n)).map(|(_, nd)| nd.clone()).collect();
    let dead: Vec<Node> = prelude_nodes.iter().filter(|item| dead_after(clean, &assign(item).unwrap().0, node.end, end)).cloned().collect();
    let callee = gr(&call.1, &called, 1).to_vec();
    let mut key = vec![callee.clone(), pointer.clone(), gr(&steps[0].1, &masked, 2).to_vec(), lim.0.clone()];
    key.extend(texts.iter().map(|t| norm(t)));
    Ok(Some(Site {
        node: node.clone(),
        result,
        callee,
        pointer,
        mask: gr(&steps[0].1, &masked, 2).to_vec(),
        limit: lim.0,
        loads: texts,
        select: words(&selector, &expand),
        index: words(called_arg, &expand),
        dead,
        key,
    }))
}

struct Clamp {
    value: Text,
    narrow: Text,
    low: Text,
    high: Text,
}

fn clamp_constant(leaves: &[&Node], narrow: &[char]) -> Option<Text> {
    let mut mapped: Vec<(Text, Text)> = vec![];
    for leaf in leaves {
        let pair = assign(leaf)?;
        put(&mut mapped, pair.0, strip(&pair.1).to_vec());
    }
    let value = mapped.iter().find(|(k, _)| k == narrow)?.1.clone();
    let value = match fm(r"\(\s*s16\s*\)\s*(@I@)", &value) {
        Some(cast) => mapped.iter().find(|(k, _)| k == gr(&value, &cast, 1))?.1.clone(),
        None => value,
    };
    if !value.is_empty() && fm(r"\(?\s*-?\s*@N@\s*\)?", &value).is_some() {
        Some(value)
    } else {
        None
    }
}

fn clamp(node: &Node) -> Option<Clamp> {
    if node.kind != K::If {
        return None;
    }
    let found = fm(r"(@I@)\s*<\s*\(?\s*(-\s*@N@)\s*\)?", strip(&node.cond))?;
    let cond = strip(&node.cond);
    node.els.as_ref()?;
    let value = gr(cond, &found, 1).to_vec();
    let then = flat(node.then.as_deref());
    let first = assign(then.last()?)?;
    let narrow = first.0.clone();
    let lowest = clamp_constant(&then, &narrow);
    let rest = flat(node.els.as_deref());
    let guard = rest.last().filter(|g| g.kind == K::If && g.els.is_none());
    let (guard, lowest) = (guard?, lowest?);
    let highest = clamp_constant(&rest[..rest.len() - 1], &narrow);
    let given = flat(guard.then.as_deref());
    let again = if given.len() == 1 { assign(given[0]) } else { None };
    let gc = strip(&guard.cond);
    let limit_m = rg(&format!(r"{}\s*<=\s*(.+)", esc(&value))).match_at(gc, 0).filter(|m| m[1].unwrap() == gc.len());
    let (highest, again, limit_m) = (highest?, again?, limit_m?);
    if again.0 != narrow || norm(&again.1) != value || norm(gr(gc, &limit_m, 1)) != norm(&highest) {
        return None;
    }
    Some(Clamp { value, narrow, low: lowest, high: strip(&highest).to_vec() })
}

struct WriteSite {
    first: Node,
    nodes_last_end: usize,
    value: Text,
    narrow: Text,
    low: Text,
    high: Text,
    callee: Text,
    pointer: Text,
    mask: Text,
    limit: Text,
    stores: Vec<Text>,
    select: Text,
    index: Text,
    ret: Text,
}

fn write_site(items: &[Node]) -> R<Option<WriteSite>> {
    let count = items.len();
    if count < 7 || items[count - 1].kind != K::Simple || fm(r"\s*return\b[^;]*;", &items[count - 1].text).is_none() {
        return Ok(None);
    }
    let ladder = &items[count - 2];
    let stores = if ladder.kind == K::If { Some(flat(ladder.then.as_deref())) } else { None };
    let Some(stores) = stores.filter(|s| !s.is_empty()) else { return Ok(None) };
    if ladder.els.is_none() {
        return Ok(None);
    }
    let mut cursor = count - 3;
    let mut scale: Option<Text> = None;
    if let Some(a) = assign(&items[cursor]) {
        if fm(r"@I@\s*\*\s*2", strip(&a.1)).is_some() {
            scale = Some(a.0);
            cursor -= 1;
        }
    }
    let masked = if items[cursor].kind == K::Simple { fm(r"\s*(@I@)\s*&=\s*(@N@)\s*;", &items[cursor].text) } else { None };
    let Some(masked) = masked else { return Ok(None) };
    let mtext = &items[cursor].text;
    let flagged = &items[cursor - 1];
    if flagged.kind != K::If || flagged.els.is_some() {
        return Ok(None);
    }
    let arm = flat(flagged.then.as_deref());
    if arm.len() != 2 || arm[1].kind != K::Simple || strip(&arm[1].text) != strip(&items[count - 1].text) {
        return Ok(None);
    }
    if arm[0].kind != K::Simple {
        return Err(());
    }
    let mname = gr(mtext, &masked, 1).to_vec();
    let call = fm_s(
        &format!(r"\s*(@I@)\s*\(\s*(@I@)\s*,\s*{}\s*&\s*@F@\s*,\s*(?:\(\s*s16\s*\)\s*)?(@I@)\s*\)\s*;", esc(&mname)),
        &arm[0].text,
    );
    let clamp_at = cursor as isize - 2;
    let Some(call) = call else { return Ok(None) };
    if clamp_at < 1 {
        return Ok(None);
    }
    let clamp_at = clamp_at as usize;
    let Some(cl) = clamp(&items[clamp_at]) else { return Ok(None) };
    let (c_callee, c_pointer, c_value) = (gr(&arm[0].text, &call, 1).to_vec(), gr(&arm[0].text, &call, 2).to_vec(), gr(&arm[0].text, &call, 3).to_vec());
    if cl.narrow != c_value {
        return Ok(None);
    }
    let mut first = clamp_at;
    while first > 0 && assign(&items[first - 1]).is_some() {
        first -= 1;
    }
    let (defs, _nodes) = prelude(items, clamp_at);
    let mut index: Vec<(Text, Text)> = vec![(mname.clone(), cs("idx"))];
    if let Some(s) = &scale {
        put(&mut index, s.clone(), cs("(idx * 2)"));
    }
    let other = flat(ladder.els.as_deref());
    let mut texts: Vec<Text> = vec![];
    let candidates: [Option<&Node>; 2] = [if stores.len() == 1 { Some(stores[0]) } else { None }, if other.len() == 1 { Some(other[0]) } else { None }];
    for leaf in candidates {
        let lhs = match leaf {
            Some(l) if l.kind == K::Simple => fm_s(&format!(r"\s*(.+?)\s*=\s*(?:\(\s*s16\s*\)\s*)?{}\s*;", esc(&c_value)), &l.text).map(|m| (l, m)),
            _ => None,
        };
        let Some((l, m)) = lhs else { return Ok(None) };
        let mut mapping = index.clone();
        put(&mut mapping, c_pointer.clone(), cs("p"));
        texts.push(words(gr(&l.text, &m, 1), &mapping));
    }
    let Some(lim) = limit(&ladder.cond, &mname)? else { return Ok(None) };
    let expand: Vec<(Text, Text)> = defs.iter().map(|(k, v)| (k.clone(), wrap(v))).collect();
    let mut selector = unwrap(&re_sub(r"\s*!=\s*0\s*$", "", strip(&flagged.cond)));
    if fm(r"\(.*\)\s*&\s*@F@", &selector).is_some() {
        selector = match rg(r"^\((.*)\)\s*&\s*@F@$").match_at(&selector, 0) {
            Some(m) => gr(&selector, &m, 1).to_vec(),
            None => selector,
        };
    }
    Ok(Some(WriteSite {
        first: items[first].clone(),
        nodes_last_end: items[count - 1].end,
        value: cl.value,
        narrow: cl.narrow,
        low: cl.low,
        high: cl.high,
        callee: c_callee,
        pointer: c_pointer,
        mask: gr(mtext, &masked, 2).to_vec(),
        limit: lim.0,
        stores: texts,
        select: words(&selector, &expand),
        index: words(&mname, &expand),
        ret: strip(&items[count - 1].text).to_vec(),
    }))
}

/// `_declared(part, name)`: (type with stars, stars).
fn declared(part: &View, name: &[char]) -> R<Option<(Text, Text)>> {
    let head = &part.clean[..part.opening];
    let signature: Text = if head.contains(&'(') {
        let lp = head.iter().rposition(|&c| c == '(').unwrap();
        let Some(rp) = head.iter().rposition(|&c| c == ')') else { return Err(()) };
        sl(head, lp + 1, rp).to_vec()
    } else {
        vec![]
    };
    let mut pieces: Vec<Text> = signature.split(|&c| c == ',').map(|p| p.to_vec()).collect();
    pieces.extend(sl(&part.clean, part.opening + 1, part.end).split(|&c| c == ';').map(|p| p.to_vec()));
    for piece in pieces {
        let m = fm(r"\s*(?:register\s+)?((?:@I@\s+)*?@I@)(?:\s+|\s*(\*+)\s*)(@I@)\s*", &piece);
        if let Some(found) = m {
            if gr(&piece, &found, 3) == name {
                let ty = gr(&piece, &found, 1).to_vec();
                let stars = gro(&piece, &found, 2).map(|s| s.to_vec()).unwrap_or_default();
                let mut t = ty;
                if !stars.is_empty() {
                    t.push(' ');
                    t.extend_from_slice(&stars);
                }
                return Ok(Some((strip(&t).to_vec(), stars)));
            }
        }
    }
    Ok(None)
}

fn read_helper(name: &str, site: &Site, pointer: &[char]) -> String {
    let star = if pointer.last() == Some(&'*') { "" } else { " " };
    format!(
        "static __inline__ s32 {name}({}{star}p, u8 sel, u8 idx)\n{{\n  s32 value;\n  if (sel)\n  {{\n    value = {}(p, idx & 0xFF);\n  }}\n  else\n  {{\n    idx &= {};\n    if (idx < {})\n    {{\n      value = {};\n    }}\n    else\n    {{\n      value = {};\n    }}\n  }}\n  return value;\n}}\n",
        txt(pointer),
        txt(&site.callee),
        txt(&site.mask),
        txt(&site.limit),
        txt(&site.loads[0]),
        txt(&site.loads[1])
    )
}

fn write_helper(name: &str, site: &WriteSite, pointer: &[char]) -> String {
    let star = if pointer.last() == Some(&'*') { "" } else { " " };
    format!(
        "static __inline__ void {name}({}{star}p, u8 sel, u8 idx, s16 v)\n{{\n  if (sel)\n  {{\n    {}(p, idx & 0xFF, v);\n  }}\n  else\n  {{\n    idx &= {};\n    if (idx < {})\n    {{\n      {} = v;\n    }}\n    else\n    {{\n      {} = v;\n    }}\n  }}\n}}\n",
        txt(pointer),
        txt(&site.callee),
        txt(&site.mask),
        txt(&site.limit),
        txt(&site.stores[0]),
        txt(&site.stores[1])
    )
}

fn top(part: &View) -> R<Option<Vec<Node>>> {
    match close(&part.clean, part.opening, '{', '}') {
        Some(stop) => list(&part.clean, part.opening + 1, stop - 1),
        None => Ok(None),
    }
}

fn each(items: &[Node]) -> Vec<Vec<Node>> {
    let mut found = vec![items.to_vec()];
    for item in items {
        for child in children(item) {
            found.extend(each(&child));
        }
    }
    found
}

fn children(node: &Node) -> Vec<Vec<Node>> {
    match node.kind {
        K::Block => vec![node.items.clone()],
        K::If => [node.then.as_deref(), node.els.as_deref()].into_iter().flatten().map(flat_list).collect(),
        _ => vec![],
    }
}

fn flat_list(node: &Node) -> Vec<Node> {
    if node.kind == K::Block {
        node.items.clone()
    } else {
        vec![node.clone()]
    }
}

fn reads(part: &View) -> R<(Option<Vec<Node>>, Vec<Site>)> {
    let Some(items) = top(part)? else { return Ok((None, vec![])) };
    let mut found = vec![];
    for run in each(&items) {
        for at in 0..run.len() {
            if let Some(site) = read_site(&part.clean, &run, at, part.end)? {
                found.push(site);
            }
        }
    }
    found.sort_by_key(|s| s.node.start);
    Ok((Some(items), found))
}

fn carrier(part: &View) -> R<Edits> {
    let clean = &part.clean;
    let body = sl(clean, part.opening, part.end);
    let mut edits: Edits = vec![];
    for hit in rg(r"\b(?:unsigned\s+char|u8)\s+(@I@)\s*;").find_all(body) {
        let name = gr(body, &hit, 1).to_vec();
        let assigns = rg(&format!(r"(?m)^[ \t]*{}\s*=\s*(@I@)\s*&\s*@F@\s*;[ \t]*\n?", txt(&name))).find_all(body);
        let mut sources: Vec<Text> = vec![];
        for a in &assigns {
            let s = gr(body, a, 1).to_vec();
            if !sources.contains(&s) {
                sources.push(s);
            }
        }
        if assigns.is_empty() || sources.len() != 1 {
            continue;
        }
        let origin = sources[0].clone();
        let o = txt(&origin);
        if has(body, &format!(r"\b{o}\s*(?:=(?!=)|[-+*/&|^]=|\+\+|--)")) || declared(part, &origin)?.is_none() {
            continue;
        }
        let removed: Vec<(usize, usize)> = assigns.iter().map(|a| (a[0].unwrap(), a[1].unwrap())).collect();
        let declaration = (hit[0].unwrap(), hit[1].unwrap());
        let replacement = cs(&format!("({o} & 0xFF)"));
        for u in rg(&format!(r"\b{}\b", txt(&name))).find_all(body) {
            let span = (u[0].unwrap(), u[1].unwrap());
            if removed.contains(&span) || removed.iter().any(|&(s, e)| s <= span.0 && span.0 < e) || (declaration.0 <= span.0 && span.0 < declaration.1) {
                continue;
            }
            edits.push((part.opening + span.0, part.opening + span.1, replacement.clone()));
        }
        for &(s, e) in &removed {
            edits.push((part.opening + s, part.opening + e, vec![]));
        }
        let line = clean[..(part.opening + declaration.0).min(clean.len())].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
        let after = clean.get(part.opening + declaration.1) == Some(&'\n');
        edits.push((line, part.opening + declaration.1 + after as usize, vec![]));
    }
    Ok(edits)
}

fn switch_tidy(text: &[char]) -> Text {
    super::csource::sub_with(&rg(r"switch\s*\(\s*\(u32\)\s*\(\s*\(short\)\s*(\([^()]*\))\s*\)\s*\)"), text, |t, m| {
        let mut o = cs("switch ");
        o.extend_from_slice(gr(t, m, 1));
        o
    })
}

fn outer_declaration(part: &View, name: &[char]) -> Edits {
    let region = sl(&part.clean, part.opening, part.end);
    match rg(&format!(r"(?m)^[ \t]*(?:@I@\s+)+{}\s*;[ \t]*\n", esc(name))).search(region, 0) {
        Some(h) => vec![(part.opening + h[0].unwrap(), part.opening + h[1].unwrap(), vec![])],
        None => vec![],
    }
}

fn drop_orphans(source: &[char], name: &[char], names: &[Text]) -> Text {
    let Some(part) = view(source, name) else { return source.to_vec() };
    let body = sl(&part.clean, part.opening, part.end);
    let mut edits: Edits = vec![];
    for hit in rg(r"(?m)^[ \t]*(?:@I@\s+)+\**(@I@)\s*;[ \t]*\n").find_all(body) {
        let n = gr(body, &hit, 1).to_vec();
        if names.contains(&n) && rg(&format!(r"\b{}\b", esc(&n))).find_all(body).len() == 1 {
            edits.push((part.opening + hit[0].unwrap(), part.opening + hit[1].unwrap(), vec![]));
        }
    }
    edit(source, &edits)
}

fn build(source: &[char], name: &[char], write: bool, carrier_on: bool, flip: bool) -> R<Option<Text>> {
    let Some(part) = view(source, name) else { return Ok(None) };
    if has(sl(&part.clean, part.opening, part.end), r"\b(?:goto|asm|__asm__)\b") || contains(source, READ) || contains(source, WRITE) {
        return Ok(None);
    }
    let (items, rds) = reads(&part)?;
    let Some(items) = items else { return Ok(None) };
    if rds.is_empty() {
        return Ok(None);
    }
    let clean = &part.clean;
    let mut texts: Vec<String> = vec![];
    let mut edits: Edits = vec![];
    let mut helpers: Vec<(Vec<Text>, String)> = vec![];
    let mut used: Vec<Text> = vec![];
    for site in &rds {
        let Some(pointer) = declared(&part, &site.pointer)? else { return Ok(None) };
        let mut key = site.key.clone();
        key.push(pointer.0.clone());
        let hname = match helpers.iter().find(|(k, _)| *k == key) {
            Some((_, n)) => n.clone(),
            None => {
                if helpers.len() >= 2 {
                    return Ok(None);
                }
                let n = if helpers.is_empty() { READ.to_string() } else { format!("{READ}_2") };
                helpers.push((key, n.clone()));
                texts.push(read_helper(&n, site, &pointer.0));
                n
            }
        };
        edits.push((site.node.start, site.node.end, cs(&format!("{} = {hname}({}, {}, {});", txt(&site.result), txt(&site.pointer), txt(&site.select), txt(&site.index)))));
        used.extend(find_ident(sl(clean, site.node.start, site.node.end)));
        for item in &site.dead {
            let first = clean[..item.start.min(clean.len())].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
            let last = if clean.get(item.end) == Some(&'\n') { item.end + 1 } else { item.end };
            let at = if strip(sl(clean, first, item.start)).is_empty() { first } else { item.start };
            edits.push((at, last, vec![]));
            used.push(assign(item).unwrap().0);
        }
    }
    if write {
        let Some(tail) = write_site(&items)? else { return Ok(None) };
        let pointer = declared(&part, &tail.pointer)?;
        let narrow = declared(&part, &tail.narrow)?;
        let (Some(pointer), Some(narrow)) = (pointer, narrow) else { return Ok(None) };
        if narrow.0 != cs("s16") && narrow.0 != cs("short") {
            return Ok(None);
        }
        for held in ["sel", "idx"] {
            if has(sl(clean, part.opening, part.end), &format!(r"\b{held}\b")) {
                return Ok(None);
            }
        }
        texts.push(write_helper(WRITE, &tail, &pointer.0));
        let (high, low) = (strip(&tail.high).to_vec(), strip(&tail.low).to_vec());
        let rise: Text = if !startswith(&low, "(") {
            let mut l = low.clone();
            while l.first().map_or(false, |c| "-( ".contains(*c)) {
                l.remove(0);
            }
            while l.last().map_or(false, |c| ") ".contains(*c)) {
                l.pop();
            }
            let mut r = vec!['-'];
            r.extend(l);
            r
        } else {
            low.clone()
        };
        let (v, nr, hi, rs) = (txt(&tail.value), txt(&tail.narrow), txt(&high), txt(&rise));
        let guard = format!("{v} <= {hi}");
        let clamp_text = if flip {
            format!("    if ({v} >= ({rs}))\n    {{\n      {nr} = {hi};\n      if ({guard})\n      {{\n        {nr} = {v};\n      }}\n    }}\n    else\n    {{\n      {nr} = {rs};\n    }}\n")
        } else {
            format!("    if ({v} < ({rs}))\n    {{\n      {nr} = {rs};\n    }}\n    else\n    {{\n      {nr} = {hi};\n      if ({guard})\n      {{\n        {nr} = {v};\n      }}\n    }}\n")
        };
        let block = format!(
            "{{\n    u32 sel = {};\n    u32 idx = {};\n    s16 {nr};\n{clamp_text}    {WRITE}({}, sel, idx, {nr});\n  }}\n  {}\n",
            txt(&tail.select),
            txt(&tail.index),
            txt(&tail.pointer),
            txt(&tail.ret)
        );
        let mut b = block;
        while b.ends_with('\n') {
            b.pop();
        }
        edits.push((tail.first.start, tail.nodes_last_end, cs(&b)));
        used.push(tail.narrow.clone());
        used.push(tail.value.clone());
        used.extend(find_ident(sl(clean, tail.first.start, tail.nodes_last_end)));
        edits.extend(outer_declaration(&part, &tail.narrow));
    }
    let Some(f) = find(source, name) else { return Ok(None) };
    let mut all = edits;
    all.push((f.0, f.0, cs(&format!("{}\n", texts.join("\n")))));
    let mut revised = edit(source, &all);
    if carrier_on {
        let extra = match view(&revised, name) {
            Some(again) => carrier(&again)?,
            None => vec![],
        };
        if extra.is_empty() {
            return Ok(None);
        }
        revised = switch_tidy(&edit(&revised, &extra));
    }
    Ok(Some(drop_orphans(&revised, name, &used)))
}

/// `variants(source, name)`: `[(family, new_source)]`; `None` keeps the Python.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let mut out: Vec<(String, Text)> = vec![];
    for (write, carrier_on, flip, family) in [
        (false, false, false, FAMILY),
        (true, false, false, FAMILY),
        (true, true, false, BUNDLE),
        (true, false, true, BUNDLE),
        (true, true, true, BUNDLE),
    ] {
        let text = build(source, name, write, carrier_on, flip).ok()?;
        if let Some(t) = text {
            if !t.is_empty() && !out.iter().any(|(_, x)| *x == t) {
                out.push((family.to_string(), t));
            }
        }
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "operand_access_helpers.variants" => {
            let Some(r) = variants(&text(a[0]), &text(a[1])) else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
