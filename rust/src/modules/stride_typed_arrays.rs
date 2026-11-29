//! stride_typed_arrays.py: symbols m2c left untyped, indexed by hand, declared as arrays of the element their stride gives.
//! `variants` answers `None` (`"ni"`) only where Python's `int(k, 0)` raises (a decimal stride with a leading zero such
//! as `(i * 010)`). A stride beyond 128 bits is kept as "huge": it is never one of 1, 2 or 4, as in Python.
use super::cs;
use super::csource::{blank, find};
use super::integer_repair_support::IDENT;
use super::pattern_repairs::{close, re, re_m, splice, Edit};
use super::wave10_p_util::{fm, gn, gno, gspan, st};
use super::wave3_m_util::{int0, lstrip, rstrip};
use crate::pyre::DOTALL;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;
const FAMILY: &str = "stride_typed_symbol_arrays";
/// A parsed stride: `u128::MAX` stands for any value that does not fit.
type Scaled = (Text, u128);
type Site = (usize, usize, Option<Scaled>);

fn ends(t: &[char], p: &str) -> bool {
    t.ends_with(&cs(p))
}

/// `_left_operand(text, plus)`: start and end of the one operand that ends before the `+` at `plus`.
pub fn left_operand(text: &[char], plus: usize) -> Option<(usize, usize)> {
    let end = rstrip(&text[..plus]).len();
    let mut at = end;
    if at > 0 && text[at - 1] == ')' {
        let mut depth = 0i64;
        while at > 0 {
            at -= 1;
            depth += match text[at] {
                ')' => 1,
                '(' => -1,
                _ => 0,
            };
            if depth == 0 {
                break;
            }
        }
        if depth != 0 {
            return None;
        }
    }
    while at > 0 && (text[at - 1].is_alphanumeric() || text[at - 1] == '_') {
        at -= 1;
    }
    if at == end {
        return None;
    }
    let before = rstrip(&text[..at]);
    if before.is_empty() || "(=,;{}".contains(*before.last().unwrap()) {
        Some((at, end))
    } else {
        None
    }
}

/// `_scaled(operand)`: `(index, stride)` for `(E * K)`, else the operand itself at stride 1. `Err`: `int(K, 0)` raises.
fn scaled(operand: &[char]) -> Result<Option<Scaled>, ()> {
    if operand.first() == Some(&'(') && close(operand, 0, '(', ')') == Some(operand.len()) {
        let product = fm(r"\((?P<i>.+?)\s*\*\s*(?P<k>0x[0-9a-fA-F]+|\d+)\s*\)", DOTALL);
        if let Some(c) = product.match_at(operand, 0) {
            let index = gn(operand, &c, &product, "i");
            let mut depth = 0i64;
            for &ch in &index {
                depth += (ch == '(') as i64 - (ch == ')') as i64;
                if depth < 0 {
                    return Ok(None);
                }
            }
            let k = int0(&gn(operand, &c, &product, "k"))?.unwrap_or(u128::MAX);
            return Ok(Some((index, k)));
        }
        return Ok(Some((operand[1..operand.len() - 1].to_vec(), 1)));
    }
    Ok(Some((operand.to_vec(), 1)))
}

/// `_site(...)`: `(start, end, index)` of the sum or bare address using the symbol at `clean[start:end]`.
fn site(source: &[char], clean: &[char], mut start: usize, end: usize, addressed: bool) -> Result<Option<Site>, ()> {
    let mut before = rstrip(&clean[..start]);
    if addressed {
        if !ends(before, "&") || ends(before, "&&") {
            return Ok(None);
        }
        start = before.len() - 1;
        before = rstrip(&clean[..start]);
    }
    let after = lstrip(&clean[end..]).first().copied();
    if ends(before, "+") {
        let Some(left) = left_operand(clean, before.len() - 1) else { return Ok(None) };
        if !matches!(after, Some(')') | Some(';') | Some(',')) {
            return Ok(None);
        }
        return Ok(scaled(&source[left.0..left.1])?.map(|s| (left.0, end, Some(s))));
    }
    if ends(before, "=") && !["==", "!=", "<=", ">="].iter().any(|p| ends(before, p)) && after == Some(';') {
        return Ok(Some((start, end, None)));
    }
    Ok(None)
}

fn count(pattern: &str, text: &[char]) -> usize {
    re(pattern).find_all(text).len()
}

/// `_written_out(source)`: two paths that set a pointer to different symbols before one shared store, written out on both.
fn written_out(mut source: Text) -> Text {
    let join = re(&format!(
        r"(?<![\w.>])(?P<p>{IDENT}) = (?P<amp>&?)(?P<a>{IDENT});\s*(?P<label>{IDENT}):\s*\*\((?P<i>[^;{{}}]+?) \+ (?P=p)\) = (?P<v>-?\w+);(?P<end>\s*break;)"
    ));
    for hit in join.find_all(&source.clone()) {
        let pointer = gn(&source, &hit, &join, "p");
        let label = gn(&source, &hit, &join, "label");
        let amp = gn(&source, &hit, &join, "amp");
        let (ps, ls) = (st(&pointer), st(&label));
        let jr = re(&format!(r"(?<![\w.>]){ps} = {}(?P<b>{IDENT});\s*goto {ls};", st(&amp)));
        let jumps = jr.find_all(&source);
        if jumps.len() != 1 || count(&format!(r"\bgoto\s+{ls}\b"), &source) != 1 {
            continue;
        }
        let jump = &jumps[0];
        let b = gn(&source, jump, &jr, "b");
        let a = gn(&source, &hit, &join, "a");
        let decl = |sym: &[char]| re_m(&format!(r"^extern\b[^;=(]*\b{}\b", st(sym))).search(&source, 0).is_some();
        if !(decl(&a) && decl(&b)) {
            continue;
        }
        let i = gn(&source, &hit, &join, "i");
        let v = gn(&source, &hit, &join, "v");
        let store = |sym: &[char]| -> Text { cs(&format!("*({} + {}{}) = {};", st(&i), st(&amp), st(sym), st(&v))) };
        let mut first = store(&a);
        first.extend(gn(&source, &hit, &join, "end"));
        let mut second = store(&b);
        second.extend(cs(" break;"));
        let mut edits: Vec<Edit> = vec![(hit[0].unwrap(), hit[1].unwrap(), first), (jump[0].unwrap(), jump[1].unwrap(), second)];
        edits.sort();
        edits.reverse();
        source = splice(source, &edits);
        if count(&format!(r"\b{ps}\b"), &source) == 1 {
            let r = re_m(&format!(r"^[ \t]*{IDENT}\s*\*\s*{ps};[ \t]*\n"));
            source = super::csource::sub(&r, &source, &[]);
        }
        return written_out(source);
    }
    source
}

fn rewrite(source: Text, name: &[char], elements: &[(u128, &str)]) -> Result<Option<Text>, ()> {
    let source = written_out(source);
    let Some(span) = find(&source, name) else { return Ok(None) };
    let clean = blank(&source);
    let Some(opening) = clean[span.0..span.1].iter().position(|&c| c == '{').map(|p| p + span.0) else { return Ok(None) };
    let (mut edits, mut retyped): (Vec<Edit>, usize) = (vec![], 0);
    let mut pointers: Vec<(Text, Vec<&str>)> = vec![];
    let decl_re = re_m(&format!(
        r"^[ \t]*extern\s+(?:(?:M2C_UNK|M2C_UNK32|s32)\s+(?P<word>{IDENT})|char\s+(?P<chars>{IDENT})\s*\[\s*\])\s*;"
    ));
    let region = &clean[opening..span.1];
    'decls: for decl in decl_re.find_all(&clean[..span.0]) {
        let word = gno(&clean, &decl, &decl_re, "word");
        let symbol = word.clone().or_else(|| gno(&clean, &decl, &decl_re, "chars")).unwrap();
        let use_re = re(&format!(r"(?<![\w.])(?<!->){}\b", st(&symbol)));
        let uses = use_re.find_all(region);
        let mut sites: Vec<Site> = vec![];
        for u in &uses {
            match site(&source, &clean, opening + u[0].unwrap(), opening + u[1].unwrap(), word.is_some())? {
                Some(s) => sites.push(s),
                None => continue 'decls,
            }
        }
        if sites.is_empty() {
            continue;
        }
        let mut strides: Vec<u128> = vec![];
        for s in &sites {
            if let Some((_, k)) = &s.2 {
                if !strides.contains(k) {
                    strides.push(*k);
                }
            }
        }
        let target_re = re(&format!(r"({IDENT})\s*=\s*$"));
        if strides.is_empty() {
            let all = sites.iter().all(|s| match target_re.search(&clean[..s.0], 0) {
                Some(l) => {
                    let local = &clean[l[2].unwrap()..l[3].unwrap()];
                    re(&format!(r"\*\s*\([^;{{}}]*\+\s*{}\s*\)", st(local))).search(region, 0).is_some()
                }
                None => false,
            });
            if all {
                strides.push(1);
            }
        }
        if strides.len() != 1 {
            continue;
        }
        let Some(&(_, element)) = elements.iter().find(|(k, _)| *k == strides[0]) else { continue };
        let mut ok = true;
        for (start, end, sc) in &sites {
            let (start, end) = (*start, *end);
            match sc {
                None => {
                    let Some(t) = target_re.search(&clean[..start], 0) else {
                        ok = false;
                        break;
                    };
                    let local = clean[t[2].unwrap()..t[3].unwrap()].to_vec();
                    match pointers.iter_mut().find(|(l, _)| *l == local) {
                        Some((_, kinds)) => {
                            if !kinds.contains(&element) {
                                kinds.push(element)
                            }
                        }
                        None => pointers.push((local, vec![element])),
                    }
                    edits.push((start, end, symbol.clone()));
                }
                Some((index, _)) => {
                    let opened = rstrip(&clean[..start]);
                    let closed = clean.len() - lstrip(&clean[end..]).len();
                    let deref = ends(opened, "(") && clean.get(closed) == Some(&')') && {
                        let inner = rstrip(&opened[..opened.len() - 1]);
                        ends(inner, "*") && {
                            let head = &inner[..inner.len() - 1];
                            re(r"(?:[=(,;{}+\-/&|?:<>!]|\*\s*\*)\s*$|^\s*$").search(head, 0).is_some()
                        }
                    };
                    if deref {
                        let inner = rstrip(&opened[..opened.len() - 1]);
                        edits.push((inner.len() - 1, closed + 1, cs(&format!("{}[{}]", st(&symbol), st(index)))));
                    } else {
                        edits.push((start, end, cs(&format!("&{}[{}]", st(&symbol), st(index)))));
                    }
                }
            }
        }
        if !ok {
            return Ok(None);
        }
        let d = (decl[0].unwrap(), decl[1].unwrap());
        edits.push((d.0, d.1, cs(&format!("extern {element} {}[];", st(&symbol)))));
        retyped += 1;
    }
    for (local, kinds) in &pointers {
        let ls = st(local);
        let declared = re_m(&format!(r"^[ \t]*(?P<t>{IDENT})(?P<s>\s*\*\s*){ls}\s*;"));
        let Some(d) = declared.search(region, 0) else { return Ok(None) };
        let taken = count(&format!(r"(?<![=!<>])\b{ls}\s*=(?!=)"), region);
        let ident = fm(IDENT, 0);
        let retargeted = edits.iter().filter(|e| ident.match_at(&e.2, 0).is_some()).count();
        if kinds.len() != 1 || taken > retargeted {
            return Ok(None);
        }
        let (ts, te) = gspan(&d, &declared, "t").unwrap();
        edits.push((opening + ts, opening + te, cs(kinds[0])));
    }
    if retyped == 0 {
        return Ok(None);
    }
    edits.sort();
    if edits.windows(2).any(|w| w[0].1 > w[1].0) {
        return Ok(None);
    }
    let mut out = source;
    for (s, e, t) in edits.iter().rev() {
        let mut n = out[..*s].to_vec();
        n.extend(t);
        n.extend_from_slice(&out[*e..]);
        out = n;
    }
    Ok(Some(folded(out, elements)))
}

/// `re.sub(pattern, f, text)` with a function replacement.
fn sub_with(r: &crate::pyre::Regex, text: &[char], f: impl Fn(&Caps) -> Text) -> Text {
    let (mut out, mut at) = (vec![], 0);
    for m in r.find_all(text) {
        out.extend_from_slice(&text[at..m[0].unwrap()]);
        out.extend(f(&m));
        at = m[1].unwrap();
    }
    out.extend_from_slice(&text[at..]);
    out
}

/// `_folded(source, name, elements)`: the reads and updates the new arrays spell directly.
fn folded(mut source: Text, elements: &[(u128, &str)]) -> Text {
    let element = elements.iter().find(|(k, _)| *k == 1).unwrap().1;
    let find_r = re_m(&format!(r"^extern {element} ({IDENT})\[\];"));
    for m in find_r.find_all(&source.clone()) {
        let symbol = st(&source[m[2].unwrap()..m[3].unwrap()]);
        let r1 = re(&format!(r"M2C_FIELD\(\(&{symbol}\[(\w+)\]\), {element} \*, (\d+|0x[0-9a-fA-F]+)\)"));
        source = sub_with(&r1, &source, |c| {
            cs(&format!("{symbol}[{} + {}]", st(&source[c[2].unwrap()..c[3].unwrap()]), st(&source[c[4].unwrap()..c[5].unwrap()])))
        });
        let r2 = re(&format!(r"\*\({element} \*\)\(&({symbol}\[\w+\])\)"));
        source = sub_with(&r2, &source, |c| source[c[2].unwrap()..c[3].unwrap()].to_vec());
    }
    let clean = blank(&source);
    let pattern = re(&format!(
        r"(?<![\w.>])(?P<t>{IDENT}) = &(?P<e>{IDENT}\[[^;\[\]]+\]);\s*\*(?P=t) (?P<op>[-+&|^]=) (?P<v>-?\w+);"
    ));
    for hit in pattern.find_all(&clean).into_iter().rev() {
        let t = gn(&clean, &hit, &pattern, "t");
        if count(&format!(r"\b{}\b", st(&t)), &clean) != 3 {
            continue;
        }
        let (es, ee) = gspan(&hit, &pattern, "e").unwrap();
        let text = cs(&format!(
            "{} {} {};",
            st(&source[es..ee]),
            st(&gn(&clean, &hit, &pattern, "op")),
            st(&gn(&clean, &hit, &pattern, "v"))
        ));
        let mut n = source[..hit[0].unwrap()].to_vec();
        n.extend(text);
        n.extend_from_slice(&source[hit[1].unwrap()..]);
        source = n;
    }
    source
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let mut result: Vec<(String, Text)> = vec![];
    for elements in [[(1u128, "u8"), (2, "u16"), (4, "s32")], [(1, "s8"), (2, "s16"), (4, "s32")]] {
        if let Some(child) = rewrite(source.to_vec(), name, &elements).ok()? {
            if !child.is_empty() && !result.iter().any(|(_, t)| *t == child) {
                result.push((FAMILY.to_string(), child));
            }
        }
    }
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stride_typed_arrays.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            None => "ni".to_string(),
        }),
        _ => None,
    }
}
