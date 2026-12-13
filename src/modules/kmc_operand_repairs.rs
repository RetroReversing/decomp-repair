//! kmc_operand_repairs.py: bounded operand rewrites suggested by KMC GCC's MIPS instruction order (`evidence`,
//! `mask_evidence`, `variants`). `variants` returns `None` ("keep the Python") when Python would raise: a mask
//! literal of 128 bits or more, or the dynamic `\b<read>\b` pattern of the mask-in-a-local rewrite failing to
//! compile (Python's `re.error`).
use super::csource::find;
use super::integer_repair_support::{edit, view, View, IDENT, INTEGER, NUMBER};
use super::pattern_repairs::{finditer, group, lstrip, re, re_m, rstrip, slice, span, Edit};
use super::wave3_m_util::int0;
use super::{cs, escape};
use crate::pyre::Regex;
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;
type Row = (Text, Text, Text);

const FLOAT: &str = r"(?:float|double|f32|f64)";
const MASK: &str = r"(?:~\s*)?(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*|-\s*(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*";
const MASK_LIMIT: usize = 6;

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}
fn strip(t: &[char]) -> &[char] {
    lstrip(rstrip(t))
}
fn full(p: &str) -> Regex {
    re(&format!(r"(?:{p})\Z"))
}
fn read() -> String {
    format!(r"(?:{IDENT}(?:(?:->|\.){IDENT})*|M2C_FIELD\(\s*{IDENT}\s*,[^,()]*\*\s*,\s*{NUMBER}\s*\))")
}

fn type_re() -> String {
    format!(r"(?:struct\s+{IDENT}|{INTEGER}|{FLOAT}|{IDENT})")
}

fn registers(re_: &Regex, text: &[char]) -> Option<[Text; 3]> {
    let m = re_.match_at(text, 0)?;
    Some([group(text, &m, 1).to_vec(), group(text, &m, 2).to_vec(), group(text, &m, 3).to_vec()])
}

/// `mask_evidence(rows)`.
pub fn mask_evidence(rows: &[Row]) -> bool {
    let and = full(r"and\s+(\$\w+)\s*,\s*(\$\w+)\s*,\s*(\$\w+)");
    let constant = re(r"addiu\s+(\$\w+)\s*,\s*\$zero\s*,\s*-");
    let dest_re = re(r"\w+\s+(\$\w+)");
    let mut constants: BTreeSet<Text> = BTreeSet::new();
    for (marker, left, right) in rows {
        let a = registers(&and, strip(left));
        let b = registers(&and, strip(right));
        if marker != &vec![' '] {
            if let (Some(a), Some(b)) = (&a, &b) {
                if a[1] != a[2] && a[0] == b[0] && a[1] == b[2] && a[2] == b[1] {
                    return true;
                }
            }
        }
        let text = strip(left);
        if let Some(load) = constant.match_at(text, 0) {
            constants.insert(group(text, &load, 1).to_vec());
        } else if let Some(a) = &a {
            if constants.contains(&a[1]) && !constants.contains(&a[2]) {
                return true;
            }
            discard_dest(&dest_re, text, &mut constants);
        } else {
            discard_dest(&dest_re, text, &mut constants);
        }
    }
    false
}

fn discard_dest(dest_re: &Regex, text: &[char], constants: &mut BTreeSet<Text>) {
    // the `elif a and ...` branch falls through to this `elif` when its condition fails
    if let Some(d) = dest_re.match_at(text, 0) {
        let t = st(text);
        if !["sw", "sb", "sh", "b", "j"].iter().any(|p| t.starts_with(p)) {
            constants.remove(group(text, &d, 1));
        }
    }
}

/// `evidence(rows)`: `(address, comparison)`.
pub fn evidence(rows: &[Row]) -> (bool, bool) {
    let addu = full(r"addu\s+(\$\w+)\s*,\s*(\$\w+)\s*,\s*(\$\w+)");
    let load = full(r"l(?:w|d)c1\s+\$\w+\s*,\s*(\S.*)");
    let comparison = re(r"c\.(?:lt|le)\.[sd]\b");
    let mut address = false;
    for (marker, left, right) in rows {
        let a = registers(&addu, strip(left));
        let b = registers(&addu, strip(right));
        if marker != &vec![' '] {
            if let (Some(a), Some(b)) = (&a, &b) {
                if a[1] != a[2] && a[0] == b[0] && a[1] == b[2] && a[2] == b[1] {
                    address = true;
                    break;
                }
            }
        }
    }
    for (i, (marker, left, _)) in rows.iter().enumerate() {
        if marker != &vec![' '] || comparison.match_at(strip(left), 0).is_none() {
            continue;
        }
        let window = &rows[i.saturating_sub(5)..i];
        let col = |c: usize| -> Vec<Text> {
            window
                .iter()
                .filter_map(|row| {
                    let t = strip(if c == 1 { &row.1 } else { &row.2 });
                    load.match_at(t, 0).map(|m| group(t, &m, 1).to_vec())
                })
                .collect()
        };
        let (a, b) = (col(1), col(2));
        if a.len() == 2 && b.len() == 2 && a[0] != a[1] && a[0] == b[1] && a[1] == b[0] {
            return (address, true);
        }
    }
    (address, false)
}

/// `_needs_register(text)`: `None` when the literal is 128 bits or more (Python is exact there).
fn needs_register(text: &[char]) -> Option<bool> {
    let no_space: Text = text.iter().copied().filter(|&c| c != ' ').collect();
    let mut end = no_space.len();
    while end > 0 && "uUlL".contains(no_space[end - 1]) {
        end -= 1;
    }
    let digits_all = &no_space[..end];
    let negate = digits_all.first() == Some(&'-');
    let invert = digits_all.first() == Some(&'~');
    let mut a = 0;
    while a < digits_all.len() && (digits_all[a] == '-' || digits_all[a] == '~') {
        a += 1;
    }
    let digits = strip(&digits_all[a..]);
    let value = match int0(digits) {
        Err(()) => return Some(false),
        Ok(None) => return None,
        Ok(Some(v)) => v,
    };
    let low = value as u32;
    let v = if invert { !low } else if negate { low.wrapping_neg() } else { low };
    Some(v > 0xFFFF)
}

fn find_idents(macros: &BTreeSet<Text>, texts: &[&[char]]) -> bool {
    let mut joined: Text = vec![];
    for (i, t) in texts.iter().enumerate() {
        if i > 0 {
            joined.push(' ');
        }
        joined.extend_from_slice(t);
    }
    re(IDENT).find_all(&joined).iter().any(|m| macros.contains(&joined[m[0].unwrap()..m[1].unwrap()]))
}

fn mask_variants(source: &[char], part: &View, macros: &BTreeSet<Text>) -> Option<Vec<(String, Text)>> {
    let body = part.body();
    let mut found: Vec<(String, Text)> = vec![];
    let mut macros = macros.clone();
    if re(r"#\s*define\s+M2C_FIELD\(\s*expr\s*,\s*type_ptr\s*,\s*offset\s*\)\s*\(\*\(type_ptr\)\(\(s8 \*\)\(expr\)\s*\+\s*\(offset\)\)\)")
        .search(&source[..part.opening], 0)
        .is_some()
    {
        macros.remove(&cs("M2C_FIELD"));
    }
    let o = part.opening + 1;
    let mut add = |start: usize, end: usize, text: String| {
        found.push(("mask_operand_order".to_string(), edit(source, &[(o + start, o + end, cs(&text))])));
    };
    let read = read();
    // x &= MASK;
    for m in re(&format!(r"(?<![\w.>*])({read})\s*&=\s*({MASK})\s*(?=;)")).find_all(body) {
        let (a, k) = (group(body, &m, 1), group(body, &m, 2));
        if needs_register(k)? && !find_idents(&macros, &[a, k]) {
            let (a, k) = (st(a), st(strip(k)));
            add(m[0].unwrap(), m[1].unwrap(), format!("{a} &= (({a} & {k}) | {k})"));
        }
    }
    for m in re(&format!(r"(?<![\w.>*&])({read})\s*&\s*({MASK})(?![\w.&(])")).find_all(body) {
        let (a, k) = (group(body, &m, 1), group(body, &m, 2));
        if needs_register(k)? && !find_idents(&macros, &[a, k]) {
            let (sp, (a, k)) = (span(&m, 2), (st(a), st(strip(k))));
            add(sp.0, sp.1, format!("(({a} & {k}) | {k})"));
        }
    }
    for m in re(&format!(r"(?<![\w.>*&~])({MASK})\s*&\s*({read})(?![\w.>(\[])")).find_all(body) {
        let (k, a) = (group(body, &m, 1), group(body, &m, 2));
        if needs_register(k)? && !find_idents(&macros, &[a, k]) {
            let (sp, (a, k)) = (span(&m, 1), (st(a), st(strip(k))));
            add(sp.0, sp.1, format!("(({a} & {k}) | {k})"));
        }
    }
    // t = MASK; ... t &= x;
    for m in re(&format!(r"(?<![\w.>*])({IDENT})\s*=\s*({MASK})\s*(?=;)")).find_all(body) {
        let (t, kraw) = (group(body, &m, 1), group(body, &m, 2));
        let k = strip(kraw);
        if !needs_register(k)? || find_idents(&macros, &[t, k]) {
            continue;
        }
        let rest = &body[m[1].unwrap()..];
        let ts = st(t);
        let u1 = re(&format!(r"(?<![\w.>*])\b{ts}\s*&=\s*({read})\s*;")).search(rest, 0);
        let u2 = || re(&format!(r"(?<![\w.>*])\b{ts}\s*=\s*{ts}\s*&\s*({read})\s*;")).search(rest, 0);
        let u3 = || re(&format!(r"(?<![\w.>*])\b{ts}\s*=\s*({read})\s*&\s*{ts}\s*;")).search(rest, 0);
        let Some(use_) = u1.or_else(u2).or_else(u3) else { continue };
        let a = group(rest, &use_, 1);
        if a == t || find_idents(&macros, &[a]) {
            continue;
        }
        let dynamic: Text = cs(&format!(r"\b{}\b", st(a)));
        let Ok(dyn_re) = Regex::new(&dynamic, 0) else { return None };
        if dyn_re.search(&body[..m[0].unwrap()], 0).is_none() {
            continue;
        }
        let sp = span(&m, 2);
        add(sp.0, sp.1, format!("(({} & {}) | {})", st(a), st(k), st(k)));
    }
    found.truncate(MASK_LIMIT);
    Some(found)
}

type Declared = Vec<(Text, Option<(Text, bool)>)>;

fn get<'a>(d: &'a Declared, k: &[char]) -> Option<&'a Option<(Text, bool)>> {
    d.iter().find(|(n, _)| n == k).map(|(_, v)| v)
}

fn relation(op: &[char]) -> &'static str {
    match st(op).as_str() {
        "<" => ">",
        ">" => "<",
        "<=" => ">=",
        _ => "<=",
    }
}

/// `variants(source, name, header, rows)`: `None` to keep the Python.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[Row]) -> Option<Vec<(String, Text)>> {
    let (address, comparison) = evidence(rows);
    let mask = mask_evidence(rows);
    if !(address || comparison || mask) {
        return Some(vec![]);
    }
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if re(r"\b(?:volatile|asm|__asm__)\b").search(&part.clean, 0).is_some() {
        return Some(vec![]);
    }
    let mut context: Text = header.to_vec();
    context.push('\n');
    context.extend_from_slice(source);
    let macros: BTreeSet<Text> = re_m(&format!(r"^\s*#\s*define\s+({IDENT})\b"))
        .find_all(&context)
        .iter()
        .map(|m| group(&context, m, 1).to_vec())
        .collect();
    let mut declared: Declared = vec![];
    let (start, _) = find(source, name)?;
    let decl_re = re(&format!(r"\b({})(\s*\*\s*|\s+)({IDENT})\s*(?=[,);=])", type_re()));
    for m in finditer(&decl_re, &part.clean, start, part.end) {
        let prefix = rstrip(&part.clean[..m[0].unwrap()]);
        match prefix.last() {
            Some(c) if "(,;{}".contains(*c) => {}
            _ => continue,
        }
        let key = group(&part.clean, &m, 3).to_vec();
        let kind = (group(&part.clean, &m, 1).to_vec(), group(&part.clean, &m, 2).contains(&'*'));
        match declared.iter_mut().find(|(n, _)| *n == key) {
            Some(e) => e.1 = None,
            None => declared.push((key, Some(kind))),
        }
    }
    let body = part.body();
    let o = part.opening + 1;
    let mut candidates: Vec<(String, Text)> = vec![];
    let in_macros = |t: &[char]| macros.contains(t);
    if address {
        let index = format!(r"(?:{IDENT}|{NUMBER})");
        let indexed = format!(r"(?&)\s*({IDENT})\s*\[\s*({index})\s*\]");
        let pointer = format!(r"({IDENT})\s*\+\s*({index})");
        let pattern = r"(?:\breturn\s+|(?<![=<>!+\-*/&|^%])=(?!=)\s*)";
        let number_full = full(NUMBER);
        let integer_full = full(INTEGER);
        'outer: for expression in [indexed, pointer] {
            for m in re(&format!(r"{pattern}({expression})(?=\s*;)")).find_all(body) {
                let (base, offset) = (group(body, &m, 2), group(body, &m, 3));
                let declaration = get(&declared, base).cloned().flatten();
                let offset_type = get(&declared, offset).cloned().flatten();
                let Some(declaration) = declaration else { continue };
                let words: Vec<Text> = {
                    let mut out = vec![];
                    let mut cur: Text = vec![];
                    for &c in &declaration.0 {
                        if py_isspace(c) {
                            if !cur.is_empty() {
                                out.push(std::mem::take(&mut cur));
                            }
                        } else {
                            cur.push(c);
                        }
                    }
                    if !cur.is_empty() {
                        out.push(cur);
                    }
                    out
                };
                let offset_ok = number_full.match_at(offset, 0).is_some()
                    || offset_type.as_ref().is_some_and(|(t, p)| !*p && integer_full.match_at(t, 0).is_some());
                if !declaration.1
                    || declaration.0 == cs("void")
                    || in_macros(base)
                    || in_macros(offset)
                    || words.iter().any(|w| in_macros(w))
                    || !offset_ok
                {
                    continue;
                }
                let (b, off, ty) = (st(base), st(offset), st(&declaration.0));
                let scaled = format!("((unsigned int){off} * (unsigned int)sizeof(*{b}))");
                let replacement = format!("({ty} *)({scaled} + (unsigned int){b})");
                let (s, e) = span(&m, 1);
                candidates.push(("kmc_address_operand_order".into(), edit(source, &[(o + s, o + e, cs(&replacement))])));
                if candidates.len() >= 4 {
                    break;
                }
            }
            if candidates.len() >= 4 {
                break 'outer;
            }
        }
    }
    if comparison {
        let cmp = re(&format!(r"\b(?:if|while)\s*\(\s*(({IDENT})\s*(<=|>=|<|>)\s*({IDENT}))\s*\)"));
        let float_full = full(FLOAT);
        for m in cmp.find_all(body) {
            let (a, op, b) = (group(body, &m, 2), group(body, &m, 3), group(body, &m, 4));
            let bad = |v: &[char]| match get(&declared, v).cloned().flatten() {
                Some((t, p)) => p || float_full.match_at(&t, 0).is_none(),
                None => true,
            };
            if a == b || in_macros(a) || in_macros(b) || bad(a) || bad(b) {
                continue;
            }
            let (s, e) = span(&m, 1);
            let text = format!("{} {} {}", st(b), relation(op), st(a));
            candidates.push(("kmc_float_comparison_order".into(), edit(source, &[(o + s, o + e, cs(&text))])));
            if candidates.iter().filter(|(f, _)| f == "kmc_float_comparison_order").count() >= 4 {
                break;
            }
        }
    }
    if mask {
        candidates.extend(mask_variants(source, &part, &macros)?);
    }
    let _ = (esc as fn(&[char]) -> String, std::marker::PhantomData::<Edit>);
    Some(candidates)
}

fn rows_of(a: &str) -> Vec<Row> {
    use super::fmt::*;
    items(a)
        .iter()
        .map(|r| {
            let p = items(r);
            (text(p[0]), text(p[1]), text(p[2]))
        })
        .collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "kmc_operand_repairs.variants" => {
            let header = text(a[2]);
            Some(variants(&text(a[0]), &text(a[1]), &header, &rows_of(a[3])).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)]))))
        }
        "kmc_operand_repairs.evidence" => {
            let (x, y) = evidence(&rows_of(a[0]));
            Some(tuple(&[b(x), b(y)]))
        }
        "kmc_operand_repairs.mask_evidence" => Some(b(mask_evidence(&rows_of(a[0])))),
        _ => None,
    }
}
