//! void_sum_return.py: a stored sum the parameter keeps, and a `void` function that hands back that sum plus a constant.
//! `variants` answers `None` (keep the Python) when the target's `addiu $v0` constant is one Python's `int(text, 0)` rejects
//! (a decimal with a leading zero), or the source has no `}` before the function's end.
use super::csource::{rfind_char, splitlines};
use super::integer_repair_support::{edit, view, View, IDENT, NUMBER};
use super::pattern_repairs::{finditer, group, re, re_m, rstrip, span};
use super::{cs, escape, rx};
use crate::pyre::{Regex, DOTALL};
use crate::scan::py_isspace;

const FAMILY_ACCUMULATE: &str = "stored_sum_param_accumulate";
const FAMILY_RETURN: &str = "void_sum_return";
type S = Vec<char>;
type Edits = Vec<(usize, usize, S)>;

fn chars(s: &str) -> S {
    s.chars().collect()
}

fn strip(t: &[char]) -> &[char] {
    let a = t.iter().position(|&c| !py_isspace(c)).unwrap_or(t.len());
    let b = t.iter().rposition(|&c| !py_isspace(c)).map_or(a, |p| p + 1);
    &t[a..b]
}

/// `_params`: the parameter names of the definition between `part_start` and its opening brace.
fn params(clean: &[char], part_start: usize, opening: usize) -> Vec<S> {
    let head = &clean[part_start..opening];
    let (o, c) = (head.iter().position(|&x| x == '('), head.iter().rposition(|&x| x == ')'));
    let inside: &[char] = match (o, c) {
        (Some(o), Some(c)) if o + 1 <= c => &head[o + 1..c],
        (Some(_), Some(_)) => &[],
        _ => &[],
    };
    let ident = re(IDENT);
    let mut names = vec![];
    for item in inside.split(|&c| c == ',') {
        let last = ident.find_all(item).last().map(|m| item[m[0].unwrap()..m[1].unwrap()].to_vec()).unwrap_or_default();
        if !last.is_empty() && last != chars("void") && !names.contains(&last) {
            names.push(last);
        }
    }
    names
}

/// `int(text, 0)` for `-?(?:0x[0-9a-fA-F]+|\d+)`: `None` when Python raises or the number is out of this port's domain.
fn int0(t: &[char]) -> Option<i128> {
    let (neg, t) = if t.first() == Some(&'-') { (true, &t[1..]) } else { (false, t) };
    if t.len() > 30 || t.iter().any(|c| !c.is_ascii()) {
        return None;
    }
    let s: String = t.iter().collect();
    let v = if let Some(h) = s.strip_prefix("0x") {
        i128::from_str_radix(h, 16).ok()?
    } else {
        if s.len() > 1 && s.starts_with('0') && s.chars().any(|c| c != '0') {
            return None;
        }
        s.parse::<i128>().ok()?
    };
    Some(if neg { -v } else { v })
}

/// `_return_constant(asm)`: K of the `addiu $v0, $reg, K` the target ends with; `Ok(None)` for Python's `None`, `Err` when Python raises.
fn return_constant(asm: &[char]) -> Result<Option<S>, ()> {
    let mut lines: Vec<S> = vec![];
    for line in splitlines(asm) {
        let code: &[char] = match line.iter().position(|&c| c == '#') {
            Some(p) => &line[..p],
            None => line,
        };
        let s = strip(code);
        if !s.is_empty() {
            lines.push(s.to_vec());
        }
    }
    let tail = re(r"(?:\bjr\s+\$ra\b)");
    let ends: Vec<usize> = (0..lines.len()).filter(|&i| tail.search(&lines[i], 0).is_some()).collect();
    if ends.len() != 1 {
        return Ok(None);
    }
    let lo = ends[0].saturating_sub(8);
    let hi = (ends[0] + 2).min(lines.len());
    let call = re(r"\bjal\b|\bjalr\b");
    let addi = re(r"\baddiu\s+\$v0\s*,\s*\$(?!zero)\w+\s*,\s*(-?(?:0x[0-9a-fA-F]+|\d+))\b");
    let mut last: Option<S> = None;
    for line in &lines[lo..hi] {
        if call.search(line, 0).is_some() {
            last = None;
        }
        if let Some(h) = addi.search(line, 0) {
            last = Some(group(line, &h, 1).to_vec());
        }
    }
    match last {
        None => Ok(None),
        Some(l) => match int0(&l) {
            None => Err(()),
            Some(0) => Ok(None),
            Some(_) => Ok(Some(l)),
        },
    }
}

fn gn(r: &Regex, t: &[char], m: &[Option<usize>], n: &str) -> S {
    group(t, m, r.names[n]).to_vec()
}

/// `_accumulate`: the edits that make `G = P + K;` advance the parameter, plus P; `None` when a later write forbids it.
fn accumulate(part: &View, sum: &Regex, hit: &[Option<usize>], params: &[S]) -> Option<(Edits, S, bool)> {
    let clean = &part.clean;
    let (g, p) = (gn(sum, clean, hit, "g"), gn(sum, clean, hit, "p"));
    if !params.contains(&p) || g == p {
        return None;
    }
    let (gs, ps): (String, String) = (g.iter().collect(), p.iter().collect());
    let hit_end = hit[1].unwrap();
    let rest = &clean[hit_end.min(part.end)..part.end.max(hit_end.min(part.end))];
    let forbid = format!(r"(?<![\w.>])(?:{gs}|{ps})\s*(?:[-+*/|&^]|<<|>>)?=(?!=)|\b{ps}\s*(?:\+\+|--)");
    if re(&forbid).search(rest, 0).is_some() {
        return None;
    }
    // the parameter now holds the sum: nothing may read it as it was, later or the next time round a loop
    let word = re(&format!(r"(?<![\w.>]){ps}\b"));
    let at = hit[0].unwrap();
    let again = super::pure_value_chain_inline::repeated(clean, part.opening, part.end.min(clean.len()));
    // (then only the child that leaves the parameter alone is good)
    let advances = word.search(rest, 0).is_none() && !again.iter().any(|&(a, b)| a < at && at < b);
    let reads = re(&format!(r"(?<![\w.>]){gs}\b(?!\s*\()")).find_all(rest);
    if reads.is_empty() {
        return None;
    }
    let lead = gn(sum, clean, hit, "lead");
    let k = gn(sum, clean, hit, "k");
    let mut text = lead.clone();
    text.extend_from_slice(&p);
    text.extend(chars(" += "));
    text.extend_from_slice(&k);
    text.extend(chars(";\n"));
    text.extend_from_slice(&lead);
    text.extend_from_slice(&g);
    text.extend(chars(" = "));
    text.extend_from_slice(&p);
    text.push(';');
    let mut edits: Edits = vec![(hit[0].unwrap(), hit_end, text)];
    for m in &reads {
        edits.push((hit_end + m[0].unwrap(), hit_end + m[1].unwrap(), p.clone()));
    }
    Some((edits, p, advances))
}

fn dedupe(v: Vec<(S, S)>) -> Vec<(S, S)> {
    let mut out: Vec<(S, S)> = vec![];
    for x in v {
        if !out.contains(&x) {
            out.push(x);
        }
    }
    out
}

/// `variants(source, name, asm='', header='')`.
pub fn variants(source: &[char], name: &[char], asm: &[char], header: &[char]) -> Option<Vec<(S, S)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let clean = &part.clean;
    let body = &clean[part.opening..part.end.max(part.opening)];
    if re_m(r"\b(?:volatile|asm|__asm__)\b|^\s*#").search(body, 0).is_some() {
        return Some(vec![]);
    }
    let nm: String = escape(name).iter().collect();
    let definition = re(&format!(r"\b{nm}\s*\(")).search(clean, 0);
    let ps = match &definition {
        Some(d) => params(clean, d[0].unwrap(), part.opening),
        None => vec![],
    };
    let sum = re_m(&format!(
        r"^(?P<lead>[ \t]*)(?P<g>{IDENT})\s*=\s*(?P<p>{IDENT})\s*\+\s*(?P<k>{NUMBER})\s*;[ \t]*$"
    ));
    let sums = super::pattern_repairs::finditer(&sum, clean, part.opening, part.end);
    let plain: Vec<(&Vec<Option<usize>>, Option<(Edits, S, bool)>)> = sums.iter().map(|h| (h, accumulate(&part, &sum, h, &ps))).collect();
    let mut out: Vec<(S, S)> = vec![];
    for (_, built) in &plain {
        if let Some((e, _, true)) = built {
            out.push((chars(FAMILY_ACCUMULATE), edit(source, e)));
        }
    }
    let k = match return_constant(asm) {
        Ok(k) => k,
        Err(()) => return None,
    };
    let is_void = re(&format!(r"\bvoid\s+{nm}\s*\(")).search(clean, 0).is_some();
    let stripped = {
        let c = rx(&[&cs(r"/\*.*?\*/")], DOTALL);
        super::csource::sub(&c, header, &[])
    };
    let (Some(k), true) = (k, is_void) else { return Some(dedupe(out)) };
    if re(&format!(r"\bvoid\s+\**{nm}\s*\(")).search(&stripped, 0).is_some() || re(r"\breturn\b").search(body, 0).is_some() {
        return Some(dedupe(out));
    }
    let close_at = rfind_char(source, '}', part.end);
    if close_at < 0 {
        return None;
    }
    let ending = rstrip(&source[..close_at as usize]);
    let indent: S = match re(r"\n([ \t]+)\S[^\n]*\Z").search(ending, 0) {
        Some(m) => group(ending, &m, 1).to_vec(),
        None => chars("    "),
    };
    let widen: Edits = finditer(&re(&format!(r"\bvoid(?=\s+{nm}\s*\()")), source, 0, source.len())
        .iter()
        .map(|m| (m[0].unwrap(), m[0].unwrap() + 4, chars("s32")))
        .collect();
    let ret = |v: &[char]| -> Edits {
        let mut t = chars("\n");
        t.extend_from_slice(&indent);
        t.extend(chars("return "));
        t.extend_from_slice(&k);
        t.extend(chars(" + "));
        t.extend_from_slice(v);
        t.push(';');
        vec![(ending.len(), ending.len(), t)]
    };
    for (hit, built) in &plain {
        let Some((e, p, advances)) = built else { continue };
        if *advances {
            let mut edits = e.clone();
            edits.extend(widen.iter().cloned());
            edits.extend(ret(p));
            out.push((chars(FAMILY_RETURN), edit(source, &edits)));
        }
        let g = gn(&sum, clean, hit, "g");
        let mut edits2 = widen.clone();
        edits2.extend(ret(&g));
        out.push((chars(FAMILY_RETURN), edit(source, &edits2)));
        let _ = span(hit, 0);
    }
    Some(dedupe(out))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "void_sum_return.variants" => {
            let asm = if a.len() > 2 { text(a[2]) } else { vec![] };
            let header = if a.len() > 3 { text(a[3]) } else { vec![] };
            Some(match variants(&text(a[0]), &text(a[1]), &asm, &header) {
                None => "ni".into(),
                Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
            })
        }
        _ => None,
    }
}
