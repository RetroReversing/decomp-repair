//! float_temp_chain_fold.py: m2c's float temporaries folded into one expression per store. Complete for every argument.
use super::integer_repair_support::{edit, view, View};
use super::pattern_repairs::{re, slice, slice_from};
use super::wave3_m_util::{finditer, grp, lstrip, strip, sub};
use super::{cs, rx};
use crate::pyre::{Regex, DOTALL};

type Text = Vec<char>;

const FAMILY: &str = "float_temp_chain_fold";
const TYPES: [&str; 20] = [
    "const", "char", "f32", "float", "s8", "s16", "s32", "u8", "u16", "u32", "int", "short", "long", "unsigned", "signed", "void", "volatile",
    "f64", "double", "sizeof",
];

fn is_type(w: &[char]) -> bool {
    let s: String = w.iter().collect();
    TYPES.contains(&s.as_str())
}
fn st(x: &[char]) -> String {
    x.iter().collect()
}
fn ident() -> Regex {
    re(r"(?<!\w)[A-Za-z_]\w*")
}
fn float_decl() -> Regex {
    re(r"\b(?:f32|float)\s+([A-Za-z_][\w\s,]*);")
}
fn barrier() -> Regex {
    re(r"^(?:if|else|for|while|do|switch|case|default|goto|return|break|continue)\b|^\w+\s*:(?!:)")
}
fn assign_re() -> Regex {
    rx(&[&cs(r"^([A-Za-z_]\w*)\s*(=|\+=|-=|\*=|/=)(?!=)\s*(.+)$")], DOTALL)
}
fn store_re() -> Regex {
    rx(
        &[&cs(
            r"^(\*?\(\s*\*\s*\(\s*(?:f32|float)\s*\*\s*\)[^;=]*?\)|\*\s*\(\s*(?:f32|float)\s*\*\s*\)[^;=]*?)\s*=(?!=)\s*(.+)$",
        )],
        DOTALL,
    )
}
fn call_re() -> Regex {
    re(r"\b(?!sizeof\b)[A-Za-z_]\w*\s*\(")
}

fn words(expr: &[char]) -> Vec<Text> {
    finditer(&ident(), expr, 0, expr.len()).iter().map(|m| expr[m[0].unwrap()..m[1].unwrap()].to_vec()).collect()
}

type Item = (usize, usize, Option<Text>);

/// `_statements(part)`.
fn statements(part: &View) -> Vec<Item> {
    let text = &part.clean;
    let mut out = vec![];
    let (mut begin, mut depth) = (part.opening + 1, 0i64);
    for i in part.opening + 1..part.end.saturating_sub(1) {
        let c = text[i];
        if c == '(' || c == '[' {
            depth += 1;
        } else if c == ')' || c == ']' {
            depth -= 1;
        } else if depth == 0 && (c == '{' || c == '}') {
            if !strip(slice(text, begin, i)).is_empty() {
                out.push((begin, i, None));
            }
            out.push((i, i + 1, None));
            begin = i + 1;
        } else if depth == 0 && c == ';' {
            out.push((begin, i + 1, Some(strip(slice(text, begin, i)).to_vec())));
            begin = i + 1;
        }
    }
    out
}

/// `_regions(part)`.
fn regions(part: &View) -> Vec<Vec<Item>> {
    let (b, c) = (barrier(), call_re());
    let (mut out, mut run): (Vec<Vec<Item>>, Vec<Item>) = (vec![], vec![]);
    for item in statements(part) {
        let stop = match &item.2 {
            None => true,
            Some(t) => b.match_at(t, 0).is_some() || c.search(t, 0).is_some(),
        };
        if stop {
            if !run.is_empty() {
                out.push(std::mem::take(&mut run));
            }
        } else {
            run.push(item);
        }
    }
    if !run.is_empty() {
        out.push(run);
    }
    out
}

fn names(expr: &[char], temps: &[Text]) -> Vec<Text> {
    words(expr).into_iter().filter(|w| !is_type(w) && !temps.contains(w)).collect()
}

type Mentions = Vec<(Text, usize)>;

fn expand(expr: &[char], env: &[(Text, (Text, Mentions))], position: usize, temps: &[Text]) -> (Text, Mentions) {
    let mut mentions: Mentions = vec![];
    let mut out = vec![];
    let mut last = 0;
    for m in finditer(&ident(), expr, 0, expr.len()) {
        let (s, e) = (m[0].unwrap(), m[1].unwrap());
        out.extend_from_slice(&expr[last..s]);
        let word = &expr[s..e];
        if let Some((_, (ex, ms))) = env.iter().find(|(k, _)| k == word) {
            mentions.extend(ms.iter().cloned());
            out.push('(');
            out.extend_from_slice(ex);
            out.push(')');
        } else {
            if !is_type(word) && !temps.contains(&word.to_vec()) {
                mentions.push((word.to_vec(), position));
            }
            out.extend_from_slice(word);
        }
        last = e;
    }
    out.extend_from_slice(&expr[last..]);
    (out, mentions)
}

struct Folded {
    removed: Vec<usize>,
    stores: Vec<(usize, Text, Text, Mentions)>,
    steps: Vec<(usize, Text)>,
    env: Vec<(Text, (Text, Mentions))>,
}

/// `_fold(run, temps)`.
fn fold(run: &[Item], temps: &[Text]) -> Option<Folded> {
    let (store_p, assign_p) = (store_re(), assign_re());
    let mut env: Vec<(Text, (Text, Mentions))> = vec![];
    let (mut removed, mut stores, mut steps) = (vec![], vec![], vec![]);
    for (position, item) in run.iter().enumerate() {
        let text = item.2.as_ref().unwrap();
        let (store, assign) = (store_p.match_at(text, 0), assign_p.match_at(text, 0));
        if let Some(sm) = store {
            let (lv, rhs) = (grp(text, &sm, 1).unwrap(), grp(text, &sm, 2).unwrap());
            let (expr, mentions) = expand(rhs, &env, position, temps);
            let mut all = mentions;
            all.extend(names(lv, temps).into_iter().map(|v| (v, position)));
            stores.push((position, lv.to_vec(), expr, all));
        } else if let Some(am) = assign.as_ref().filter(|m| temps.contains(&grp(text, m, 1).unwrap().to_vec())) {
            let temp = grp(text, am, 1).unwrap().to_vec();
            let op = grp(text, am, 2).unwrap();
            let rhs = grp(text, am, 3).unwrap();
            let (mut expr, mut mentions) = expand(rhs, &env, position, temps);
            if op != ['='] {
                let (before, earlier) = env.iter().find(|(k, _)| *k == temp).map(|(_, v)| v.clone())?;
                let mut e2 = cs("(");
                e2.extend_from_slice(&before);
                e2.extend(cs(") "));
                e2.push(op[0]);
                e2.extend(cs(" ("));
                e2.extend_from_slice(&expr);
                e2.push(')');
                expr = e2;
                let mut m2 = earlier;
                m2.extend(mentions);
                mentions = m2;
            }
            match env.iter_mut().find(|(k, _)| *k == temp) {
                Some(slot) => slot.1 = (expr, mentions),
                None => env.push((temp, (expr, mentions))),
            }
            removed.push(position);
        } else if let Some(am) = assign.as_ref() {
            let op = st(grp(text, am, 2).unwrap());
            if ["=", "+=", "-="].contains(&op.as_str()) {
                if words(grp(text, am, 3).unwrap()).iter().any(|w| temps.contains(w)) {
                    return None;
                }
                steps.push((position, grp(text, am, 1).unwrap().to_vec()));
            } else {
                return None;
            }
        } else {
            return None;
        }
    }
    Some(Folded { removed, stores, steps, env })
}

fn has_word(t: &[char], w: &[char]) -> bool {
    re(&format!(r"\b{}\b", st(w))).search(t, 0).is_some()
}

/// `_region_edits(part, run, temps)`.
fn region_edits(part: &View, run: &[Item], temps: &[Text]) -> Vec<(usize, usize, Text)> {
    let Some(f) = fold(run, temps) else { return vec![] };
    let Folded { removed, stores, steps, env } = f;
    if removed.len() < 3 || stores.is_empty() || stores[0].0 < removed[0] {
        return vec![];
    }
    let (start, stop) = (run[0].0, run[run.len() - 1].1);
    let mut outside = sub(&float_decl(), &[], slice(&part.clean, part.opening + 1, start), 0);
    outside.extend_from_slice(slice(&part.clean, stop, part.end - 1));
    if env.iter().any(|(t, _)| has_word(&outside, t)) {
        return vec![];
    }
    let first = removed[0];
    let store_vars: Vec<Text> = stores.iter().flat_map(|s| names(&s.1, temps)).collect();
    let expr_vars: Vec<Text> = stores.iter().flat_map(|s| names(&s.2, temps)).collect();
    if store_vars.iter().any(|v| expr_vars.contains(v)) {
        return vec![];
    }
    for (_, _, _, mentions) in &stores {
        for (var, at) in mentions {
            if steps.iter().any(|(step, name)| name == var && first <= *step && step < at) {
                return vec![];
            }
        }
    }
    let inside: Vec<&Text> = run.iter().map(|i| i.2.as_ref().unwrap()).collect();
    let assign_p = assign_re();
    let ok = env.iter().any(|(t, _)| {
        let mut count = 0;
        for i in first + 1..run.len() {
            let a = assign_p.match_at(inside[i], 0);
            let cond = match &a {
                None => true,
                Some(m) => grp(inside[i], m, 1).unwrap() != &t[..] || has_word(grp(inside[i], m, 3).unwrap(), t),
            };
            if cond && has_word(inside[i], t) {
                count += 1;
            }
        }
        count >= 2
    });
    if !ok {
        return vec![];
    }
    let raw = slice(&part.clean, run[first].0, run[first].1);
    let begin = run[first].0 + raw.len() - lstrip(raw).len();
    let src = &part.source;
    let line = src[..begin.min(src.len())].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    let mut indent = slice(src, line, begin).to_vec();
    if !strip(&indent).is_empty() {
        indent = cs("    ");
    }
    let sep = {
        let mut s = cs("\n");
        s.extend_from_slice(&indent);
        s
    };
    let mut text: Text = vec![];
    for (k, (_, lv, expr, _)) in stores.iter().enumerate() {
        if k > 0 {
            text.extend_from_slice(&sep);
        }
        text.extend_from_slice(lv);
        text.extend(cs(" = "));
        text.extend_from_slice(expr);
        text.push(';');
    }
    let mut edits = vec![(begin, run[first].1, text)];
    for &i in &removed[1..] {
        edits.push((run[i].0, run[i].1, vec![]));
    }
    for s in &stores {
        edits.push((run[s.0].0, run[s.0].1, vec![]));
    }
    edits
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let body = slice(&part.clean, part.opening + 1, part.end - 1);
    let mut temps: Vec<Text> = vec![];
    for m in finditer(&float_decl(), body, 0, body.len()) {
        for piece in grp(body, &m, 1).unwrap().split(|&c| c == ',') {
            let t = strip(piece).to_vec();
            if !t.is_empty() && !temps.contains(&t) {
                temps.push(t);
            }
        }
    }
    if temps.is_empty() {
        return vec![];
    }
    let mut edits = vec![];
    for run in regions(&part) {
        edits.extend(region_edits(&part, &run, &temps));
    }
    if edits.is_empty() {
        vec![]
    } else {
        vec![(FAMILY.to_string(), edit(source, &edits))]
    }
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let _ = slice_from;
    match name {
        "float_temp_chain_fold.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, x)| tuple(&[s(&cs(f)), s(x)]))),
        _ => None,
    }
}
