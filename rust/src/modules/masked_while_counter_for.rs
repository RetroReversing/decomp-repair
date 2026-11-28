//! masked_while_counter_for.py: m2c's `while (1)` over a masked word counter, written as the narrow counter's `for` loop.
//! Complete, except that a number the Python's `int(x, 0)` rejects or that overflows 128 bits answers `ni`.
use super::csource::{blank, find};
use super::integer_repair_support::IDENT;
use super::pattern_repairs::{close, finditer, lstrip, re, rstrip, slice, slice_from};
use super::wave3_m_util::{fullmatch, grp, int0, span, sub, Caps};
use super::cs;

type Text = Vec<char>;

const FAMILY: &str = "masked_while_counter_for";
const NUM: &str = r"(?:0x[0-9A-Fa-f]+|\d+)";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `int(s, 0)`; `Err` when Python raises or the value does not fit (the caller answers `ni`).
fn num(s: &[char]) -> Result<u128, ()> {
    int0(s)?.ok_or(())
}

fn mask_type(mask: u128) -> Option<&'static str> {
    match mask {
        0xFF => Some("u8"),
        0xFFFF => Some("u16"),
        _ => None,
    }
}

/// `_bound(test, counter)`: `(mask, bound)` of `(counter & MASK) >= bound`.
fn bound(test: &[char], counter: &[char]) -> Result<Option<(u128, u128)>, ()> {
    let cast = re(r"\(\s*(?:u32|s32|int|unsigned int)\s*\)");
    let flat = sub(&re(r"[\s()]"), &[], &sub(&cast, &[], test, 0), 0);
    let pat = cs(&format!(r"{}&({NUM})>=({NUM})", st(counter)));
    match fullmatch(&[&pat], 0, &flat) {
        Some(m) => Ok(Some((num(grp(&flat, &m, 1).unwrap())?, num(grp(&flat, &m, 2).unwrap())?))),
        None => Ok(None),
    }
}

/// `_helpers(clean)`: `[(name, mask)]` in dict order (a repeated name keeps its first place, its last value).
fn helpers(clean: &[char]) -> Result<Vec<(Text, u128)>, ()> {
    let pat = re(&format!(r"\b({IDENT})\s*\(\s*{IDENT}\s+({IDENT})\s*\)\s*\{{\s*return\s+\2\s*&\s*({NUM})\s*;\s*\}}"));
    let mut found: Vec<(Text, u128)> = vec![];
    for hit in pat.find_all(clean) {
        let name = grp(clean, &hit, 1).unwrap().to_vec();
        let v = num(grp(clean, &hit, 3).unwrap())?;
        match found.iter_mut().find(|(n, _)| *n == name) {
            Some((_, x)) => *x = v,
            None => found.push((name, v)),
        }
    }
    Ok(found)
}

/// `_masked(counter, mask, helpers)`: the pattern for every spelling of the masked counter.
fn masked(counter: &str, mask: u128, helpers: &[(Text, u128)]) -> String {
    let spelled = format!(r"\(\s*{counter}\s*\)|{counter}");
    let number = format!(r"(?:0x{mask:X}|0x{mask:x}|{mask})\b");
    let core = format!(r"(?:{spelled})\s*&\s*{number}");
    let mut forms = vec![
        format!(r"\(\s*\(\s*(?:int|s32|u32)\s*\)\s*\(\s*{core}\s*\)\s*\)"),
        format!(r"\(\s*(?:int|s32|u32)\s*\)\s*\(\s*{core}\s*\)"),
        format!(r"\(\s*{core}\s*\)"),
        core,
    ];
    for (name, value) in helpers {
        if *value == mask {
            forms.push(format!(r"\b{}\s*\(\s*{counter}\s*\)", st(name)));
        }
    }
    format!("(?:{})", forms.join("|"))
}

const DECL_TYPES: &str = "u8|u16|u32|s16|s32|int|unsigned int|unsigned short|unsigned char";

/// `_declaration(body, name)`: the match of a `type name;` declaration.
fn declaration(body: &[char], name: &[char]) -> Option<Caps> {
    re(&format!(r"(?<=[;{{}}])\s*(?:{DECL_TYPES})\s+{}\s*;", st(name))).search(body, 0)
}

/// `_declaration_free(text, name)`.
fn declaration_free(text: &[char], name: &[char]) -> Text {
    match declaration(text, name) {
        None => text.to_vec(),
        Some(m) => {
            let mut o = text[..m[0].unwrap()].to_vec();
            o.extend_from_slice(&text[m[1].unwrap()..]);
            o
        }
    }
}

fn word(name: &[char]) -> String {
    format!(r"\b{}\b", st(name))
}

fn rewrite(source: &[char], clean: &[char], span_: (usize, usize), loop_: &Caps, helpers: &[(Text, u128)]) -> Result<Option<Text>, ()> {
    let counter = grp(clean, loop_, 1).unwrap().to_vec();
    let (loop_start, loop_end) = span(loop_, 0);
    let Some(end) = close(clean, loop_end - 1, '{', '}') else { return Ok(None) };
    let inner = slice(clean, loop_end, end - 1);
    let exit = re(&format!(r"(?<![\w.>])(?P<counter>{IDENT})\s*\+\+\s*;\s*if\s*\((?P<test>[^;{{}}]*)\)\s*(?:\{{\s*break\s*;\s*\}}|break\s*;)\s*$"));
    let Some(stop) = exit.search(inner, 0) else { return Ok(None) };
    if grp(inner, &stop, 1).unwrap() != &counter[..] {
        return Ok(None);
    }
    let Some((mask, bnd)) = bound(grp(inner, &stop, 2).unwrap(), &counter)? else { return Ok(None) };
    if mask_type(mask).is_none() || !(0 < bnd && bnd <= mask) {
        return Ok(None);
    }
    let cname = st(&counter);
    let mut body = slice(source, loop_end, loop_end + stop[0].unwrap()).to_vec();
    let masked_s = masked(&cname, mask, helpers);
    let masked_re = re(&masked_s);
    let head = re(&format!(r"\s*({IDENT})\s*=\s*{masked_s}\s*;")).match_at(&body, 0);
    let copy: Option<Text> = head.as_ref().map(|h| grp(&body, h, 1).unwrap().to_vec());
    if let Some(h) = &head {
        body = slice_from(&body, h[1].unwrap()).to_vec();
    }
    if re(r"\b(?:continue|goto)\b").search(&body, 0).is_some() {
        return Ok(None);
    }
    body = sub(&masked_re, &counter, &body, 0);
    if let Some(c) = &copy {
        body = sub(&re(&word(c)), &counter, &body, 0);
    }
    let (first, last) = span_;
    let before0 = slice(source, first, loop_start).to_vec();
    let mut after = sub(&masked_re, &counter, slice(source, end, last), 0);
    if let Some(c) = &copy {
        let blanked = blank(&after);
        let uses = re(&word(c)).find_all(&blanked).len();
        let mut safe = 0;
        for m in finditer(&re(&format!(r"\b{}\s*(?:<|>=)\s*({NUM})", st(c))), &blanked, 0, blanked.len()) {
            if num(grp(&blanked, &m, 1).unwrap())? < bnd {
                safe += 1;
            }
        }
        if uses != safe || re(&word(c)).search(&declaration_free(&before0, c), 0).is_some() {
            return Ok(None);
        }
        after = sub(&re(&word(c)), &counter, &after, 0);
    }
    let mut both = before0.clone();
    both.extend_from_slice(&after);
    let rest = declaration_free(&both, &counter);
    let rest_b = blank(&rest);
    let reads = re(&word(&counter)).find_all(&rest_b).len();
    let ok = re(&format!(r"\b{cname}\s*(?:<|>=)\s*{NUM}")).find_all(&rest_b).len();
    if reads > ok {
        return Ok(None);
    }
    let Some(declared) = declaration(&before0, &counter) else { return Ok(None) };
    let narrow = format!("{} {cname};", mask_type(mask).unwrap());
    let (ds, de) = span(&declared, 0);
    let dtext = &before0[ds..de];
    let lead = &dtext[..dtext.len() - lstrip(dtext).len()];
    let mut before = before0[..ds].to_vec();
    before.extend_from_slice(lead);
    before.extend(cs(&narrow));
    before.extend_from_slice(&before0[de..]);
    if let Some(c) = &copy {
        if let Some(g) = declaration(&before, c) {
            let mut b = before[..g[0].unwrap()].to_vec();
            b.extend_from_slice(&before[g[1].unwrap()..]);
            before = b;
        }
    }
    let mut out = source[..first].to_vec();
    out.extend_from_slice(&before);
    out.extend(cs(&format!("for ({cname} = 0; {cname} < {bnd}; {cname}++)\n    {{")));
    out.extend_from_slice(rstrip(&body));
    out.extend(cs("\n    }"));
    out.extend_from_slice(&after);
    out.extend_from_slice(&source[last..]);
    Ok(Some(out))
}

/// `variants(source, name)`. `Err`: the Python raises (`int(x, 0)` on a leading-zero decimal) or a number is beyond 128 bits.
pub fn variants(source: &[char], name: &[char]) -> Result<Vec<(String, Text)>, ()> {
    let Some(span_) = find(source, name) else { return Ok(vec![]) };
    let clean = blank(source);
    let helpers = helpers(&clean)?;
    let Some(opening) = (span_.0..clean.len()).find(|&i| clean[i] == '{') else { return Err(()) };
    let mut out = vec![];
    let pat = re(&format!(r"\b(?P<counter>{IDENT})\s*=\s*0\s*;\s*while\s*\(\s*1\s*\)\s*\{{"));
    for lp in finditer(&pat, &clean, opening, span_.1) {
        if let Some(child) = rewrite(source, &clean, (opening, span_.1), &lp, &helpers)? {
            out.push((FAMILY.to_string(), child));
        }
    }
    out.truncate(4);
    Ok(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "masked_while_counter_for.variants" => {
            let Ok(r) = variants(&text(a[0]), &text(a[1])) else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
