//! product_split_sum.py: a product `e * N` by a small constant written as the sum `e + (e * (N - 1))`.
//! `None` (keep the Python): non-ASCII text (Python's `isalnum`/`\d` are Unicode-wide), or an integer literal Python's
//! `int(x, 0)` rejects (leading-zero decimal) or that is over 30 digits.
use super::{cs, rx};
use crate::modules::csource;
use crate::pyre::Regex;
use crate::scan::py_isspace;

type Text = Vec<char>;
const LIMIT: usize = 16;
const MAX_FACTOR: u128 = 64;
const MAX_OPERAND: usize = 120;

const NUM: &str = r"(?:0[xX][0-9A-Fa-f]+|\d+)";
const TYPES: &str = r"(?:[us](?:8|16|32|64)|int|short|char|long|unsigned|signed|f32|f64|float|double)";

fn pat(p: &str) -> Regex {
    rx(&[&cs(p)], 0)
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn join(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}
fn sl(t: &[char], a: usize, b: usize) -> &[char] {
    csource::sl(t, a, b)
}
fn alnum(c: char) -> bool {
    c.is_ascii_alphanumeric()
}

fn int0(t: &[char]) -> Result<u128, ()> {
    let s = st(t);
    if !s.is_ascii() || s.len() > 30 {
        return Err(());
    }
    if let Some(h) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        return u128::from_str_radix(h, 16).map_err(|_| ());
    }
    if s.len() > 1 && s.starts_with('0') && s.chars().any(|c| c != '0') {
        return Err(());
    }
    s.parse().map_err(|_| ())
}

fn group_start(text: &[char], close: usize) -> Option<usize> {
    let mut depth = 0i64;
    for i in (0..=close).rev() {
        if text[i] == ')' {
            depth += 1;
        } else if text[i] == '(' {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

fn group_end(text: &[char], open: usize) -> Option<usize> {
    let mut depth = 0i64;
    for i in open..text.len() {
        if text[i] == '(' {
            depth += 1;
        } else if text[i] == ')' {
            depth -= 1;
            if depth == 0 {
                return Some(i + 1);
            }
        }
    }
    None
}

/// (char, index) of the last non-blank character before `index`; `(None, -1)` for ('', -1).
fn prev_char(text: &[char], index: usize) -> (Option<char>, isize) {
    let mut i = index as isize - 1;
    while i >= 0 && py_isspace(text[i as usize]) {
        i -= 1;
    }
    if i >= 0 { (Some(text[i as usize]), i) } else { (None, -1) }
}

fn before_ok(c: Option<char>) -> bool {
    match c {
        None => true,
        Some(c) => "(,=+-<>?:[{;}|^!~".contains(c),
    }
}

struct Ctx {
    cast_before: Regex,
    cast_after: Regex,
    chain: Regex,
    word_end: Regex,
    impure: Regex,
    after_bad: Regex,
}

fn ctx() -> Ctx {
    let cast = format!(r"\(\s*{TYPES}(?:\s+{TYPES})*(?:\s*\*+)?\s*\)\s*");
    Ctx {
        cast_before: pat(&format!(r"{cast}$")),
        cast_after: pat(&cast),
        chain: pat(r"[A-Za-z_]\w*(?:\s*(?:\.|->)\s*[A-Za-z_]\w*|\s*\[[^\[\]]*\])*"),
        word_end: pat(r"([A-Za-z_]\w*)\s*$"),
        impure: pat(r"\+\+|--|[A-Za-z_]\w*\s*\(|[=<>!?,]|&&|\|\||\bsizeof\b|\bvolatile\b|\d\.\d|\d[fF]\b"),
        after_bad: pat(r"\s*(?:[.(\[\w]|\*=)"),
    }
}

fn binds_alone(cx: &Ctx, text: &[char], start: usize) -> bool {
    let (c, i) = prev_char(text, start);
    if (c == Some('-') || c == Some('+')) && i > 0 && Some(text[i as usize - 1]) == c {
        return false;
    }
    if c == Some('&') {
        return false;
    }
    if let Some(ch) = c {
        if ch == ')' || alnum(ch) || ch == '_' {
            let head = &text[..i as usize + 1];
            return match cx.word_end.search(head, 0) {
                Some(w) => &head[w[2].unwrap()..w[3].unwrap()] == cs("return").as_slice() && ch != ')',
                None => false,
            };
        }
    }
    before_ok(c)
}

fn operand_before(cx: &Ctx, text: &[char], star: usize) -> Option<(usize, usize)> {
    let (c, i) = prev_char(text, star);
    let ch = c?;
    if ch == ')' {
        let open = group_start(text, i as usize)?;
        let head = &text[..open];
        if cx.word_end.search(head, 0).is_some() {
            return None;
        }
        let start = cx.cast_before.search(head, 0).map_or(open, |m| m[0].unwrap());
        return if binds_alone(cx, text, start) { Some((start, i as usize + 1)) } else { None };
    }
    if ch == ']' || alnum(ch) || ch == '_' {
        let upto = &text[..i as usize + 1];
        for m in cx.chain.find_all(upto) {
            let (s, e) = (m[0].unwrap(), m[1].unwrap());
            if e == i as usize + 1 && (s == 0 || !(alnum(text[s - 1]) || "_.>".contains(text[s - 1]))) {
                return if binds_alone(cx, text, s) { Some((s, i as usize + 1)) } else { None };
            }
        }
    }
    None
}

fn operand_after(cx: &Ctx, text: &[char], index: usize) -> Option<(usize, usize)> {
    let mut i = index;
    while i < text.len() && py_isspace(text[i]) {
        i += 1;
    }
    let cast = cx.cast_after.match_at(text, i);
    let j = cast.as_ref().map_or(i, |c| c[1].unwrap());
    if j < text.len() && text[j] == '(' {
        let end = group_end(text, j)?;
        return Some((i, end));
    }
    if cast.is_some() {
        return None;
    }
    cx.chain.match_at(text, i).map(|m| (m[0].unwrap(), m[1].unwrap()))
}

fn words(t: &[char]) -> Vec<Text> {
    pat(r"[A-Za-z_]\w*").find_all(t).iter().map(|m| t[m[0].unwrap()..m[1].unwrap()].to_vec()).collect()
}

fn pure(cx: &Ctx, operand: &[char], floats: &[Text], volatiles: &[Text]) -> bool {
    let stripped = {
        let v = pat(r"\([su](?:8|16|32|64)\)|\(int\)").find_all(operand);
        let mut out = vec![];
        let mut at = 0;
        for m in v {
            out.extend_from_slice(&operand[at..m[0].unwrap()]);
            at = m[1].unwrap();
        }
        out.extend_from_slice(&operand[at..]);
        out
    };
    let plain: Text = st(&stripped).replace("->", ".").chars().collect();
    let shifted: Text = st(&plain).replace("<<", " ").replace(">>", " ").chars().collect();
    if operand.len() > MAX_OPERAND || cx.impure.search(&shifted, 0).is_some() {
        return false;
    }
    !words(operand).iter().any(|w| floats.contains(w) || volatiles.contains(w))
}

struct Site {
    a: usize,
    b: usize,
    operand: Text,
    factor: Text,
}

fn sites(cx: &Ctx, text: &[char], header: &[char]) -> Result<Vec<Site>, ()> {
    let both = join(&[header, &['\n'], text]);
    let floats: Vec<Text> = pat(r"\b(?:f32|f64|float|double)\s+\**\s*([A-Za-z_]\w*)").find_all(&both).iter().map(|m| both[m[2].unwrap()..m[3].unwrap()].to_vec()).collect();
    let volatiles: Vec<Text> = pat(r"\bvolatile\b[^;{}]*?\b([A-Za-z_]\w*)\s*(?:[;,=\[)]|$)").find_all(&both).iter().map(|m| both[m[2].unwrap()..m[3].unwrap()].to_vec()).collect();
    let lit_re = pat(&format!(r"\s*({NUM})(?![\w.])"));
    let num_end = pat(&format!(r"(?<![\w.])({NUM})$"));
    let mut out = vec![];
    for m in pat(r"(?<![*=/<>&|^+\-%!])\*(?![*=])").find_all(text) {
        let star = m[0].unwrap();
        if let Some(lit) = lit_re.match_at(text, star + 1) {
            if cx.after_bad.match_at(text, lit[1].unwrap()).is_none() {
                let span = operand_before(cx, text, star);
                let factor = int0(&text[lit[2].unwrap()..lit[3].unwrap()])?;
                if let Some(span) = span {
                    if (2..=MAX_FACTOR).contains(&factor) && pure(cx, &text[span.0..span.1], &floats, &volatiles) {
                        out.push(Site { a: span.0, b: lit[1].unwrap(), operand: text[span.0..span.1].to_vec(), factor: text[lit[2].unwrap()..lit[3].unwrap()].to_vec() });
                        continue;
                    }
                }
            }
        }
        let (c, i) = prev_char(text, star);
        if c.map_or(false, alnum) {
            if let Some(number) = num_end.search(&text[..i as usize + 1], 0) {
                let (n0, n1) = (number[2].unwrap(), number[3].unwrap());
                let v = int0(&text[n0..n1])?;
                if (2..=MAX_FACTOR).contains(&v) && binds_alone(cx, text, n0) {
                    if let Some(after) = operand_after(cx, text, star + 1) {
                        if pure(cx, &text[after.0..after.1], &floats, &volatiles) && pat(r"\s*[.(\[]").match_at(sl(text, after.1, usize::MAX), 0).is_none() {
                            out.push(Site { a: n0, b: after.1, operand: text[after.0..after.1].to_vec(), factor: text[n0..n1].to_vec() });
                        }
                    }
                }
            }
        }
    }
    Ok(out)
}

fn spell(factor: &[char]) -> Result<String, ()> {
    let less = int0(factor)? - 1;
    let hex = st(factor).to_lowercase().starts_with("0x");
    Ok(if hex { format!("0x{:X}", less) } else { less.to_string() })
}

type Entry = (usize, usize, Text, Text);

fn apply(source: &[char], chosen: &[&Entry], which: usize) -> Text {
    let mut c: Vec<&&Entry> = chosen.iter().collect();
    c.sort_by(|x, y| y.cmp(x));
    let mut text = source.to_vec();
    for e in c {
        let form = if which == 0 { &e.2 } else { &e.3 };
        text = join(&[sl(&text, 0, e.0), form, sl(&text, e.1, usize::MAX)]);
    }
    text
}

/// `variants(source, name=None, header=None)`; `header` is `None` for Python's None.
pub fn variants(source: &[char], header: Option<&[char]>) -> Option<Vec<(Text, Text)>> {
    if source.iter().any(|c| !c.is_ascii()) || header.map_or(false, |h| h.iter().any(|c| !c.is_ascii())) {
        return None;
    }
    let family = cs("product_split_sum");
    let cx = ctx();
    let mut entries: Vec<Entry> = vec![];
    let mut seen: Vec<(usize, usize)> = vec![];
    // Numeric-looking offsets in comments must not reject otherwise valid products.
    // The shared mask also excludes strings and directives without moving source spans.
    let code = csource::code_only(source);
    let header_code = csource::code_only(header.unwrap_or(&[]));
    for s in sites(&cx, &code, &header_code).ok()? {
        if seen.contains(&(s.a, s.b)) {
            continue;
        }
        seen.push((s.a, s.b));
        let rest = spell(&s.factor).ok()?;
        let op = st(&s.operand);
        let first = format!("{op} + ({op} * {rest})");
        let second = format!("({op} * {rest}) + {op}");
        let before = prev_char(source, s.a).0;
        let after = source[s.b..].iter().find(|&&c| !py_isspace(c)).copied();
        let bare = matches!((before, after), (Some('('), Some(')')) | (Some('('), Some(',')) | (Some(','), Some(')')) | (Some(','), Some(',')) | (Some('='), Some(';')));
        entries.push((s.a, s.b, cs(&if bare { first } else { format!("({first})") }), cs(&if bare { second } else { format!("({second})") })));
    }
    if entries.is_empty() {
        return Some(vec![]);
    }
    let mut out: Vec<Text> = vec![];
    for e in &entries {
        out.push(apply(source, &[e], 0));
        out.push(apply(source, &[e], 1));
    }
    let flat: Vec<&Entry> = entries
        .iter()
        .enumerate()
        .filter(|(i, s)| !entries.iter().enumerate().any(|(j, o)| j != *i && o.0 <= s.0 && s.1 <= o.1))
        .map(|(_, s)| s)
        .collect();
    if flat.len() > 1 {
        out.push(apply(source, &flat, 0));
    }
    let mut unique: Vec<Text> = vec![];
    for t in out {
        if !unique.contains(&t) {
            unique.push(t);
        }
    }
    Some(unique.into_iter().filter(|t| t != source).take(LIMIT).map(|t| (family.clone(), t)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "product_split_sum.variants" => {
            let header: Option<Text> = match a.get(2) {
                None => None,
                Some(&"none") => None,
                Some(h) => Some(text(h)),
            };
            Some(variants(&text(a[0]), header.as_deref()).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(f), s(t)]))))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn children(source: &str) -> Vec<String> {
        variants(&cs(source), None).unwrap().into_iter().map(|(_, child)| st(&child)).collect()
    }

    #[test]
    fn comment_offset_does_not_suppress_real_product() {
        let out = children("int f(int x) { /* field 08 */ return x * 2; }");
        assert!(!out.is_empty());
        assert!(out.iter().all(|s| s.contains("/* field 08 */")));
        assert!(out.iter().any(|s| s.contains("x + (x * 1)")));
    }

    #[test]
    fn comments_strings_and_directives_are_not_products() {
        for source in [
            "int f(int x) { /* field 08 * 2 */ return x; }",
            "int f(int x) { // x * 2\n return x; }",
            "char *s = \"x * 08\"; int f(int x) { return x; }",
            "#define TIMES(x) ((x) * 2)\nint f(int x) { return x; }",
        ] {
            assert!(children(source).is_empty(), "{source}");
        }
        let out = children("char *s = \"x * 08\"; int f(int x) { return x * 2; }");
        assert!(!out.is_empty());
        assert!(out.iter().all(|s| s.contains("\"x * 08\"")));
    }

    #[test]
    fn header_comments_do_not_declare_float_or_volatile_operands() {
        let source = cs("int f(int x) { return x * 2; }");
        let hidden = cs("/* float x; volatile int x; */");
        assert!(!variants(&source, Some(&hidden)).unwrap().is_empty());
        for header in ["extern volatile int x;", "extern float x;"] {
            assert!(variants(&source, Some(&cs(header))).unwrap().is_empty(), "{header}");
        }
    }

    #[test]
    fn ordinary_literal_handling_is_unchanged() {
        assert!(children("int f(int x) { return x * 4; }").iter().any(|s| s.contains("x * 3")));
        assert!(children("int f(int x) { return x * 0x10; }").iter().any(|s| s.contains("x * 0xF")));
        // Leading-zero integer spellings have always declined this repair safely.
        assert!(variants(&cs("int f(int x) { return x * 010; }"), None).is_none());
        assert!(variants(&cs("int f(int x) { return x * 08; }"), None).is_none());
    }
}
