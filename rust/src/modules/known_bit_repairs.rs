//! known_bit_repairs.py: bounded low-zero-bit masks from range-proven scalar initializers.
//! `variants(source, name, header, arch)` returns `[(family, new_source)]`. `None` (`ni`, keep the Python): a literal
//! in a `&=` update or a multiplier exceeds 128 bits (Python integers are unbounded).
use super::call_lifetime_repairs::block_path;
use super::csource::sub;
use super::integer_abi::scalar;
use super::integer_repair_support::{edit, integer, View, IDENT, INTEGER, NUMBER};
use super::pattern_repairs::{finditer, group, lstrip, py_int, re, re_m, rstrip, slice, span};
use super::repair_source_view::read;
use super::value_range_repairs::bounds;
use super::{cs, escape};
use std::collections::HashMap;

type Text = Vec<char>;
const FAMILY: &str = "known_zero_mask";
const LIMIT: usize = 6;

struct Decl {
    start: usize,
    end: usize,
    name: Text,
    rhs: Text,
}

struct Ctx<'a> {
    part: &'a View,
    context: &'a [char],
    arch: Option<&'a [char]>,
    macros: Vec<Text>,
    decls: Vec<Decl>,
}

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn sat(v: i128) -> i64 {
    v.clamp(i64::MIN as i128, i64::MAX as i128) as i64
}

impl Ctx<'_> {
    /// `declaration(var, at)`; the inner `None` is Python's `None`, the outer `None` is `ni`.
    fn declaration(&self, var: &[char], at: usize) -> Option<Option<usize>> {
        let part = self.part;
        let v = esc(var);
        let matches: Vec<usize> = (0..self.decls.len()).filter(|&i| self.decls[i].name == var && part.opening < self.decls[i].start && self.decls[i].start < at).collect();
        if matches.len() != 1 {
            return Some(None);
        }
        let d = &self.decls[matches[0]];
        let tail = slice(&part.clean, d.end, at);
        let update = re(&format!(r"\b{v}\s*&=\s*{NUMBER}\s*;"));
        let updates = finditer(&update, tail, 0, tail.len());
        for m in &updates {
            let upto = d.end + m[0].unwrap();
            let last = rstrip(slice(&part.clean, 0, upto)).last().copied();
            if !matches!(last, None | Some(';') | Some('{') | Some('}')) || block_path(part, upto) != block_path(part, d.start) {
                return Some(None);
            }
        }
        let tail = sub(&update, tail, &[]);
        if re(&format!(r"\b{INTEGER}\s+\**\s*{v}\b")).find_all(part.body()).len() != 1 {
            return Some(None);
        }
        if re(&format!(r"(?<!&)&(?!&)\s*\(*\s*{v}\b")).search(part.body(), 0).is_some() {
            return Some(None);
        }
        if re(&format!(r"\b{v}\s*(?:[+\-*/%&|^]?=(?!=)|\+\+|--)|(?:\+\+|--)\s*\b{v}\b")).search(&tail, 0).is_some() {
            return Some(None);
        }
        let (inner, outer) = (block_path(part, at), block_path(part, d.start));
        if inner.len() < outer.len() || inner[..outer.len()] != outer[..] {
            return Some(None);
        }
        let words = re(IDENT).find_all(slice(&part.clean, d.start, at));
        let span_text = slice(&part.clean, d.start, at);
        if words.iter().any(|w| self.macros.contains(&group(span_text, w, 0).to_vec())) {
            return Some(None);
        }
        Some(Some(matches[0]))
    }

    fn interval(&self, expr: &[char], at: usize, depth: usize) -> Option<Option<(i64, i64)>> {
        if depth > 4 {
            return Some(None);
        }
        let stripped = lstrip(rstrip(expr));
        let cast = re(&format!(r"(?:\(\s*({INTEGER})\s*\)\s*({IDENT}))\Z")).match_at(stripped, 0);
        if let Some(c) = cast {
            let abi = scalar(group(stripped, &c, 1), self.context, self.arch, &[]);
            if let Some((bits, signed)) = abi {
                let var = esc(group(stripped, &c, 2));
                if !signed && (bits == 8 || bits == 16) && re(&format!(r"\b{INTEGER}\s+{var}\s*[;=]")).search(self.part.body(), 0).is_some() {
                    return Some(Some((0, (1i64 << bits) - 1)));
                }
            }
            return Some(None);
        }
        let mut known: HashMap<String, (i64, i64)> = HashMap::new();
        let words = re(IDENT).find_all(expr);
        let mut seen: Vec<Text> = vec![];
        for w in &words {
            let word = group(expr, w, 0).to_vec();
            if seen.contains(&word) {
                continue;
            }
            seen.push(word.clone());
            let Some(di) = self.declaration(&word, at)? else { return Some(None) };
            let d = &self.decls[di];
            let Some(mut value) = self.interval(&d.rhs, d.start, depth + 1)? else { return Some(None) };
            let w_esc = esc(&word);
            let tail = slice(&self.part.clean, d.end, at);
            let ups = finditer(&re(&format!(r"\b{w_esc}\s*&=\s*({NUMBER})\s*;")), tail, 0, tail.len());
            if !ups.is_empty() {
                let mut low = value.1;
                for u in &ups {
                    low = low.min(sat(integer(group(tail, u, 1))?));
                }
                value = (0, low);
            }
            known.insert(word.iter().collect(), value);
        }
        Some(bounds(expr, &known))
    }
}

pub fn variants(source: &[char], name: &[char], header: &[char], arch: Option<&[char]>) -> Option<Vec<(String, Text)>> {
    let Some(part) = read(source, name) else { return Some(vec![]) };
    let mut context = header.to_vec();
    context.push('\n');
    context.extend_from_slice(source);
    if re(r"\b(?:volatile|asm|__asm__|goto)\b").search(part.body(), 0).is_some() {
        return Some(vec![]);
    }
    let mut macros: Vec<Text> = vec![];
    for m in re_m(&format!(r"^\s*#\s*define\s+({IDENT})")).find_all(&context) {
        let w = group(&context, &m, 1).to_vec();
        if !macros.contains(&w) {
            macros.push(w);
        }
    }
    let decl_re = re(&format!(r"\b({INTEGER})\s+({IDENT})\s*=\s*([^;{{}}]+);"));
    let mut decls = vec![];
    let mut types = vec![];
    for m in finditer(&decl_re, &part.clean, 0, part.clean.len()) {
        types.push(group(&part.clean, &m, 1).to_vec());
        decls.push(Decl { start: m[0].unwrap(), end: m[1].unwrap(), name: group(&part.clean, &m, 2).to_vec(), rhs: group(&part.clean, &m, 3).to_vec() });
    }
    let ctx = Ctx { part: &part, context: &context, arch, macros, decls };
    let mut result: Vec<(String, Text)> = vec![];
    for (i, d) in ctx.decls.iter().enumerate() {
        if !(part.opening < d.start && d.start < part.end) {
            continue;
        }
        let Some((bits, _)) = scalar(&types[i], &context, arch, &[]) else { continue };
        if bits != 32 {
            continue;
        }
        let Some(b) = ctx.interval(&d.rhs, d.start, 0)? else { continue };
        if b.0 < 0 || b.1 > 0x7fffffff {
            continue;
        }
        let mult = re(&format!(r"\s*(.+)\s*\*\s*({NUMBER})\s*\Z")).match_at(&d.rhs, 0);
        let shift = re(r"\s*(.+)\s*<<\s*(\d+)\s*\Z").match_at(&d.rhs, 0);
        let factor: i128 = if let Some(m) = &mult {
            integer(group(&d.rhs, m, 2))?
        } else if let Some(m) = &shift {
            match py_int(group(&d.rhs, m, 2), 10) {
                Some(n) if n < 31 => 1i128 << n,
                _ => 1,
            }
        } else {
            1
        };
        let zeros = if factor > 0 { factor.trailing_zeros() } else { 0 };
        if !(1..=8).contains(&zeros) {
            continue;
        }
        let mask: u64 = 0xffffffff ^ ((1u64 << zeros) - 1);
        let var = esc(&d.name);
        let tail_end = part.end;
        let region = slice(&part.clean, d.end, tail_end);
        for u in finditer(&re(&format!(r"\b{var}\s*<<\s*(\d+)")), region, 0, region.len()) {
            let at = d.end + u[0].unwrap();
            if py_int(group(region, &u, 1), 10).map_or(true, |n| n >= 32) || ctx.declaration(&d.name, at)?.is_none() {
                continue;
            }
            let mut text = cs("(");
            text.extend_from_slice(&d.name);
            text.extend(format!(" & {:#x}u)", mask).chars());
            result.push((FAMILY.to_string(), edit(source, &[(at, at + d.name.len(), text)])));
        }
        for u in finditer(&re(&format!(r"\b{var}\s*&\s*({NUMBER})")), region, 0, region.len()) {
            let at = d.end + u[0].unwrap();
            if integer(group(region, &u, 1))? != mask as i128 || ctx.declaration(&d.name, at)?.is_none() {
                continue;
            }
            let (_, e) = span(&u, 0);
            let mut text = cs("((unsigned int)");
            text.extend_from_slice(&d.name);
            text.push(')');
            result.push((FAMILY.to_string(), edit(source, &[(at, d.end + e, text)])));
        }
    }
    let mut out: Vec<(String, Text)> = vec![];
    for r in result {
        if !out.contains(&r) {
            out.push(r);
        }
    }
    out.truncate(LIMIT);
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "known_bit_repairs.variants" => {
            let arch = if a[3] == "none" { None } else { Some(text(a[3])) };
            Some(match variants(&text(a[0]), &text(a[1]), &text(a[2]), arch.as_deref()) {
                Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
                None => "ni".into(),
            })
        }
        _ => None,
    }
}
