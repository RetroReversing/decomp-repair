//! pointer_pair_loop.py: a search loop m2c wrote with two stepped pointers and a `goto`, written as the one-pointer
//! `do`/`while` it came from. Public Python-named function: `variants(source, name)`. `Err(())` is where Python raises
//! (`int(text, 0)` on an octal-looking literal such as `010`); `dispatch` answers `ni`.
use super::csource::{strip, sub_with};
use super::integer_repair_support::{edit, view, View, IDENT, NUMBER};
use super::pattern_repairs::{finditer, group, py_int, re, re_m, slice, slice_from, span, Edit};
use crate::pyre::Regex;
use std::cell::Cell;

type Text = Vec<char>;
type R<T> = Result<T, ()>;
const FAMILY: &str = "pointer_pair_loop";

fn chars(s: &str) -> Text {
    s.chars().collect()
}

fn string(t: &[char]) -> String {
    t.iter().collect()
}

fn plain_re() -> Regex {
    re_m(r"\b(?:goto|break|continue|return|switch|do|while|for|case|default|volatile|asm|__asm__)\b|^\s*#")
}

fn label_re() -> Regex {
    re(&format!(r"(?<![\w.:?])({IDENT})\s*:(?![:=])"))
}

/// `_span(clean, at, open, close)`: the index just past the balanced group whose opener is at `at`.
fn balanced(clean: &[char], at: usize, open: char, close: char) -> Option<usize> {
    let mut depth = 0i64;
    for index in at..clean.len() {
        depth += (clean[index] == open) as i64 - (clean[index] == close) as i64;
        if depth == 0 {
            return Some(index + 1);
        }
    }
    None
}

/// `_number(text)`: `int(re.sub('[uUlL]+$', '', text), 0)`.
fn number(text: &[char]) -> R<i128> {
    let mut t = text.to_vec();
    while matches!(t.last(), Some('u') | Some('U') | Some('l') | Some('L')) {
        t.pop();
    }
    if t.len() > 1 && (t[1] == 'x' || t[1] == 'X') {
        return py_int(&t[2..], 16).ok_or(());
    }
    if t.len() > 1 && t[0] == '0' && t.iter().any(|&d| d != '0') {
        return Err(());
    }
    py_int(&t, 10).ok_or(())
}

struct Loop {
    start: usize,
    end: usize,
    cond: (usize, usize),
    then: (usize, usize),
    rest: (usize, usize),
    goto: (usize, usize),
    d: (usize, usize),
    label: Text,
}

/// `_Loop(part)`: `None` when the loop is not found or not `ok`.
fn find_loop(part: &View) -> Option<Loop> {
    let clean = &part.clean;
    let plain = plain_re();
    let labels = label_re();
    for label in finditer(&labels, clean, part.opening, part.end) {
        let (ls, le) = span(&label, 0);
        let name = group(clean, &label, 1).to_vec();
        let n = string(&name);
        let region = slice(clean, part.opening, part.end);
        if n == "default" || n == "case" || finditer(&re(&format!(r"\bgoto\s+{n}\s*;")), region, 0, region.len()).len() != 1 {
            continue;
        }
        let Some(head) = re(r"\s*if\s*\(").match_at(clean, le) else { continue };
        let cond_end = balanced(clean, head[1].unwrap() - 1, '(', ')');
        let then = cond_end.and_then(|c| re(r"\s*\{").match_at(clean, c));
        let then_end = then.as_ref().and_then(|t| balanced(clean, t[1].unwrap() - 1, '{', '}'));
        let other = then_end.and_then(|t| re(r"\s*else\s*\{").match_at(clean, t));
        let other_end = other.as_ref().and_then(|o| balanced(clean, o[1].unwrap() - 1, '{', '}'));
        let tail = other_end.and_then(|o| re(r"\s*\}").match_at(clean, o));
        let closing = match (&other, other_end) {
            (Some(o), Some(oe)) => {
                let region = slice(clean, o[1].unwrap(), oe - 1);
                re(&format!(r"\bif\s*\(([^;{{}}]*)\)\s*goto\s+{n}\s*;\s*$")).search(region, 0).map(|c| (region.to_vec(), c))
            }
            _ => None,
        };
        let (Some(_), Some((_, closing))) = (tail, closing) else { continue };
        let (other, other_end, then, then_end, cond_end) =
            (other.unwrap(), other_end.unwrap(), then.unwrap(), then_end.unwrap(), cond_end.unwrap());
        let at = other[1].unwrap();
        let lp = Loop {
            start: ls,
            end: other_end,
            cond: (head[1].unwrap(), cond_end - 1),
            then: (then[1].unwrap(), then_end - 1),
            rest: (at, at + closing[0].unwrap()),
            goto: (at + closing[0].unwrap(), other_end - 1),
            d: (at + closing[2].unwrap(), at + closing[3].unwrap()),
            label: name,
        };
        let t = slice(clean, lp.then.0, lp.then.1);
        let r = slice(clean, lp.rest.0, lp.rest.1);
        let ok = plain.search(t, 0).is_none() && plain.search(r, 0).is_none() && labels.search(t, 0).is_none() && labels.search(r, 0).is_none();
        return if ok { Some(lp) } else { None };
    }
    None
}

fn written(name: &str, text: &[char]) -> bool {
    re(&format!(r"\b{name}\s*(?:=(?!=)|[-+*/%&|^]=|<<=|>>=|\+\+|--)|(?:\+\+|--)\s*{name}\b|(?&)\s*{name}\b")).search(text, 0).is_some()
}

struct Pair {
    base: Text,
    mark: Text,
    offset: i128,
    init: (usize, usize),
}

/// `_pair(loop)`.
fn pair(part: &View, lp: &Loop) -> R<Option<Pair>> {
    let clean = &part.clean;
    let rest = slice(clean, lp.rest.0, lp.rest.1);
    let mut steps: Vec<(i128, Vec<Text>)> = vec![];
    for step in finditer(&re(&format!(r"\b({IDENT})\s*\+=\s*({NUMBER})\s*;")), rest, 0, rest.len()) {
        let amount = number(group(rest, &step, 2))?;
        let name = group(rest, &step, 1).to_vec();
        match steps.iter_mut().find(|(k, _)| *k == amount) {
            Some(slot) => slot.1.push(name),
            None => steps.push((amount, vec![name])),
        }
    }
    let before = slice(clean, part.opening, lp.start);
    let region = slice(clean, part.opening, part.end);
    let after = slice(clean, lp.end, part.end);
    let cond = slice(clean, lp.cond.0, lp.cond.1);
    for (_, names) in &steps {
        for mark in names {
            for base in names {
                if base == mark || names.iter().filter(|n| *n == mark).count() != 1 || names.iter().filter(|n| *n == base).count() != 1 {
                    continue;
                }
                let (m, b) = (string(mark), string(base));
                let init = finditer(&re(&format!(r"\b{m}\s*=\s*{b}\s*\+\s*({NUMBER})\s*;")), before, 0, before.len());
                let every = finditer(&re(&format!(r"\b{m}\s*=(?!=)")), region, 0, region.len());
                let mark_word = re(&format!(r"\b{m}\b"));
                let base_word = re(&format!(r"\b{b}\b"));
                if init.len() == 1
                    && every.len() == 1
                    && mark_word.search(after, 0).is_none()
                    && re(&format!(r"\b{m}\b|\b{b}\b")).search(cond, 0).is_none()
                    && base_word.search(after, 0).is_none()
                    && re(&format!(r"(?&)\s*(?:{m}|{b})\b")).search(region, 0).is_none()
                {
                    let amount_offset = number(group(before, &init[0], 1))?;
                    return Ok(Some(Pair { base: base.clone(), mark: mark.clone(), offset: amount_offset, init: span(&init[0], 0) }));
                }
            }
        }
    }
    Ok(None)
}

/// `_sink(text, clean, base)`.
fn sink(text: &[char], clean: &[char], base: &str) -> R<Option<Text>> {
    let mut edits: Vec<Edit> = vec![];
    let word = re(&format!(r"\b{base}\b(?!\s*\+=)"));
    let any_word = re(&format!(r"\b{base}\b"));
    let lone_before = re(r"[(,]\s*$");
    let lone_after = re(r"\s*[,)]");
    for step in finditer(&re(&format!(r"\b{base}\s*\+=\s*({NUMBER})\s*;[ \t]*")), clean, 0, clean.len()) {
        let (ss, se) = span(&step, 0);
        let before = &clean[..ss];
        let depth = before.iter().filter(|&&c| c == '{').count() as i64 - before.iter().filter(|&&c| c == '}').count() as i64;
        let (mut end, mut level) = (clean.len(), depth);
        for index in se..clean.len() {
            level += (clean[index] == '{') as i64 - (clean[index] == '}') as i64;
            if level < depth {
                end = index;
                break;
            }
        }
        edits.push((ss, se, vec![]));
        let amount = number(group(clean, &step, 1))?;
        let region = slice(clean, se, end);
        for u in finditer(&word, region, 0, region.len()) {
            let at = se + u[0].unwrap();
            let lone = lone_before.search(&clean[..at], 0).is_some() && lone_after.match_at(slice_from(clean, at + base.chars().count()), 0).is_some();
            let rep = if lone { format!("{base} + {amount}") } else { format!("({base} + {amount})") };
            edits.push((at, at + base.chars().count(), chars(&rep)));
        }
        if any_word.search(slice_from(clean, end), 0).is_some() {
            return Ok(None);
        }
    }
    Ok(Some(edit(text, &edits)))
}

/// `_fold(loop, pair)`: the new `then` and `rest` text with the mark pointer gone.
fn fold(source: &[char], part: &View, lp: &Loop, p: &Pair) -> R<Option<(Text, Text)>> {
    let (b, m) = (string(&p.base), string(&p.mark));
    let then = slice(source, lp.then.0, lp.then.1);
    let rest = slice(source, lp.rest.0, lp.rest.1);
    let then_clean = slice(&part.clean, lp.then.0, lp.then.1);
    // `then_clean.replace(f'{base} +=', '')`
    let needle = chars(&format!("{b} +="));
    let mut replaced: Text = vec![];
    let mut i = 0;
    while i < then_clean.len() {
        if then_clean[i..].starts_with(&needle) {
            i += needle.len();
        } else {
            replaced.push(then_clean[i]);
            i += 1;
        }
    }
    if written(&b, &replaced) || re(&format!(r"\b{b}\s*=(?!=)")).search(then_clean, 0).is_some() {
        return Ok(None);
    }
    let Some(sunk) = sink(then, then_clean, &b)? else { return Ok(None) };
    let failed = Cell::new(false);
    let first = sub_with(&re(&format!(r"\b{m}\s*\+\s*({NUMBER})")), &sunk, |t, c| match number(group(t, c, 1)) {
        Ok(n) => chars(&format!("{b} + {}", p.offset + n)),
        Err(()) => {
            failed.set(true);
            vec![]
        }
    });
    if failed.get() {
        return Err(());
    }
    let second_rep = chars(&format!("({b} + {})", p.offset));
    let then = sub_with(&re(&format!(r"\b{m}\b")), &first, |_, _| second_rep.clone());
    let step = re(&format!(r"\b{m}\s*\+=\s*(?:{NUMBER})\s*;[ \t]*"));
    let count = finditer(&step, rest, 0, rest.len()).len();
    let stripped = sub_with(&step, rest, |_, _| vec![]);
    if count != 1 || re(&format!(r"\b{m}\b")).search(&stripped, 0).is_some() {
        return Ok(None);
    }
    Ok(Some((then, stripped)))
}

fn declaration(part: &View, mark: &str) -> Option<(usize, usize)> {
    let region = slice(&part.clean, part.opening, part.end);
    let ty = "(?:char|u8|s8|u16|s16|u32|s32|void)";
    let m = re_m(&format!(
        r"^[ \t]*{ty}\s*\*\s*{mark}\s*;[ \t]*\n?|(?<=[;{{}} \t]){ty}\s*\*\s*{mark}\s*;[ \t]*"
    ))
    .search(region, 0)?;
    Some(span(&m, 0))
}

/// `_sentinel(source, name)`: edits that make a halfword-loaded `u32` local a `u16` local.
fn sentinel(part: &View) -> Option<Vec<Edit>> {
    let body = slice(&part.clean, part.opening, part.end);
    let decls = finditer(&re(&format!(r"(?<![\w*])(?:u32|s32|int|unsigned int)\s+({IDENT})\s*;")), body, 0, body.len());
    for decl in decls {
        let local = string(group(body, &decl, 1));
        let sets = finditer(&re(&format!(r"(?<![\w.]){local}\s*=(?!=)\s*([^;]*);")), body, 0, body.len());
        if sets.is_empty()
            || sets.iter().any(|s| re(r"(?:\*\s*\(\s*u16\s*\*\s*\)[^;]*)\Z").match_at(strip(group(body, s, 1)), 0).is_none())
        {
            continue;
        }
        if re(&format!(r"(?&)\s*{local}\b|\b{local}\s*(?:[-+*/%&|^]=|<<=|>>=|\+\+|--)|(?:\+\+|--)\s*{local}\b")).search(body, 0).is_some() {
            continue;
        }
        let casts = finditer(&re(&format!(r"\(\s*u16\s*\)\s*{local}\b")), body, 0, body.len());
        if casts.is_empty() && re(&format!(r"\b{local}\s*[!=]=\s*0[xX][fF]{{4}}\b")).search(body, 0).is_none() {
            continue;
        }
        let (ds, de) = span(&decl, 0);
        let text = string(&body[ds..de]);
        let replacement = if text.starts_with("u32") || text.starts_with("s32") || text.starts_with("int") {
            let first = text.split_whitespace().next().unwrap().to_string();
            text.replacen(&first, "u16", 1)
        } else {
            format!("u16 {local};")
        };
        let mut found: Vec<Edit> = vec![(part.opening + ds, part.opening + de, chars(&replacement))];
        for c in &casts {
            found.push((part.opening + c[0].unwrap(), part.opening + c[1].unwrap(), chars(&local)));
        }
        return Some(found);
    }
    None
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> R<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let lp = find_loop(&part);
    let pr = match &lp {
        Some(l) => pair(&part, l)?,
        None => None,
    };
    let narrow = sentinel(&part);
    let build = |do_: bool, fold_: bool, halfword: bool| -> R<Option<Text>> {
        let mut edits: Vec<Edit> = vec![];
        if do_ || fold_ {
            let Some(l) = &lp else { return Ok(None) };
            if fold_ && pr.is_none() {
                return Ok(None);
            }
            let (mut then, mut rest) = (slice(source, l.then.0, l.then.1).to_vec(), slice(source, l.rest.0, l.rest.1).to_vec());
            if fold_ {
                let p = pr.as_ref().unwrap();
                let Some(folded) = fold(source, &part, l, p)? else { return Ok(None) };
                then = folded.0;
                rest = folded.1;
                edits.push((part.opening + p.init.0, part.opening + p.init.1, vec![]));
                if let Some(m) = declaration(&part, &string(&p.mark)) {
                    edits.push((part.opening + m.0, part.opening + m.1, vec![]));
                }
            }
            let cond = string(slice(source, l.cond.0, l.cond.1));
            let text = if do_ {
                format!("do {{ if ({cond}) {{{} break; }}{}}} while ({});", string(&then), string(&rest), string(slice(source, l.d.0, l.d.1)))
            } else {
                format!("{}:\nif ({cond}) {{{}}} else {{{}{}}}", string(&l.label), string(&then), string(&rest), string(slice(source, l.goto.0, l.goto.1)))
            };
            edits.push((l.start, l.end, chars(&text)));
        }
        if halfword {
            let Some(n) = &narrow else { return Ok(None) };
            edits.extend(n.iter().cloned());
        }
        Ok(if edits.is_empty() { None } else { Some(edit(source, &edits)) })
    };
    let mut out: Vec<(String, Text)> = vec![];
    for (do_, fold_, halfword, family) in [
        (true, true, true, FAMILY),
        (true, true, false, FAMILY),
        (false, true, true, "derived_pointer_fold"),
        (true, false, true, "goto_match_break_loop"),
        (true, false, false, "goto_match_break_loop"),
        (false, true, false, "derived_pointer_fold"),
        (false, false, true, "sentinel_halfword_local"),
    ] {
        if let Some(text) = build(do_, fold_, halfword)? {
            if !text.is_empty() && text != source && out.iter().all(|(_, seen)| text != *seen) {
                out.push((family.to_string(), text));
            }
        }
    }
    Ok(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "pointer_pair_loop.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Ok(v) => list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])),
            Err(()) => "ni".to_string(),
        }),
        _ => None,
    }
}
