//! byte_test_index_split.py: a command word split into a tested byte and an index (m2c form written as the game had it).
//! Complete for every argument; where the Python would raise (a `None.end()` / `None.start()` on a missing match) the
//! answer is `ni`.
use super::integer_repair_support::{view, IDENT};
use super::pattern_repairs::{finditer, re, re_m, slice, slice_from};
use super::wave3_m_util::join;
use super::{cs, escape};
use crate::pyre::Regex;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;
type R<T> = Result<T, ()>;

const FAMILY: &str = "byte_test_index_split";
const LIMIT: usize = 8;

fn st(c: &Caps, k: usize) -> usize { c[2 * k].unwrap() }
fn en(c: &Caps, k: usize) -> usize { c[2 * k + 1].unwrap() }
fn g<'a>(t: &'a [char], c: &Caps, k: usize) -> &'a [char] { &t[st(c, k)..en(c, k)] }
fn lit(s: &str) -> Text { cs(s) }

fn rfind(t: &[char], ch: char, end: usize) -> Option<usize> {
    let end = end.min(t.len());
    t[..end].iter().rposition(|&c| c == ch)
}

/// The indent: `re.match(r'[ \t]*', text[at:]).group(0)`.
fn indent(t: &[char], at: usize) -> Text {
    slice_from(t, at).iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect()
}

fn cond_re() -> Regex {
    re(&format!(r"if \((\((\(\(u32\) ({IDENT})\) >> (?:8|0x8|0x10|16|0x18|24))\) & 0[xX][fF][fF])\)"))
}

/// `text[at:cs]` etc. with Python clipping.
fn cat(parts: &[&[char]]) -> Text { join(parts) }

/// `_flag(text, cond)`.
fn flag(text: &[char], cond: &Caps) -> R<Option<Text>> {
    let Some(head) = rfind(text, '{', st(cond, 0)) else { return Ok(None) };
    let decls = re(r"\{[ \t]*\n(?:[ \t]*(?:u8|s8|u16|s16|u32|s32|int)[ \t]+\w+[ \t]*;[ \t]*\n)*").match_at(slice_from(text, head), 0).ok_or(())?;
    let at = head + decls[1].unwrap();
    let ind = indent(text, at);
    let line = cat(&[&ind, &lit("u8 flag = "), g(text, cond, 2), &lit(";\n")]);
    Ok(Some(cat(&[slice(text, 0, at), &line, slice(text, at, st(cond, 1)), &lit("flag"), slice_from(text, en(cond, 1))])))
}

/// `_copy(text, cond, x)`.
fn copy(text: &[char], cond: &Caps, x: &[char]) -> R<Option<Text>> {
    let tail = slice_from(text, en(cond, 0));
    let xs: String = escape(x).iter().collect();
    let Some(then) = re(&format!(r"\b{xs}\s*&\s*0[xX][fF][fF]\b")).search(tail, 0) else { return Ok(None) };
    let at = rfind(text, '\n', st(cond, 0)).map_or(0, |p| p + 1);
    let ind = indent(text, at);
    let head = rfind(text, '{', st(cond, 0));
    // `text[-1:]` when there is no `{`: the match result is then ignored
    let decls = match head {
        Some(h) => re(r"\{[ \t]*\n").match_at(slice_from(text, h), 0),
        None => None,
    };
    let (Some(head), Some(decls)) = (head, decls) else { return Ok(None) };
    let use_ = en(cond, 0) + then[0].unwrap();
    let out = cat(&[slice(text, 0, use_), &lit("idx & 0xFF"), slice_from(text, en(cond, 0) + then[1].unwrap())]);
    let ins = cat(&[&ind, &lit("idx = "), x, &lit(";\n")]);
    let out = cat(&[slice(&out, 0, at), &ins, slice_from(&out, at)]);
    let d = head + decls[1].unwrap();
    let decl = cat(&[&ind, &lit("u8 idx;\n")]);
    Ok(Some(cat(&[slice(&out, 0, d), &decl, slice_from(&out, d)])))
}

fn index_patterns(o: &str) -> (Regex, Regex) {
    let first = re(&format!(r"\*\(\((\w+) \*\) \(\(\(char \*\) \({o} \+ ({IDENT})\)\) \+ (0[xX][0-9a-fA-F]+|\d+)\)\)"));
    let second = re(&format!(r"\*\(\((\w+) \*\) \(\(\(char \*\) \(&({IDENT})\)\) \+ {o}\)\)"));
    (first, second)
}

/// `_index(text, x)`.
fn index(text: &[char], x: &[char]) -> R<Option<Text>> {
    let xs: String = escape(x).iter().collect();
    let Some(scale) = re_m(&format!(r"^[ \t]*({IDENT})\s*=\s*{xs}\s*\*\s*2\s*;[ \t]*\n")).search(text, 0) else { return Ok(None) };
    let o = g(text, &scale, 1);
    let os: String = escape(o).iter().collect();
    let rest = slice_from(text, scale[1].unwrap());
    let (first_re, second_re) = index_patterns(&os);
    let (Some(first), Some(_)) = (first_re.search(rest, 0), second_re.search(rest, 0)) else { return Ok(None) };
    let new_first = cat(&[&lit("(("), g(rest, &first, 1), &lit(" *) ((char *) "), g(rest, &first, 2), &lit(" + "), g(rest, &first, 3), &lit("))["), x, &lit("]")]);
    let out = cat(&[slice(rest, 0, st(&first, 0)), &new_first, slice_from(rest, en(&first, 0))]);
    let second = second_re.search(&out, 0).ok_or(())?;
    let new_second = cat(&[&lit("(("), g(&out, &second, 1), &lit(" *) &"), g(&out, &second, 2), &lit(")["), x, &lit("]")]);
    let out2 = cat(&[slice(&out, 0, st(&second, 0)), &new_second, slice_from(&out, en(&second, 0))]);
    let s0 = st(&second, 0);
    let brk = lit("break;");
    let upto = match super::pattern_repairs::find_text(slice_from(&out2, s0), &brk, 0) {
        Some(_) => super::pattern_repairs::find_text(&out2, &brk, s0).unwrap(),
        None => out2.len(),
    };
    if re(&format!(r"\b{os}\b")).search(slice(&out2, 0, upto), 0).is_some() { return Ok(None); }
    Ok(Some(cat(&[slice(text, 0, st(&scale, 0)), &out2])))
}

/// `variants(source, name, header='')`; `None` when the Python raises.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    run(source, &part).ok()
}

fn run(source: &[char], part: &super::integer_repair_support::View) -> R<Vec<(Text, Text)>> {
    let (lo, hi) = (part.opening + 1, part.end - 1);
    let cre = cond_re();
    let mut out = vec![];
    for cond in finditer(&cre, source, lo, hi) {
        let before = slice(source, st(&cond, 0).saturating_sub(400).max(lo), st(&cond, 0));
        let gs: String = escape(g(source, &cond, 3)).iter().collect();
        let Some(idx) = re_m(&format!(r"^[ \t]*({IDENT})\s*=\s*\(\(u32\) {gs}\) >> (?:0x10|16)\s*;")).search(before, 0) else { continue };
        let x: Text = g(before, &idx, 1).to_vec();
        let brk = lit("break;");
        let region_end = match super::pattern_repairs::find_text(source, &brk, en(&cond, 0)) {
            None => hi,
            Some(p) => p + 600,
        };
        let region = slice(source, 0, region_end);
        let tail = slice_from(source, region_end);
        let a = flag(region, &cond)?;
        let b = copy(region, &cond, &x)?;
        let c = index(region, &x)?;
        let mut steps: Vec<Text> = vec![];
        if let (Some(_), Some(_), Some(c)) = (&a, &b, &c) {
            let whole = c.clone();
            let m = cre.search(&whole, lo);
            let whole = match m { Some(m) => copy(&whole, &m, &x)?, None => None };
            let m = match &whole { Some(w) => cre.search(w, lo), None => None };
            let whole = match (&whole, m) { (Some(w), Some(m)) => flag(w, &m)?, _ => None };
            if let Some(w) = whole { steps.push(w); }
        }
        steps.extend([a, b, c].into_iter().flatten());
        for text in steps {
            out.push((lit(FAMILY), cat(&[&text, tail])));
            if out.len() >= LIMIT { return Ok(out); }
        }
    }
    Ok(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "byte_test_index_split.variants" => {
            let Some(v) = variants(&text(a[0]), &text(a[1])) else { return Some("ni".into()) };
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
