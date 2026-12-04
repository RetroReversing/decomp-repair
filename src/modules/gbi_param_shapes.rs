//! gbi_param_shapes.py: the shapes around `gbi_macro_param_cursor`'s macros that its straight rewrite of an m2c draft leaves as m2c
//! wrote them (missing parameters, narrow widths, sums in place, the cursor read first). Ported in full: `variants`, `finish`.
//! `Err` (answered `ni`) where the Python raises (a function the edits made unreadable, a `0`-prefixed decimal in `int(x, 0)`,
//! a sibling's own raise).
use super::csource::sub_with;
use super::gbi_macro_commands::{cstrip, primary, variants as macro_variants, wrapped};
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{close, finditer, re, re_m, slice};
use super::scaffold_strip;
use super::wave3_m_util::{grp, int0, strip};
use super::{cs, escape};

type Text = Vec<char>;
type R<T> = Result<T, ()>;

const FAMILY: &str = "gbi_param_shapes";
const PARAMETER_FAMILY: &str = "gbi_macro_param_cursor";
const SCALAR: &str = r"(?:s32|u32|int)";
const BLOCK: &str = r"\{ Gfx \*({IDENT}) = \(\*\(Gfx \*\*\) ({IDENT})\);";

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}
fn s_(t: &str) -> Text {
    t.chars().collect()
}
fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}
fn block_re() -> crate::pyre::Regex {
    re(&BLOCK.replace("{IDENT}", IDENT))
}
fn contains_str(t: &[char], s: &str) -> bool {
    let n = cs(s);
    t.windows(n.len()).any(|w| w == &n[..])
}
/// `re.sub(pattern, repl_fn, text, count)` over every (or the first `count`) match.
fn sub_n(r: &crate::pyre::Regex, t: &[char], count: usize, mut f: impl FnMut(&[Option<usize>]) -> Text) -> Text {
    let (mut out, mut last) = (vec![], 0);
    for (k, m) in r.find_all(t).iter().enumerate() {
        if count > 0 && k == count {
            break;
        }
        out.extend_from_slice(&t[last..m[0].unwrap()]);
        out.extend(f(m));
        last = m[1].unwrap();
    }
    out.extend_from_slice(&t[last..]);
    out
}
fn remove(r: &crate::pyre::Regex, t: &[char], count: usize) -> Text {
    sub_n(r, t, count, |_| vec![])
}
fn find_text(t: &[char], needle: &str) -> Option<usize> {
    let n = cs(needle);
    (0..t.len().saturating_sub(n.len() - 1)).find(|&i| t[i..].starts_with(&n))
}

struct Sig {
    part: View,
    start: usize,
    end: usize,
}

fn signature(source: &[char], name: &[char]) -> Option<Sig> {
    let part = view(source, name)?;
    let close_at = part.clean[..part.opening].iter().rposition(|&c| c == ')')?;
    let mut depth = 0i64;
    for i in (0..=close_at).rev() {
        depth += (part.clean[i] == ')') as i64;
        depth -= (part.clean[i] == '(') as i64;
        if depth == 0 {
            return Some(Sig { part, start: i + 1, end: close_at });
        }
    }
    None
}

fn fill_gaps(source: &[char], name: &[char]) -> R<Text> {
    let Some(sig) = signature(source, name) else { return Ok(source.to_vec()) };
    let params: Vec<Text> = source[sig.start..sig.end].split(|&c| c == ',').map(|p| strip(p).to_vec()).collect();
    let tail = re(r"\barg(\d+)$");
    let floats = re(r"\b(?:f32|f64|float|double|s64|u64)\b");
    let (mut out, mut following): (Vec<Text>, u64) = (vec![], 0);
    for param in &params {
        let Some(m) = tail.search(param, 0) else { return Ok(source.to_vec()) };
        let digits = grp(param, &m, 1).unwrap();
        if digits.len() > 15 {
            return Err(());
        }
        let number: u64 = digits.iter().collect::<String>().parse().map_err(|_| ())?;
        if number < following || floats.search(param, 0).is_some() {
            return Ok(source.to_vec());
        }
        for k in following..number {
            out.push(s_(&format!("s32 arg{k}")));
        }
        out.push(param.clone());
        following = number + 1;
    }
    if out.len() > params.len() {
        let joined: Text = out.join(&[',', ' '][..]);
        Ok(edit(source, &[(sig.start, sig.end, joined)]))
    } else {
        Ok(source.to_vec())
    }
}

fn body_of(source: &[char], name: &[char]) -> R<Text> {
    let part = view(source, name).ok_or(())?;
    Ok(source[part.opening..part.end].to_vec())
}

fn replace_body(source: &[char], name: &[char], body: &[char]) -> R<Text> {
    let part = view(source, name).ok_or(())?;
    Ok(cat(&[&source[..part.opening], body, &source[part.end..]]))
}

fn retype(source: &[char], name: &[char], param: &[char], kind: &[char]) -> R<Text> {
    let sig = signature(source, name).ok_or(())?;
    let seg = &source[sig.start..sig.end];
    let r = re(&format!(r"\b{SCALAR}(\s+{})\b", esc(param)));
    let text = sub_n(&r, seg, 0, |m| cat(&[kind, &seg[m[2].unwrap()..m[3].unwrap()]]));
    Ok(cat(&[&source[..sig.start], &text, &source[sig.end..]]))
}

fn params_of(source: &[char], name: &[char]) -> Vec<Text> {
    let Some(sig) = signature(source, name) else { return vec![] };
    let seg = strip(&source[sig.start..sig.end]).to_vec();
    re(&format!(r"\b{SCALAR}\s+({IDENT})\s*(?:,|$)")).find_all(&seg).iter().map(|m| grp(&seg, m, 1).unwrap().to_vec()).collect()
}

fn assignments(body: &[char], local: &[char]) -> usize {
    re(&format!(r"(?<![\w.>]){}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)", esc(local))).find_all(body).len()
}

fn substitute(body: &[char], local: &[char], text: &[char]) -> Text {
    let l = esc(local);
    let body = remove(&re(&format!(r"\n[ \t]*{l}\s*=(?!=)[^;]*;")), body, 1);
    let body = remove(&re(&format!(r"\n[ \t]*{SCALAR}\s+{l}\s*;")), &body, 0);
    sub_n(&re(&format!(r"(?<![\w.>])({l})\b")), &body, 0, |_| text.to_vec())
}

fn signed_halves(source: &[char], name: &[char]) -> R<Text> {
    let mut source = source.to_vec();
    for param in params_of(&source, name) {
        let body = body_of(&source, name)?;
        let p = esc(&param);
        let pair = format!(r"\(s32\) \({p} << 0x10\) >> ");
        let read = re(&format!(r"\(s16\) {p}\b|\({pair}(0x[0-9A-Fa-f]+|\d+)\)|{pair}(0x[0-9A-Fa-f]+|\d+)"));
        if read.find_all(&body).is_empty() {
            continue;
        }
        let rest = remove(&read, &body, 0);
        let low = re_m(&format!(r"^[ \t]*g[DS]P\w+\(.*?[(,] ?{p} (?:<<|\*) (?:0x[0-9a-fA-F]+|\d+)[,)]"));
        if re(&format!(r"\b{p}\b")).find_all(&rest).len() != low.find_all(&rest).len() {
            continue;
        }
        let mut failed = false;
        let replaced = sub_n(&read, &body, 0, |m| {
            let count = grp(&body, &m.to_vec(), 1).or_else(|| grp(&body, &m.to_vec(), 2));
            let shift: i128 = match count {
                None => 0,
                Some(c) => match int0(c) {
                    Ok(Some(v)) if v < (1u128 << 100) => v as i128 - 16,
                    _ => {
                        failed = true;
                        0
                    }
                },
            };
            if shift == 0 {
                param.clone()
            } else if shift < 0 {
                s_(&format!("({} * {})", param.iter().collect::<String>(), 1u128 << (-shift) as u32))
            } else {
                s_(&format!("({} >> {})", param.iter().collect::<String>(), shift))
            }
        });
        if failed {
            return Err(());
        }
        source = replace_body(&source, name, &replaced)?;
        source = retype(&source, name, &param, &cs("s16"))?;
    }
    Ok(source)
}

fn unsigned_halves(source: &[char], name: &[char]) -> R<Text> {
    let mut source = source.to_vec();
    for param in params_of(&source, name) {
        let body = body_of(&source, name)?;
        let p = esc(&param);
        let copies = re(&format!(r"(?<![\w.>])({IDENT})\s*=\s*{p} & 0xFFFF\s*;")).find_all(&body);
        if copies.len() != 1 || re(&format!(r"\b{p}\b")).find_all(&body).len() != 1 {
            continue;
        }
        let local = grp(&body, &copies[0], 1).unwrap().to_vec();
        if assignments(&body, &local) != 1 {
            continue;
        }
        let l = esc(&local);
        let lword = re(&format!(r"\b{l}\b"));
        let computed = re(&format!(r"(?<![\w.>]){IDENT}\s*=(?!=)([^;]*);")).find_all(&body).iter().any(|m| lword.search(grp(&body, m, 1).unwrap(), 0).is_some());
        if computed {
            let mut replacement = param.clone();
            replacement.extend(cs(" &= 0xFFFF;"));
            let b = sub_n(&re(&format!(r"(?<![\w.>]){l}\s*=\s*{p} & 0xFFFF\s*;")), &body, 0, |_| replacement.clone());
            let b = remove(&re(&format!(r"\n[ \t]*{SCALAR}\s+{l}\s*;")), &b, 0);
            let b = sub_n(&re(&format!(r"(?<![\w.>]){l}\b")), &b, 0, |_| param.clone());
            source = replace_body(&source, name, &b)?;
        } else {
            source = replace_body(&source, name, &substitute(&body, &local, &param))?;
            source = retype(&source, name, &param, &cs("u16"))?;
        }
    }
    Ok(source)
}

fn narrow_locals(source: &[char], name: &[char]) -> R<Text> {
    let mut source = source.to_vec();
    let first = body_of(&source, name)?;
    let found = re(&format!(r"\n[ \t]*{SCALAR}\s+({IDENT})\s*;")).find_all(&first);
    for f in found {
        let local = grp(&first, &f, 1).unwrap().to_vec();
        let mut body = body_of(&source, name)?;
        let l = esc(&local);
        let values: Vec<Text> = re(&format!(r"(?<![\w.>]){l}\s*=(?!=)\s*([^;]+);")).find_all(&body).iter().map(|m| grp(&body, m, 1).unwrap().to_vec()).collect();
        if values.len() != 1 || assignments(&body, &local) != 1 {
            continue;
        }
        let mask = re(r"(.+) & (0[xX][0-9a-fA-F]+)\Z");
        let Some(m) = mask.match_at(&values[0], 0) else { continue };
        let k = &grp(&values[0], &m, 2).unwrap()[2..];
        let kv = u128::from_str_radix(&k.iter().collect::<String>(), 16).ok();
        let e = grp(&values[0], &m, 1).unwrap().to_vec();
        if kv.is_none_or(|v| v > 0xFFFF) || !primary(&e) {
            continue;
        }
        if kv == Some(0xFFFF) {
            let inner = cstrip(&e);
            let r = re(&format!(r"(?<![\w.>])({l}\s*=\s*)[^;]+;"));
            let src = body.clone();
            body = sub_n(&r, &src, 1, |m| {
                let mut o = grp(&src, &m.to_vec(), 1).unwrap().to_vec();
                o.extend_from_slice(&inner);
                o.push(';');
                o
            });
        }
        let src = body.clone();
        body = sub_n(&re(&format!(r"\b{SCALAR}(\s+{l}\s*;)")), &src, 1, |m| cat(&[&cs("u16"), &src[m[2].unwrap()..m[3].unwrap()]]));
        source = replace_body(&source, name, &body)?;
    }
    Ok(source)
}

fn settled(source: &[char], name: &[char], read: &[char], local: &[char]) -> R<bool> {
    let body = body_of(source, name)?;
    let assigned: Vec<usize> = re(&format!(r"(?<![\w.>]){}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)", esc(read))).find_all(&body).iter().map(|m| m[0].unwrap()).collect();
    let own = re(&format!(r"(?<![\w.>]){}\s*=(?!=)", esc(local))).search(&body, 0);
    if assigned.len() > 1 {
        return Ok(false);
    }
    if !assigned.is_empty() {
        let own = own.ok_or(())?;
        if assigned.iter().any(|&at| at > own[0].unwrap()) {
            return Ok(false);
        }
    }
    Ok(re(&format!(r"\b(?:u32|unsigned(?: int)?)\s+{}\b", esc(read))).search(source, 0).is_none())
}

fn sums_in_place(source: &[char], name: &[char]) -> R<Text> {
    let mut source = source.to_vec();
    let term = format!(r"(?:{IDENT}|0[xX][0-9a-fA-F]+|\d+)");
    let total = format!(r"\(*{term}(?:\)*\s*(?:\+|-|>>)\s*\(*{term})+\)*");
    let first = body_of(&source, name)?;
    let found = re(&format!(r"\n[ \t]*({IDENT})\s*=\s*({total})\s*;")).find_all(&first);
    let hex = re(r"\b0[xX][0-9a-fA-F]+");
    for f in found {
        let (local, value) = (grp(&first, &f, 1).unwrap().to_vec(), grp(&first, &f, 2).unwrap().to_vec());
        let body = body_of(&source, name)?;
        let l = esc(&local);
        if re(&format!(r"\n[ \t]*{SCALAR}\s+{l}\s*;")).search(&body, 0).is_none() || assignments(&body, &local) != 1 {
            continue;
        }
        let stripped = remove(&hex, &value, 0);
        let reads: Vec<Text> = re(IDENT).find_all(&stripped).iter().map(|m| stripped[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
        if reads.contains(&local) {
            continue;
        }
        let mut all = true;
        for r in &reads {
            if !settled(&source, name, r, &local)? {
                all = false;
                break;
            }
        }
        if !all {
            continue;
        }
        let m = re(&format!(r"\n[ \t]*{l}\s*=\s*([^;]+);")).search(&body, 0).ok_or(())?;
        let value = strip(grp(&body, &m, 1).unwrap()).to_vec();
        let cut = find_text(&body, "{ Gfx *").map_or(body.len().saturating_sub(1), |i| i);
        if re(&format!(r"\b{l}\b")).search(&body[cut..], 0).is_none() {
            continue;
        }
        let text = if wrapped(&value) { value.clone() } else { cat(&[&['('], &value, &[')']]) };
        source = replace_body(&source, name, &substitute(&body, &local, &text))?;
    }
    let body = body_of(&source, name)?;
    let r = re(&format!(r"\(\(?({IDENT}(?: >> \d+)?)\)? - 1\) \+ 1(?=[,)])"));
    let b = sub_n(&r, &body, 0, |m| body[m[2].unwrap()..m[3].unwrap()].to_vec());
    replace_body(&source, name, &b)
}

fn sdk_line(source: &[char], name: &[char]) -> R<Text> {
    let orig = body_of(source, name)?;
    let mut body = orig.clone();
    let loads = re(&format!(r"gDPLoadTile\([^;]*?, ({IDENT}) \* [24], [^;]*?, \(\(\1 \+ ({IDENT})\) - 1\) \* [24], "));
    for load in loads.find_all(&orig) {
        let (low, width) = (grp(&orig, &load, 1).unwrap().iter().collect::<String>(), grp(&orig, &load, 2).unwrap().iter().collect::<String>());
        let whole = format!("(((({low} + {width}) - 1) - {low}) + 1)");
        let pairs = [
            (format!(r"\(s32\) \({} \+ 7\) >> 3", escape_s(&width)), format!("(({whole} + 7) >> 3)")),
            (format!(r"\(s32\) \(\({} >> 1\) \+ 7\) >> 3", escape_s(&width)), format!("((({whole} >> 1) + 7) >> 3)")),
        ];
        for (found, line) in pairs {
            let line = s_(&line);
            body = sub_n(&re(&found), &body.clone(), 0, |_| line.clone());
        }
    }
    replace_body(source, name, &body)
}

fn escape_s(s: &str) -> String {
    esc(&s_(s))
}

fn cursor_first(source: &[char], name: &[char]) -> R<Text> {
    let body = body_of(source, name)?;
    let br = block_re();
    let Some(block) = br.search(&body, 0) else { return Ok(source.to_vec()) };
    let param = grp(&body, &block, 2).unwrap().to_vec();
    if re(&format!(r"(?<![\w.>*]){}\s*[&|^+-]?=(?!=)", esc(&param))).search(&body, 0).is_some() {
        return Ok(source.to_vec());
    }
    let lead = re(&format!(r"(?:(?:\n[ \t]*)+{IDENT}\s*&?=(?!=)(?:(?!->|\*\(|\(\*)[^;])*;)+(?=(?:\n[ \t]*)+\{{ Gfx \*)")).search(&body, 0);
    let Some(lead) = lead else { return Ok(source.to_vec()) };
    let (bs, be) = (block[0].unwrap(), block[1].unwrap());
    if lead[1].unwrap() > bs {
        return Ok(source.to_vec());
    }
    let line = body[..bs].iter().rposition(|&c| c == '\n');
    let from = match line {
        Some(p) => p,
        None => body.len() - 1,
    };
    let mid: &[char] = if from < be { &body[from..be] } else { &[] };
    let out = cat(&[&body[..lead[0].unwrap()], mid, &body[lead[0].unwrap()..lead[1].unwrap()], &body[be..]]);
    replace_body(source, name, &out)
}

/// `finish(source, name)`: finished sources for a source `gbi_macro_param_cursor` wrote; the fullest first.
pub fn finish(source: &[char], name: &[char]) -> R<Vec<Text>> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let region = &source[part.opening..part.end];
    if block_re().search(region, 0).is_none() || re(r"\b(?:if|else|for|while|do|switch|goto)\b").search(slice(&part.clean, part.opening, part.end), 0).is_some() {
        return Ok(vec![]);
    }
    let widened = signed_halves(&fill_gaps(source, name)?, name)?;
    let narrowed = narrow_locals(&unsigned_halves(&widened, name)?, name)?;
    let summed = sums_in_place(&narrowed, name)?;
    let shaped = cursor_first(&summed, name)?;
    let mut out: Vec<Text> = vec![];
    for t in [sdk_line(&shaped, name)?, shaped, widened] {
        if !out.contains(&t) {
            out.push(t);
        }
    }
    Ok(out.into_iter().filter(|t| t != source).collect())
}

fn flat(source: &[char], name: &[char]) -> R<Option<Text>> {
    if view(source, name).is_none() {
        return Ok(None);
    }
    let plain = scaffold_strip::plain(source, name, &[]).ok_or(())?.filter(|t| !t.is_empty());
    let mut text = plain.unwrap_or_else(|| source.to_vec());
    let opening_re = re(r"(?<=[;{}])\s*\{");
    let decl = re_m(&format!(r"^[ \t]*(?:{IDENT}\s+)+\**\s*{IDENT}\s*;"));
    loop {
        let part = view(&text, name).ok_or(())?;
        let region = slice(&part.clean, part.opening, part.end);
        let mut edits = vec![];
        for o in opening_re.find_all(region) {
            let start = part.opening + o[1].unwrap() - 1;
            let end = close(&part.clean, start, '{', '}').ok_or(())? - 1;
            let inner = slice(&part.clean, start + 1, end);
            if part.clean.get(end) == Some(&'}') && !inner.contains(&'{') && decl.search(inner, 0).is_none() {
                edits = vec![(start, start + 1, vec![]), (end, end + 1, vec![])];
                break;
            }
        }
        if edits.is_empty() {
            return Ok(if text != source { Some(text) } else { None });
        }
        text = edit(&text, &edits);
    }
}

/// `variants(source, name, header='')`: `[(family, new_source)]`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> R<Vec<(String, Text)>> {
    let Some(sig) = signature(source, name) else { return Ok(vec![]) };
    let parameter = re(&format!(r"(?:void|s32|u32|int|Gfx)\s*\*\s*\*\s*{IDENT}\s*(?=[,)])"));
    if parameter.search(&source[..(sig.end + 1).min(source.len())], sig.start).is_none() {
        return Ok(vec![]); // only a display list cursor passed by address
    }
    let flat = flat(source, name)?;
    let mut drafts: Vec<Text> = vec![source.to_vec()];
    for start in [Some(source.to_vec()), flat] {
        let Some(start) = start.filter(|t| !t.is_empty()) else { continue };
        for (family, text) in macro_variants(&start, name, header)? {
            if family == PARAMETER_FAMILY {
                drafts.push(text);
            }
        }
    }
    let mut out: Vec<Text> = vec![];
    for d in &drafts {
        for t in finish(d, name)? {
            if !out.contains(&t) {
                out.push(t);
            }
        }
    }
    Ok(out.into_iter().map(|t| (FAMILY.to_string(), t)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "gbi_param_shapes.variants" => Some(variants(&text(a[0]), &text(a[1]), &text(a[2])).map_or("ni".into(), |v| list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))),
        "gbi_param_shapes.finish" => Some(finish(&text(a[0]), &text(a[1])).map_or("ni".into(), |v| list(&v, |t| s(t)))),
        _ => None,
    }
}
