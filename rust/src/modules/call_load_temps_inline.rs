//! call_load_temps_inline.py: memory reads staged in temporaries before a call, written back into the call's argument.
//! `variants(source, name, header)` always answers: no Python exception is reachable.
use super::integer_repair_support::{address_taken, edit, view, View, IDENT, NUMBER};
use super::pattern_repairs::{close, finditer, re, re_m, slice, slice_from, Edit};
use super::wave3_m_util::{lstrip, rstrip, strip};
use super::{cs, escape};
use crate::pyre::Regex;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;
const FAMILY: &str = "call_load_temps_inline";
const LIMIT: usize = 8;
const TYPE: &str = r"(?:u8|s8|u16|s16|u32|s32|f32)";

fn p(s: &str) -> String {
    s.replace("$ID", IDENT).replace("$NUM", NUMBER).replace("$TYPE", TYPE)
}
fn rg(s: &str) -> Regex {
    re(&p(s))
}
fn full(s: &str) -> Regex {
    re(&format!("(?:{})\\Z", p(s)))
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}
fn holds(read: &str) -> &'static [&'static str] {
    match read {
        "u8" => &["u8", "s16", "u16", "s32"],
        "s8" => &["s8", "s16", "s32"],
        "u16" => &["u16", "s32"],
        "s16" => &["s16", "s32"],
        "u32" => &["u32"],
        "s32" => &["s32"],
        "f32" => &["f32"],
        _ => &[],
    }
}
fn idents(t: &[char]) -> Vec<Text> {
    rg(r"$ID").find_all(t).iter().map(|m| t[m[0].unwrap()..m[1].unwrap()].to_vec()).collect()
}
fn grp(t: &[char], m: &Caps, k: usize) -> Text {
    t[m[2 * k].unwrap()..m[2 * k + 1].unwrap()].to_vec()
}

/// `_declared(clean, name)`: (type, is pointer) of the one declaration of `name`.
fn declared(clean: &[char], name: &[char]) -> Option<(Text, bool)> {
    let r = rg(&format!(r"(?<![\w.>])($TYPE|void|char)\s*(\*?)\s*(?<![\w]){}\b\s*(?=[;,)])", esc(name)));
    let found = r.find_all(clean);
    if found.len() != 1 {
        return None;
    }
    let f = &found[0];
    Some((grp(clean, f, 1), f[5].unwrap() > f[4].unwrap()))
}

/// `_own(clean, part, name)`: `name` is a parameter or a local of the function.
fn own(clean: &[char], part: &View, name: &[char]) -> bool {
    let paren = clean[..part.opening].iter().rposition(|&c| c == '(');
    let from = paren.map_or(0, |at| clean[..at].iter().rposition(|&c| c == '\n').map_or(0, |n| n + 1));
    let signature = slice(clean, from, part.opening);
    let declaration = format!(r"(?<![\w.>]){IDENT}[\s*]+{}\s*(?=[;,)=])", esc(name));
    re(&declaration).search(signature, 0).is_some()
        || re_m(&format!(r"^[ \t]*(?:register\s+)?{declaration}")).search(part.body(), 0).is_some()
}

/// `_read(clean, expression)`: the type a plain memory read yields.
fn read(clean: &[char], expression: &[char]) -> Option<Text> {
    let mut text = strip(expression).to_vec();
    while text.first() == Some(&'(') && close(&text, 0, '(', ')') == Some(text.len()) {
        text = strip(&text[1..text.len() - 1]).to_vec();
    }
    if rg(r"\+\+|--|\bvolatile\b|(?<!\bsizeof)(?<![*\s(])(?<=\w)\s*\((?!\s*$TYPE\s*\*)").search(&text, 0).is_some() {
        return None;
    }
    if let Some(c) = rg(r"\*\s*(?=\()").match_at(&text, 0) {
        let rest = text[c[1].unwrap()..].to_vec();
        if let Some(d) = rg(r"\(\s*($TYPE)\s*\*\s*\)\s*").match_at(&rest, 0) {
            let tail = &rest[d[1].unwrap()..];
            if (tail.first() == Some(&'(') && close(tail, 0, '(', ')') == Some(tail.len())) || full(r"$ID").match_at(tail, 0).is_some() {
                return Some(grp(&rest, &d, 1));
            }
            return None;
        }
        if close(&rest, 0, '(', ')') == Some(rest.len()) {
            return rg(r"\(\s*\(\s*($TYPE)\s*\*\s*\)").match_at(&rest, 0).map(|i| grp(&rest, &i, 1));
        }
        if full(r"$ID").match_at(&rest, 0).is_some() {
            return declared(clean, &rest).filter(|d| d.1).map(|d| d.0);
        }
        return None;
    }
    let plain = full(r"\*\s*($ID)").match_at(&text, 0).or_else(|| full(r"($ID)\s*\[\s*-?\s*$NUM\s*\]").match_at(&text, 0));
    if let Some(m) = plain {
        return declared(clean, &grp(&text, &m, 1)).filter(|d| d.1).map(|d| d.0);
    }
    None
}

/// One statement found by `_backwards`: `(begin, end, is_step, first, second)`; a step's pointer is `first`, a load's
/// temporary is `first` and its expression `second`.
#[derive(Clone)]
struct Item {
    begin: usize,
    end: usize,
    step: bool,
    first: Text,
    second: Text,
}

const STEP_TEXT: &str = r"(?P<p>$ID)\s*(?:\+=|-=)\s*$NUM\s*;";

/// `_backwards(clean, low, at)`: the loads and pointer steps right before `at`, in source order.
fn backwards(clean: &[char], low: usize, mut at: usize) -> Vec<Item> {
    let steps = [
        full(&format!(r"do\s*\{{\s*{STEP_TEXT}\s*\}}\s*while\s*\(\s*0\s*\)\s*;")),
        full(&format!(r"\{{\s*{STEP_TEXT}\s*\}}")),
        full(STEP_TEXT),
    ];
    let load = full(r"(?P<t>$ID)\s*=(?!=)\s*(?P<e>[^;{}=]+);");
    let mut found: Vec<Item> = vec![];
    loop {
        let head = rstrip(slice(clean, low, at));
        let end = low + head.len();
        let starts: Vec<usize> = head.iter().enumerate().filter(|(_, &c)| ";{}".contains(c)).map(|(i, _)| i).collect();
        let tail = if starts.len() > 8 { &starts[starts.len() - 8..] } else { &starts[..] };
        let mut item: Option<Item> = None;
        for &start in tail.iter().rev() {
            let text = &head[start + 1..];
            let stripped = lstrip(text);
            let begin = low + start + 1 + text.len() - stripped.len();
            let mut hit = None;
            for r in &steps {
                if let Some(m) = r.match_at(stripped, 0) {
                    hit = Some(grp_named(stripped, &m, r, "p"));
                    break;
                }
            }
            if let Some(pn) = hit {
                item = Some(Item { begin, end, step: true, first: pn, second: vec![] });
                break;
            }
            if let Some(m) = load.match_at(stripped, 0) {
                item = Some(Item { begin, end, step: false, first: grp_named(stripped, &m, &load, "t"), second: grp_named(stripped, &m, &load, "e") });
                break;
            }
        }
        if item.is_none() {
            let stripped = lstrip(head);
            let begin = low + head.len() - stripped.len();
            if let Some(m) = load.match_at(stripped, 0) {
                item = Some(Item { begin, end, step: false, first: grp_named(stripped, &m, &load, "t"), second: grp_named(stripped, &m, &load, "e") });
            }
        }
        let Some(item) = item else { return found };
        at = item.begin;
        found.insert(0, item);
    }
}

fn grp_named(t: &[char], m: &Caps, r: &Regex, n: &str) -> Text {
    super::wave10_p_util::gn(t, m, r, n)
}

/// `_call_statement(clean, hit, low)`: `(start, end, argument spans)` of the statement that is this call.
fn call_statement(clean: &[char], hit: &Caps, low: usize) -> Option<(usize, usize, Vec<(usize, usize)>)> {
    let opening = hit[1].unwrap() - 1;
    let closing = close(clean, opening, '(', ')')?;
    let semi = re(r"\s*;").match_at(slice_from(clean, closing), 0)?;
    let end_semi = closing + semi[1].unwrap();
    let hs = hit[0].unwrap();
    let last_mark: isize = slice(clean, low, hs).iter().rposition(|&c| ";{}".contains(c)).map_or(-1, |i| (i + low) as isize);
    let mut start = (last_mark + 1) as usize;
    start = start.max(low);
    let lead = slice(clean, start, hs);
    if full(r"\s*(?:$ID\s*=\s*)?").match_at(lead, 0).is_none() {
        return None;
    }
    start += lead.len() - lstrip(lead).len();
    let (mut spans, mut depth, mut last) = (vec![], 0i64, opening + 1);
    for at in (opening + 1)..(closing - 1) {
        depth += "([".contains(clean[at]) as i64 - ")]".contains(clean[at]) as i64;
        if clean[at] == ',' && depth == 0 {
            spans.push((last, at));
            last = at + 1;
        }
    }
    spans.push((last, closing - 1));
    let inside = slice(clean, opening + 1, closing - 1);
    if re(r"\+\+|--|(?<![=!<>])=(?!=)").search(inside, 0).is_some() {
        return None;
    }
    let call = call_re();
    let ty = full(r"$TYPE|void|char");
    for m in call.find_all(inside) {
        if ty.match_at(&grp_named(inside, &m, &call, "f"), 0).is_none() {
            return None;
        }
    }
    Some((start, end_semi, spans))
}

fn call_re() -> Regex {
    rg(r"(?<![\w.>])(?!(?:if|while|for|switch|return|sizeof|do|else)\b)(?P<f>$ID)\s*\(")
}

fn line(source: &[char], start: usize, end: usize) -> (usize, usize) {
    let first = source[..start].iter().rposition(|&c| c == '\n').map_or(0, |n| n + 1);
    let last = source[end.min(source.len())..].iter().position(|&c| c == '\n').map(|n| n + end);
    if let Some(last) = last {
        if strip(slice(source, first, start)).is_empty() && strip(slice(source, end, last)).is_empty() {
            return (first, last + 1);
        }
    }
    (start, end)
}

/// `_prototype_trim(source, clean, body_start, callee, count)`.
fn prototype_trim(clean: &[char], body_start: usize, callee: &[char], count: usize) -> Vec<(isize, usize, Text)> {
    let r = rg(&format!(r"(?<![\w.]){}\s*\(([^()]*)\)\s*;", esc(callee)));
    for hit in r.find_all(&clean[..body_start.min(clean.len())]) {
        let inner = grp(clean, &hit, 1);
        let params = inner.split(|&c| c == ',').count();
        if params == count && !inner.windows(3).any(|w| w == ['.', '.', '.']) {
            let rf = inner.iter().rposition(|&c| c == ',').map_or(-1, |i| i as isize);
            return vec![(hit[2].unwrap() as isize + rf, hit[3].unwrap(), vec![])];
        }
    }
    vec![]
}

fn children(source: &[char], part: &View, hit: &Caps) -> Vec<Text> {
    let clean = &part.clean;
    let low = part.opening + 1;
    let Some((start, end, spans)) = call_statement(clean, hit, low) else { return vec![] };
    let run = backwards(clean, low, start);
    let stray: Option<usize> = if spans.len() > 1 { Some(spans.len() - 1) } else { None };
    struct Load {
        begin: usize,
        stop: usize,
        name: Text,
        expression: Text,
        inside: Vec<usize>,
        extra: Vec<usize>,
    }
    let (mut loads, mut stepped, mut steps): (Vec<Load>, Vec<Text>, Vec<Item>) = (vec![], vec![], vec![]);
    let hit_end = hit[1].unwrap();
    for item in &run {
        if item.step {
            steps.push(item.clone());
            if !stepped.contains(&item.first) {
                stepped.push(item.first.clone());
            }
            continue;
        }
        let (name, expression) = (&item.first, &item.second);
        let decl = declared(clean, name);
        let kind_read = read(clean, expression);
        let expr_idents = idents(expression);
        let bad = match (&decl, &kind_read) {
            (Some(d), Some(k)) => d.1 || !holds(&st(k)).contains(&st(&d.0).as_str()) || stepped.iter().any(|s| expr_idents.contains(s)),
            _ => true,
        };
        if bad {
            loads.clear();
            stepped.clear();
            steps.clear();
            continue;
        }
        let uses = rg(&format!(r"(?<![\w.>]){}\b", esc(name))).find_all(slice(clean, low, part.end));
        let inside: Vec<usize> = uses.iter().map(|m| low + m[0].unwrap()).filter(|&a| hit_end <= a && a < end).collect();
        let write_re = re(r"\s*(?:=(?!=)|[-+*/|&^]=|<<=|>>=|\+\+|--)");
        let writes = uses.iter().filter(|m| write_re.match_at(slice_from(clean, low + m[1].unwrap()), 0).is_some()).count();
        let extra: Vec<usize> = inside
            .iter()
            .copied()
            .filter(|&a| match stray {
                Some(s) => strip(slice(clean, spans[s].0, spans[s].1)) == &name[..] && spans[s].0 <= a && a < spans[s].1,
                None => false,
            })
            .collect();
        if writes != 1 || uses.len() != 2 + inside.len() || inside.is_empty() || inside.len() > 1 + extra.len() {
            loads.clear();
            stepped.clear();
            steps.clear();
            continue;
        }
        loads.push(Load { begin: item.begin, stop: item.end, name: name.clone(), expression: strip(expression).to_vec(), inside, extra });
    }
    if loads.is_empty() {
        return vec![];
    }
    let first = loads.iter().map(|l| l.begin).min().unwrap();
    steps.retain(|s| s.begin > first);
    let named = idents(slice(clean, hit_end, end));
    for item in &steps {
        let pointer = &item.first;
        if named.contains(pointer) || !own(clean, part, pointer) || address_taken(part.body(), pointer) {
            return vec![];
        }
    }
    if loads.iter().any(|l| idents(&l.expression).iter().any(|i| loads.iter().any(|o| o.name == *i))) {
        return vec![];
    }
    let mut moved: Text = vec![];
    for item in &steps {
        moved.push(' ');
        moved.extend_from_slice(slice(source, item.begin, item.end));
    }
    let callee = grp_named(clean, hit, &call_re(), "f");
    let child = |drop: bool| -> Option<Text> {
        let mut edits: Vec<Edit> = vec![];
        let mut gone: Option<&Text> = None;
        for l in &loads {
            if drop && !l.extra.is_empty() && l.inside.len() > 1 {
                gone = Some(&l.name);
            }
        }
        if drop && gone.is_none() {
            return None;
        }
        for l in &loads {
            let (a, b) = line(source, l.begin, l.stop);
            edits.push((a, b, vec![]));
            let whole = l.expression.first() == Some(&'(') && close(&l.expression, 0, '(', ')') == Some(l.expression.len());
            let text: Text = if whole { l.expression.clone() } else { cs(&format!("({})", st(&l.expression))) };
            for &at in &l.inside {
                if Some(&l.name) == gone && l.extra.contains(&at) {
                    continue;
                }
                edits.push((at, at + l.name.len(), text.clone()));
            }
        }
        for item in &steps {
            let (a, b) = line(source, item.begin, item.end);
            edits.push((a, b, vec![]));
        }
        if !moved.is_empty() {
            edits.push((end, end, moved.clone()));
        }
        if drop {
            let s = stray.unwrap();
            let previous = spans[s - 1].1;
            edits.push((previous, spans[s].1, vec![]));
            for (a, b, t) in prototype_trim(clean, part.opening, &callee, spans.len()) {
                edits.push((a as usize, b, t));
            }
        }
        for l in &loads {
            let r = re_m(&p(&format!(r"^[ \t]*$TYPE[ \t]+{}[ \t]*;[ \t]*\n", esc(&l.name))));
            if let Some(d) = r.search(slice(clean, low, part.end), 0) {
                edits.push((low + d[0].unwrap(), low + d[1].unwrap(), vec![]));
            }
        }
        Some(edit(source, &edits))
    };
    let plain = child(false);
    [child(true), plain].into_iter().flatten().filter(|t| !t.is_empty()).collect()
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if rg(r"\b(?:asm|__asm__|setjmp|longjmp)\b").search(part.body(), 0).is_some() || re_m(r"^\s*#").search(part.body(), 0).is_some() {
        return vec![];
    }
    let call = call_re();
    let mut result = vec![];
    for hit in finditer(&call, &part.clean, part.opening + 1, part.end) {
        for text in children(source, &part, &hit) {
            if text != source {
                result.push((FAMILY.to_string(), text));
            }
        }
    }
    result.truncate(LIMIT);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "call_load_temps_inline.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
