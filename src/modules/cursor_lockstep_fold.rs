//! cursor_lockstep_fold.py: a second cursor kept beside a pointer, folded back into offsets from the one pointer.
//! Public Python-named functions: `variants`. A number Python cannot read or that does not fit `i128` hands the case back.
use super::csource::{blank, sub_with};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, finditer, group, re, re_m, rstrip, slice};
use super::wave24a_util::{add, clear_overflow, esc, fullmatch, mul, number, overflowed, st};
use crate::pyre::Regex;
use std::collections::{BTreeMap, BTreeSet, HashMap};

type Text = Vec<char>;
type E = (usize, usize, Text);

const FAMILY: &str = "cursor_lockstep_fold";
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|[0-9]+)";
const CASTS: &str = r"(?:unsigned\s+(?:char|short|int|long)|signed\s+(?:char|short|int|long)|[su](?:8|16|32)|int|long|short|char)";
const OFFSET: &str = r"(\(\s*-?\s*(?:0[xX][0-9a-fA-F]+|[0-9]+)\s*\)|-?\s*(?:0[xX][0-9a-fA-F]+|[0-9]+))";

fn ch(s: &str) -> Text {
    s.chars().collect()
}

fn lstrip_ws(t: &[char]) -> &[char] {
    let mut a = 0;
    while a < t.len() && crate::scan::py_isspace(t[a]) {
        a += 1;
    }
    &t[a..]
}
fn strip_ws(t: &[char]) -> &[char] {
    rstrip(lstrip_ws(t))
}

#[derive(Clone, Copy, PartialEq)]
enum Helper {
    Lit(i128),
    Add(i128),
}

/// `_helpers(clean)`
fn helpers_of(clean: &[char]) -> HashMap<String, Helper> {
    let mut found = HashMap::new();
    let pat = re(&format!(
        r"(?:static\s+|inline\s+)*[\w\s*]+?\b({IDENT})\s*\(([^)]*)\)\s*{{\s*return\s+([^;{{}}]+);\s*}}"
    ));
    for hit in finditer(&pat, clean, 0, clean.len()) {
        let name = st(group(clean, &hit, 1));
        let params = strip_ws(group(clean, &hit, 2)).to_vec();
        let body = strip_ws(group(clean, &hit, 3)).to_vec();
        if params.is_empty() || params == ch("void") {
            if fullmatch(&format!(r"-?\s*{NUMBER}"), &body).is_some() {
                let squeezed: Text = body.iter().copied().filter(|&c| c != ' ').collect();
                found.insert(name, Helper::Lit(number(&squeezed)));
            }
        } else {
            let parameter = re(&format!(r"({IDENT})\s*$")).search(&params, 0);
            let add_m = parameter.as_ref().and_then(|p| {
                fullmatch(&format!(r"{}\s*\+\s*({NUMBER})", esc(group(&params, p, 1))), &body)
            });
            if let Some(a) = add_m {
                if !params.contains(&',') {
                    found.insert(name, Helper::Add(number(group(&body, &a, 1))));
                }
            }
        }
    }
    found
}

type Lin = BTreeMap<String, i128>;

struct Parser<'a> {
    tokens: Vec<Text>,
    at: usize,
    counters: &'a BTreeSet<String>,
}

fn only_const(v: &Lin) -> bool {
    v.keys().all(|k| k.is_empty())
}

impl Parser<'_> {
    fn peek(&self) -> Option<&Text> {
        self.tokens.get(self.at)
    }
    fn peek_is(&self, s: &str) -> bool {
        self.peek().is_some_and(|t| *t == ch(s))
    }
    fn take(&mut self) -> Text {
        self.at += 1;
        self.tokens[self.at - 1].clone()
    }
    fn expression(&mut self) -> Option<Lin> {
        let mut value = self.term();
        while self.peek_is("+") || self.peek_is("-") {
            let sign: i128 = if self.take() == ch("+") { 1 } else { -1 };
            let other = self.term();
            let (Some(v), Some(o)) = (value.as_ref(), other.as_ref()) else { return None };
            let mut keys: BTreeSet<&String> = v.keys().collect();
            keys.extend(o.keys());
            let mut merged = Lin::new();
            for k in keys {
                let l = *v.get(k).unwrap_or(&0);
                let r = *o.get(k).unwrap_or(&0);
                merged.insert(k.clone(), add(l, mul(sign, r)));
            }
            value = Some(merged);
        }
        value
    }
    fn term(&mut self) -> Option<Lin> {
        let mut value = self.unary();
        while self.peek_is("*") {
            self.take();
            let other = self.unary();
            let (Some(mut v), Some(mut o)) = (value.take(), other) else { return None };
            if only_const(&v) {
                std::mem::swap(&mut v, &mut o);
            }
            if !only_const(&o) {
                return None;
            }
            let factor = *o.get("").unwrap_or(&0);
            value = Some(v.into_iter().map(|(k, c)| (k, mul(c, factor))).collect());
        }
        value
    }
    fn unary(&mut self) -> Option<Lin> {
        let token = self.peek()?.clone();
        if token == ch("-") {
            self.take();
            let v = self.unary()?;
            return Some(v.into_iter().map(|(k, c)| (k, mul(c, -1))).collect());
        }
        if token == ch("+") {
            self.take();
            return self.unary();
        }
        if token == ch("(") {
            self.take();
            let v = self.expression();
            if !self.peek_is(")") {
                return None;
            }
            self.take();
            return v;
        }
        self.take();
        if fullmatch(NUMBER, &token).is_some() {
            let mut l = Lin::new();
            l.insert(String::new(), number(&token));
            return Some(l);
        }
        let name = st(&token);
        if self.counters.contains(&name) {
            let mut l = Lin::new();
            l.insert(name, 1);
            return Some(l);
        }
        None
    }
}

/// `_linear(text, counters)`
fn linear(text: &[char], counters: &BTreeSet<String>) -> Option<Lin> {
    let cleaned = sub_with(&re(&format!(r"\(\s*{CASTS}\s*\)")), text, |_, _| vec![]);
    let tokens: Vec<Text> = re(&format!(r"{NUMBER}|{IDENT}|[-+*()]"))
        .find_all(&cleaned)
        .iter()
        .map(|m| cleaned[m[0].unwrap()..m[1].unwrap()].to_vec())
        .collect();
    let joined: Text = tokens.iter().flatten().copied().collect();
    let squeezed: Text = cleaned.iter().copied().filter(|&c| !crate::scan::py_isspace(c)).collect();
    if joined != squeezed {
        return None;
    }
    let n = tokens.len();
    let mut p = Parser { tokens, at: 0, counters };
    let value = p.expression()?;
    if p.at != n {
        return None;
    }
    Some(value.into_iter().filter(|(k, c)| *c != 0 || k.is_empty()).collect())
}

/// `_blocks(clean, base, end)`
fn blocks_of(clean: &[char], base: usize, end: usize) -> Vec<(usize, usize)> {
    let (mut stack, mut out) = (vec![], vec![]);
    for (i, &c) in slice(clean, base, end).iter().enumerate() {
        if c == '{' {
            stack.push(base + i);
        } else if c == '}' {
            if let Some(s) = stack.pop() {
                out.push((s, base + i + 1));
            }
        }
    }
    out
}

fn innermost(blocks: &[(usize, usize)], at: usize) -> Option<(usize, usize)> {
    let mut best: Option<(usize, usize)> = None;
    for &b in blocks {
        if b.0 < at && at < b.1 && best.is_none_or(|x| b.1 - b.0 < x.1 - x.0) {
            best = Some(b);
        }
    }
    best
}

/// `_statement_span(clean, start, stop)`
fn statement_span(clean: &[char], start: usize, stop: usize) -> (usize, usize) {
    let line = clean[..start].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
    let tail = clean[stop.min(clean.len())..].iter().position(|&c| c == '\n').map_or(clean.len(), |i| stop + i);
    if strip_ws(&clean[line..start]).is_empty() && strip_ws(slice(clean, stop, tail)).is_empty() {
        return (line, (tail + 1).min(clean.len()));
    }
    let mut after = stop;
    while after < clean.len() && (clean[after] == ' ' || clean[after] == '\t') {
        after += 1;
    }
    (start, after)
}

#[derive(Clone)]
struct Pointer {
    name: Text,
    base: Text,
    offset: i128,
    declaration: (usize, usize),
    init: (usize, usize),
}

type Use = (usize, usize, Text);

fn index_value(text: &[char], helpers: &HashMap<String, Helper>, counters: &BTreeSet<String>) -> Option<Lin> {
    let replaced = sub_with(&re(&format!(r"\b({IDENT})\s*\(\s*\)")), text, |t, m| {
        let name = st(group(t, m, 1));
        match helpers.get(&name) {
            Some(Helper::Lit(v)) => ch(&v.to_string()),
            _ => t[m[0].unwrap()..m[1].unwrap()].to_vec(),
        }
    });
    linear(&replaced, counters)
}

type Write = (usize, usize, i128);

/// `_writes(clean, name, lo, hi)`: `None` when a write is not `+= literal`.
fn writes_of(clean: &[char], name: &[char], lo: usize, hi: usize) -> Option<Vec<Write>> {
    let n = esc(name);
    let pat = re(&format!(
        r"(?<![\w.>*&])(?:\+\+\s*{n}\b|{n}\b\s*(?:\+\+|--|[-+*/|&^]?=(?!=)|<<=|>>=))"
    ));
    let plus_re = format!(r"(?:{n}\s*\+=\s*({NUMBER})|{n}\s*\+\+|\+\+\s*{n})\s*;");
    let mut found = vec![];
    for m in finditer(&pat, slice(clean, lo, hi), 0, usize::MAX) {
        let at = lo + m[0].unwrap();
        let stop = clean[at..].iter().position(|&c| c == ';').map(|i| at + i);
        let text: &[char] = match stop {
            Some(s) => &clean[at..s + 1],
            None => &clean[0..0],
        };
        let plus = fullmatch(&plus_re, text)?;
        let n_val = if plus[2].is_some() { number(group(text, &plus, 1)) } else { 1 };
        found.push((at, stop.unwrap() + 1, n_val));
    }
    Some(found)
}

fn ends_with_star_space(seg: &[char]) -> bool {
    re(r"\*\s*$").search(seg, 0).is_some()
}

fn fold(clean: &[char], base: usize, end: usize, helpers: &HashMap<String, Helper>, pointer: &Pointer, keep: bool) -> Option<Vec<E>> {
    let q = &pointer.name;
    let init = pointer.init;
    let mut uses: Vec<Use> = vec![];
    let mut steps: Vec<Write> = vec![];
    let region_text = slice(clean, base, end);
    for m in finditer(&re(&format!(r"(?<![\w.>]){}\b", esc(q))), region_text, 0, usize::MAX) {
        let at = base + m[0].unwrap();
        if (init.0 <= at && at < init.1) || (pointer.declaration.0 <= at && at < pointer.declaration.1) {
            continue;
        }
        let tail = &clean[at..end];
        if let Some(step) = re(&format!(r"{}\s*(?:\+=\s*({NUMBER})|\+\+)\s*;", esc(q))).match_at(tail, 0) {
            let n = if step[2].is_some() { number(group(tail, &step, 1)) } else { 1 };
            steps.push((at, at + step[1].unwrap(), n));
            continue;
        }
        let use_m = re(&format!(r"{}\s*\[", esc(q))).match_at(tail, 0)?;
        let open_at = at + use_m[1].unwrap() - 1;
        let stop = close(clean, open_at, '[', ']').filter(|&s| s != 0)?;
        uses.push((at, stop, clean[open_at + 1..stop - 1].to_vec()));
    }
    if uses.is_empty() {
        return None;
    }
    let last = uses.iter().map(|u| u.1).chain(steps.iter().map(|s| s.1)).max().unwrap();
    let region = (init.1, last);
    for u in &uses {
        if region.0 > u.0 {
            return None;
        }
    }
    let blocks = blocks_of(clean, base, end);
    if !steps.is_empty() {
        return lockstep(clean, base, helpers, pointer, &uses, &steps, region, keep);
    }
    counter(clean, base, end, helpers, pointer, &uses, &blocks)
}

fn control() -> Regex {
    re(r"\b(?:case|default|break|goto|return|continue|if|else|for|while|do|switch)\b|[{}]")
}

#[allow(clippy::too_many_arguments)]
fn lockstep(
    clean: &[char],
    base: usize,
    helpers: &HashMap<String, Helper>,
    pointer: &Pointer,
    uses: &[Use],
    steps: &[Write],
    region: (usize, usize),
    keep: bool,
) -> Option<Vec<E>> {
    let p = &pointer.base;
    let k = pointer.offset;
    let writes = writes_of(clean, p, region.0, region.1)?;
    let mut paired: Vec<(Write, Write)> = vec![];
    for step in steps {
        let before: Vec<&Write> = writes
            .iter()
            .filter(|w| w.1 <= step.0 && w.2 == step.2 && !paired.iter().any(|x| x.0 == **w))
            .collect();
        let write = **before.last()?;
        if control().search(slice(clean, write.1, step.0), 0).is_some() {
            return None;
        }
        paired.push((write, *step));
    }
    if paired.len() != writes.len() {
        return None;
    }
    let mut new: Vec<E> = vec![];
    let ps = st(p);
    for (write, step) in &paired {
        let n = write.2;
        let window = slice(clean, write.1, step.0);
        if keep {
            let (a, b) = statement_span(clean, step.0, step.1);
            new.push((a, b, vec![]));
            continue;
        }
        for m in finditer(&re(&format!(r"(?<![\w.>]){}\b", esc(p))), window, 0, usize::MAX) {
            let at = write.1 + m[0].unwrap();
            let tail = slice(clean, at + p.len(), step.0);
            if let Some(index) = re(r"\s*\[").match_at(tail, 0) {
                let open_at = at + p.len() + index[1].unwrap() - 1;
                let stop = close(clean, open_at, '[', ']').filter(|&s| s != 0)?;
                let from = at + p.len() + index[1].unwrap();
                let inner = clean[from..stop - 1].to_vec();
                let stripped = strip_ws(&inner).to_vec();
                let literal = fullmatch(NUMBER, &stripped).is_some();
                let text = if literal { ch(&add(number(&stripped), n).to_string()) } else { ch(&format!("{} + {}", st(&stripped), n)) };
                new.push((from, stop - 1, text));
            } else {
                let seg = slice(clean, at.saturating_sub(2).max(base), at);
                let far = slice(clean, at.saturating_sub(12).max(base), at);
                if ends_with_star_space(seg) && re(r"[\w)\]]\s*\*\s*$").search(far, 0).is_none() {
                    let mut trimmed = seg.len();
                    while trimmed > 0 && (seg[trimmed - 1] == '*' || seg[trimmed - 1] == ' ') {
                        trimmed -= 1;
                    }
                    new.push((at - seg.len() + trimmed, at + p.len(), ch(&format!("{ps}[{n}]"))));
                } else {
                    return None;
                }
            }
        }
        let (low, high) = statement_span(clean, write.0, write.1);
        new.push((low, high, vec![]));
        new.push((step.0, step.1, if n != 1 { ch(&format!("{ps} += {n};")) } else { ch(&format!("{ps}++;")) }));
    }
    let windows: Vec<(usize, usize)> = paired.iter().map(|(w, s)| (w.1, s.0)).collect();
    for (at, stop, text) in uses {
        if keep && windows.iter().any(|&(lo, hi)| lo <= *at && *at < hi) {
            return None;
        }
        let value = index_value(text, helpers, &BTreeSet::new())?;
        if !(value.len() == 1 && value.contains_key("")) {
            return None;
        }
        new.push((*at, *stop, ch(&format!("{ps}[{}]", add(k, value[""])))));
    }
    Some(new)
}

fn counter(
    clean: &[char],
    base: usize,
    _end: usize,
    helpers: &HashMap<String, Helper>,
    pointer: &Pointer,
    uses: &[Use],
    blocks: &[(usize, usize)],
) -> Option<Vec<E>> {
    let p = &pointer.base;
    let k = pointer.offset;
    let do_re = re(r"\bdo\s*$");
    let while_re = re(r"\s*while\b");
    let loops: Vec<(usize, usize)> = blocks
        .iter()
        .copied()
        .filter(|b| {
            do_re.search(slice(clean, b.0.saturating_sub(60).max(base), b.0), 0).is_some()
                && while_re.match_at(slice(clean, b.1, b.1 + 40), 0).is_some()
                && uses.iter().all(|(at, stop, _)| b.0 < *at && *stop < b.1)
        })
        .collect();
    let mut outer: Option<(usize, usize)> = None;
    for b in &loops {
        if outer.is_none_or(|o| b.1 - b.0 < o.1 - o.0) {
            outer = Some(*b);
        }
    }
    let outer = outer?;
    let region = (pointer.init.1, outer.1);
    let writes = writes_of(clean, p, region.0, region.1)?;
    if writes.len() != 1 {
        return None;
    }
    let write = writes[0];
    let m_step = write.2;
    let mut counters: BTreeSet<String> = BTreeSet::new();
    let cast_re = re(&format!(r"\(\s*{CASTS}\s*\)"));
    let ident = re(IDENT);
    for (_, _, text) in uses {
        let cleaned = sub_with(&cast_re, text, |_, _| vec![]);
        for w in ident.find_all(&cleaned) {
            let name = st(&cleaned[w[0].unwrap()..w[1].unwrap()]);
            if !helpers.contains_key(&name) {
                counters.insert(name);
            }
        }
    }
    if counters.len() != 1 {
        return None;
    }
    let counter_name = counters.iter().next().unwrap().clone();
    let cn = ch(&counter_name);
    let steps = writes_of(clean, &cn, region.0, region.1)?;
    if steps.len() != 1 || steps[0].2 != 1 {
        return None;
    }
    if innermost(blocks, steps[0].0) != innermost(blocks, write.0) {
        return None;
    }
    let reset = finditer(
        &re(&format!(r"(?<![\w.>]){}\s*=\s*0\s*;", esc(&cn))),
        slice(clean, base, pointer.init.0),
        0,
        usize::MAX,
    );
    let last_reset = reset.last()?;
    match writes_of(clean, &cn, base + last_reset[1].unwrap(), pointer.init.0) {
        Some(w) if w.is_empty() => {}
        _ => return None,
    }
    let body = &clean[outer.0..outer.1];
    if re(r"\b(?:continue|return)\b").search(body, 0).is_some() {
        return None;
    }
    for g in re(r"\bgoto\s+(\w+)").find_all(body) {
        let label = group(body, &g, 1);
        if re(&format!(r"\b{}\s*:", esc(label))).search(body, 0).is_none() {
            return None;
        }
    }
    let ps = st(p);
    let mut new = vec![];
    let mut cs_set = BTreeSet::new();
    cs_set.insert(counter_name.clone());
    for (at, stop, text) in uses {
        if *stop > write.0 {
            return None;
        }
        let value = index_value(text, helpers, &cs_set)?;
        if value.keys().any(|key| !key.is_empty() && *key != counter_name) || *value.get(&counter_name).unwrap_or(&0) != m_step {
            return None;
        }
        new.push((*at, *stop, ch(&format!("{ps}[{}]", add(k, *value.get("").unwrap_or(&0))))));
    }
    Some(new)
}

fn declaration_re() -> Regex {
    re_m(&format!(
        r"^[ \t]*((?:register\s+)?(?:unsigned\s+)?{IDENT})[ \t]*\*[ \t]*({IDENT})[ \t]*(=[^;\n]*)?;[ \t]*\n"
    ))
}

/// `_cursors(clean, base, end, helpers, parameters)`
fn cursors(clean: &[char], base: usize, end: usize, helpers: &HashMap<String, Helper>, parameters: &[Text]) -> Vec<Pointer> {
    let region = slice(clean, base, end);
    let decls = declaration_re().find_all(region);
    let mut every: Vec<Text> = vec![];
    let mut pointers: Vec<(Text, (usize, usize))> = vec![];
    for m in &decls {
        let name = group(region, m, 2).to_vec();
        if !every.contains(&name) {
            every.push(name.clone());
        }
        if m[6].is_none() {
            let spot = (base + m[0].unwrap(), base + m[1].unwrap());
            if let Some(slot) = pointers.iter_mut().find(|x| x.0 == name) {
                slot.1 = spot;
            } else {
                pointers.push((name, spot));
            }
        }
    }
    // (a name that is declared with an initialiser later replaces its spot in `pointers` only when `not m[3]`, as above)
    for name in parameters {
        if !every.contains(name) {
            every.push(name.clone());
        }
    }
    let mut out = vec![];
    for (q, spot) in pointers {
        let inits_all = finditer(&re(&format!(r"(?<![\w.>*]){}\s*=\s*([^;=]+);", esc(&q))), region, 0, usize::MAX);
        let inits: Vec<&Vec<Option<usize>>> = inits_all
            .iter()
            .filter(|m| re(r"[=!<>]\s*$").search(slice(clean, (base + m[0].unwrap()).saturating_sub(1).max(base), base + m[0].unwrap()), 0).is_none())
            .collect();
        if inits.len() != 1 {
            continue;
        }
        let m = inits[0];
        let text = strip_ws(group(region, m, 1)).to_vec();
        let mut found: Option<(Text, i128)> = None;
        if let Some(f) = fullmatch(&format!(r"({IDENT})\s*\+\s*({NUMBER})"), &text) {
            found = Some((group(&text, &f, 1).to_vec(), number(group(&text, &f, 2))));
        } else if let Some(c) = fullmatch(&format!(r"({IDENT})\s*\(\s*({IDENT})\s*\)"), &text) {
            if let Some(Helper::Add(v)) = helpers.get(&st(group(&text, &c, 1))) {
                found = Some((group(&text, &c, 2).to_vec(), *v));
            }
        }
        let Some((p, offset)) = found else { continue };
        if !every.contains(&p) || p == q {
            continue;
        }
        out.push(Pointer {
            name: q,
            base: p,
            offset,
            declaration: spot,
            init: (base + m[0].unwrap(), base + m[1].unwrap()),
        });
    }
    out
}

/// The same second cursor read through `M2C_FIELD(q, T, k)` rather than subscripted: each read becomes `p` at
/// `offset + k` and `q`'s step goes. Only where both are byte pointers that one loop body steps by the same number after
/// every read, so `q - p` stays `offset` wherever it is read and nothing is computed differently.
fn member_reads(clean: &[char], base: usize, end: usize, pointer: &Pointer) -> Option<Vec<E>> {
    let (q, p) = (esc(&pointer.name), esc(&pointer.base));
    let whole = slice(clean, 0, end);
    for name in [&q, &p] {
        let byte = re(&format!(r"(?<![\w.>])(?:char|s8|u8|signed\s+char|unsigned\s+char|void)\s*\*\s*{name}\s*[;,)=]"));
        byte.search(whole, 0)?;
    }
    let region = slice(clean, base, end);
    let step_of = |name: &str| -> Option<(usize, usize, i128)> {
        let writes: Vec<_> = finditer(&re(&format!(r"(?<![\w.>*])(?:\+\+|--)\s*{name}\b|(?<![\w.>*]){name}\b\s*(?:\+\+|--|(?:<<|>>|[-+*/%|&^])?=(?!=))")), region, 0, usize::MAX)
            .into_iter()
            .map(|m| base + m[0].unwrap())
            .filter(|&at| !(pointer.init.0 <= at && at < pointer.init.1) && at > pointer.init.0)
            .collect();
        let &[at] = writes.as_slice() else { return None };
        let step = re(&format!(r"{name}\s*\+=\s*({NUMBER})\s*;"));
        let tail = &clean[at..end];
        let m = step.match_at(tail, 0)?;
        Some((at, at + m[1].unwrap(), number(group(tail, &m, 1))))
    };
    let (q_step, p_step) = (step_of(&q)?, step_of(&p)?);
    if q_step.2 != p_step.2 {
        return None;
    }
    let blocks = blocks_of(clean, base, end);
    let body = innermost(&blocks, q_step.0)?;
    if innermost(&blocks, p_step.0) != Some(body) || pointer.init.1 > body.0 {
        return None;
    }
    let head = slice(clean, base, body.0);
    if re(r"(?:\bdo|\bfor\s*\([^{}]*\))\s*$").search(head, 0).is_none() || re(r"\bcontinue\b").search(slice(clean, body.0, body.1), 0).is_some() {
        return None;
    }
    let first_step = q_step.0.min(p_step.0);
    let mut edits: Vec<E> = vec![];
    let read = re(&format!(r"M2C_FIELD\(\s*({q})\s*,[^,;()]*,\s*(-?\s*{NUMBER})\s*\)"));
    for m in finditer(&read, region, 0, usize::MAX) {
        let k: Text = slice(clean, base + m[4].unwrap(), base + m[5].unwrap()).iter().copied().filter(|c| !c.is_whitespace()).collect();
        if base + m[0].unwrap() < body.0 || base + m[1].unwrap() > first_step {
            return None;
        }
        let total = add(pointer.offset, signed(&k));
        let written = if total < 0 { format!("-{:#x}", -total) } else { format!("{total:#x}") };
        edits.push((base + m[2].unwrap(), base + m[3].unwrap(), pointer.base.clone()));
        edits.push((base + m[4].unwrap(), base + m[5].unwrap(), ch(&written)));
    }
    // Every other mention of `q` is its declaration, its first value or its step.
    let mentions = finditer(&re(&format!(r"(?<![\w.>]){q}\b")), region, 0, usize::MAX)
        .into_iter()
        .map(|m| base + m[0].unwrap())
        .filter(|&at| !(pointer.init.0 <= at && at < pointer.init.1) && !(pointer.declaration.0 <= at && at < pointer.declaration.1))
        .count();
    if edits.is_empty() || mentions != edits.len() / 2 + 1 {
        return None;
    }
    let span = statement_span(clean, q_step.0, q_step.1);
    edits.push((span.0, span.1, vec![]));
    Some(edits)
}

fn consistent(edits: &[E]) -> bool {
    let mut spans: Vec<(usize, usize)> = edits.iter().map(|e| (e.0, e.1)).collect();
    spans.sort();
    spans.windows(2).all(|w| w[0].1 <= w[1].0)
}

fn size_of(t: &[char]) -> Option<i128> {
    match st(t).as_str() {
        "u8" | "s8" => Some(1),
        "u16" | "s16" => Some(2),
        "u32" | "s32" | "f32" => Some(4),
        _ => None,
    }
}

fn byte_reads(q: &[char]) -> Regex {
    let qs = st(q);
    let charp = format!(r"\(\s*\(\s*\(\s*char\s*\*\s*\)\s*{qs}\s*\)\s*\+\s*{OFFSET}\s*\)");
    re(&format!(
        r"\*\s*\(\s*\(\s*({IDENT})\s*\*\s*\)\s*{charp}\s*\)|\(\s*\(\s*Field_({IDENT})\s*\*\s*\)\s*{charp}\s*\)\s*->\s*v"
    ))
}

fn signed(text: &[char]) -> i128 {
    let squeezed: Text = text.iter().copied().filter(|&c| c != ' ').collect();
    let mut a = 0;
    let mut b = squeezed.len();
    while a < b && (squeezed[a] == '(' || squeezed[a] == ')') {
        a += 1;
    }
    while b > a && (squeezed[b - 1] == '(' || squeezed[b - 1] == ')') {
        b -= 1;
    }
    let t = &squeezed[a..b];
    if t.first() == Some(&'-') {
        mul(-1, number(&t[1..]))
    } else {
        number(t)
    }
}

/// `_typed(source, name)`
fn typed(source: &[char], name: &[char]) -> Option<Text> {
    let part = view(source, name)?;
    let clean = &part.clean;
    let base = part.opening + 1;
    let end = part.end - 1;
    let body = slice(clean, base, end);
    let mut changes: Vec<E> = vec![];
    let decl_re = re_m(&format!(r"^[ \t]*(?:void|char)[ \t]*\*[ \t]*({IDENT})[ \t]*;[ \t]*\n"));
    for decl in finditer(&decl_re, body, 0, usize::MAX) {
        let q = group(body, &decl, 1).to_vec();
        let qs = st(&q);
        let init = finditer(
            &re(&format!(r"(?<![\w.>*]){qs}\s*=\s*\(\s*\(\s*char\s*\*\s*\)\s*({IDENT})\s*\)\s*\+\s*({NUMBER})\s*;")),
            body,
            0,
            usize::MAX,
        );
        if init.len() != 1 {
            continue;
        }
        let init = &init[0];
        let p = group(body, init, 1).to_vec();
        let ps = st(&p);
        let k = number(group(body, init, 2));
        let Some(ptype) = re_m(&format!(r"^[ \t]*({IDENT})[ \t]*\*[ \t]*{}[ \t]*;", esc(&p))).search(body, 0) else { continue };
        let t = group(body, &ptype, 1).to_vec();
        let Some(size) = size_of(&t) else { continue };
        let ts = st(&t);
        let mentions: BTreeSet<usize> = finditer(&re(&format!(r"(?<![\w.>]){}\b", esc(&q))), body, 0, usize::MAX)
            .iter()
            .map(|m| base + m[0].unwrap())
            .collect();
        let mut covered: BTreeSet<usize> = BTreeSet::new();
        covered.insert(base + init[0].unwrap());
        covered.insert(base + decl[2].unwrap());
        let mut edits: Vec<E> = vec![];
        let mut ok = k % size == 0;
        for m in finditer(&byte_reads(&q), body, 0, usize::MAX) {
            let (kind, offset) = if m[2].is_some() { (group(body, &m, 1), group(body, &m, 2)) } else { (group(body, &m, 3), group(body, &m, 4)) };
            let value = signed(offset);
            if st(kind) != ts || value % size != 0 {
                ok = false;
                break;
            }
            edits.push((base + m[0].unwrap(), base + m[1].unwrap(), ch(&format!("{qs}[{}]", value / size))));
            for &at in &mentions {
                if base + m[0].unwrap() <= at && at < base + m[1].unwrap() {
                    covered.insert(at);
                }
            }
        }
        for m in finditer(&re(&format!(r"(?<![\w.>*]){qs}\s*\+=\s*({NUMBER})\s*;")), body, 0, usize::MAX) {
            let n = number(group(body, &m, 1));
            if n % size != 0 {
                ok = false;
                break;
            }
            covered.insert(base + m[0].unwrap());
            let rest = &body[m[1].unwrap()..];
            let after = re(&format!(r"(\s*){ps}\s*\+=\s*({NUMBER})\s*;")).match_at(rest, 0);
            match after {
                Some(a) if number(group(rest, &a, 2)) == n / size => {
                    let ws = st(group(rest, &a, 1));
                    edits.push((
                        base + m[0].unwrap(),
                        base + m[1].unwrap() + a[1].unwrap(),
                        ch(&format!("{ps} += {};{ws}{qs} += {};", n / size, n / size)),
                    ));
                }
                _ => edits.push((base + m[0].unwrap(), base + m[1].unwrap(), ch(&format!("{qs} += {};", n / size)))),
            }
        }
        if !ok || edits.is_empty() || mentions.iter().any(|a| !covered.contains(a)) {
            continue;
        }
        edits.push((base + init[0].unwrap(), base + init[1].unwrap(), ch(&format!("{qs} = {ps} + {};", k / size))));
        let whole = &body[decl[0].unwrap()..decl[1].unwrap()];
        let swapped = re(r"(?:void|char)(?=[ \t]*\*)")
            .search(whole, 0)
            .map(|m| {
                let mut o = whole[..m[0].unwrap()].to_vec();
                o.extend(ch(&ts));
                o.extend_from_slice(&whole[m[1].unwrap()..]);
                o
            })
            .unwrap_or_else(|| whole.to_vec());
        edits.push((base + decl[0].unwrap(), base + decl[1].unwrap(), swapped));
        changes.extend(edits);
    }
    if changes.is_empty() || !consistent(&changes) {
        return None;
    }
    Some(edit(source, &changes))
}

fn variants_inner(source: &[char], name: &[char]) -> Vec<Text> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let base = part.opening + 1;
    let end = part.end - 1;
    let helpers = helpers_of(&blank(source));
    let header = &clean[..part.opening];
    let mut parameters: Vec<Text> = vec![];
    if let Some(open) = header.iter().rposition(|&c| c == '(') {
        let mut tail = rstrip(&header[open + 1..]).to_vec();
        while tail.last() == Some(&')') {
            tail.pop();
        }
        for m in re(&format!(r"\*\s*({IDENT})\s*(?:,|$)")).find_all(&tail) {
            parameters.push(group(&tail, &m, 1).to_vec());
        }
    }
    let mut folds: Vec<Vec<Vec<E>>> = vec![];
    for pointer in cursors(clean, base, end, &helpers, &parameters) {
        let amp = re(&format!(r"(?&)\s*{}\b|(?&)\s*{}\b", esc(&pointer.name), esc(&pointer.base)));
        if amp.search(slice(clean, base, end), 0).is_some() {
            continue;
        }
        let init_span = statement_span(clean, pointer.init.0, pointer.init.1);
        let drop: Vec<E> = vec![(init_span.0, init_span.1, vec![]), (pointer.declaration.0, pointer.declaration.1, vec![])];
        let moved = fold(clean, base, end, &helpers, &pointer, false);
        let kept = fold(clean, base, end, &helpers, &pointer, true);
        let members = member_reads(clean, base, end, &pointer);
        let options: Vec<Vec<E>> = [moved, kept, members]
            .into_iter()
            .flatten()
            .map(|mut f| {
                f.extend(drop.clone());
                f
            })
            .collect();
        if !options.is_empty() {
            folds.push(options);
        }
    }
    if folds.is_empty() {
        return vec![];
    }
    let mut out: Vec<Text> = vec![];
    if folds.len() > 1 {
        for choice in [0usize, usize::MAX] {
            let together: Vec<E> = folds
                .iter()
                .flat_map(|o| o[if choice == 0 { 0 } else { o.len() - 1 }].clone())
                .collect();
            if consistent(&together) {
                out.push(edit(source, &together));
            }
        }
    }
    for options in &folds {
        for f in options {
            out.push(edit(source, f));
        }
    }
    let mut result: Vec<Text> = vec![];
    for text in out {
        if !result.contains(&text) && text != source {
            result.push(text);
        }
    }
    result
}

/// `variants(source, name)`: `[(family, text)]`; `None` when a number was beyond `i128` or unreadable (keep the Python).
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    clear_overflow();
    let found = variants_inner(source, name);
    let mut found: Vec<(Text, Text)> = found.into_iter().map(|t| (ch(FAMILY), t)).collect();
    if let Some(t) = typed(source, name) {
        let seen: Vec<Text> = found.iter().map(|f| f.1.clone()).collect();
        for text in variants_inner(&t, name) {
            if !seen.contains(&text) && text != source {
                found.push((ch(FAMILY), text));
            }
        }
    }
    if overflowed() {
        return None;
    }
    Some(found)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "cursor_lockstep_fold.variants" => {
            if a.len() != 2 || a.iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |v| list(&v, |(f, t)| tuple(&[s(f), s(t)]))))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants_inner(&ch(src), &ch("f")).iter().map(|t| st(t)).collect()
    }

    const SRC: &str = "void f(u8 *a) {\n    char *p;\n    void *q;\n    s32 i;\n\n    p = a;\n    q = p + 0xA;\n    i = 4;\n    do {\n        g(M2C_FIELD(q, u8 *, -2), M2C_FIELD(q, u8 *, 0), p);\n        q += 0x60;\n        i -= 1;\n        p += 0x60;\n    } while (i != -1);\n}\n";

    #[test]
    fn reads_through_a_second_cursor_are_read_off_the_first() {
        let out = run(SRC);
        assert!(out.iter().any(|c| c.contains("M2C_FIELD(p, u8 *, 0x8), M2C_FIELD(p, u8 *, 0xa), p") && !c.contains('q') && c.contains("p += 0x60;")), "{out:?}");
    }

    #[test]
    fn cursors_that_drift_apart_or_are_read_after_a_step_are_left() {
        for src in [
            SRC.replace("q += 0x60", "q += 0x40"),
            SRC.replace("p += 0x60;\n", "p += 0x60;\n        g(M2C_FIELD(q, u8 *, 0));\n"),
            SRC.replace("i -= 1;\n", "i -= 1;\n        p = a;\n"),
            SRC.replace("    } while (i != -1);\n", "    } while (i != -1);\n    g(q);\n"),
            SRC.replace("void *q;", "s32 *q;"),
        ] {
            assert!(!run(&src).iter().any(|c| c.contains("M2C_FIELD(p, u8 *, 0x8)")), "{src}");
        }
    }
}
