//! reload_temp_inline.py: a local that only caches a plain memory read, written as the read itself where it is used.
//! Complete; `Err(())` (answered `ni`) only where the Python raises (it asks a `_Function` that did not find the function
//! for its temporaries, after an inlining that left the function unreadable).
use super::integer_repair_support::{edit, view, words as address_words, View};
use super::line_scan::{block_end, block_start, layout, lines, mentions, packed, words, Line};
use super::pattern_repairs::{re, re_m, rstrip, slice};
use super::wave3_m_util::{fullmatch, grp, strip};
use super::{cs, escape};
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;
type R<T> = Result<T, ()>;
type Set = BTreeSet<Text>;

const FAMILY: &str = "reload_temp_inline";
const LIMIT: usize = 12;
const TYPES: [&str; 17] = ["s8", "u8", "s16", "u16", "s32", "u32", "s64", "u64", "f32", "f64", "int", "char", "short", "long", "unsigned", "signed", "float"];

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn e(t: &[char]) -> String {
    escape(t).iter().collect()
}
fn full(p: &str, t: &[char]) -> bool {
    fullmatch(&[&cs(p)], 0, t).is_some()
}
fn norm(t: &[char]) -> Text {
    let mut out = vec![];
    for w in t.split(|c| crate::scan::py_isspace(*c)).filter(|x| !x.is_empty()) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.extend_from_slice(w);
    }
    out
}
fn is_type(w: &[char]) -> bool {
    TYPES.iter().any(|t| cs(t) == w) || w == &cs("double")[..] || w == &cs("register")[..]
}

const DEF: &str = r"(?P<t>[A-Za-z_]\w*) = (?P<e>[^;]*);";
const EFFECT: &str = r"\b(?!M2C_(?:FIELD|BITWISE)\b)[A-Za-z_]\w*\s*\(|\+\+|--|\bvolatile\b|(?<![=!<>])=(?!=)";
const CALL: &str = r"\b(?!M2C_(?:FIELD|BITWISE)\b)[A-Za-z_]\w*\s*\(";
const HEADER: &str = r"(?:if|while|for)\s*\(.*\)|else(?:\s+if\s*\(.*\))?|do";
const DECL: &str = r"(?:[A-Za-z_]\w*[ \t]+)+\**[ \t]*[A-Za-z_]\w*(?:[ \t]*,[ \t]*\**[ \t]*[A-Za-z_]\w*)*;";
const LOOP_HEAD: &str = r"do|(?:while|for)\s*\(.*\)";

/// `_DEF.fullmatch(s)`: `(t, e)`.
pub(crate) fn def(s: &[char]) -> Option<(Text, Text)> {
    let r = re(&format!("(?:{DEF})\\Z"));
    let m = r.match_at(s, 0)?;
    Some((grp(s, &m, 1)?.to_vec(), grp(s, &m, 2)?.to_vec()))
}

fn plain(x: &[char]) -> bool {
    full(r"[A-Za-z_]\w*(?:(?:->|\.)[A-Za-z_]\w*)*|-?(?:0[xX][0-9A-Fa-f]+|\d+)[uUlL]*", strip(x))
}

pub(crate) fn pure(x: &[char]) -> bool {
    re(EFFECT).search(x, 0).is_none()
}

fn header_condition(s: &[char]) -> Text {
    match re(r"(?:else\s+)?(?:if|while|for)\s*\((.*)\)\s*;?$").match_at(s, 0) {
        Some(m) => grp(s, &m, 1).unwrap().to_vec(),
        None => vec![],
    }
}

fn pure_helpers(text: &[char]) -> Vec<Text> {
    let h = re(r"\b(?:static\s+inline|inline\s+static|inline)\s+[^;{}()]*?\b(?P<name>[A-Za-z_]\w*)\s*\([^;{}()]*\)\s*\{\s*return\s+(?P<e>[^;{}]*);\s*\}");
    let mut out = vec![];
    for m in h.find_all(text) {
        let (n, x) = (grp(text, &m, 1).unwrap(), grp(text, &m, 2).unwrap());
        if pure(x) {
            out.push(n.to_vec());
        }
    }
    out
}

pub(crate) struct Func {
    pub(crate) ok: bool,
    pub(crate) part: Option<View>,
    pub(crate) helpers: Vec<Text>,
    pub(crate) body: Vec<Line>,
    pub(crate) locals: Set,
    pub(crate) declarations: BTreeSet<usize>,
    pub(crate) assigned: Set,
    /// `def` of each body line, read once: asked of every line for every temporary
    defined: Vec<Option<(Text, Text)>>,
}

fn rstrip_chars<'a>(t: &'a [char], c: char) -> &'a [char] {
    let mut b = t.len();
    while b > 0 && t[b - 1] == c {
        b -= 1;
    }
    &t[..b]
}

fn is_decl_line(s: &[char]) -> bool {
    full(DECL, s) && re(r"(?:return|goto|else|case)\b").match_at(s, 0).is_none()
}

fn idents(s: &[char]) -> Vec<Text> {
    re(r"[A-Za-z_]\w*").find_all(s).iter().map(|m| s[m[0].unwrap()..m[1].unwrap()].to_vec()).collect()
}

impl Func {
    pub(crate) fn new(source: &[char], name: &[char]) -> Func {
        let mut f = Func { ok: false, part: None, helpers: vec![], body: vec![], locals: Set::new(), declarations: BTreeSet::new(), assigned: Set::new(), defined: vec![] };
        let Some(part) = view(source, name) else { return f };
        f.ok = true;
        f.helpers = pure_helpers(slice(&part.clean, 0, part.opening));
        f.body = lines(&part, source);
        f.defined = f.body.iter().map(|l| def(l.stripped())).collect();
        let signature = slice(&part.clean, 0, part.opening);
        let lp = signature.iter().rposition(|&c| c == '(').map_or(0, |p| p + 1);
        let params = rstrip_chars(rstrip(&signature[lp..]), ')');
        let ps = strip(params);
        if !(ps.is_empty() || ps == &cs("void")[..]) {
            let r = re(r"(\w+)\s*(?:,|$)");
            for m in r.find_all(params) {
                f.locals.insert(grp(params, &m, 1).unwrap().to_vec());
            }
        }
        let mut declared = Set::new();
        for (k, line) in f.body.iter().enumerate() {
            let s = line.stripped();
            if is_decl_line(s) {
                f.declarations.insert(k);
                for n in idents(s) {
                    if !is_type(&n) {
                        declared.insert(n);
                    }
                }
            }
        }
        for line in &f.body {
            let s = line.stripped();
            if is_decl_line(s) {
                declared.remove(&idents(s)[0]);
            }
        }
        f.locals.extend(declared);
        let mut text: Text = vec![];
        for (i, l) in f.body.iter().enumerate() {
            if i > 0 {
                text.push('\n');
            }
            text.extend_from_slice(&l.text);
        }
        let amp = address_words(&text);
        f.locals = f.locals.iter().filter(|n| !amp.after_amp(n) || re(&format!(r"(?&)\s*{}\b", e(n))).search(&text, 0).is_none()).cloned().collect();
        let a1 = re(r"(?<![\w.>])([A-Za-z_]\w*)\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)");
        let a2 = re(r"(?<![\w.>])([A-Za-z_]\w*)\s*(?:\+\+|--)|(?:\+\+|--)\s*([A-Za-z_]\w*)");
        for line in &f.body {
            for m in a1.find_all(&line.text) {
                f.assigned.insert(grp(&line.text, &m, 1).unwrap().to_vec());
            }
            for m in a2.find_all(&line.text) {
                let g = grp(&line.text, &m, 1).or_else(|| grp(&line.text, &m, 2)).unwrap();
                f.assigned.insert(g.to_vec());
            }
        }
        f.part = Some(part);
        f
    }

    fn structural(&self, s: &[char]) -> bool {
        for k in ["{", "}", "else", "do"] {
            if s == &cs(k)[..] {
                return true;
            }
        }
        let t = strip(rstrip_chars(s, ';')).to_vec();
        full(HEADER, &t) && pure(&header_condition(s))
    }

    pub(crate) fn local_set(&self, s: &[char], avoid: &Set) -> bool {
        let p = format!(
            r"(?P<t>[A-Za-z_]\w*) (?:[-+*/%&|^]|<<|>>)?= (?P<e>[^;]*);|(?P<u>[A-Za-z_]\w*)(?:\+\+|--);|(?:\+\+|--)(?P<v>[A-Za-z_]\w*);"
        );
        let r = super::rx(&[&cs("(?:"), &cs(&p), &cs(r")\Z")], 0);
        let Some(m) = r.match_at(s, 0) else { return false };
        let g = |n: &str| grp(s, &m, *r.names.get(n).unwrap());
        let x = g("t").or_else(|| g("u")).or_else(|| g("v")).unwrap().to_vec();
        self.locals.contains(&x) && !avoid.contains(&x) && pure(g("e").unwrap_or(&[]))
    }

    fn quiet(&self, low: usize, high: usize, t: &[char], avoid: &Set) -> bool {
        let mut a = avoid.clone();
        a.insert(t.to_vec());
        for k in low..=high {
            let s = self.body[k].stripped();
            if !(self.structural(s) || self.local_set(s, &a)) {
                return false;
            }
        }
        true
    }

    fn jumps(&self, low: usize, high: usize) -> bool {
        let r = re(r"\b(?:continue|break|goto|return)\b|^\w+:");
        (low..=high.min(self.body.len().saturating_sub(1))).any(|k| low <= k && r.search(self.body[k].stripped(), 0).is_some())
    }

    fn reach(&self, start: usize, t: &[char], avoid: &Set, depth: usize) -> Option<(usize, Text)> {
        self.scan(start as isize - 1, t, avoid, depth)
    }

    fn header_at(&self, i: isize) -> Text {
        if i > 0 {
            self.body[i as usize - 1].stripped().to_vec()
        } else {
            vec![]
        }
    }

    fn scan(&self, mut i: isize, t: &[char], avoid: &Set, depth: usize) -> Option<(usize, Text)> {
        let body = &self.body;
        while i >= 0 {
            let iu = i as usize;
            let s = body[iu].stripped();
            if let Some((dt, de)) = def(s) {
                if dt == t {
                    return if pure(&de) && !mentions(&de, t) { Some((iu, strip(&de).to_vec())) } else { None };
                }
            }
            if s == &cs("}")[..] {
                let low = block_start(body, iu)?;
                let header = self.header_at(low as isize);
                if full(LOOP_HEAD, &header) && !self.quiet(low, iu, t, avoid) {
                    if depth > 2 || self.jumps(low, iu) {
                        return None;
                    }
                    let ran = self.scan(i - 1, t, avoid, depth + 1);
                    let entry = self.scan(if header == cs("do") { low as isize - 2 } else { low as isize - 1 }, t, avoid, depth);
                    let (ran, entry) = (ran?, entry?);
                    if norm(&ran.1) != norm(&entry.1) {
                        return None;
                    }
                    return Some(entry);
                }
                if !self.quiet(low, iu, t, avoid) {
                    if depth > 2 || self.jumps(low, iu) {
                        return None;
                    }
                    let (ran, entry);
                    if full(r"if\s*\(.*\)", &header) {
                        ran = self.scan(i - 1, t, avoid, depth + 1);
                        entry = self.scan(low as isize - 2, t, avoid, depth);
                    } else if header == cs("else") && low >= 2 && body[low - 2].stripped() == &cs("}")[..] {
                        let then = block_start(body, low - 2)?;
                        let h2 = if then > 0 { body[then - 1].stripped().to_vec() } else { vec![] };
                        if !full(r"if\s*\(.*\)", &h2) {
                            return None;
                        }
                        ran = self.scan(i - 1, t, avoid, depth + 1);
                        entry = self.scan(low as isize - 3, t, avoid, depth + 1);
                    } else {
                        return None;
                    }
                    let (ran, entry) = (ran?, entry?);
                    if norm(&ran.1) != norm(&entry.1) {
                        return None;
                    }
                    return Some(entry);
                }
                i = low as isize - 1;
                continue;
            }
            if s == &cs("{")[..] {
                let header = self.header_at(i);
                if header == cs("else") && iu >= 2 && body[iu - 2].stripped() == &cs("}")[..] {
                    let then = block_start(body, iu - 2)?;
                    let h2 = if then > 0 { body[then - 1].stripped().to_vec() } else { vec![] };
                    if !full(r"if\s*\(.*\)", &h2) {
                        return None;
                    }
                    i = then as isize - 1;
                    continue;
                }
                if full(LOOP_HEAD, &header) {
                    let closing = block_end(body, iu)?;
                    if depth > 2 || self.jumps(iu, closing) {
                        return None;
                    }
                    let mut found = if header != cs("do") { self.scan(closing as isize - 1, t, avoid, depth + 1) } else { None };
                    if header == cs("do") {
                        let tail = if closing + 1 < body.len() { body[closing + 1].stripped().to_vec() } else { vec![] };
                        if !full(r"while\s*\(.*\)\s*;", &tail) || !pure(&header_condition(&tail)) {
                            return None;
                        }
                        found = self.scan(closing as isize - 1, t, avoid, depth + 1);
                    }
                    let entry = self.scan(if header == cs("do") { i - 2 } else { i - 1 }, t, avoid, depth);
                    let (found, entry) = (found?, entry?);
                    if norm(&found.1) != norm(&entry.1) {
                        return None;
                    }
                    return Some(entry);
                }
                i -= 1;
                continue;
            }
            let mut a = avoid.clone();
            a.insert(t.to_vec());
            if self.structural(s) || self.local_set(s, &a) {
                i -= 1;
                continue;
            }
            return None;
        }
        None
    }

    fn uses(&self, t: &[char]) -> Vec<usize> {
        (0..self.body.len())
            .filter(|&k| {
                let line = &self.body[k];
                mentions(&line.text, t) && !self.declarations.contains(&k) && !self.defines(k, t)
            })
            .collect()
    }

    fn defines(&self, k: usize, t: &[char]) -> bool {
        self.defined[k].as_ref().is_some_and(|(dt, _)| dt == t)
    }

    fn defs(&self, t: &[char]) -> Vec<usize> {
        (0..self.body.len()).filter(|&k| self.defines(k, t)).collect()
    }

    fn line_ok(&self, k: usize, t: &[char]) -> bool {
        let text = &self.body[k].text;
        let mut skip: Vec<Text> = ["if", "while", "for", "sizeof", "return"].iter().map(|x| cs(x)).collect();
        skip.extend(self.helpers.iter().cloned());
        let calls: Vec<Vec<Option<usize>>> = re(CALL)
            .find_all(text)
            .into_iter()
            .filter(|m| {
                let g = &text[m[0].unwrap()..m[1].unwrap()];
                let head = g.split(|&c| c == '(').next().unwrap();
                !skip.iter().any(|x| x[..] == *strip(head))
            })
            .collect();
        if re(r"\+\+|--").search(text, 0).is_some() || calls.len() > 1 {
            return false;
        }
        if let Some(c) = calls.first() {
            let at = c[0].unwrap() + text[c[0].unwrap()..].iter().position(|&x| x == '(').unwrap();
            let (mut depth, mut end) = (0i32, None);
            for n in at..text.len() {
                depth += (text[n] == '(') as i32;
                depth -= (text[n] == ')') as i32;
                if depth == 0 {
                    end = Some(n);
                    break;
                }
            }
            return match end {
                Some(end) => re(&format!(r"(?<![\w.>]){}\b", e(t))).find_all(text).iter().all(|m| at < m[0].unwrap() && m[0].unwrap() < end),
                None => false,
            };
        }
        true
    }

    fn declared_params(&self) -> Set {
        let part = self.part.as_ref().unwrap();
        let signature = slice(&part.clean, 0, part.opening);
        let lp = match signature.iter().rposition(|&c| c == '(') {
            Some(p) => p,
            None => signature.len().saturating_sub(1),
        };
        re(r"\w+").find_all(&signature[lp..]).iter().map(|m| signature[lp..][m[0].unwrap()..m[1].unwrap()].to_vec()).collect()
    }

    fn plan(&self, t: &[char]) -> Option<Vec<(usize, usize, Text)>> {
        let defs = self.defs(t);
        if defs.is_empty() || self.declared_params().contains(t) {
            return None;
        }
        let te = e(t);
        let assign = re(&format!(r"(?<![\w.>]){te}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{te}\b|\b{te}\s*(?:\+\+|--)"));
        for (l, defined) in self.body.iter().zip(&self.defined) {
            if defined.is_none() && mentions(&l.text, t) && assign.search(&l.text, 0).is_some() {
                return None;
            }
        }
        let mut edits: Vec<(usize, usize, Text)> = vec![];
        for k in self.uses(t) {
            let line = &self.body[k];
            if !self.line_ok(k, t) {
                return None;
            }
            let found = self.reach(k, t, &Set::new(), 0)?;
            let expr = found.1;
            let names: Set = words(&expr).into_iter().filter(|w| self.assigned.contains(w) || self.locals.contains(w)).collect();
            let found = self.reach(k, t, &names, 0)?;
            if found.1 != expr {
                return None;
            }
            let head = self.body[k].stripped();
            if re(r"for\b").match_at(head, 0).is_some() {
                return None;
            }
            if full(r"while\s*\(.*\)", head) {
                let closing = if k + 1 < self.body.len() && self.body[k + 1].stripped() == &cs("{")[..] { block_end(&self.body, k + 1) } else { None };
                let closing = closing?;
                if self.jumps(k + 1, closing) {
                    return None;
                }
                let edge = self.scan(closing as isize - 1, t, &names, 0)?;
                if norm(&edge.1) != norm(&expr) {
                    return None;
                }
            }
            let text: Text = if plain(&expr) { expr.clone() } else { [cs("("), expr.clone(), cs(")")].concat() };
            for m in re(&format!(r"(?<![\w.>]){te}\b")).find_all(&line.source) {
                edits.push((line.start + m[0].unwrap(), line.start + m[1].unwrap(), text.clone()));
            }
        }
        for k in defs {
            edits.push((self.body[k].start, self.body[k].end, vec![]));
        }
        Some(edits)
    }

    fn temps(&self) -> Vec<Text> {
        // each name its lines define, and whether every one of them sets it to something pure
        let mut names: BTreeMap<&Text, bool> = BTreeMap::new();
        for (t, x) in self.defined.iter().flatten() {
            if self.locals.contains(t) && self.assigned.contains(t) {
                let all = names.entry(t).or_insert(true);
                *all = *all && pure(x);
            }
        }
        names.into_iter().filter(|&(_, all)| all).map(|(t, _)| t.clone()).collect()
    }
}

fn sub_group(pattern: &str, text: &[char], repl: impl Fn(&[char], &Vec<Option<usize>>) -> Text) -> Text {
    let mut out = vec![];
    let mut at = 0;
    for m in re(pattern).find_all(text) {
        out.extend_from_slice(&text[at..m[0].unwrap()]);
        out.extend(repl(text, &m));
        at = m[1].unwrap();
    }
    out.extend_from_slice(&text[at..]);
    out
}

fn drop_name(source: &[char], t: &[char]) -> Text {
    let te = e(t);
    let out = sub_group(&format!(r"(?m)^([ \t]*)((?:[A-Za-z_]\w*[ \t]+)+\**[ \t]*){te};[ \t]*\n"), source, |_, _| vec![]);
    let out = sub_group(
        &format!(r"(?m)^((?:[ \t]*(?:[A-Za-z_]\w*[ \t]+)+\**[ \t]*(?:\w+[ \t]*,[ \t]*)*)){te}[ \t]*,[ \t]*"),
        &out,
        |t, m| grp(t, m, 1).unwrap().to_vec(),
    );
    sub_group(
        &format!(r"(?m)^((?:[ \t]*(?:[A-Za-z_]\w*[ \t]+)+\**[ \t]*(?:\w+[ \t]*,[ \t]*)*\w+)),[ \t]*\**{te};"),
        &out,
        |t, m| {
            let mut x = grp(t, m, 1).unwrap().to_vec();
            x.push(';');
            x
        },
    )
}

fn inline_one(source: &[char], name: &[char], t: &[char], f: Option<&Func>) -> Option<Text> {
    let own;
    let f = match f {
        Some(f) => f,
        None => {
            own = Func::new(source, name);
            &own
        }
    };
    if !f.ok {
        return None;
    }
    let edits = f.plan(t)?;
    Some(drop_name(&edit(source, &edits), t))
}

fn inner(source: &[char], name: &[char]) -> R<Vec<(Text, Text)>> {
    let f = Func::new(source, name);
    if !f.ok {
        return Ok(vec![]);
    }
    let mut out: Vec<(Text, Text)> = vec![];
    let mut text = source.to_vec();
    let mut taken: Vec<Text> = vec![];
    for t in f.temps() {
        if out.len() >= LIMIT {
            break;
        }
        if let Some(child) = inline_one(source, name, &t, Some(&f)) {
            if !child.is_empty() && child != source {
                out.push((cs(FAMILY), child));
            }
        }
    }
    for _ in 0..12 {
        let mut progress = false;
        let current = Func::new(&text, name);
        if !current.ok {
            return Err(());
        }
        for t in current.temps() {
            if let Some(child) = inline_one(&text, name, &t, Some(&current)) {
                if !child.is_empty() && child != text {
                    text = child;
                    progress = true;
                    taken.push(t);
                    break;
                }
            }
        }
        if !progress {
            break;
        }
    }
    if taken.len() > 1 {
        out.push((cs(FAMILY), text));
    }
    Ok(out)
}

/// Locals whose address is only taken by discarded statements (`(void)&t;`, a fence a search left), each inlined with its
/// fences gone. `Func` keeps a local out of reach while its address is taken, so these made no child: on a 100-instruction
/// GBA function the inline paid off only together with a second rewrite (482 -> 62), and stripping the fence alone was no
/// better either, one step more than a pair search takes.
fn fenced(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let body = slice(&part.clean, part.opening, part.end);
    let fence = re(r"(?<=[;{}])\s*\(\s*void\s*\)\s*(?&)\s*([A-Za-z_]\w*)\s*;");
    let hits: Vec<(usize, usize, Text)> =
        fence.find_all(body).iter().map(|m| (part.opening + m[0].unwrap(), part.opening + m[1].unwrap(), grp(body, m, 1).unwrap().to_vec())).collect();
    let names: Set = hits.iter().map(|h| h.2.clone()).collect();
    let mut out = vec![];
    for t in names {
        let cuts: Vec<(usize, usize, Text)> = hits.iter().filter(|h| h.2 == t).map(|h| (h.0, h.1, vec![])).collect();
        if re(&format!(r"(?&)\s*{}\b", e(&t))).find_all(body).len() == cuts.len() {
            let bare = edit(source, &cuts);
            // `if (p) {` with its brace on the line is read laid out, as `variants` does
            let bare = if packed(&bare, name) { layout(&bare, name).filter(|l| !l.is_empty()).unwrap_or(bare) } else { bare };
            out.extend(inline_one(&bare, name, &t, None).filter(|child| *child != bare).map(|child| (cs(FAMILY), child)));
        }
    }
    out
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> R<Vec<(Text, Text)>> {
    let mut out = inner(source, name)?;
    let room = LIMIT.saturating_sub(out.len());
    out.extend(fenced(source, name).into_iter().take(room));
    if out.len() < LIMIT {
        let laid = if packed(source, name) { layout(source, name) } else { None };
        if let Some(laid) = laid.filter(|l| !l.is_empty()) {
            let more: Vec<(Text, Text)> = inner(&laid, name)?.into_iter().filter(|c| !out.contains(c)).take(LIMIT - out.len()).collect();
            out.extend(more);
        }
    }
    Ok(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "reload_temp_inline.variants" => Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |v| list(&v, |(f, t)| tuple(&[s(f), s(t)])))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_temp_whose_address_only_a_fence_takes_is_inlined_with_it() {
        let source = "void f(R *p) {\n    u8 t;\n    if (p != 0) {\n        (void)&t;\n        t = p->mC;\n        if (!(0x10 & t)) {\n            p->mC = (u8) (t | 0x10);\n        }\n    }\n}\n";
        let run = |source: &str| -> Vec<String> { variants(&cs(source), &cs("f")).unwrap().iter().map(|(_, t)| t.iter().collect()).collect() };
        let out = run(source);
        assert_eq!(out.len(), 1, "{out:?}");
        assert!(out[0].contains("(!(0x10 & p->mC))") && out[0].contains("p->mC = (u8) (p->mC | 0x10);"), "{}", out[0]);
        assert!(!out[0].contains("(void)") && !out[0].contains(" t;"), "{}", out[0]);
        // an address something uses keeps the local
        assert!(run(&source.replace("        t = p->mC;\n", "        t = p->mC;\n        g(&t);\n")).is_empty());
    }
}
