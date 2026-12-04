//! equality_ladder_chain.py: m2c's tree of `==`/`!=` tests on one value, written back as the `if` / `else if` chain it came from.
//! Public (Python names): [`variants`]`(source, name) -> Result<Vec<(family, text)>, Bail>`, [`FAMILY`], [`FAMILIES`].
//! `Err(Bail)` (answered `ni`): a literal beyond `i128`. A `_Decline` in the Python is the empty answer.
use super::cs;
use super::csource::sub;
use super::goto_structure_repairs::Arena;
use super::integer_repair_support::view;
use super::pattern_repairs::{close, group, re, re_m};
use super::wave21a_util::{encode, esc, st, Bail, Text};
use super::wave24a_util::fullmatch;

pub const FAMILY: &str = "equality_ladder_chain";
pub const FAMILIES: [&str; 1] = [FAMILY];
const MIN_VALUES: usize = 3;
const MAX_VALUES: usize = 16;
const MAX_STATEMENTS: usize = 400;
const MAX_STEPS: usize = 2000;
const ID: &str = r"[A-Za-z_]\w*";
const NUMBER: &str = r"-?(?:0[xX][0-9A-Fa-f]+|[1-9]\d*|0)[uU]?";
const INTEGER: &str = r"(?:(?:unsigned|signed)\s+(?:char|short|int|long)|unsigned|signed|[su](?:8|16|32)|char|short|int|long)";
const WIDE: &str = r"(?:s32|int|long|signed(?:\s+(?:int|long))?)";

/// A decline (empty answer) or a hand-back.
enum Stop {
    Decline,
    Bail,
}
impl From<Bail> for Stop {
    fn from(_: Bail) -> Stop {
        Stop::Bail
    }
}

fn test_re() -> String {
    format!(r"\s*({ID})\s*(==|!=)\s*({NUMBER})\s*")
}

/// `int(text.rstrip('uU'), 0)`.
fn literal(text: &[char]) -> Result<i128, Bail> {
    let mut t = text;
    while matches!(t.last(), Some('u' | 'U')) {
        t = &t[..t.len() - 1];
    }
    let (neg, rest) = if t.first() == Some(&'-') { (true, &t[1..]) } else { (false, t) };
    let hex = rest.len() >= 2 && rest[0] == '0' && (rest[1] == 'x' || rest[1] == 'X');
    let (digits, base) = if hex { (&rest[2..], 16u32) } else { (rest, 10u32) };
    if digits.is_empty() {
        return Err(Bail);
    }
    let mut v: i128 = 0;
    for &c in digits {
        let d = c.to_digit(base).ok_or(Bail)?;
        v = v.checked_mul(base as i128).and_then(|x| x.checked_add(d as i128)).ok_or(Bail)?;
    }
    Ok(if neg { -v } else { v })
}

/// `_number(text)`: the 32-bit word a literal compares as.
fn number(text: &[char]) -> Result<i128, Bail> {
    Ok(literal(text)? & 0xFFFF_FFFF)
}

fn written(name: &[char], text: &[char]) -> bool {
    let n = esc(name);
    re(&format!(
        r"(?<![\w.>]){n}\s*(?:\+\+|--|(?:<<|>>|[+*/%&|^\-])?=(?!=))|(?:\+\+|--)\s*{n}\b|(?<!&)&\s*{n}\b"
    ))
    .search(text, 0)
    .is_some()
}

struct Constant {
    name: Text,
    start: usize,
    end: usize,
    value: Option<Text>,
}

/// `_constant_locals(clean, body_start, body_end)`.
fn constant_locals(clean: &[char], body_start: usize, body_end: usize) -> Result<Vec<Constant>, Bail> {
    let body = &clean[body_start..body_end];
    let mut found: Vec<Constant> = vec![];
    let pattern = re_m(&format!(r"^[ \t]*({INTEGER})\s+({ID})\s*(?:=\s*({NUMBER})\s*)?;[ \t]*\n?"));
    for hit in pattern.find_all(body) {
        let name = group(body, &hit, 2).to_vec();
        let n = esc(&name);
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        let mut rest = body.to_vec();
        for c in rest.iter_mut().take(he).skip(hs) {
            *c = ' ';
        }
        if re(&format!(r"(?<!&)&\s*{n}\b|(?:\+\+|--)\s*{n}\b|(?<![\w.>]){n}\s*(?:\+\+|--|(?:<<|>>|[+*/%&|^\-])=)")).search(&rest, 0).is_some() {
            continue;
        }
        let sets = re(&format!(r"(?<![\w.>]){n}\s*=(?!=)")).find_all(&rest).len();
        let literals = re(&format!(r"(?:^|[;{{}}:])\s*{n}\s*=\s*{NUMBER}\s*;")).find_all(&rest).len();
        let value = hit[6].map(|_| group(body, &hit, 3).to_vec());
        if sets != literals || !(sets > 0 || value.is_some()) {
            continue;
        }
        let mut values: Vec<Text> = value.iter().cloned().collect();
        for m in re(&format!(r"(?<![\w.>]){n}\s*=\s*({NUMBER})\s*;")).find_all(&rest) {
            values.push(group(&rest, &m, 1).to_vec());
        }
        let ty = group(body, &hit, 1);
        if fullmatch(WIDE, ty).is_none() {
            let mut ok = true;
            for v in &values {
                let x = literal(v)?;
                if !(0 <= x && x <= 127) {
                    ok = false;
                    break;
                }
            }
            if !ok {
                continue;
            }
        }
        let c = Constant { name: name.clone(), start: body_start + hs, end: body_start + he, value };
        match found.iter_mut().find(|f| f.name == name) {
            Some(f) => *f = c,
            None => found.push(c),
        }
    }
    Ok(found)
}

/// A position: a block (`None` is the top-level run from the first `if`, `Some(l)` an arena list) and an index in it.
type Blk = Option<usize>;
type Pos = (Blk, usize);

struct Tree<'a> {
    source: &'a [char],
    clean: &'a [char],
    arena: &'a Arena,
    top: Vec<usize>,
    selector: Text,
    constants: &'a [Constant],
    spelled: &'a [(i128, Text)],
    /// label name to its position chain `((block, i), *follow)`.
    labels: Vec<(Text, Vec<Pos>)>,
}

impl<'a> Tree<'a> {
    fn block(&self, b: Blk) -> &[usize] {
        match b {
            None => &self.top,
            Some(l) => &self.arena.lists[l],
        }
    }

    fn index(&mut self, blk: Blk, follow: &[Pos]) -> Result<(), Stop> {
        let stmts = self.block(blk).to_vec();
        for (i, &s) in stmts.iter().enumerate() {
            let mut here = vec![(blk, i)];
            here.extend_from_slice(follow);
            let kind = self.arena.sts[s].kind;
            if kind == "label" {
                let n = self.arena.sts[s].name.clone().unwrap();
                if self.labels.iter().any(|l| l.0 == n) {
                    return Err(Stop::Decline);
                }
                self.labels.push((n, here));
            } else if kind == "if" {
                let mut after = vec![(blk, i + 1)];
                after.extend_from_slice(follow);
                let (then, other) = (self.arena.sts[s].then.clone(), self.arena.sts[s].other.clone());
                for part in [then, other].into_iter().flatten() {
                    self.index(Some(part.list), &after)?;
                }
            } else if kind != "simple" && kind != "goto" {
                return Err(Stop::Decline);
            }
        }
        Ok(())
    }

    fn spelled_of(&self, v: i128) -> &[char] {
        &self.spelled.iter().find(|s| s.0 == v).unwrap().1
    }

    fn run(&self, value: Option<i128>, literal_: bool, env: &[(Text, Option<Text>)]) -> Result<Vec<Text>, Stop> {
        let mut out: Vec<Text> = vec![];
        let mut stack: Vec<Pos> = vec![(None, 0)];
        let mut steps = 0;
        let mut env: Vec<(Text, Option<Text>)> = env.to_vec();
        let test_p = test_re();
        let set_p = format!(r"\s*({ID})\s*=\s*({NUMBER})\s*;");
        while let Some((blk, i)) = stack.pop() {
            let stmts = self.block(blk);
            if i >= stmts.len() {
                continue;
            }
            steps += 1;
            if steps > MAX_STEPS {
                return Err(Stop::Decline);
            }
            let s = &self.arena.sts[stmts[i]];
            stack.push((blk, i + 1));
            match s.kind {
                "if" => {
                    let (c0, c1) = s.cond.unwrap();
                    let ctext = &self.clean[c0..c1];
                    let Some(test) = fullmatch(&test_p, ctext) else { return Err(Stop::Decline) };
                    if group(ctext, &test, 1) != self.selector.as_slice() {
                        return Err(Stop::Decline);
                    }
                    let equal = match value {
                        Some(v) => number(group(ctext, &test, 3))? == v,
                        None => false,
                    };
                    let part = if equal == (group(ctext, &test, 2) == ['=', '=']) { &s.then } else { &s.other };
                    if let Some(p) = part {
                        stack.push((Some(p.list), 0));
                    }
                }
                "goto" => {
                    let target = s.target.as_ref().and_then(|t| self.labels.iter().find(|l| l.0 == *t));
                    let Some(target) = target else { return Err(Stop::Decline) };
                    let (tb, ti) = target.1[0];
                    if self.arena.sts[self.block(tb)[ti]].start < s.start {
                        return Err(Stop::Decline);
                    }
                    stack = target.1[1..].iter().rev().copied().collect();
                    stack.push((tb, ti + 1));
                }
                "simple" => {
                    let code = &self.clean[s.start..s.end];
                    if let Some(setting) = fullmatch(&set_p, code) {
                        let n = group(code, &setting, 1);
                        if self.constants.iter().any(|c| c.name == n) {
                            let v = group(code, &setting, 2).to_vec();
                            match env.iter_mut().find(|e| e.0 == n) {
                                Some(e) => e.1 = Some(v),
                                None => env.push((n.to_vec(), Some(v))),
                            }
                            continue;
                        }
                    }
                    if written(&self.selector, code) || declaration(code) {
                        return Err(Stop::Decline);
                    }
                    out.push(self.text(s.start, s.end, code, if literal_ { value } else { None }, &env)?);
                    if re(r"\s*return\b").match_at(code, 0).is_some() {
                        return Ok(out);
                    }
                }
                _ => {}
            }
        }
        Ok(out)
    }

    fn text(&self, start: usize, end: usize, code: &[char], value: Option<i128>, env: &[(Text, Option<Text>)]) -> Result<Text, Stop> {
        let mut edits: Vec<(usize, usize, Text)> = vec![];
        for c in self.constants {
            for hit in re(&format!(r"(?<![\w.>]){}\b", esc(&c.name))).find_all(code) {
                let number = env.iter().find(|e| e.0 == c.name).and_then(|e| e.1.clone());
                let Some(number) = number else { return Err(Stop::Decline) };
                let rep = if number.first() == Some(&'-') {
                    let mut t = cs("(");
                    t.extend_from_slice(&number);
                    t.push(')');
                    t
                } else {
                    number
                };
                edits.push((hit[0].unwrap(), hit[1].unwrap(), rep));
            }
        }
        if let Some(v) = value {
            let pat = format!(r"(?<![=!<>+\-*/%&|^])=\s*(?:\(\s*{ID}\s*\**\s*\)\s*)?({})\s*;", esc(&self.selector));
            if let Some(read) = re(&pat).search(code, 0) {
                edits.push((read[2].unwrap(), read[3].unwrap(), self.spelled_of(v).to_vec()));
            }
        }
        let mut text = self.source[start..end].to_vec();
        edits.sort();
        for (a, b, new) in edits.into_iter().rev() {
            let mut t = text[..a.min(text.len())].to_vec();
            t.extend(new);
            t.extend_from_slice(&text[b.min(text.len())..]);
            text = t;
        }
        Ok(super::csource::strip(&text).to_vec())
    }
}

fn declaration(code: &[char]) -> bool {
    re(&format!(
        r"\s*(?!return\b|goto\b|else\b)(?:(?:static|const|volatile|register|struct|union|enum|unsigned|signed)\s+)*{ID}(?:\s+|\s*\*+\s*)(?={ID}\s*[;=,\[]){ID}"
    ))
    .match_at(code, 0)
    .is_some()
}

fn arm(lines: &[Text], pad: &[char]) -> Text {
    let mut out = vec![];
    for l in lines {
        out.extend_from_slice(pad);
        out.extend(cs("    "));
        out.extend_from_slice(l);
        out.push('\n');
    }
    out
}

fn indent(source: &[char], at: usize) -> Text {
    let start = source[..at].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    let lead = &source[start..at];
    if lead.iter().all(|&c| crate::scan::py_isspace(c)) { lead.to_vec() } else { cs("    ") }
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Result<Vec<(&'static str, Text)>, Bail> {
    match variants_inner(source, name) {
        Ok(r) => Ok(r),
        Err(Stop::Decline) => Ok(vec![]),
        Err(Stop::Bail) => Err(Bail),
    }
}

fn variants_inner(source: &[char], name: &[char]) -> Result<Vec<(&'static str, Text)>, Stop> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let Some(end) = close(&part.clean, part.opening, '{', '}').filter(|&e| e != 0) else { return Ok(vec![]) };
    let mut arena = Arena::empty();
    let Ok(root) = arena.parse(&part.clean, part.opening + 1, end - 1) else { return Ok(vec![]) };
    let function = arena.lists[root].clone();
    let clean = &part.clean;
    let Some(first) = function.iter().position(|&s| arena.sts[s].kind == "if") else { return Ok(vec![]) };
    let cond_of = |s: usize| {
        let (a, b) = arena.sts[s].cond.unwrap();
        &clean[a..b]
    };
    let test_p = test_re();
    let ctext = cond_of(function[first]);
    let Some(test) = fullmatch(&test_p, ctext) else { return Ok(vec![]) };
    let selector = group(ctext, &test, 1).to_vec();
    let sel = esc(&selector);
    let header = &clean[..part.opening];
    let body = &clean[part.opening..end];
    let owned = re(&format!(r"{}\s*\([^()]*\b{sel}\s*[,)]", esc(name))).search(header, 0).is_some()
        || re_m(&format!(r"^[ \t]*(?:{INTEGER}|{ID}\s*\*+)\s*{sel}\s*[;=]")).search(body, 0).is_some();
    if !owned || re(&format!(r"(?<!&)&\s*{sel}\b|\bvolatile\b[^;\n]*\b{sel}\b")).search(body, 0).is_some() {
        return Ok(vec![]);
    }
    let tail: Vec<usize> = function[first..].to_vec();
    let mut values: Vec<i128> = vec![];
    let mut spelled: Vec<(i128, Text)> = vec![];
    for (s, _) in arena.walked(&tail) {
        if arena.sts[s].kind != "if" {
            continue;
        }
        let ct = cond_of(s);
        let Some(found) = fullmatch(&test_p, ct) else { return Ok(vec![]) };
        if group(ct, &found, 1) != selector.as_slice() {
            return Ok(vec![]);
        }
        let value = number(group(ct, &found, 3))?;
        if !spelled.iter().any(|x| x.0 == value) {
            values.push(value);
            spelled.push((value, group(ct, &found, 3).to_vec()));
        }
    }
    if !(MIN_VALUES <= values.len() && values.len() <= MAX_VALUES) {
        return Ok(vec![]);
    }
    let mut constants = constant_locals(clean, part.opening + 1, end - 1)?;
    constants.retain(|c| c.name != selector);
    let mut env: Vec<(Text, Option<Text>)> = constants.iter().map(|c| (c.name.clone(), c.value.clone())).collect();
    let mut removed: Vec<(usize, usize)> = constants.iter().map(|c| (c.start, c.end)).collect();
    let set_p = format!(r"\s*({ID})\s*=\s*({NUMBER})\s*;");
    for &s in &function[..first] {
        let st_ = &arena.sts[s];
        let code = &clean[st_.start..st_.end];
        if st_.kind != "simple" {
            return Ok(vec![]);
        }
        let setting = fullmatch(&set_p, code);
        let setname = setting.as_ref().map(|m| group(code, m, 1).to_vec()).filter(|n| constants.iter().any(|c| c.name == *n));
        if let (Some(n), Some(m)) = (setname, &setting) {
            let v = group(code, m, 2).to_vec();
            match env.iter_mut().find(|e| e.0 == n) {
                Some(e) => e.1 = Some(v),
                None => env.push((n, Some(v))),
            }
            let ls = source[..st_.start].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
            removed.push((ls, st_.end + (source.get(st_.end) == Some(&'\n')) as usize));
        } else {
            let inside = constants.iter().any(|c| c.start <= st_.start && st_.start < c.end);
            if !inside && constants.iter().any(|c| re(&format!(r"(?<![\w.>]){}\b", esc(&c.name))).search(code, 0).is_some()) {
                return Ok(vec![]);
            }
        }
    }
    let mut tree = Tree { source, clean, arena: &arena, top: tail.clone(), selector: selector.clone(), constants: &constants, spelled: &spelled, labels: vec![] };
    tree.index(None, &[])?;
    let first_start = arena.sts[function[first]].start;
    let pad = indent(source, first_start);
    let last_end = arena.sts[*function.last().unwrap()].end;
    let mut result: Vec<(&'static str, Text)> = vec![];
    let squash = re(r"\{\n(?:[ \t]*\n)+");
    for literal_ in [true, false] {
        // `_chain`
        let mut runs: Vec<(Option<i128>, Vec<Text>)> = vec![];
        for v in values.iter().map(|v| Some(*v)).chain([None]) {
            runs.push((v, tree.run(v, literal_, &env)?));
        }
        for r in runs.iter_mut() {
            if r.1.last().map_or(false, |l| *l == cs("return;")) {
                r.1.pop();
            }
        }
        if runs.iter().map(|r| r.1.len()).sum::<usize>() > MAX_STATEMENTS {
            return Err(Stop::Decline);
        }
        let none_run = runs.last().unwrap().1.clone();
        let arms: Vec<i128> = values.iter().copied().filter(|v| runs.iter().find(|r| r.0 == Some(*v)).unwrap().1 != none_run).collect();
        if arms.len() < MIN_VALUES {
            return Err(Stop::Decline);
        }
        let mut chain: Text = vec![];
        for v in &arms {
            if chain.is_empty() {
                chain.extend(cs("if"));
            } else {
                chain.extend_from_slice(&pad);
                chain.extend(cs("} else if"));
            }
            chain.extend(cs(&format!(" ({} == {}) {{\n", st(&selector), st(tree.spelled_of(*v)))));
            chain.extend(arm(&runs.iter().find(|r| r.0 == Some(*v)).unwrap().1, &pad));
        }
        if !none_run.is_empty() {
            chain.extend_from_slice(&pad);
            chain.extend(cs("} else {\n"));
            chain.extend(arm(&none_run, &pad));
        }
        chain.extend_from_slice(&pad);
        chain.push('}');
        let mut text = source[..first_start].to_vec();
        text.extend(chain);
        text.extend_from_slice(&source[last_end..]);
        let mut rem = removed.clone();
        rem.sort();
        for (a, b) in rem.into_iter().rev() {
            let mut t = text[..a.min(text.len())].to_vec();
            t.extend_from_slice(&text[b.min(text.len())..]);
            text = t;
        }
        let text = sub(&squash, &text, &cs("{\n"));
        if text != source && result.iter().all(|(_, o)| *o != text) {
            result.push((FAMILY, text));
        }
    }
    Ok(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::text;
    match name {
        "equality_ladder_chain.variants" => {
            if a.len() != 2 || a.iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            Some(match variants(&text(a[0]), &text(a[1])) {
                Ok(r) => encode(&r),
                Err(_) => "ni".into(),
            })
        }
        _ => None,
    }
}
