//! linear_subscript_view.py: byte tables walked by address arithmetic, written back as the arrays and records the game declared.
//! Public Python-named functions: `variants`. Python errors that the module does not catch (`int('010', 0)`, a zero
//! division, a number beyond `i128`) hand the case back (`ni`); `_Unknown` is `Fail::Unknown`.
use super::csource::{blank, find};
use super::integer_repair_support::IDENT;
use super::pattern_repairs::{close, finditer, group, py_int, re, re_m, rstrip, slice};
use super::wave24a_util::{esc, fullmatch, st};
use crate::pyre::Regex;
use crate::scan::py_isspace;

type Text = Vec<char>;
type Terms = Vec<(String, i128)>;

#[derive(Debug)]
enum Fail {
    Unknown,
    Raise,
}
type R<T> = Result<T, Fail>;

const FAMILY: &str = "linear_subscript_view";
const LIMIT: usize = 6;
const BYTE: &str = r"(?:unsigned\s+char|signed\s+char|u8|s8|char)";

fn ch(s: &str) -> Text {
    s.chars().collect()
}

fn size_of(kind: &str) -> Option<i128> {
    // `BYTE` takes `signed char` and `unsigned char` (with any blanks between the words) as a table's type, so they
    // have a size too: without it a table declared `extern signed char T[];` raised and the module answered nothing.
    let words: Vec<&str> = kind.split_whitespace().collect();
    if matches!(words.as_slice(), ["signed", "char"] | ["unsigned", "char"]) {
        return Some(1);
    }
    match kind {
        "u8" | "s8" | "char" => Some(1),
        "u16" | "s16" => Some(2),
        "u32" | "s32" | "f32" | "int" | "float" => Some(4),
        "u64" | "s64" | "f64" => Some(8),
        _ => None,
    }
}
fn size(kind: &str) -> R<i128> {
    size_of(kind).ok_or(Fail::Raise)
}

fn strip_ws(t: &[char]) -> &[char] {
    super::csource::strip(t)
}
fn lstrip_ws(t: &[char]) -> &[char] {
    let mut a = 0;
    while a < t.len() && py_isspace(t[a]) {
        a += 1;
    }
    &t[a..]
}

// ---- ordered-dict helpers
fn tget(t: &Terms, k: &str) -> Option<i128> {
    t.iter().find(|x| x.0 == k).map(|x| x.1)
}
fn tset(t: &mut Terms, k: &str, v: i128) {
    if let Some(x) = t.iter_mut().find(|x| x.0 == k) {
        x.1 = v;
    } else {
        t.push((k.to_string(), v));
    }
}
fn tdel(t: &mut Terms, k: &str) {
    t.retain(|x| x.0 != k);
}
fn tmerge(a: &Terms, b: &Terms) -> Terms {
    let mut out = a.clone();
    for (k, v) in b {
        tset(&mut out, k, *v);
    }
    out
}
fn tmeets(a: &Terms, b: &Terms) -> bool {
    a.iter().any(|x| b.iter().any(|y| y.0 == x.0))
}
fn mulc(a: i128, b: i128) -> R<i128> {
    a.checked_mul(b).ok_or(Fail::Raise)
}
fn addc(a: i128, b: i128) -> R<i128> {
    a.checked_add(b).ok_or(Fail::Raise)
}

fn closing(text: &[char], at: usize) -> R<usize> {
    let pair = match text.get(at) {
        Some('(') => ')',
        Some('[') => ']',
        _ => return Err(Fail::Raise),
    };
    match close(text, at, text[at], pair) {
        Some(e) => Ok(e - 1),
        None => Err(Fail::Unknown),
    }
}

fn depth_step(c: char) -> i64 {
    (c == '(' || c == '[') as i64 - (c == ')' || c == ']') as i64
}

fn split_sum(text: &[char]) -> R<Vec<Text>> {
    let (mut terms, mut depth, mut last) = (vec![], 0i64, 0usize);
    for (i, &c) in text.iter().enumerate() {
        depth += depth_step(c);
        if depth == 0 && c == '+' {
            if (i > 0 && text[i - 1] == '+') || matches!(text.get(i + 1), Some('+') | Some('=')) {
                return Err(Fail::Unknown);
            }
            terms.push(text[last..i].to_vec());
            last = i + 1;
        }
    }
    terms.push(text[last..].to_vec());
    Ok(terms)
}

fn unwrap_(text: &[char]) -> R<Text> {
    let mut t = strip_ws(text).to_vec();
    while t.first() == Some(&'(') && closing(&t, 0)? == t.len() - 1 {
        t = strip_ws(&t[1..t.len() - 1]).to_vec();
    }
    Ok(t)
}

/// `int(text, 0)` for a literal the patterns allowed; `Raise` when Python raises.
fn int0(t: &[char]) -> R<i128> {
    if t.len() >= 2 && t[0] == '0' && (t[1] == 'x' || t[1] == 'X') {
        return py_int(t, 16).ok_or(Fail::Raise);
    }
    if t.len() > 1 && t[0] == '0' {
        return if t.iter().all(|&c| c == '0') { Ok(0) } else { Err(Fail::Raise) };
    }
    py_int(t, 10).ok_or(Fail::Raise)
}

fn number(text: &[char]) -> R<Option<i128>> {
    let t = unwrap_(text)?;
    if fullmatch(r"(?:0[xX][0-9a-fA-F]+|\d+)[uU]?", &t).is_some() {
        let mut e = t.len();
        while e > 0 && (t[e - 1] == 'u' || t[e - 1] == 'U') {
            e -= 1;
        }
        return Ok(Some(int0(&t[..e])?));
    }
    Ok(None)
}

fn factored(text: &[char]) -> R<(String, i128)> {
    let t = unwrap_(text)?;
    let pat = format!(r"(?:(0x[0-9A-Fa-f]+|\d+)\s*\*\s*({IDENT})|({IDENT})\s*\*\s*(0x[0-9A-Fa-f]+|\d+))");
    if let Some(m) = fullmatch(&pat, &t) {
        if m[2].is_some() {
            return Ok((st(group(&t, &m, 2)), int0(group(&t, &m, 1))?));
        }
        return Ok((st(group(&t, &m, 3)), int0(group(&t, &m, 4))?));
    }
    Ok((st(&t), 1))
}

type Lin = (Option<String>, Terms, i128);

fn linear(text: &[char], roots: &[String]) -> R<Lin> {
    let (mut root, mut terms, mut constant): (Option<String>, Terms, i128) = (None, vec![], 0);
    let mut text = unwrap_(text)?;
    if let Some(c) = re(&format!(r"\(\s*{BYTE}\s*\*\s*\)")).match_at(&text, 0) {
        text = unwrap_(&text[c[1].unwrap()..])?;
    }
    let parts = split_sum(&text)?;
    if parts.len() > 1 {
        for part in &parts {
            let (r, t, c) = linear(part, roots)?;
            if let Some(r) = r {
                if root.is_some() {
                    return Err(Fail::Unknown);
                }
                root = Some(r);
            }
            for (key, stride) in t {
                if tget(&terms, &key).is_some() {
                    return Err(Fail::Unknown);
                }
                terms.push((key, stride));
            }
            constant = addc(constant, c)?;
        }
        return Ok((root, terms, constant));
    }
    if let Some(v) = number(&text)? {
        return Ok((None, vec![], v));
    }
    let ts = st(&text);
    if roots.contains(&ts) {
        return Ok((Some(ts), vec![], 0));
    }
    let mut depth = 0i64;
    for (i, &c) in text.iter().enumerate() {
        depth += depth_step(c);
        if depth != 0 {
            continue;
        }
        if c == '*' && !strip_ws(&text[..i]).is_empty() {
            if let Some(scale) = number(&text[i + 1..])? {
                if scale != 0 {
                    let (index, inner) = factored(&text[..i])?;
                    return Ok((None, vec![(index, mulc(scale, inner)?)], 0));
                }
            }
        }
        if text[i] == '<' && text.get(i + 1) == Some(&'<') {
            if let Some(shift) = number(&text[i + 2..])? {
                if !(0..127).contains(&shift) {
                    return Err(Fail::Raise);
                }
                return Ok((None, vec![(st(&unwrap_(&text[..i])?), 1i128 << shift)], 0));
            }
        }
    }
    depth = 0;
    for (i, &c) in text.iter().enumerate() {
        depth += depth_step(c);
        if depth == 0
            && "-+*/".contains(c)
            && i > 0
            && !"(&".contains(text[i - 1])
            && !(c == '-' && text.get(i + 1) == Some(&'>'))
        {
            return Err(Fail::Unknown);
        }
    }
    for r in roots {
        if re(&format!(r"\b{}\b", esc(&ch(r)))).search(&text, 0).is_some() {
            return Err(Fail::Unknown);
        }
    }
    Ok((None, vec![(ts, 1)], 0))
}

struct Access {
    start: usize,
    end: usize,
    root: String,
    via: Option<String>,
    terms: Terms,
    constant: i128,
    kind: String,
}

fn depth_end(body: &[char], at: usize) -> usize {
    let mut depth = 0i64;
    for i in at..body.len() {
        match body[i] {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth < 0 {
                    return i;
                }
            }
            _ => {}
        }
    }
    body.len()
}

fn idents_of(t: &[char]) -> Vec<String> {
    let mut v: Vec<String> = vec![];
    for m in re(r"(?<![\w.>])[A-Za-z_]\w*").find_all(t) {
        let w = st(&t[m[0].unwrap()..m[1].unwrap()]);
        if !v.contains(&w) {
            v.push(w);
        }
    }
    v
}

fn write_pattern(word: &str) -> Regex {
    re(&format!(r"(?<![\w.>]){word}\s*(?:[-+*/&|^]?=(?!=)|<<=|>>=|\+\+|--)|(?:\+\+|--)\s*{word}\b"))
}

fn unchanged(body: &[char], index: &[char], a: usize, b: usize) -> bool {
    let between = slice(body, a, b);
    for word in idents_of(index) {
        if size_of(&word).is_some() {
            continue;
        }
        if write_pattern(&word).search(between, 0).is_some() {
            return false;
        }
        if (word.starts_with("D_") || word.starts_with('g'))
            && re(r"(?<![\w.>])(?!(?:if|for|while|switch|return|sizeof)\b)[A-Za-z_]\w*\s*\(").search(between, 0).is_some()
        {
            return false;
        }
    }
    true
}

struct Scaled {
    name: String,
    index: String,
    stride: i128,
    declared: (usize, usize),
    assigned: (usize, usize),
}

fn span_of(m: &[Option<usize>]) -> (usize, usize) {
    (m[0].unwrap(), m[1].unwrap())
}

fn scaled_locals(body: &[char]) -> R<Vec<Scaled>> {
    let mut out: Vec<Scaled> = vec![];
    let decl_re = re_m(&format!(r"^[ \t]*(?:s32|u32|int)\s+({IDENT})\s*(?:=[^;{{}},]+)?;[ \t]*\n?"));
    for decl in finditer(&decl_re, body, 0, usize::MAX) {
        let name = st(group(body, &decl, 1));
        let writes_re = re(&format!(
            r"(?<![\w.>]){name}\s*(?:[-+*/&|^]?=(?!=)|<<=|>>=|\+\+|--)|(?:\+\+|--|(?&))\s*{name}\b"
        ));
        let mut nwrites = finditer(&writes_re, body, 0, usize::MAX).len();
        let stmt_re = re_m(&format!(r"^[ \t]*{name}\s*=\s*([^;{{}}]+);[ \t]*\n?"));
        let mut stmt = stmt_re.search(body, 0);
        let initial = re_m(&format!(r"^[ \t]*(?:s32|u32|int)\s+{name}\s*=\s*([^;{{}},]+);[ \t]*\n?")).search(body, 0);
        let mut decl_span = span_of(&decl);
        if let Some(init) = initial {
            stmt = Some(init.clone());
            decl_span = span_of(&init);
            // writes = [None] + writes[1:] when there were any, else [None]
            nwrites = if nwrites > 0 { nwrites } else { 1 };
        }
        let Some(stmt) = stmt else { continue };
        if nwrites != 1 {
            continue;
        }
        let (_, terms, constant) = match linear(group(body, &stmt, 1), &[]) {
            Ok(x) => x,
            Err(Fail::Unknown) => continue,
            Err(e) => return Err(e),
        };
        if constant == 0 && terms.len() == 1 {
            let (index, stride) = terms[0].clone();
            if stride > 1 {
                let item = Scaled { name: name.clone(), index, stride, declared: decl_span, assigned: span_of(&stmt) };
                if let Some(x) = out.iter_mut().find(|x| x.name == name) {
                    *x = item;
                } else {
                    out.push(item);
                }
            }
        }
    }
    Ok(out)
}

#[derive(Clone)]
struct RawPtr {
    text: Text,
    kind: String,
    decl: (usize, usize),
    stmt: (usize, usize),
}

#[derive(Clone)]
struct Ptr {
    root: String,
    terms: Terms,
    constant: i128,
    kind: String,
    decl: (usize, usize),
    stmt: (usize, usize),
}

fn resolve_ptr(
    name: &str,
    seen: &[String],
    raw: &[(String, RawPtr)],
    resolved: &mut Vec<(String, Ptr)>,
    roots: &[String],
    scaled: &[Scaled],
) -> R<Ptr> {
    if let Some(p) = resolved.iter().find(|x| x.0 == name) {
        return Ok(p.1.clone());
    }
    if seen.iter().any(|s| s == name) {
        return Err(Fail::Unknown);
    }
    let r = &raw.iter().find(|x| x.0 == name).unwrap().1;
    let mut all: Vec<String> = roots.to_vec();
    for (n, _) in raw {
        if !all.contains(n) {
            all.push(n.clone());
        }
    }
    let (mut root, mut terms, mut constant) = linear(&r.text, &all)?;
    if let Some(rt) = root.clone() {
        if raw.iter().any(|x| x.0 == rt) {
            let mut s2 = seen.to_vec();
            s2.push(name.to_string());
            let base = resolve_ptr(&rt, &s2, raw, resolved, roots, scaled)?;
            if tmeets(&base.terms, &terms) {
                return Err(Fail::Unknown);
            }
            root = Some(base.root.clone());
            terms = tmerge(&base.terms, &terms);
            constant = addc(base.constant, constant)?;
        }
    }
    let Some(root) = root else { return Err(Fail::Unknown) };
    for sc in scaled {
        if tget(&terms, &sc.name) == Some(1) && tget(&terms, &sc.index).is_none() {
            tdel(&mut terms, &sc.name);
            tset(&mut terms, &sc.index, sc.stride);
        }
    }
    let p = Ptr { root, terms, constant, kind: r.kind.clone(), decl: r.decl, stmt: r.stmt };
    resolved.push((name.to_string(), p.clone()));
    Ok(p)
}

fn pointers_of(body: &[char], roots: &[String], scaled: &[Scaled]) -> R<Vec<(String, Ptr)>> {
    let mut raw: Vec<(String, RawPtr)> = vec![];
    let decl_re = re_m(&format!(r"^[ \t]*({BYTE})\s*\*\s*({IDENT})\s*;[ \t]*\n?"));
    for decl in finditer(&decl_re, body, 0, usize::MAX) {
        let kind = st(group(body, &decl, 1));
        let name = st(group(body, &decl, 2));
        let writes_re = re(&format!(r"(?<![\w.>]){name}\s*(?:=(?!=)|\+=|-=|\+\+|--)|(?:\+\+|--|(?&))\s*{name}\b(?!\s*\[)"));
        let writes = finditer(&writes_re, body, 0, usize::MAX);
        if writes.len() != 1 || body[writes[0][1].unwrap() - 1] != '=' {
            continue;
        }
        let stmt_re = re_m(&format!(r"^[ \t]*{name}\s*=\s*([^;{{}}]+);[ \t]*\n?"));
        let Some(stmt) = stmt_re.search(body, 0) else { continue };
        let item = RawPtr { text: group(body, &stmt, 1).to_vec(), kind, decl: span_of(&decl), stmt: span_of(&stmt) };
        if let Some(x) = raw.iter_mut().find(|x| x.0 == name) {
            x.1 = item;
        } else {
            raw.push((name, item));
        }
    }
    let mut resolved: Vec<(String, Ptr)> = vec![];
    let names: Vec<String> = raw.iter().map(|x| x.0.clone()).collect();
    for n in &names {
        match resolve_ptr(n, &[], &raw, &mut resolved, roots, scaled) {
            Ok(_) | Err(Fail::Unknown) => {}
            Err(e) => return Err(e),
        }
    }
    Ok(resolved)
}

fn stable(body: &[char], p: &Ptr, usepos: usize) -> bool {
    let stmt = p.stmt;
    if usepos < stmt.1 || usepos > depth_end(body, stmt.1) {
        return false;
    }
    let between = slice(body, stmt.1, usepos);
    for (term, _) in &p.terms {
        for word in idents_of(&ch(term)) {
            if size_of(&word).is_some() {
                continue;
            }
            if write_pattern(&word).search(between, 0).is_some() {
                return false;
            }
        }
    }
    true
}

fn inside(at: usize, spans: &[(usize, usize)]) -> bool {
    spans.iter().any(|&(a, b)| a <= at && at < b)
}

struct Found {
    found: Vec<Access>,
    pointers: Vec<(String, Ptr)>,
    bases: Vec<String>,
    broken: Vec<String>,
}

fn ptr<'a>(ps: &'a [(String, Ptr)], n: &str) -> Option<&'a Ptr> {
    ps.iter().find(|x| x.0 == n).map(|x| &x.1)
}

#[allow(clippy::too_many_arguments)]
fn add_access(
    body: &[char],
    names: &[String],
    pointers: &[(String, Ptr)],
    rows: &[String],
    scaled: &[Scaled],
    found: &mut Vec<Access>,
    claimed: &mut Vec<(usize, usize)>,
    start: usize,
    end: usize,
    text: &[char],
    kind: &str,
    index: Option<&[char]>,
) -> R<()> {
    let attempt = (|| -> R<()> {
        let (root, mut terms, mut constant) = linear(text, names)?;
        let Some(mut root) = root else { return Ok(()) };
        for sc in scaled {
            if tget(&terms, &sc.name) == Some(1) && tget(&terms, &sc.index).is_none() {
                let a = sc.assigned;
                if !(a.1 <= start && start <= depth_end(body, a.1) && unchanged(body, &ch(&sc.index), a.1, start)) {
                    return Err(Fail::Unknown);
                }
                tdel(&mut terms, &sc.name);
                tset(&mut terms, &sc.index, sc.stride);
            }
        }
        if let Some(index) = index {
            let (other, more, extra) = linear(index, names)?;
            if other.is_some() || tmeets(&more, &terms) {
                return Err(Fail::Unknown);
            }
            let sz = size(kind)?;
            let mut scaled_more: Terms = vec![];
            for (k, v) in &more {
                scaled_more.push((k.clone(), mulc(*v, sz)?));
            }
            terms = tmerge(&terms, &scaled_more);
            constant = addc(constant, mulc(extra, sz)?)?;
        }
        let mut via = None;
        if let Some(p) = ptr(pointers, &root) {
            via = Some(root.clone());
            if rows.contains(&root) && (tmeets(&p.terms, &terms) || !stable(body, p, start)) {
                return Err(Fail::Unknown);
            }
            terms = tmerge(&p.terms, &terms);
            constant = addc(p.constant, constant)?;
            root = p.root.clone();
        }
        found.push(Access { start, end, root, via, terms, constant, kind: kind.to_string() });
        claimed.push((start, end));
        Ok(())
    })();
    match attempt {
        Ok(()) | Err(Fail::Unknown) => Ok(()),
        Err(e) => Err(e),
    }
}

fn accesses(body: &[char], roots: &[(String, String)], scaled: &[Scaled]) -> R<Found> {
    let root_names: Vec<String> = roots.iter().map(|x| x.0.clone()).collect();
    let pointers = pointers_of(body, &root_names, scaled)?;
    let bases: Vec<String> = pointers.iter().filter(|(_, p)| p.terms.is_empty() && p.constant == 0).map(|x| x.0.clone()).collect();
    let rows: Vec<String> = pointers.iter().filter(|(n, _)| !bases.contains(n)).map(|x| x.0.clone()).collect();
    let mut names = root_names.clone();
    for (n, _) in &pointers {
        if !names.contains(n) {
            names.push(n.clone());
        }
    }
    let mut found: Vec<Access> = vec![];
    let mut claimed: Vec<(usize, usize)> = vec![];
    let mut covered: Vec<(usize, usize)> = vec![];
    for r in &rows {
        covered.push(ptr(&pointers, r).unwrap().decl);
    }
    for r in &rows {
        covered.push(ptr(&pointers, r).unwrap().stmt);
    }
    let first = re(r"\*\s*(\(\s*)?\(\s*([A-Za-z_]\w*)\s*\*\s*\)\s*(?=[A-Za-z_(])");
    for m in finditer(&first, body, 0, usize::MAX) {
        let kind = st(group(body, &m, 2));
        if size_of(&kind).is_none() || inside(m[0].unwrap(), &covered) {
            continue;
        }
        let mend = m[1].unwrap();
        let (end, text): (usize, Text);
        if body[mend] == '(' {
            let e = closing(body, mend)? + 1;
            end = e;
            text = body[mend + 1..e - 1].to_vec();
        } else {
            let w = re(r"[A-Za-z_]\w*").match_at(&body[mend..], 0).unwrap();
            let word = body[mend..mend + w[1].unwrap()].to_vec();
            end = mend + word.len();
            text = word;
        }
        let mut end = end;
        if m[2].is_some() {
            let outer = closing(body, m[2].unwrap())?;
            if !strip_ws(slice(body, end, outer)).is_empty() {
                continue;
            }
            end = outer + 1;
        }
        add_access(body, &names, &pointers, &rows, scaled, &mut found, &mut claimed, m[0].unwrap(), end, &text, &kind, None)?;
    }
    let second = re(&format!(r"(?<![\w.>])({IDENT})\s*\["));
    for m in finditer(&second, body, 0, usize::MAX) {
        let name = st(group(body, &m, 1));
        let mut both = covered.clone();
        both.extend(claimed.iter().copied());
        if !names.contains(&name) || inside(m[0].unwrap(), &both) {
            continue;
        }
        let end = closing(body, m[1].unwrap() - 1)? + 1;
        let after = lstrip_ws(&body[end.min(body.len())..]);
        if after.first() == Some(&'[')
            || after.first() == Some(&'.')
            || (after.first() == Some(&'-') && after.get(1) == Some(&'>'))
            || rstrip(&body[..m[0].unwrap()]).last() == Some(&'&')
        {
            continue;
        }
        let kind = match ptr(&pointers, &name) {
            Some(p) => p.kind.clone(),
            None => roots.iter().find(|x| x.0 == name).unwrap().1.clone(),
        };
        add_access(body, &names, &pointers, &rows, scaled, &mut found, &mut claimed, m[0].unwrap(), end, &ch(&name), &kind, Some(&body[m[1].unwrap()..end - 1]))?;
    }
    let mut allowed = covered.clone();
    allowed.extend(claimed.iter().copied());
    for b in &bases {
        let p = ptr(&pointers, b).unwrap();
        allowed.push(p.decl);
        allowed.push(p.stmt);
    }
    let mut broken: Vec<String> = vec![];
    for name in &names {
        let root = match ptr(&pointers, name) {
            Some(p) => p.root.clone(),
            None => name.clone(),
        };
        let pat = re(&format!(r"(?<![\w.>]){}\b", esc(&ch(name))));
        for m in finditer(&pat, body, 0, usize::MAX) {
            if !inside(m[0].unwrap(), &allowed) && !broken.contains(&root) {
                broken.push(root.clone());
            }
        }
    }
    Ok(Found { found, pointers, bases, broken })
}

fn modulo(a: i128, b: i128) -> R<i128> {
    if b == 0 {
        Err(Fail::Raise)
    } else {
        Ok(a.rem_euclid(b))
    }
}
fn floordiv(a: i128, b: i128) -> R<i128> {
    if b == 0 {
        Err(Fail::Raise)
    } else {
        Ok(a.div_euclid(b) - if b < 0 && a.rem_euclid(b) != 0 { 1 } else { 0 })
    }
}

fn shape(strides: &[i128], sz: i128) -> R<(Vec<i128>, bool)> {
    for w in strides.windows(2) {
        if modulo(w[0], w[1])? != 0 {
            return Err(Fail::Unknown);
        }
    }
    if modulo(*strides.last().unwrap(), sz)? != 0 {
        return Err(Fail::Unknown);
    }
    let mut dims = vec![];
    for w in strides.windows(2) {
        dims.push(floordiv(w[0], w[1])?);
    }
    let pad = floordiv(*strides.last().unwrap(), sz)?;
    Ok(if pad > 1 {
        dims.push(pad);
        (dims, true)
    } else {
        (dims, false)
    })
}

fn strides_of(accs: &[&Access]) -> R<Vec<i128>> {
    let mut strides: Vec<i128> = vec![];
    for a in accs {
        let mut vals: Vec<i128> = a.terms.iter().map(|t| t.1).collect();
        vals.sort();
        vals.dedup();
        if vals.len() != a.terms.len() {
            return Err(Fail::Unknown);
        }
        for v in vals {
            if !strides.contains(&v) {
                strides.push(v);
            }
        }
    }
    strides.sort_by(|a, b| b.cmp(a));
    Ok(strides)
}

fn subscripts(a: &Access, strides: &[i128], extra: bool) -> String {
    let mut s = String::new();
    for st_ in strides {
        // `{stride: key}`: the last key wins
        let key = a.terms.iter().rev().find(|t| t.1 == *st_).map(|t| t.0.clone()).unwrap_or_else(|| "0".to_string());
        s.push_str(&format!("[{key}]"));
    }
    if extra {
        s.push_str("[0]");
    }
    s
}

struct Plan {
    declaration: Option<String>,
    typedefs: Vec<String>,
    replace: Vec<(usize, String)>, // (index into the found accesses, replacement)
    view: Option<String>,
}

fn hex(v: i128) -> String {
    format!("{:X}", v)
}

fn record_rows(name: &str, offsets: &[(i128, Vec<usize>)], aliases: &[String], all: &[Access]) -> R<Option<Plan>> {
    let every: Vec<&Access> = offsets.iter().flat_map(|g| g.1.iter().map(|&i| &all[i])).collect();
    let mut strides: Vec<Vec<i128>> = vec![];
    for a in &every {
        let t: Vec<i128> = a.terms.iter().map(|x| x.1).collect();
        if !strides.contains(&t) {
            strides.push(t);
        }
    }
    if !aliases.is_empty() || offsets.len() < 2 || strides.len() != 1 || strides[0].len() != 1 {
        return Ok(None);
    }
    let stride = strides[0][0];
    let base = offsets.iter().map(|g| g.0).min().unwrap();
    let mut sorted: Vec<&(i128, Vec<usize>)> = offsets.iter().collect();
    sorted.sort_by_key(|g| g.0);
    let (mut lines, mut replace, mut at) = (vec![], vec![], 0i128);
    for (offset, group_) in sorted {
        let mut kinds: Vec<&str> = vec![];
        for &i in group_ {
            if !kinds.contains(&all[i].kind.as_str()) {
                kinds.push(&all[i].kind);
            }
        }
        if kinds.len() != 1 {
            return Ok(None);
        }
        let kind = kinds[0];
        let member = offset - base;
        if member < at || modulo(member, size(kind)?)? != 0 || member + size(kind)? > stride {
            return Ok(None);
        }
        if member > at {
            lines.push(format!("    u8 pad{}[0x{}];", hex(at), hex(member - at)));
        }
        lines.push(format!("    {kind} m{};", hex(member)));
        at = member + size(kind)?;
        for &i in group_ {
            replace.push((i, format!("{name}.r[{}].m{}", all[i].terms[0].0, hex(member))));
        }
    }
    if stride > at {
        lines.push(format!("    u8 pad{}[0x{}];", hex(at), hex(stride - at)));
    }
    let head = if base != 0 { format!("    u8 head[0x{}];\n", hex(base)) } else { String::new() };
    let typedefs = format!(
        "typedef struct\n{{\n{}\n}} Row_{name};\ntypedef struct\n{{\n{head}    Row_{name} r[1];\n}} Rows_{name};\n",
        lines.join("\n")
    );
    Ok(Some(Plan { declaration: Some(String::new()), typedefs: vec![format!("{typedefs}extern Rows_{name} {name};\n")], replace, view: None }))
}

fn plan(name: &str, mine: &[usize], all: &[Access], pointers: &[(String, Ptr)], bases: &[String], pointer: bool) -> R<Plan> {
    let mut offsets: Vec<(i128, Vec<usize>)> = vec![];
    for &i in mine {
        let c = all[i].constant;
        if let Some(g) = offsets.iter_mut().find(|g| g.0 == c) {
            g.1.push(i);
        } else {
            offsets.push((c, vec![i]));
        }
    }
    let aliases: Vec<String> = bases.iter().filter(|n| ptr(pointers, n).unwrap().root == name).cloned().collect();
    let accs: Vec<&Access> = mine.iter().map(|&i| &all[i]).collect();
    if offsets.len() == 1 && offsets[0].0 == 0 && aliases.is_empty() {
        let mut kinds: Vec<&str> = vec![];
        for a in &accs {
            if !kinds.contains(&a.kind.as_str()) {
                kinds.push(&a.kind);
            }
        }
        if kinds.len() != 1 {
            return Err(Fail::Unknown);
        }
        let kind = kinds[0];
        let strides = strides_of(&accs)?;
        if strides.is_empty() {
            return Err(Fail::Unknown);
        }
        let (dims, extra) = shape(&strides, size(kind)?)?;
        let inner: String = dims.iter().map(|d| format!("[{d}]")).collect();
        let declaration = if pointer {
            if !inner.is_empty() { format!("extern {kind} (*{name}){inner};") } else { format!("extern {kind} *{name};") }
        } else {
            format!("extern {kind} {name}[]{inner};")
        };
        let replace = mine.iter().map(|&i| (i, format!("{name}{}", subscripts(&all[i], &strides, extra)))).collect();
        return Ok(Plan { declaration: Some(declaration), typedefs: vec![], replace, view: None });
    }
    if pointer || offsets.is_empty() || offsets.iter().map(|g| g.0).min().unwrap() < 0 {
        return Err(Fail::Unknown);
    }
    if let Some(rows) = record_rows(name, &offsets, &aliases, all)? {
        return Ok(rows);
    }
    let view = format!("View_{name}");
    let (mut lines, mut replace, mut at) = (vec![], vec![], 0i128);
    let mut ordered: Vec<&(i128, Vec<usize>)> = offsets.iter().collect();
    ordered.sort_by_key(|g| g.0);
    for (position, g) in ordered.iter().enumerate() {
        let (offset, group_) = (g.0, &g.1);
        let mut kinds: Vec<&str> = vec![];
        for &i in group_ {
            if !kinds.contains(&all[i].kind.as_str()) {
                kinds.push(&all[i].kind);
            }
        }
        if kinds.len() != 1 || offset < at || modulo(offset, size(kinds[0])?)? != 0 {
            return Err(Fail::Unknown);
        }
        let kind = kinds[0];
        let sz = size(kind)?;
        if offset > at {
            lines.push(format!("    u8 pad{}[0x{}];", hex(at), hex(offset - at)));
        }
        let gaccs: Vec<&Access> = group_.iter().map(|&i| &all[i]).collect();
        let strides = strides_of(&gaccs)?;
        let gap = if position + 1 < ordered.len() { Some(ordered[position + 1].0 - offset) } else { None };
        let (mut dims, mut extra) = (vec![], false);
        if !strides.is_empty() {
            let (d, e) = shape(&strides, sz)?;
            extra = e;
            let row = strides[0];
            let count = match gap {
                Some(g) => floordiv(g, row)?,
                None => 16,
            };
            if count < 1 {
                return Err(Fail::Unknown);
            }
            dims = vec![count];
            dims.extend(d);
        }
        let mut total = sz;
        for d in &dims {
            total = mulc(total, *d)?;
        }
        let dim_text: String = dims.iter().map(|d| format!("[{d}]")).collect();
        lines.push(format!("    {kind} m{}{dim_text};", hex(offset)));
        at = offset + total;
        for &i in group_ {
            let a = &all[i];
            let owner: Option<String> = match &a.via {
                Some(v) if bases.contains(v) => Some(v.clone()),
                Some(_) if aliases.len() == 1 => Some(aliases[0].clone()),
                _ => None,
            };
            let owner = owner.unwrap_or_else(|| format!("(({view} *) {name})"));
            let subs = if !strides.is_empty() { subscripts(a, &strides, extra) } else { String::new() };
            replace.push((i, format!("{owner}->m{}{subs}", hex(offset))));
        }
    }
    let typedef = format!("typedef struct\n{{\n{}\n}} {view};\n", lines.join("\n"));
    Ok(Plan { declaration: None, typedefs: vec![typedef], replace, view: Some(view) })
}

fn replace_first(hay: &[char], old: &[char], new: &[char]) -> Text {
    match super::pattern_repairs::find_text(hay, old, 0) {
        Some(i) => {
            let mut o = hay[..i].to_vec();
            o.extend_from_slice(new);
            o.extend_from_slice(&hay[i + old.len()..]);
            o
        }
        None => hay.to_vec(),
    }
}

#[allow(clippy::too_many_arguments)]
fn apply(
    source: &[char],
    span: (usize, usize),
    chosen: &[String],
    plans: &[(String, Plan)],
    all: &[Access],
    pointers: &[(String, Ptr)],
    bases: &[String],
    declarations: &[(String, Text)],
    scaled: &[Scaled],
) -> R<Option<Text>> {
    let (start, end) = span;
    let mut body = source[start..end].to_vec();
    let mut edits: Vec<(usize, usize, Text)> = vec![];
    for name in chosen {
        let plan = &plans.iter().find(|x| &x.0 == name).unwrap().1;
        let view = plan.view.clone().unwrap_or_else(|| "None".to_string());
        for (i, text) in &plan.replace {
            edits.push((all[*i].start, all[*i].end, ch(text)));
        }
        for (pname, p) in pointers {
            if &p.root != name {
                continue;
            }
            if bases.contains(pname) {
                let v = re(&format!(r"({pname}\s*=\s*)[^;]+;")).search(&body, p.stmt.0).ok_or(Fail::Raise)?;
                let g1 = st(group(&body, &v, 1));
                edits.push((v[0].unwrap(), v[1].unwrap(), ch(&format!("{g1}({view} *) {name};"))));
                let d = re(&format!(r"{BYTE}(\s*\*\s*){pname}\s*;")).search(&body, p.decl.0).ok_or(Fail::Raise)?;
                let g1 = st(group(&body, &d, 1));
                edits.push((d[0].unwrap(), d[1].unwrap(), ch(&format!("{view}{g1}{pname};"))));
            } else {
                edits.push((p.decl.0, p.decl.1, vec![]));
                edits.push((p.stmt.0, p.stmt.1, vec![]));
            }
        }
    }
    let blanked = blank(&body);
    for sc in scaled {
        let mut gone: Vec<(usize, usize)> = vec![sc.declared, sc.assigned];
        gone.extend(edits.iter().map(|e| (e.0, e.1)));
        let pat = re(&format!(r"(?<![\w.>]){}\b", sc.name));
        let mentions: Vec<usize> = finditer(&pat, &blanked, 0, usize::MAX).iter().map(|m| m[0].unwrap()).collect();
        if mentions.len() > 2 || (sc.declared == sc.assigned && mentions.len() > 1) {
            if mentions.iter().all(|&at| gone.iter().any(|&(a, b)| a <= at && at < b)) {
                edits.push((sc.declared.0, sc.declared.1, vec![]));
                if sc.assigned != sc.declared {
                    edits.push((sc.assigned.0, sc.assigned.1, vec![]));
                }
            }
        }
    }
    edits.sort();
    for w in edits.windows(2) {
        if w[1].0 < w[0].1 {
            return Ok(None);
        }
    }
    for (a, b, text) in edits.iter().rev() {
        let mut nb = body[..(*a).min(body.len())].to_vec();
        nb.extend_from_slice(text);
        nb.extend_from_slice(slice(&body, *b, body.len()));
        body = nb;
    }
    let mut head = source[..start].to_vec();
    let tail = &source[end..];
    let mut types: Text = vec![];
    for name in chosen {
        let plan = &plans.iter().find(|x| &x.0 == name).unwrap().1;
        for t in &plan.typedefs {
            types.extend(ch(t));
        }
        if let Some(decl) = &plan.declaration {
            let old = &declarations.iter().find(|x| &x.0 == name).unwrap().1;
            head = replace_first(&head, old, &ch(decl));
        }
    }
    let line = head.iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
    let mut out = head[..line].to_vec();
    out.extend(types);
    out.extend_from_slice(&head[line..]);
    out.extend_from_slice(&body);
    out.extend_from_slice(tail);
    Ok(Some(out))
}

/// A byte offset stepped beside a counter: `o = 0; ... i += 1; o += K;`, each written nowhere else, so `o` is `i * K`.
struct Stepped {
    name: String,
    index: String,
    stride: i128,
    spans: [(usize, usize); 3], // the declaration, `o = 0;` and `o += K;`, each a whole line
}

fn stepped_offsets(body: &[char]) -> R<Vec<Stepped>> {
    let mut out: Vec<Stepped> = vec![];
    let decl_re = re_m(&format!(r"^[ \t]*(?:s32|u32|int)\s+({IDENT})\s*;[ \t]*\n?"));
    for decl in finditer(&decl_re, body, 0, usize::MAX) {
        let name = st(group(body, &decl, 1));
        if out.iter().any(|x| x.name == name) || finditer(&write_pattern(&name), body, 0, usize::MAX).len() != 2 {
            continue;
        }
        let Some(init) = re_m(&format!(r"^[ \t]*{name}\s*=\s*0\s*;[ \t]*\n?")).search(body, 0) else { continue };
        let Some(step) = re_m(&format!(r"^[ \t]*{name}\s*\+=\s*(0[xX][0-9a-fA-F]+|\d+)\s*;[ \t]*\n?")).search(body, 0) else { continue };
        let Ok(stride) = int0(group(body, &step, 1)) else { continue };
        if stride < 2 {
            continue;
        }
        // the counter's step is the line before or the line after
        let count = format!(r"[ \t]*({IDENT})\s*(?:\+=\s*1|\+\+)\s*;[ \t]*");
        let before = re(&format!(r"(?:^|\n){count}\n$")).search(&body[..step[0].unwrap()], 0);
        let after = re(&format!(r"^{count}(?:\n|$)")).match_at(&body[step[1].unwrap()..], 0);
        let index = match (before, after) {
            (Some(m), _) => st(group(&body[..step[0].unwrap()], &m, 1)),
            (None, Some(m)) => st(group(&body[step[1].unwrap()..], &m, 1)),
            _ => continue,
        };
        if index == name || finditer(&write_pattern(&index), body, 0, usize::MAX).len() != 2 {
            continue;
        }
        let Some(zero) = re(&format!(r"(?<![\w.>]){index}\s*=\s*0\s*;")).search(body, 0) else { continue };
        // both start at 0 together: no loop starts, and nothing jumps in, between the two
        let (a, b) = (zero[0].unwrap().min(init[0].unwrap()), zero[0].unwrap().max(init[0].unwrap()));
        if b > step[0].unwrap() || re(r"\b(?:for|while|do|goto|case|default)\b|^[ \t]*[A-Za-z_]\w*\s*:").search(slice(body, a, b), 0).is_some() {
            continue;
        }
        out.push(Stepped { name, index, stride, spans: [span_of(&decl), span_of(&init), span_of(&step)] });
    }
    Ok(out)
}

fn symbol_address(name: &str) -> Option<i128> {
    let digits = name.strip_prefix("D_")?;
    if digits.len() != 8 || !digits.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    i128::from_str_radix(digits, 16).ok()
}

/// Byte tables named by their addresses (`D_8014FD79`, `D_8014FD7A`) that are all read at one stride K, with every
/// read inside the K bytes that start at the lowest: one array of K-byte records named after the lowest symbol, the
/// tables its members. Separate objects let the compiler move a load of one table over a store to another; members of
/// one array may alias, so the order the source wrote stays.
fn merged_record(source: &[char], span: (usize, usize), roots: &[(String, String)], held: &[String], f: &Found, declarations: &[(String, Text)]) -> R<Option<Text>> {
    let (start, end) = span;
    let clean = blank(source);
    let body = &clean[start..end];
    let stepped = stepped_offsets(body)?;
    // (address, table, its reads as (access, index, byte in the table))
    let mut tables: Vec<(i128, &str, Vec<(usize, String, i128)>)> = vec![];
    let mut stride: Option<i128> = None;
    for (root, kind) in roots {
        let Some(address) = symbol_address(root) else { continue };
        if size_of(kind) != Some(1) || held.contains(root) || f.broken.contains(root) || f.pointers.iter().any(|p| &p.1.root == root) {
            continue;
        }
        let mut reads = vec![];
        for (i, a) in f.found.iter().enumerate().filter(|x| &x.1.root == root) {
            if a.via.is_some() || a.terms.len() != 1 || size_of(&a.kind) != Some(1) || a.constant < 0 {
                return Ok(None);
            }
            let (mut index, mut k) = a.terms[0].clone();
            if k == 1 {
                let Some(sp) = stepped.iter().find(|x| x.name == index) else { return Ok(None) };
                if a.start < sp.spans[1].1 {
                    return Ok(None);
                }
                index = sp.index.clone();
                k = sp.stride;
            }
            if k < 2 || *stride.get_or_insert(k) != k {
                return Ok(None);
            }
            reads.push((i, index, a.constant));
        }
        if !reads.is_empty() {
            tables.push((address, root, reads));
        }
    }
    let Some(stride) = stride else { return Ok(None) };
    tables.sort_by_key(|t| t.0);
    let Some(first) = tables.first() else { return Ok(None) };
    let (base, low) = (first.0, first.1.to_string());
    if tables.len() < 2 || tables.iter().any(|t| t.2.iter().any(|r| t.0 - base + r.2 >= stride)) {
        return Ok(None);
    }
    let record = format!("Rec_{low}");
    if re(&format!(r"\b{record}\b")).search(source, 0).is_some() {
        return Ok(None);
    }
    let mut members: Vec<(i128, String)> = vec![];
    let mut edits: Vec<(usize, usize, Text)> = vec![];
    for (address, _, reads) in &tables {
        for (i, index, constant) in reads {
            let a = &f.found[*i];
            let member = address - base + constant;
            match members.iter().find(|m| m.0 == member) {
                Some(m) if m.1 != a.kind => return Ok(None),
                Some(_) => {}
                None => members.push((member, a.kind.clone())),
            }
            edits.push((a.start, a.end, ch(&format!("{low}[{index}].m{}", hex(member)))));
        }
    }
    members.sort();
    let (mut lines, mut at) = (vec![], 0i128);
    for (member, kind) in &members {
        if *member > at {
            lines.push(format!("    u8 pad{}[0x{}];", hex(at), hex(member - at)));
        }
        lines.push(format!("    {kind} m{};", hex(*member)));
        at = member + 1;
    }
    if stride > at {
        lines.push(format!("    u8 pad{}[0x{}];", hex(at), hex(stride - at)));
    }
    // a stepped offset every mention of which is now gone goes with them
    for sp in &stepped {
        let pat = re(&format!(r"(?<![\w.>]){}\b", sp.name));
        let mentions: Vec<usize> = finditer(&pat, body, 0, usize::MAX).iter().map(|m| m[0].unwrap()).collect();
        let gone = |at: usize| sp.spans.iter().any(|&(a, b)| a <= at && at < b) || edits.iter().any(|e| e.0 <= at && at < e.1);
        if mentions.len() > 2 && mentions.iter().all(|&at| gone(at)) {
            for &(a, b) in &sp.spans {
                edits.push((a, b, vec![]));
            }
        }
        // one still used elsewhere stays: the reads through it are written with the counter already
    }
    edits.sort();
    if edits.windows(2).any(|w| w[1].0 < w[0].1) {
        return Ok(None);
    }
    let mut new_body = source[start..end].to_vec();
    for (a, b, text) in edits.iter().rev() {
        let mut nb = new_body[..*a].to_vec();
        nb.extend_from_slice(text);
        nb.extend_from_slice(&new_body[*b..]);
        new_body = nb;
    }
    let mut head = source[..start].to_vec();
    for (_, name, _) in &tables {
        let Some(old) = declarations.iter().find(|x| x.0 == *name).map(|x| &x.1) else { return Ok(None) };
        if *name == low {
            let new = format!("typedef struct\n{{\n{}\n}} {record};\nextern {record} {low}[];", lines.join("\n"));
            head = replace_first(&head, old, &ch(&new));
        } else {
            let mut line = old.clone();
            line.push('\n');
            head = if super::pattern_repairs::find_text(&head, &line, 0).is_some() { replace_first(&head, &line, &[]) } else { replace_first(&head, old, &[]) };
        }
    }
    head.extend_from_slice(&new_body);
    head.extend_from_slice(&source[end..]);
    Ok(Some(head))
}

fn short_casts(source: &[char]) -> Text {
    let pat = re(r"\(\(\(s32\) \(([^()]*(?:\[[^][]*\][^()]*)*)\)\) << 16\) >> (1[6-9]|2\d|3[01])\b");
    super::csource::sub_with(&pat, source, |t, m| {
        let g1 = st(group(t, m, 1));
        let n = py_int(group(t, m, 2), 10).unwrap_or(0) - 16;
        ch(&format!("((s16) {g1} >> {n})"))
    })
}

fn variants_inner(source: &[char], name: &[char]) -> R<Vec<Text>> {
    let clean = blank(source);
    let Some((start, end)) = find(source, name) else { return Ok(vec![]) };
    let body = slice(&clean, start, end).to_vec();
    let mut outside = clean[..start].to_vec();
    outside.extend_from_slice(&clean[end..]);
    let mut roots: Vec<(String, String)> = vec![];
    let mut declarations: Vec<(String, Text)> = vec![];
    let set = |roots: &mut Vec<(String, String)>, declarations: &mut Vec<(String, Text)>, r: String, kind: String, decl: Text| {
        if let Some(x) = roots.iter_mut().find(|x| x.0 == r) {
            x.1 = kind;
        } else {
            roots.push((r.clone(), kind));
        }
        if let Some(x) = declarations.iter_mut().find(|x| x.0 == r) {
            x.1 = decl;
        } else {
            declarations.push((r, decl));
        }
    };
    let head = &clean[..start];
    let arr = re_m(&format!(r"^[ \t]*extern\s+({BYTE})\s+({IDENT})\s*\[\s*\]\s*;"));
    for m in finditer(&arr, head, 0, usize::MAX) {
        let root = st(group(head, &m, 2));
        let word = re(&format!(r"\b{root}\b"));
        if word.find_all(&outside).len() == 1 && word.search(&body, 0).is_some() {
            set(&mut roots, &mut declarations, root, st(group(head, &m, 1)), lstrip_ws(&source[m[0].unwrap()..m[1].unwrap()]).to_vec());
        }
    }
    let mut held: Vec<String> = vec![];
    let held_re = re_m(&format!(r"^[ \t]*extern\s+(?:s32|u32|int|{BYTE}\s*\*)\s*\b({IDENT})\s*;"));
    for m in finditer(&held_re, head, 0, usize::MAX) {
        let root = st(group(head, &m, 1));
        let word = re(&format!(r"\b{root}\b"));
        let mentions = word.find_all(&body).len();
        let cast = re(&format!(r"\(\s*{BYTE}\s*\*\s*\)\s*(?=\(?\s*{root}\b)")).find_all(&body).len();
        if mentions > 0 && word.find_all(&outside).len() == 1 && cast == mentions {
            set(&mut roots, &mut declarations, root.clone(), "u8".to_string(), lstrip_ws(&source[m[0].unwrap()..m[1].unwrap()]).to_vec());
            if !held.contains(&root) {
                held.push(root);
            }
        }
    }
    if roots.is_empty() {
        return Ok(vec![]);
    }
    let attempt = (|| -> R<(Vec<Scaled>, Found)> {
        let scaled = scaled_locals(&body)?;
        let f = accesses(&body, &roots, &scaled)?;
        Ok((scaled, f))
    })();
    let (scaled, f) = match attempt {
        Ok(x) => x,
        Err(Fail::Unknown) => return Ok(vec![]),
        Err(e) => return Err(e),
    };
    let mut plans: Vec<(String, Plan)> = vec![];
    for (root, _) in &roots {
        let mine: Vec<usize> = (0..f.found.len()).filter(|&i| &f.found[i].root == root).collect();
        if mine.is_empty() || f.broken.contains(root) {
            continue;
        }
        if !held.contains(root) {
            let mut all_plain = true;
            for &i in &mine {
                let a = &f.found[i];
                let vals_ok = a.terms.iter().all(|t| t.1 == 1);
                if !(a.constant == 0 && a.via.is_none() && vals_ok && size(&a.kind)? == 1) {
                    all_plain = false;
                    break;
                }
            }
            if all_plain {
                continue;
            }
        }
        match plan(root, &mine, &f.found, &f.pointers, &f.bases, held.contains(root)) {
            Ok(p) => {
                if let Some(x) = plans.iter_mut().find(|x| &x.0 == root) {
                    x.1 = p;
                } else {
                    plans.push((root.clone(), p));
                }
            }
            Err(Fail::Unknown) => continue,
            Err(e) => return Err(e),
        }
    }
    // the one record over neighbouring tables comes first, so the limit never cuts it
    let merged = merged_record(source, (start, end), &roots, &held, &f, &declarations)?.filter(|t| t.as_slice() != source);
    if plans.is_empty() {
        return Ok(merged.into_iter().collect());
    }
    let all_names: Vec<String> = plans.iter().map(|x| x.0.clone()).collect();
    let mut choices: Vec<Vec<String>> = vec![all_names.clone()];
    if plans.len() > 1 {
        let records: Vec<String> = plans.iter().filter(|p| !p.1.typedefs.is_empty()).map(|p| p.0.clone()).collect();
        if !records.is_empty() && records.len() < plans.len() {
            choices.push(all_names.iter().filter(|n| !records.contains(n)).cloned().collect());
        }
        for n in &all_names {
            choices.push(vec![n.clone()]);
        }
    }
    let mut out: Vec<Text> = merged.into_iter().collect();
    for (position, chosen) in choices.iter().enumerate() {
        let child = apply(source, (start, end), chosen, &plans, &f.found, &f.pointers, &f.bases, &declarations, &scaled)?;
        let Some(child) = child else { continue };
        if child.is_empty() || child == source {
            continue;
        }
        let texts: Vec<Text> = if position == 0 { vec![short_casts(&child), child.clone()] } else { vec![child.clone()] };
        for t in texts {
            if !out.contains(&t) {
                out.push(t);
            }
        }
    }
    out.truncate(LIMIT);
    Ok(out)
}

/// `variants(source, name)`: `[(family, text)]`; `None`: a Python error the module does not catch (keep the Python).
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    match variants_inner(source, name) {
        Ok(v) => Some(v.into_iter().map(|t| (ch(FAMILY), t)).collect()),
        Err(_) => None,
    }
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "linear_subscript_view.variants" => {
            if a.len() != 2 || a.iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |v| list(&v, |(f, t)| tuple(&[s(f), s(t)]))))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn children(source: &str, name: &str) -> Option<Vec<String>> {
        variants(&ch(source), &ch(name)).map(|v| v.into_iter().map(|(_, t)| st(&t)).collect())
    }

    /// A table declared `signed char` or `unsigned char` has a size: the module answers (it used to hand the case back).
    #[test]
    fn two_word_char_tables_have_a_size() {
        for kind in ["signed char", "unsigned char", "unsigned  char", "char"] {
            let source = format!(
                "extern {kind} T[];\n\nint f(int i, int j) {{\n    return T[i * 4 + j];\n}}\n"
            );
            let out = children(&source, "f").unwrap_or_else(|| panic!("no answer for {kind}"));
            assert!(out.iter().any(|c| c.contains(&format!("extern {kind} T[][4];")) && c.contains("return T[i][j];")), "{kind}: {out:?}");
        }
        assert_eq!(size_of("signed char"), Some(1));
        assert_eq!(size_of("unsigned char"), Some(1));
        assert_eq!(size_of("signed int"), None);
    }

    const TABLES: &str = "extern u8 D_80100009[];\nextern u8 D_8010000A[];\nextern u8 D_8010000B[];\n\nvoid f(s32 n, s32 key) {\n    s32 i;\n    s32 o;\n\n    i = 0;\n    if (n > 0) {\n        o = 0;\n        do {\n            if (D_80100009[o] == key) {\n                D_8010000A[n * 7] = D_8010000A[o];\n                D_8010000B[n * 7] = D_8010000B[o];\n                return;\n            }\n            i += 1;\n            o += 7;\n        } while (i < n);\n    }\n}\n";

    /// Three address-named byte tables one byte apart, read at a stride of 7 (through `n * 7` and through an offset
    /// stepped by 7 beside the counter), are one array of 7-byte records, and the offset local goes.
    #[test]
    fn neighbouring_tables_at_one_stride_are_one_record_array() {
        let out = children(TABLES, "f").unwrap();
        let want = "typedef struct\n{\n    u8 m0;\n    u8 m1;\n    u8 m2;\n    u8 pad3[0x4];\n} Rec_D_80100009;\nextern Rec_D_80100009 D_80100009[];\n\nvoid f(s32 n, s32 key) {\n    s32 i;\n\n    i = 0;\n    if (n > 0) {\n        do {\n            if (D_80100009[i].m0 == key) {\n                D_80100009[n].m1 = D_80100009[i].m1;\n                D_80100009[n].m2 = D_80100009[i].m2;\n                return;\n            }\n            i += 1;\n        } while (i < n);\n    }\n}\n";
        assert_eq!(out[0], want, "{out:?}");
    }

    /// No record when a table lies beyond the stride, when the strides differ, or when the offset is not the counter's.
    #[test]
    fn tables_that_are_not_one_record_stay_apart() {
        let merged = |source: &str| children(source, "f").unwrap().iter().any(|c| c.contains("Rec_D_"));
        assert!(merged(TABLES));
        assert!(!merged(&TABLES.replace("D_8010000B", "D_80100010")));
        assert!(!merged(&TABLES.replace("D_8010000B[n * 7]", "D_8010000B[n * 6]")));
        assert!(!merged(&TABLES.replace("            i += 1;\n", "            i += 2;\n")));
        assert!(!merged(&TABLES.replace("            o += 7;\n", "            o += 7;\n            o = n;\n")));
        assert!(!merged(&TABLES.replace("D_8010000A", "gTableA").replace("D_8010000B", "gTableB")));
    }
}
