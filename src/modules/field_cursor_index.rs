//! field_cursor_index.py: a cursor stepped through a record's pointer array, written back as the indexed `for` loop.
//! Public: [`variants`]`(source, name, header)`. `Err(())` (answered `ni`) only where the Python raises (`int(x, 0)` rejects a
//! decimal literal with a leading zero) or the value exceeds 128 bits, or `scaffold_strip.strip` hands back (its own `ni`).
use super::csource::{blank, find, sub};
use super::pattern_repairs::{close, re, re_m, slice};
use super::scaffold_strip;
use super::wave3_m_util::{fullmatch, int0, strip};
use super::{cs, escape};
use crate::scan::py_isspace;

type Text = Vec<char>;
type R<T> = Result<T, ()>;

const FAMILY: &str = "field_cursor_index";
const STRIPPED: &str = "field_cursor_index_strip";
const ID: &str = r"[A-Za-z_]\w*";
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|\d+)";

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn e(t: &[char]) -> String {
    escape(t).iter().collect()
}
fn full(p: &str, t: &[char]) -> Option<Vec<Option<usize>>> {
    fullmatch(&[&cs(p)], 0, t)
}
fn g<'a>(t: &'a [char], m: &[Option<usize>], k: usize) -> &'a [char] {
    &t[m[2 * k].unwrap()..m[2 * k + 1].unwrap()]
}
fn go<'a>(t: &'a [char], m: &[Option<usize>], k: usize) -> Option<&'a [char]> {
    match (m[2 * k], m[2 * k + 1]) {
        (Some(a), Some(b)) => Some(&t[a..b]),
        _ => None,
    }
}
fn int_auto(t: &[char]) -> R<u128> {
    int0(t)?.ok_or(())
}

fn scalar_size(w: &str) -> Option<i128> {
    Some(match w {
        "s8" | "u8" | "char" | "void" => 1,
        "s16" | "u16" | "short" => 2,
        "s32" | "u32" | "int" | "f32" | "float" => 4,
        _ => return None,
    })
}

fn step(var: &[char]) -> String {
    let v = e(var);
    format!(r"(?:{v}\s*\+=\s*1|{v}\s*\+\+|\+\+\s*{v}|{v}\s*=\s*{v}\s*\+\s*1)\s*;")
}

/// `_size(declaration)`: byte size of what a declaration's text declares, or `None`.
fn size(declaration: &[char]) -> Option<i128> {
    let text = sub(&re(r"\b(?:extern|static|const|volatile|struct|register|unsigned)\b"), declaration, &cs(" "));
    if text.contains(&'*') {
        return Some(4);
    }
    let last = text.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()).last()?;
    scalar_size(&st(last))
}

/// `_member(text, record, member)`: `(element size, length)` of `member[N]` in the struct named or typedef'd `record`.
fn member(text: &[char], record: &[char], member: &[char]) -> R<Option<(i128, u128)>> {
    let blocks = re(&format!(r"(?:typedef\s+)?struct\s*({ID})?\s*\{{"));
    let field = re(&format!(r"([^;{{}}]*?)\b{}\s*\[\s*({NUMBER})\s*\]\s*;", e(member)));
    for block in blocks.find_all(text) {
        let Some(end) = close(text, block[1].unwrap() - 1, '{', '}').filter(|&c| c != 0) else { continue };
        let alias = re(&format!(r"\s*({ID})\s*;")).match_at(&text[end.min(text.len())..], 0);
        let alias_name = alias.as_ref().map(|a| g(&text[end..], a, 1));
        let first = go(text, &block, 1);
        if Some(record) != first && Some(record) != alias_name {
            continue;
        }
        let region = slice(text, block[1].unwrap(), end);
        if let Some(f) = field.find_all(region).first() {
            return Ok(match size(g(region, f, 1)) {
                Some(s) => Some((s, int_auto(g(region, f, 2))?)),
                None => None,
            });
        }
    }
    Ok(None)
}

/// `_literal_step(text)`.
fn literal_step(text: &[char]) -> R<Option<i128>> {
    if let Some(m) = full(&format!(r"\s*({NUMBER})[uUlL]*\s*"), text) {
        return Ok(Some(int_auto(g(text, &m, 1))? as i128));
    }
    Ok(full(r"\s*sizeof\s*\(\s*([\w \t*]+?)\s*\)\s*", text).and_then(|m| size(g(text, &m, 1))))
}

fn counter_start_is_zero(clean: &[char], counter: &[char], loop_start: usize) -> bool {
    let c = e(counter);
    let pat = re(&format!(r"(?<![\w.>])({c})\s*(?:([-+*/|&^]|<<|>>)?=(?!=)|\+\+|--)|(?:\+\+|--)\s*{c}\b"));
    let Some(last) = pat.find_all(&clean[..loop_start]).pop() else { return false };
    if re(&format!(r"{c}\s*=\s*0[uUlL]*\s*[;,]")).match_at(&clean[last[0].unwrap()..], 0).is_none() {
        return false;
    }
    let mut depth = 0i64;
    for &ch in slice(clean, last[1].unwrap(), loop_start) {
        depth += (ch == '{') as i64 - (ch == '}') as i64;
        if depth < 0 {
            return false;
        }
    }
    true
}

fn word_count(name: &[char], t: &[char]) -> usize {
    re(&format!(r"\b{}\b", e(name))).find_all(t).len()
}

fn variants_one(source: &[char], name: &[char], header: &[char]) -> R<Vec<(String, Text)>> {
    let Some(span) = find(source, name) else { return Ok(vec![]) };
    let clean = blank(source);
    let mut types = header.to_vec();
    types.push('\n');
    types.extend_from_slice(source);
    let types_clean = blank(&types);
    let mut out = vec![];
    let region = slice(&clean, span.0, span.1);
    for d in re(r"\bdo\s*\{").find_all(region) {
        let start = span.0 + d[0].unwrap();
        let opening = span.0 + d[1].unwrap() - 1;
        let Some(end) = close(&clean, opening, '{', '}').filter(|&c| c != 0) else { continue };
        let after = slice(&clean, end, span.1);
        let Some(tail) = re(&format!(r"\s*while\s*\(\s*({ID})\s*<\s*\(?\s*({NUMBER}[uUlL]*)\s*\)?\s*\)\s*;")).match_at(after, 0) else { continue };
        let bound_text = g(after, &tail, 2);
        let trimmed: Text = {
            let mut t = bound_text.to_vec();
            while t.last().is_some_and(|c| "uUlL".contains(*c)) {
                t.pop();
            }
            t
        };
        let bound = int_auto(&trimmed)?;
        if bound < 1 {
            continue;
        }
        let counter = g(after, &tail, 1).to_vec();
        let loop_end = end + tail[1].unwrap();
        let before = slice(&clean, span.0, start);
        let init_re = re(&format!(
            r"(?:(?:[A-Za-z_][\w \t]*?)\s*\*\s*)?\b({ID})\s*=\s*(?:\(\s*[\w \t]*\*\s*\)\s*)?({ID})\s*;[ \t]*\n?\s*$"
        ));
        let Some(init) = init_re.search(before, 0) else { continue };
        let (cursor, base) = (g(before, &init, 1).to_vec(), g(before, &init, 2).to_vec());
        if cursor == counter || cursor == base {
            continue;
        }
        let body = slice(&clean, opening + 1, end - 1);
        let cu = e(&cursor);
        let steps = re(&format!(r"\b{cu}\s*\+=\s*([^;]+?)\s*;\s*$")).find_all(body);
        let Some(step0) = steps.first() else { continue };
        let stride = literal_step(g(body, step0, 1))?;
        let count = re(&step(&counter)).find_all(body);
        let (Some(stride), true) = (stride.filter(|&s| s != 0), count.len() == 1) else { continue };
        let inner = &body[..step0[0].unwrap()];
        let (cs0, ce0) = (count[0][0].unwrap(), count[0][1].unwrap());
        let mut counted: Text = inner[..cs0.min(inner.len())].to_vec();
        counted.extend(std::iter::repeat(' ').take(ce0 - cs0));
        counted.extend_from_slice(if ce0 < inner.len() { &inner[ce0..] } else { &[] });
        let ct = e(&counter);
        let ba = e(&base);
        if re(r"\b(?:continue|break|goto)\b").search(inner, 0).is_some()
            || re(&format!(r"\b{ct}\b")).search(&counted, 0).is_some()
            || re(&format!(r"\b{ba}\s*(?:[-+*/|&^]?=(?!=)|\+\+|--)|(?:&|\+\+|--)\s*{ba}\b")).search(inner, 0).is_some()
            || re(&format!(r"\b{cu}\b")).search(slice(&clean, loop_end, span.1), 0).is_some()
        {
            continue;
        }
        if !counter_start_is_zero(&clean, &counter, start) {
            continue;
        }
        let mut replace: Option<Vec<(usize, usize, Text)>> = Some(vec![]);
        let base_decl = re(&format!(r"\b({ID})\s*\*+\s*{ba}\b")).search(&types_clean, 0);
        let typed = re(&format!(
            r"\(\s*\(\s*(?:volatile\s+)?(?:struct\s+)?({ID})\s*\*\s*\)\s*{cu}\s*\)\s*->\s*({ID})\s*\[\s*0\s*\]"
        ));
        let field = re(&format!(r"M2C_FIELD\(\s*{cu}\s*,\s*([^,()]+?)\s*,\s*({NUMBER})\s*\)"));
        for u in typed.find_all(inner) {
            let (record, mem) = (g(inner, &u, 1), g(inner, &u, 2));
            let shape = member(&types_clean, record, mem)?;
            let bad = match shape {
                None => true,
                Some((sz, len)) => sz != stride || bound > len || base_decl.is_none() || g(&types_clean, base_decl.as_ref().unwrap(), 1) != record,
            };
            if bad {
                replace = None;
                break;
            }
            let mut t = base.clone();
            t.extend(cs("->"));
            t.extend_from_slice(mem);
            t.push('[');
            t.extend_from_slice(&counter);
            t.push(']');
            replace.as_mut().unwrap().push((opening + 1 + u[0].unwrap(), opening + 1 + u[1].unwrap(), t));
        }
        let Some(mut replace) = replace else { continue };
        for u in field.find_all(inner) {
            let mut t = cs("M2C_FIELD(");
            t.extend_from_slice(&base);
            t.extend(cs(", "));
            t.extend_from_slice(g(inner, &u, 1));
            t.extend(cs(", "));
            t.extend_from_slice(g(inner, &u, 2));
            t.extend(cs(" + "));
            t.extend_from_slice(&counter);
            t.extend(cs(&format!(" * {stride})")));
            replace.push((opening + 1 + u[0].unwrap(), opening + 1 + u[1].unwrap(), t));
        }
        if replace.is_empty() || replace.len() != word_count(&cursor, inner) {
            continue;
        }
        replace.push((opening + 1 + cs0, opening + 1 + ce0, vec![]));
        replace.push((opening + 1 + step0[0].unwrap(), opening + 1 + step0[1].unwrap(), vec![]));
        replace.sort();
        replace.reverse();
        let mut body_src: Text = slice(source, opening + 1, end - 1).to_vec();
        for (lo, hi, new) in &replace {
            let mut t = slice(&body_src, 0, lo - opening - 1).to_vec();
            t.extend_from_slice(new);
            t.extend_from_slice(slice(&body_src, hi - opening - 1, body_src.len()));
            body_src = t;
        }
        body_src = sub(&re(r"\n[ \t]*\n"), &body_src, &['\n']);
        let line_start = source[..start].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let indent: Text = source[line_start..].iter().copied().take_while(|&c| c == ' ' || c == '\t').collect();
        let mut loop_t = cs("for (");
        for p in [&counter[..], &cs(" = 0; "), &counter, &cs(" < "), bound_text, &cs("; "), &counter, &cs("++) {")] {
            loop_t.extend_from_slice(p);
        }
        let mut b = body_src.clone();
        while b.last().is_some_and(|&c| py_isspace(c)) {
            b.pop();
        }
        loop_t.extend(b);
        loop_t.push('\n');
        loop_t.extend(indent);
        loop_t.push('}');
        let init_start = span.0 + init[0].unwrap();
        let declaration = re(r"(?:[A-Za-z_][\w \t]*?)\s*\*").match_at(&clean[init_start..], 0).is_some();
        let mut result: Text = source[..init_start].to_vec();
        result.extend(loop_t);
        result.extend_from_slice(&source[loop_end..]);
        if !declaration {
            let decl = re_m(&format!(r"^[ \t]*[A-Za-z_][\w \t]*?\s*\*\s*{cu}\s*;[ \t]*\n"));
            if let Some(m) = decl.search(&result, 0) {
                let mut gone = result[..m[0].unwrap()].to_vec();
                gone.extend_from_slice(&result[m[1].unwrap()..]);
                if gone != result && word_count(&cursor, &blank(&gone)) == 0 {
                    result = gone;
                }
            }
        }
        out.push((FAMILY.to_string(), result));
    }
    let _ = strip;
    Ok(out)
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> R<Vec<(String, Text)>> {
    let found = variants_one(source, name, header)?;
    let mut result = found.clone();
    for (_, text) in &found {
        let plain = scaffold_strip::strip(text, name, header).ok_or(())?;
        if let Some(p) = plain {
            if !p.is_empty() && p != *text {
                result.push((STRIPPED.to_string(), p));
            }
        }
    }
    result.truncate(6);
    Ok(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "field_cursor_index.variants" => {
            let header = a.get(2).map_or(vec![], |h| text(h));
            Some(variants(&text(a[0]), &text(a[1]), &header).map_or("ni".into(), |v| list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)]))))
        }
        _ => None,
    }
}
