//! measured_pointer_scale.py: tests duplicated pointer scaling against measured MIPS shifts and byte steps. The one public
//! function is `variants(source, name, header, rows)`; `rows` are the (mark, wanted, current) triples of a measured diff.
//! Every helper of the Python is ported. `None` (keep the Python) where the Python raises: an `integer()` that is not a
//! number (`int()` ValueError), or an IndexError on `rsplit(' ', 1)[1]`.
use super::csource::{sub, strip as py_strip};
use super::integer_repair_support::{calls, edit, integer, locals_for, view, View, IDENT, NUMBER};
use super::pattern_repairs::{close, close_paren, finditer};
use super::{cs, escape, rx};
use crate::pyre::{Regex, DOTALL, MULTILINE};
use crate::scan::py_isspace;
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap};

#[derive(Debug, Clone, Copy)]
struct Raise;
type R<T> = Result<T, Raise>;

#[derive(Clone, Debug)]
struct Row {
    m: String,
    w: String,
    c: String,
}
impl Row {
    fn side(&self, side: usize) -> &str {
        if side == 1 { &self.w } else { &self.c }
    }
    fn is(&self, m: &str, w: &str, c: &str) -> bool {
        self.m == m && self.w == w && self.c == c
    }
}

fn esc(s: &str) -> String {
    escape(&cs(s)).iter().collect()
}
fn rg(p: &str, flags: u32) -> Regex {
    rx(&[&cs(p)], flags)
}
fn int(s: &str) -> R<i128> {
    integer(&cs(s)).ok_or(Raise)
}

struct Cap<'a> {
    t: Cow<'a, [char]>,
    c: Vec<Option<usize>>,
    re: Regex,
}
impl<'a> Cap<'a> {
    fn s(&self) -> usize {
        self.c[0].unwrap()
    }
    fn e(&self) -> usize {
        self.c[1].unwrap()
    }
    fn gi(&self, n: usize) -> Option<String> {
        match (self.c[2 * n], self.c[2 * n + 1]) {
            (Some(a), Some(b)) => Some(self.t[a..b].iter().collect()),
            _ => None,
        }
    }
    fn g(&self, n: &str) -> String {
        self.gi(self.re.names[n]).unwrap_or_default()
    }
    fn gs(&self, n: &str) -> usize {
        self.c[2 * self.re.names[n]].unwrap()
    }
    fn ge(&self, n: &str) -> usize {
        self.c[2 * self.re.names[n] + 1].unwrap()
    }
    fn gx(&self, n: usize) -> String {
        self.gi(n).unwrap_or_default()
    }
    fn text(&self) -> String {
        self.t[self.s()..self.e()].iter().collect()
    }
}

/// `re.fullmatch(pattern, text)`.
fn fm(pat: &str, text: &str) -> Option<Cap<'static>> {
    let r = rg(&format!("(?:{pat})\\Z"), 0);
    let t = cs(text);
    r.match_at(&t, 0).map(|c| Cap { t: Cow::Owned(t), c, re: r })
}
/// `re.match(pattern, text)`.
fn mt(pat: &str, text: &str) -> Option<Cap<'static>> {
    let r = rg(pat, 0);
    let t = cs(text);
    r.match_at(&t, 0).map(|c| Cap { t: Cow::Owned(t), c, re: r })
}
fn mt_flags(pat: &str, text: &[char], flags: u32, full: bool) -> Option<Cap<'static>> {
    let r = rg(&if full { format!("(?:{pat})\\Z") } else { pat.to_string() }, flags);
    r.match_at(text, 0).map(|c| Cap { t: Cow::Owned(text.to_vec()), c, re: r })
}
/// `pattern.match(text, pos)`.
fn mt_at<'a>(r: &Regex, text: &'a [char], pos: usize) -> Option<Cap<'a>> {
    if pos > text.len() {
        return None;
    }
    r.match_at(text, pos).map(|c| Cap { t: Cow::Borrowed(text), c, re: r.clone() })
}
/// `re.search(pattern, text)`.
fn se<'a>(pat: &str, text: &'a [char]) -> Option<Cap<'a>> {
    let r = rg(pat, 0);
    r.search(text, 0).map(|c| Cap { t: Cow::Borrowed(text), c, re: r })
}
fn has(pat: &str, text: &[char]) -> bool {
    se(pat, text).is_some()
}
fn fa<'a>(r: &Regex, text: &'a [char], pos: usize, end: usize) -> Vec<Cap<'a>> {
    finditer(r, text, pos, end).into_iter().map(|c| Cap { t: Cow::Borrowed(text), c, re: r.clone() }).collect()
}
fn fall<'a>(pat: &str, text: &'a [char], flags: u32) -> Vec<Cap<'a>> {
    let r = rg(pat, flags);
    fa(&r, text, 0, text.len())
}
/// `re.findall(pattern, text)` for a pattern with one group.
fn findall1(pat: &str, text: &[char]) -> Vec<String> {
    fall(pat, text, 0).iter().map(|c| c.gx(1)).collect()
}
fn count(pat: &str, text: &[char]) -> usize {
    fall(pat, text, 0).len()
}

fn write_suffix() -> Regex {
    rg(r"\s*(?:=(?!=)|(?:[-+*/%&|^]|<<|>>)=|\+\+|--)", 0)
}
fn write_follows(text: &[char], pos: usize) -> bool {
    mt_at(&write_suffix(), text, pos).is_some()
}
fn shift_re() -> String {
    format!(r"sll\s+(\$\w+),\s*(\$\w+),\s*({NUMBER})")
}

fn sl<'a>(t: &'a [char], a: usize, b: usize) -> &'a [char] {
    let (a, b) = (a.min(t.len()), b.min(t.len()));
    if a >= b { &t[0..0] } else { &t[a..b] }
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn rstrip_set(t: &[char], set: &str) -> Vec<char> {
    let mut b = t.len();
    while b > 0 && set.contains(t[b - 1]) {
        b -= 1;
    }
    t[..b].to_vec()
}
fn rstrip_ws(t: &[char]) -> &[char] {
    let mut b = t.len();
    while b > 0 && py_isspace(t[b - 1]) {
        b -= 1;
    }
    &t[..b]
}
fn ed(source: &[char], edits: &[(usize, usize, String)]) -> Vec<char> {
    let v: Vec<(usize, usize, Vec<char>)> = edits.iter().map(|(a, b, t)| (*a, *b, cs(t))).collect();
    edit(source, &v)
}
/// `x & -x != 1 << n` helper: `x & -x == 1 << n`.
fn lowbit_is(x: i128, n: i128) -> bool {
    x != 0 && (x & -x) == (1i128 << n)
}
fn strs(a: &[&str]) -> BTreeSet<String> {
    a.iter().map(|s| s.to_string()).collect()
}

// ---------------------------------------------------------------------------------------------------------------

fn word_shifts(rows: &[Row]) -> R<Vec<(usize, String, i128)>> {
    let mut hits = vec![];
    for (row, r) in rows.iter().enumerate() {
        if r.m == " " {
            continue;
        }
        let (wanted, staged) = (fm(&shift_re(), &r.w), fm(&shift_re(), &r.c));
        if let (Some(w), Some(s)) = (wanted, staged) {
            if w.gx(1) == s.gx(1) && w.gx(2) == s.gx(2) {
                let amount = int(&w.gx(3))?;
                if 1 <= amount && amount <= 29 && int(&s.gx(3))? == amount + 2 {
                    hits.push((row, w.gx(1), amount));
                }
            }
        }
    }
    Ok(hits)
}

fn float_table(part: &View, name: &[char], header: &[char], rows: &[Row]) -> R<Option<Vec<char>>> {
    let decl_area = &part.clean[..part.opening];
    let n = esc(&st(name));
    let signature = se(&format!(r"\bf32\s+{n}\(s32 (?P<index>{IDENT})\)\s*$"), decl_area);
    let stmt = rstrip_set(part.body(), "}\n ");
    let first_body = mt_flags(
        &format!(r"\s*return \*\(&(?P<base>{IDENT}) \+ \(\(\((?P<index>{IDENT}) \+ (?P<offset>{NUMBER})\) & (?P<mask>{NUMBER})\) \* 4\)\);\s*"),
        &stmt,
        0,
        true,
    );
    let (offset, body);
    let first_ok = match (&signature, &first_body) {
        (Some(s), Some(b)) => s.g("index") == b.g("index") && int(&b.g("mask"))? == 255,
        _ => false,
    };
    if first_ok {
        let b = first_body.unwrap();
        offset = format!("({} + {})", b.g("index"), b.g("offset"));
        body = Some(b);
    } else {
        let signature = se(&format!(r"\bf32\s+{n}\s*\(\s*f32\s+({IDENT})\s*\)\s*$"), decl_area);
        let cast_index = format!(r"\(s32\)\s*(?P<index>{IDENT})");
        let address = format!(r"\s*return\s*\*\(&(?P<base>{IDENT})\s*\+\s*\(\(");
        let tail = format!(r"\s*&\s*(?P<mask>{NUMBER})\)\s*\*\s*4\)\)\s*;\s*");
        let mut b = mt_flags(&format!("{address}{cast_index}{tail}"), &stmt, 0, true);
        if b.is_none() {
            b = mt_flags(&format!(r"{address}\((?P<biased>{cast_index}\s*[+-]\s*{NUMBER})\){tail}"), &stmt, 0, true);
        }
        let (sig, b) = match (signature, b) {
            (Some(s), Some(b)) => (s, b),
            _ => return Ok(None),
        };
        if sig.gx(1) != b.g("index") {
            return Ok(None);
        }
        let mut o = format!("(s32){}", b.g("index"));
        if b.re.names.contains_key("biased") {
            if let Some(bias) = b.gi(b.re.names["biased"]) {
                o = format!("({bias})");
            }
        }
        offset = o;
        body = Some(b);
    }
    let body = body.unwrap();
    let base = body.g("base");
    let decl = se(&format!(r"\bextern M2C_UNK {base};"), decl_area);
    let lw = format!(r"lwc1\s+\$\w+,\s*%lo\({base}\)\(\$\w+\)");
    let mut any_lw = false;
    for r in rows {
        if fm(&lw, &r.w).is_some() {
            any_lw = true;
            break;
        }
    }
    let any_cvt = rows.iter().any(|r| fm(r"cvt\.s\.w\s+\$\w+,\s*\$\w+", &r.c).is_some());
    let decl = match decl {
        Some(d) if !has(&format!(r"\b{base}\b"), header) && count(&format!(r"(\b{base}\b)"), &part.clean) == 2 && any_lw && any_cvt => d,
        _ => return Ok(None),
    };
    let end = rstrip_ws(&part.clean[..part.end]).len() - 1;
    let replacement = format!("\n    return {base}[{offset} & {}];\n", body.g("mask"));
    Ok(Some(ed(&part.source, &[(decl.s(), decl.e(), format!("extern f32 {base}[];")), (part.opening + 1, end, replacement)])))
}

fn stride(part: &View, header: &[char], amount: Option<i128>, bases: &BTreeSet<String>) -> R<Option<(usize, usize, String)>> {
    let pattern = rg(&format!(r"(?m)^    (?P<local>{IDENT}) = (?P<index>{IDENT}) \* (?P<stride>{NUMBER});"), 0);
    for hit in fa(&pattern, &part.clean, part.opening + 1, part.end) {
        let stride = int(&hit.g("stride"))?;
        if !(0 < stride && stride <= 0x10000) || stride % 4 != 0 {
            continue;
        }
        let local = hit.g("local");
        if !has(&format!(r"\bs32 {local};"), part.body()) {
            continue;
        }
        let uses = findall1(&format!(r"\*\(&({IDENT}) \+ {local}\)"), part.body());
        let set: BTreeSet<&String> = uses.iter().collect();
        if uses.is_empty() || set.len() != uses.len() || count(&format!(r"\b{local}\b"), part.body()) != uses.len() + 2 {
            continue;
        }
        if let Some(a) = amount {
            if uses.len() < 2 || !uses.iter().any(|u| bases.contains(u)) || !lowbit_is(stride, a) {
                continue;
            }
        }
        if uses.iter().any(|symbol| !has(&format!(r"\bextern M2C_UNK {symbol};"), &part.clean[..part.opening]) || has(&format!(r"\b{symbol}\b"), header)) {
            continue;
        }
        return Ok(Some((hit.gs("stride"), hit.ge("stride"), (stride / 4).to_string())));
    }
    Ok(None)
}

fn stage_call(part: &View, rows: &[Row]) -> R<Option<(usize, usize, String)>> {
    let changed: Vec<&str> = rows.iter().filter(|r| r.m != " ").map(|r| r.w.as_str()).collect();
    if !changed.iter().any(|op| fm(r"andi \$v[01], \$a2, (?:1|0x1)", op).is_some()) {
        return Ok(None);
    }
    if !changed.iter().any(|op| fm(r"addu \$a2, \$a2, \$v[01]", op).is_some()) {
        return Ok(None);
    }
    let pattern = rg(&format!(r"(?m)^    (?P<call>{IDENT}\([^;\n]+, )(?P<value>{IDENT}) \+ \((?P=value) & 1\)\);"), 0);
    let names: BTreeSet<String> = locals_for(part).iter().map(|d| st(d.name(part))).collect();
    for hit in fa(&pattern, &part.clean, part.opening + 1, part.end) {
        let value = hit.g("value");
        if !names.contains(&value) || has(&format!(r"\b{value}\b"), &cs(&hit.g("call"))) {
            continue;
        }
        if !has(&format!(r"(?m)^    {value} = M2C_FIELD\({IDENT}, s32 \*, {NUMBER}\);\s*$"), sl(&part.clean, part.opening + 1, hit.s())) {
            // `re.search` with the (?m) flag inside the pattern
            continue;
        }
        let replacement = format!("    {value} = {value} + ({value} & 1);\n    {}{value});", hit.g("call"));
        return Ok(Some((hit.s(), hit.e(), replacement)));
    }
    Ok(None)
}

fn scale_bases(rows: &[Row], row: usize, register: &str, side: usize) -> BTreeSet<String> {
    let code: Vec<&str> = rows.iter().map(|r| r.side(side)).collect();
    let index = esc(register);
    let high = format!(r"lui (?P<base>\$\w+), %hi\((?P<name>{IDENT})\)");
    let mut result = BTreeSet::new();
    let mut i = row + 1;
    while i + 2 < code.len() {
        if let Some(hit) = fm(&high, code[i]) {
            let (base, name) = (esc(&hit.g("base")), hit.g("name"));
            if fm(&format!(r"addu {base}, {base}, {index}"), code[i + 1]).is_some() {
                let immediate = fm(&format!(r"lw \$\w+, %lo\({name}\)\({base}\)"), code[i + 2]).is_some();
                let call_slot = i + 3 < code.len()
                    && fm(&format!(r"jal {IDENT}"), code[i + 2]).is_some()
                    && fm(&format!(r"lw \$a[0-3], %lo\({name}\)\({base}\)"), code[i + 3]).is_some();
                if immediate || call_slot {
                    result.insert(name.clone());
                    if hit.g("base") == register {
                        break;
                    }
                }
            }
        }
        if mt(&format!(r"(?:[bj]\w*|\w+ {index},)\s"), code[i]).is_some() {
            break;
        }
        i += 1;
    }
    if row + 2 < code.len() {
        if let Some(add) = fm(&format!(r"addu {index}, {index}, (?P<base>\$\w+)"), code[row + 1]) {
            if fm(&format!(r"lw \$\w+, (?:0|0x0)?\({index}\)"), code[row + 2]).is_some() {
                let base = esc(&add.g("base"));
                let mut i = row as isize - 1;
                while i > 0 {
                    let iu = i as usize;
                    if mt(&format!(r"\w+ {base},"), code[iu]).is_some() {
                        if let Some(bind) = fm(&high, code[iu - 1]) {
                            if bind.g("base") == add.g("base") && fm(&format!(r"addiu {base}, {base}, %lo\({}\)", bind.g("name")), code[iu]).is_some() {
                                result.insert(bind.g("name"));
                            }
                        }
                        break;
                    }
                    i -= 1;
                }
            }
        }
    }
    result
}

fn read_declaration(part: &View, header: &[char], symbol: &str, uses: usize, kind: &str) -> Option<(usize, usize)> {
    let found = se(&format!(r"\bextern {kind} {symbol};"), &part.clean[..part.opening])?;
    if has(&format!(r"\b{symbol}\b"), header) || count(&format!(r"(\b{symbol}\b)"), &part.clean) != uses + 1 {
        return None;
    }
    Some((found.s(), found.e()))
}

struct Inline<'a> {
    kind: &'a str,
    width: i128,
    byte_shift: Option<i128>,
    require_cast: bool,
    declared: &'a str,
}
impl<'a> Inline<'a> {
    fn new(kind: &'a str, width: i128, byte_shift: Option<i128>) -> Inline<'a> {
        Inline { kind, width, byte_shift, require_cast: false, declared: "M2C_UNK" }
    }
}

fn inline_scale(part: &View, header: &[char], symbols: &BTreeSet<String>, o: &Inline) -> R<Option<Vec<char>>> {
    let (kind, width, byte_shift) = (o.kind, o.width, o.byte_shift);
    let product = format!(r"\((?P<value>.+) \* (?P<scale>{NUMBER})\)");
    let patterns = [
        rg(&format!(r"(?:(?&)(?P<table>{IDENT}) \+ {product})\Z"), DOTALL),
        rg(&format!(r"(?:{product} \+ &(?P<table>{IDENT}))\Z"), DOTALL),
    ];
    let mut matches: Vec<Vec<(usize, usize, String)>> = vec![];
    let deref_re = rg(r"\*\(", 0);
    let cast_re = format!(r"\(\s*{kind}\s*\)\s*$");
    for deref in fa(&deref_re, &part.clean, part.opening + 1, part.end) {
        if o.require_cast {
            let from = part.opening.max(deref.s().saturating_sub(16));
            if !has(&cast_re, sl(&part.clean, from, deref.s())) {
                continue;
            }
        }
        let end = match close_paren(&part.clean, deref.e() - 1) {
            Some(e) => e,
            None => continue,
        };
        if write_follows(&part.clean, end) {
            continue;
        }
        let address = sl(&part.clean, deref.e(), end - 1).to_vec();
        let mut hit = None;
        for p in &patterns {
            if let Some(m) = p.match_at(&address, 0) {
                hit = Some(Cap { t: Cow::Owned(address.clone()), c: m, re: p.clone() });
                break;
            }
        }
        let hit = match hit {
            Some(h) => h,
            None => continue,
        };
        let (table, value) = (hit.g("table"), hit.g("value"));
        if !symbols.contains(&table) || has(r"[;{}=]|\+\+|--", &cs(&value)) {
            continue;
        }
        let scale = int(&hit.g("scale"))?;
        if width > 1 && scale != width && byte_shift.is_none() {
            continue;
        }
        if let Some(b) = byte_shift {
            if !lowbit_is(scale, b) {
                continue;
            }
        }
        let declaration = read_declaration(part, header, &table, 1, o.declared);
        if let Some(decl) = declaration {
            if !has(r"/[*/]", sl(&part.source, deref.s(), end)) {
                let (text, declared_type);
                if width > 1 && scale != width {
                    let mut value = value.clone();
                    if close_paren(&cs(&format!("({value})")), 0) != Some(value.chars().count() + 2) {
                        continue;
                    }
                    if fm(IDENT, &value).is_none() {
                        value = format!("({value})");
                    }
                    text = format!("*({kind} *)({table} + {value} * {})", hit.g("scale"));
                    declared_type = "u8".to_string();
                } else {
                    let index = if width > 1 { value.clone() } else { format!("{value} * {}", hit.g("scale")) };
                    text = format!("{table}[{index}]");
                    declared_type = kind.to_string();
                }
                matches.push(vec![(decl.0, decl.1, format!("extern {declared_type} {table}[];")), (deref.s(), end, text)]);
            }
        }
    }
    Ok(if matches.len() == 1 { Some(ed(&part.source, &matches[0])) } else { None })
}
fn repeated_word_table(part: &View, header: &[char], rows: &[Row], shifts: &[(usize, String, i128)]) -> R<Vec<(String, Vec<char>)>> {
    let mut tables: BTreeMap<String, usize> = BTreeMap::new();
    for (row, register, amount) in shifts {
        if *amount != 2 {
            continue;
        }
        let a = scale_bases(rows, *row, register, 1);
        let b = scale_bases(rows, *row, register, 2);
        for t in a.intersection(&b) {
            *tables.entry(t.clone()).or_insert(0) += 1;
        }
    }
    let mut candidates = vec![];
    for (table, count_) in &tables {
        if *count_ < 2 {
            continue;
        }
        let mut refs: Vec<(usize, usize, String)> = vec![];
        let prefix = rg(&format!(r"\*\(\s*&{}\s*\+\s*\(", esc(table)), 0);
        for access in fa(&prefix, &part.clean, part.opening + 1, part.end) {
            let end = match close_paren(&part.clean, access.e() - 1) {
                Some(e) => e,
                None => continue,
            };
            let index = mt_flags(r"(.+?)\s*\*\s*(?:4|0x4)\s*", sl(&part.clean, access.e(), end - 1), DOTALL, true);
            let outer = mt_at(&rg(r"\s*\)", 0), sl(&part.clean, end, part.end), 0);
            let (index, outer) = match (index, outer) {
                (Some(i), Some(o)) => (i, o),
                _ => continue,
            };
            let i1 = index.gx(1);
            if has(r"[;{}=]|\+\+|--", &cs(&i1)) {
                continue;
            }
            let stop = end + outer.e();
            if write_follows(&part.clean, stop) || has(r"/[*/]", sl(&part.source, access.s(), stop)) {
                continue;
            }
            refs.push((access.s(), stop, format!("{table}[{i1}]")));
        }
        if refs.len() < 2 {
            continue;
        }
        let decl = match read_declaration(part, header, table, refs.len(), "M2C_UNK") {
            Some(d) => d,
            None => continue,
        };
        let mut all = vec![(decl.0, decl.1, format!("extern M2C_UNK {table}[];"))];
        all.extend(refs);
        candidates.push(("measured_repeated_word_table".to_string(), ed(&part.source, &all)));
        if candidates.len() == 2 {
            break;
        }
    }
    Ok(candidates)
}

fn indirect_halfword_table(part: &View, header: &[char], rows: &[Row], row: usize, register: &str, amount: i128) -> R<Option<Vec<char>>> {
    if amount != 1 || row + 2 >= rows.len() {
        return Ok(None);
    }
    let r = esc(register);
    if fm(&format!(r"addu {r}, {r}, \$s[0-7]"), &rows[row + 1].w).is_none() || rows[row + 1].w != rows[row + 1].c {
        return Ok(None);
    }
    let address = esc(&format!("({register})"));
    let load = match fm(&format!(r"lhu (\$a[0-3]), {address}"), &rows[row + 2].w) {
        Some(l) => l,
        None => return Ok(None),
    };
    if fm(&format!(r"lhu {}, (?:2|0x2){address}", esc(&load.gx(1))), &rows[row + 2].c).is_none() {
        return Ok(None);
    }
    let mut picks: Vec<Vec<(usize, usize, String)>> = vec![];
    let body = part.body();
    for decl in fall(&format!(r"\b(?P<type>M2C_UNK)\s*\*\s*(?P<ptr>{IDENT})\s*;"), body, 0) {
        let ptr = decl.g("ptr");
        let assignments = fall(&format!(r"\b{ptr}\s*=\s*(?P<address>(?&)(?P<table>{IDENT}))\s*;"), body, 0);
        let lookup = fall(&format!(r"\*\(\((?P<index>[^;{{}}=]+?) \* (?:2|0x2)\) \+ {ptr}\)"), body, 0);
        if assignments.len() < 2 || lookup.len() != 1 {
            continue;
        }
        if count(&format!(r"\b{ptr}\b"), body) != assignments.len() + 2 {
            continue;
        }
        if assignments.iter().any(|h| read_declaration(part, header, &h.g("table"), 1, "M2C_UNK").is_none()) {
            continue;
        }
        let use_ = &lookup[0];
        let index = use_.g("index");
        if close_paren(&cs(&format!("({index})")), 0) != Some(index.chars().count() + 2) || write_follows(body, use_.e()) || has(r"\+\+|--", &cs(&index)) {
            continue;
        }
        let mut fixes: Vec<(usize, usize, String)> = vec![(decl.gs("type"), decl.ge("type"), "u16".into()), (use_.s(), use_.e(), format!("{ptr}[{index}]"))];
        for h in &assignments {
            fixes.push((h.gs("address"), h.gs("address"), "(u16 *)".into()));
        }
        let offset = part.opening + 1;
        picks.push(fixes.into_iter().map(|(a, b, t)| (offset + a, offset + b, t)).collect());
    }
    Ok(if picks.len() == 1 { Some(ed(&part.source, &picks[0])) } else { None })
}

fn float_record_load(part: &View, header: &[char], rows: &[Row], row: usize, register: &str, amount: i128) -> R<Option<Vec<char>>> {
    if amount < 2 || row + 4 >= rows.len() {
        return Ok(None);
    }
    let (hi, add, load, convert) = (&rows[row + 1], &rows[row + 2], &rows[row + 3], &rows[row + 4]);
    if [hi, add, load].iter().any(|r| r.m != " " || r.w != r.c) {
        return Ok(None);
    }
    let base = match fm(&format!(r"lui (?P<reg>\$\w+), %hi\((?P<table>{IDENT})\)"), &hi.w) {
        Some(b) => b,
        None => return Ok(None),
    };
    if add.w != format!("addu {}, {}, {register}", base.g("reg"), base.g("reg")) {
        return Ok(None);
    }
    let addr = esc(&format!("%lo({})({})", base.g("table"), base.g("reg")));
    let field = match fm(&format!(r"lwc1 (\$f\d+), {addr}"), &load.w) {
        Some(f) => f,
        None => return Ok(None),
    };
    if !convert.is(">", "", &format!("cvt.s.w {}, {}", field.gx(1), field.gx(1))) {
        return Ok(None);
    }
    inline_scale(part, header, &BTreeSet::from([base.g("table")]), &Inline::new("f32", 4, Some(amount)))
}

fn relocated_scaled_load(part: &View, header: &[char], rows_in: &[Row], row: usize, register: &str, amount: i128) -> R<Option<Vec<char>>> {
    let mut rows: Vec<Row> = rows_in.to_vec();
    if row + 1 < rows.len() {
        let r = &rows[row + 1];
        if r.m == " " && r.w == r.c && fm(&format!(r"sw \$ra, {NUMBER}\(\$sp\)"), &r.w).is_some() {
            rows.remove(row + 1);
        }
    }
    let mut load_row = row + 3;
    if load_row < rows.len() && (rows[load_row].w.starts_with("jr ") || rows[load_row].w.starts_with("jal ")) {
        load_row += 1;
    }
    if load_row >= rows.len() || rows[load_row].m == " " {
        return Ok(None);
    }
    let mut local: BTreeSet<usize> = BTreeSet::from([row, load_row]);
    if rows[row + 1].m != " " {
        local.insert(row + 1);
    }
    let mut high: Vec<(String, String, String)> = vec![];
    let mut low: Vec<(String, String)> = vec![];
    for side in [1usize, 2] {
        let addend = if side == 2 { r"(?:\+(?:0x2|2))?" } else { "" };
        let base = match fm(&format!(r"lui (\$\w+), %hi\(({IDENT})({addend})\)"), rows[row + 1].side(side)) {
            Some(b) => b,
            None => return Ok(None),
        };
        let (b1, b2, b3) = (base.gx(1), base.gx(2), base.gx(3));
        if fm(&format!(r"addu {}, {}, {}", esc(&b1), esc(&b1), esc(register)), rows[row + 2].side(side)).is_none() {
            return Ok(None);
        }
        if load_row == row + 4 {
            let preceding = rows[row + 3].side(side);
            if preceding != "jr $ra" && fm(&format!(r"jal {IDENT}"), preceding).is_none() {
                return Ok(None);
            }
        }
        let load = match fm(&format!(r"(lh|lhu|lb|lbu|lw) (\$\w+), %lo\({b2}{}\)\({}\)", esc(&b3), esc(&b1)), rows[load_row].side(side)) {
            Some(l) => l,
            None => return Ok(None),
        };
        high.push((b1, b2, b3));
        low.push((load.gx(1), load.gx(2)));
    }
    if high[0].0 != high[1].0 || low[0].1 != low[1].1 {
        return Ok(None);
    }
    if low[0].0 == "lbu" && low[1].0 == "lw" {
        let value = esc(&low[0].1);
        let sb = format!(r"sb {value}, .+");
        if high[0] != high[1]
            || load_row != row + 3
            || amount < 2
            || rows[row + 1..load_row].iter().any(|e| e.m != " " || e.w != e.c)
            || rows.iter().enumerate().any(|(i, r)| !local.contains(&i) && r.m != " " && r.m != "o")
            || !rows[(load_row + 1).min(rows.len())..(load_row + 3).min(rows.len())].iter().any(|r| r.w == r.c && fm(&sb, &r.w).is_some())
        {
            return Ok(None);
        }
        let mut o = Inline::new("u8", 1, Some(amount));
        o.require_cast = true;
        return inline_scale(part, header, &BTreeSet::from([high[0].1.clone()]), &o);
    }
    if low[0] != low[1] || low[0].0 == "lw" {
        return Ok(None);
    }
    if !high[1].2.is_empty() && high[0].1 != high[1].1 {
        return Ok(None);
    }
    let (kind, width) = match low[0].0.as_str() {
        "lh" => ("s16", 2),
        "lhu" => ("u16", 2),
        "lb" => ("s8", 1),
        _ => ("u8", 1),
    };
    if width == 1 && (amount < 2 || !high[1].2.is_empty()) {
        return Ok(None);
    }
    if rows.iter().enumerate().any(|(i, r)| r.m != " " && !local.contains(&i)) && (width != 2 || high[1].2.is_empty() || (row + 2..load_row).any(|i| rows[i].m != " ")) {
        return Ok(None);
    }
    inline_scale(part, header, &BTreeSet::from([high[0].1.clone()]), &Inline::new(kind, width, Some(amount)))
}

fn halfword_scans(source: &[char], name: &[char], rows: &[Row]) -> R<Option<Vec<char>>> {
    let changes: Vec<usize> = rows.iter().enumerate().filter(|(_, r)| r.m != " ").map(|(i, _)| i).collect();
    if changes.len() != 2 {
        return Ok(None);
    }
    let mut bases = BTreeSet::new();
    for &row in &changes {
        if row < 1 || row + 3 >= rows.len() {
            return Ok(None);
        }
        let (target, current) = (fm(&shift_re(), &rows[row].w), fm(&shift_re(), &rows[row].c));
        let (target, current) = match (target, current) {
            (Some(t), Some(c)) => (t, c),
            _ => return Ok(None),
        };
        if target.gx(1) != current.gx(1) || target.gx(2) != current.gx(2) || int(&target.gx(3))? != 1 || int(&current.gx(3))? != 2 {
            return Ok(None);
        }
        let register = esc(&target.gx(1));
        let (clip, add, load, branch) = (&rows[row - 1].w, &rows[row + 1].w, &rows[row + 2].w, &rows[row + 3].w);
        if fm(&format!(r"andi {}, \$\w+, (?:65535|0x[fF]{{4}})", esc(&target.gx(2))), clip).is_none() {
            return Ok(None);
        }
        let base = match fm(&format!(r"addu {register}, {register}, (\$a[0-3])"), add) {
            Some(b) => b,
            None => return Ok(None),
        };
        let value = match fm(&format!(r"lhu (\$\w+), (?:0|0x0)?\({register}\)"), load) {
            Some(v) => v,
            None => return Ok(None),
        };
        let lp = match fm(&format!(r"b(?:eq|ne)l? {}, \$\w+, ({NUMBER})", esc(&value.gx(1))), branch) {
            Some(l) => l,
            None => return Ok(None),
        };
        let lv = int(&lp.gx(1))?;
        if lv % 4 != 0 || lv / 4 > row as i128 - 1 {
            return Ok(None);
        }
        bases.insert(base.gx(1));
    }
    if bases != strs(&["$a0"]) {
        return Ok(None);
    }
    let part = match view(source, name) {
        Some(p) => p,
        None => return Ok(None),
    };
    let signature = format!(r"\b{}\(\s*u16\s*\*\s*(?P<base>{IDENT})\s*[,)]\s*[^{{}};]*$", esc(&st(name)));
    let wh = match se(&signature, &part.clean[..part.opening]) {
        Some(w) => w,
        None => return Ok(None),
    };
    let pointer = wh.g("base");
    let pattern = rg(&format!(r"\*\(\(\((?P<index>{IDENT} & (?:0x[fF]{{4}}|65535))\) \* (?:2|0x2)\) \+ {pointer}\)"), 0);
    let refs = fa(&pattern, &part.clean, part.opening + 1, part.end);
    let idx: BTreeSet<String> = refs.iter().map(|r| r.g("index")).collect();
    if refs.len() != changes.len() || idx.len() != 1 {
        return Ok(None);
    }
    let eq = rg(r"\s*(?:==|!=)", 0);
    if refs.iter().any(|r| mt_at(&eq, &part.clean, r.e()).is_none()) {
        return Ok(None);
    }
    let edits: Vec<(usize, usize, String)> = refs.iter().map(|r| (r.s(), r.e(), format!("*(({}) + {pointer})", r.g("index")))).collect();
    Ok(Some(ed(source, &edits)))
}

fn shared_shift(part: &View, header: &[char], symbols: &BTreeSet<String>, amount: i128) -> R<Option<Vec<char>>> {
    let pattern = rg(&format!(r"(?m)^\s*(?P<offset>{IDENT}) = \({IDENT} & (?:255|0xFF)\) << (?P<amount>{NUMBER});"), 0);
    let body = part.body();
    for hit in fa(&pattern, &part.clean, part.opening + 1, part.end) {
        let offset = hit.g("offset");
        if int(&hit.g("amount"))? != amount || !has(&format!(r"\bs32 {offset};"), body) {
            continue;
        }
        let refs = fall(&format!(r"\*\(&(?P<table>{IDENT}) \+ {offset}\)"), body, 0);
        if refs.iter().any(|r| write_follows(body, r.e())) {
            continue;
        }
        let names: Vec<String> = refs.iter().map(|r| r.g("table")).collect();
        let set: BTreeSet<String> = names.iter().cloned().collect();
        if names.is_empty() || set != *symbols || set.len() != names.len() {
            continue;
        }
        if count(&format!(r"\b{offset}\b"), body) != refs.len() + 2 {
            continue;
        }
        let decls: Vec<Option<(usize, usize)>> = names.iter().map(|t| read_declaration(part, header, t, 1, "M2C_UNK")).collect();
        if decls.iter().any(|d| d.is_none()) {
            continue;
        }
        let mut edits = vec![(hit.gs("amount"), hit.ge("amount"), (amount - 2).to_string())];
        let start = part.opening + 1;
        for ((table, decl), r) in names.iter().zip(decls).zip(&refs) {
            let d = decl.unwrap();
            edits.push((d.0, d.1, format!("extern M2C_UNK {table}[];")));
            edits.push((start + r.s(), start + r.e(), format!("{table}[{offset}]")));
        }
        return Ok(Some(ed(&part.source, &edits)));
    }
    Ok(None)
}

fn indirect_word_stores(lp: &[&str], register: &str) -> R<BTreeSet<i128>> {
    let mut offsets = BTreeSet::new();
    for i in 0..lp.len().saturating_sub(1) {
        let load = match fm(&format!(r"lw (\$\w+), (?:0|0x0)?\({}\)", esc(register)), lp[i]) {
            Some(l) => l,
            None => continue,
        };
        if load.gx(1) == register {
            continue;
        }
        let reg = esc(&load.gx(1));
        for following in &lp[i + 1..(i + 3).min(lp.len())] {
            if let Some(store) = fm(&format!(r"sw \$zero, ({NUMBER})\({reg}\)"), following) {
                offsets.insert(int(&store.gx(1))?);
                break;
            }
            if fm(&format!(r"addiu (?!{reg},|{},)\$\w+, \$\w+, {NUMBER}", esc(register)), following).is_none() {
                break;
            }
        }
    }
    Ok(offsets)
}

fn loop_step(source: &[char], name: &[char], rows: &[Row]) -> R<Option<Vec<char>>> {
    let changed: Vec<usize> = rows.iter().enumerate().filter(|(_, r)| r.m != " ").map(|(i, _)| i).collect();
    if changed.len() != 1 {
        return Ok(None);
    }
    let index = changed[0];
    let step = r"addiu (?P<reg>\$\w+), (?P=reg), (?P<step>-?(?:0x[0-9a-fA-F]+|[0-9]+))";
    let (wanted, current) = (fm(step, &rows[index].w), fm(step, &rows[index].c));
    let (wanted, current) = match (wanted, current) {
        (Some(w), Some(c)) => (w, c),
        _ => return Ok(None),
    };
    let wreg = wanted.g("reg");
    if wreg != current.g("reg") || wreg == "$sp" || wreg == "$zero" {
        return Ok(None);
    }
    let conv = |val: &str| -> R<i128> {
        let sign = if val.starts_with('-') { -1 } else { 1 };
        Ok(sign * int(val.trim_start_matches('-'))?)
    };
    let (byte_step, scaled_step) = (conv(&wanted.g("step"))?, conv(&current.g("step"))?);
    if byte_step == 0 || (scaled_step != 2 * byte_step && scaled_step != 4 * byte_step) || index < 2 {
        return Ok(None);
    }
    let branch = match fm(&format!(r"b(?:nez|eqz|gtz|gez|ltz|lez) \$\w+, ({NUMBER})"), &rows[index - 1].w) {
        Some(b) => b,
        None => return Ok(None),
    };
    let bv = int(&branch.gx(1))?;
    let (start, misalignment) = (bv.div_euclid(4), bv.rem_euclid(4));
    if misalignment != 0 || start >= index as i128 - 1 {
        return Ok(None);
    }
    let width = scaled_step.div_euclid(byte_step);
    let (load, store) = if width == 2 { (r"lh[u]?", "sh") } else { ("lw", "sw") };
    let operand = format!(r"\$\w+, (?:0|0x0)?\({}\)", esc(&wreg));
    let lp: Vec<&str> = rows[start as usize..index - 1].iter().map(|r| r.w.as_str()).collect();
    let direct = lp.iter().any(|a| fm(&format!("{load} {operand}"), a).is_some()) && lp.iter().any(|a| fm(&format!("{store} {operand}"), a).is_some());
    let indirect = if width == 4 && byte_step == 4 && !direct { indirect_word_stores(&lp, &wreg)? } else { BTreeSet::new() };
    if !direct && indirect.len() < 2 {
        return Ok(None);
    }
    let part = match view(source, name) {
        Some(p) => p,
        None => return Ok(None),
    };
    let bits = width * 8;
    let operator = if byte_step > 0 { r"\+=" } else { "-=" };
    let body = part.body();
    let mut updates = vec![];
    for hit in fall(&format!(r"(?m)^\s*(?P<ptr>{IDENT})\s*{operator}\s*(?P<step>{NUMBER})\s*;"), body, 0) {
        if int(&hit.g("step"))? != byte_step.abs() || byte_step.rem_euclid(width) != 0 {
            continue;
        }
        let ptr = hit.g("ptr");
        let declaration = if direct { format!(r"[su]{bits}\s*\*\s*{ptr}\b") } else { format!(r"void\s*\*\s*\*\s*{ptr}\b") };
        let before = &body[..hit.s()];
        if count(&format!(r"(?m)^\s*{declaration}\s*;"), before) != 1 {
            continue;
        }
        if direct {
            if !has(&format!(r"(?m)^\s*\*\s*{ptr}\s*[+\-*/%&|^]?=(?!=)"), before) {
                continue;
            }
        } else {
            let fields = findall1(&format!(r"M2C_FIELD\(\*{ptr}, [su]32 \*, ({NUMBER})\) = 0;"), before);
            let mut set = BTreeSet::new();
            for f in &fields {
                set.insert(int(f)?);
            }
            if set != indirect {
                continue;
            }
        }
        if has(&format!(r"(?&)\s*{ptr}\b"), body) {
            continue;
        }
        let offset = part.opening + 1;
        updates.push((offset + hit.gs("step"), offset + hit.ge("step"), (byte_step.abs() / width).to_string()));
    }
    Ok(if updates.len() == 1 { Some(ed(source, &updates)) } else { None })
}

fn divmod4(v: i128) -> (i128, i128) {
    (v.div_euclid(4), v.rem_euclid(4))
}

fn under_scaled_halfword_cursor(source: &[char], name: &[char], rows: &[Row]) -> R<Option<Vec<char>>> {
    let s = st(source);
    if !s.contains("char *") || !s.contains("+=") {
        return Ok(None);
    }
    let mut advances: Vec<(i128, i128)> = vec![];
    let mut target: Vec<&str> = vec![];
    let mut previous = "";
    let step = format!(r"addiu (\$\w+), \1, ({NUMBER})");
    let back_edge = format!(r"bnez \$\w+, ({NUMBER})(?: \[bytes [0-9a-f]+\])?");
    for r in rows {
        if r.w.is_empty() {
            continue;
        }
        if r.m != " " {
            if let (Some(a), Some(b)) = (fm(&step, &r.w), fm(&step, &r.c)) {
                let (a1, a2, b2) = (a.gx(1), int(&a.gx(2))?, b.gx(2));
                if a1 == b.gx(1) && a1 != "$sp" && a1 != "$zero" {
                    let bi = int(&b2)?;
                    if 0 < bi && bi <= 32 && a2 == 2 * bi {
                        if let Some(branch) = fm(&back_edge, previous) {
                            let (start, remainder) = divmod4(int(&branch.gx(1))?);
                            let halfword = format!(r"lh[u]? \$\w+, (?:0|0x0)?\({}\)", esc(&a1));
                            if remainder == 0 && start < target.len() as i128 - 1 && target[start as usize..].iter().any(|op| fm(&halfword, op).is_some()) {
                                advances.push((bi, a2));
                            }
                        }
                    }
                }
            }
        }
        target.push(&r.w);
        previous = &r.w;
    }
    if advances.len() != 1 {
        return Ok(None);
    }
    let part = match view(source, name) {
        Some(p) => p,
        None => return Ok(None),
    };
    let (current, wanted) = advances[0];
    let body = part.body();
    let mut edits = vec![];
    for hit in fall(&format!(r"(?m)^\s*char\s*\*\s*({IDENT})\s*;"), body, 0) {
        let pointer = hit.gx(1);
        let assignment = format!(r"\b{pointer}\s*=\s*\(*\s*\*\s*\([su]16\s*\*\*\)");
        let use_ = format!(r"\*\s*\([su]16\s*\*\)\s*{pointer}\b");
        if !has(&assignment, body) || !has(&use_, body) {
            continue;
        }
        for update in fall(&format!(r"(?m)^\s*{pointer}\s*\+=\s*({NUMBER})\s*;"), body, 0) {
            if int(&update.gx(1))? == current {
                let offset = part.opening + 1;
                edits.push((offset + update.c[2].unwrap(), offset + update.c[3].unwrap(), wanted.to_string()));
            }
        }
    }
    Ok(if edits.len() == 1 { Some(ed(source, &edits)) } else { None })
}

fn call_byte_offset(source: &[char], name: &[char], rows: &[Row]) -> R<Option<Vec<char>>> {
    let mism: Vec<usize> = rows.iter().enumerate().filter(|(_, r)| r.m != " ").map(|(i, _)| i).collect();
    if mism.len() != 1 || mism[0] < 2 {
        return Ok(None);
    }
    let i = mism[0];
    let add = format!(r"addiu \$a1, \$a1, ({NUMBER})");
    let (target, candidate) = (fm(&add, &rows[i].w), fm(&add, &rows[i].c));
    let call = fm(&format!(r"jal ({IDENT})"), &rows[i - 1].w);
    let (target, candidate, call) = match (target, candidate, call) {
        (Some(t), Some(c), Some(k)) if rows[i - 1].w == rows[i - 1].c => (t, c, k),
        _ => return Ok(None),
    };
    let tv = int(&target.gx(1))?;
    if !(0 < tv) || int(&candidate.gx(1))? != 2 * tv {
        return Ok(None);
    }
    if !rows[i.saturating_sub(4).max(0)..i - 1].iter().any(|r| r.w == r.c && fm(r"lhu \$a2, (?:0|0x0)?\(\$a1\)", &r.w).is_some()) {
        return Ok(None);
    }
    let part = match view(source, name) {
        Some(p) => p,
        None => return Ok(None),
    };
    let parameters = match se(&format!(r"\b{}\s*\([^,()]+,\s*u16\s*\*\s*({IDENT})\s*\)\s*$", esc(&st(name))), &part.clean[..part.opening]) {
        Some(p) => p,
        None => return Ok(None),
    };
    let pointer = parameters.gx(1);
    let stmt = rstrip_set(part.body(), "}\n ");
    let body = match mt_flags(
        &format!(r"\s*{}\([^,;{{}}]+,\s*(?P<address>{pointer}\s*\+\s*(?P<offset>{NUMBER}))\s*,\s*\*\s*{pointer}\s*\)\s*;\s*", call.gx(1)),
        &stmt,
        0,
        true,
    ) {
        Some(b) => b,
        None => return Ok(None),
    };
    if int(&body.g("offset"))? != tv {
        return Ok(None);
    }
    let (a, b) = (part.opening + 1 + body.gs("address"), part.opening + 1 + body.ge("address"));
    if st(sl(source, a, b)) == body.g("address") {
        return Ok(Some(ed(source, &[(a, b, format!("(u8 *){}", body.g("address")))])));
    }
    Ok(None)
}

fn preloaded_base(rows: &[Row], before: usize, register: &str) -> Option<String> {
    let reg = esc(register);
    let low = format!(r"addiu {reg}, {reg}, %lo\(({IDENT})\)");
    let mut i = before as isize - 1;
    while i > 0 {
        let iu = i as usize;
        let r = &rows[iu];
        if !(mt(&format!(r"\w+ {reg},"), &r.w).is_some() || mt(&format!(r"\w+ {reg},"), &r.c).is_some()) {
            i -= 1;
            continue;
        }
        if r.m == " " && r.w == r.c {
            if let Some(binding) = fm(&low, &r.w) {
                let high = format!("lui {register}, %hi({})", binding.gx(1));
                if rows[iu - 1].is(" ", &high, &high) {
                    return Some(binding.gx(1));
                }
            }
        }
        break;
    }
    None
}

fn preloaded_word_offset(part: &View, header: &[char], rows: &[Row], row: usize, register: &str) -> R<Option<Vec<char>>> {
    if row == 0 || row + 2 >= rows.len() || rows.iter().filter(|r| r.m != " ").count() != 1 {
        return Ok(None);
    }
    let shift = match fm(&shift_re(), &rows[row].w) {
        Some(s) => s,
        None => return Ok(None), // the Python subscripts None here (TypeError); `row` always comes from `_word_shifts`
    };
    if fm(&format!(r"andi {}, \$\w+, (?:65535|0x[fF]{{4}})", esc(&shift.gx(2))), &rows[row - 1].w).is_none() {
        return Ok(None);
    }
    let add = match fm(&format!(r"addu (\$\w+), {}, (\$\w+)", esc(register)), &rows[row + 1].w) {
        Some(a) => a,
        None => return Ok(None),
    };
    if fm(&format!(r"lw \$\w+, (?:0|0x0)?\({}\)", esc(&add.gx(1))), &rows[row + 2].w).is_none() {
        return Ok(None);
    }
    let table_base = match preloaded_base(rows, row, &add.gx(2)) {
        Some(t) => t,
        None => return Ok(None),
    };
    let body = part.body();
    let mut edits = vec![];
    let pattern = rg(
        &format!(r"(?m)^\s*(?P<offset>{IDENT}) = (?P<index>{IDENT})(?P<scale> \* (?:4|0x4));\s*(?P<cursor>{IDENT}) = (?P=offset) \+ &(?P<table>{IDENT});"),
        0,
    );
    for hit in fa(&pattern, &part.clean, part.opening + 1, part.end) {
        let (offset, index, cursor, table) = (hit.g("offset"), hit.g("index"), hit.g("cursor"), hit.g("table"));
        if table != table_base || !has(&format!(r"\bu16 {index};"), body) {
            continue;
        }
        if !has(&format!(r"\bs32 {offset};"), body) || !has(&format!(r"\bs32 \*{cursor};"), body) {
            continue;
        }
        let uses = findall1(&format!(r"\*\({offset} \+ &({IDENT})\)"), body);
        if uses.is_empty() || count(&format!(r"\b{offset}\b"), body) != uses.len() + 3 {
            continue;
        }
        let mut syms = vec![table.clone()];
        syms.extend(uses.iter().cloned());
        if syms.iter().any(|s| read_declaration(part, header, s, 1, "M2C_UNK").is_none()) {
            continue;
        }
        edits.push((hit.gs("scale"), hit.ge("scale"), String::new()));
    }
    Ok(if edits.len() == 1 { Some(ed(&part.source, &edits)) } else { None })
}

fn guarded_halfword_table(part: &View, header: &[char], rows: &[Row], row: usize, register: &str, amount: i128) -> R<Option<Vec<char>>> {
    if row + 4 >= rows.len() {
        return Ok(None);
    }
    let (high, add, load, branch) = (&rows[row + 1], &rows[row + 2], &rows[row + 3], &rows[row + 4]);
    if [high, add, branch].iter().any(|r| r.m != " " || r.w != r.c) {
        return Ok(None);
    }
    let base = match fm(&format!(r"lui (\$\w+), %hi\(({IDENT})\)"), &high.w) {
        Some(b) => b,
        None => return Ok(None),
    };
    let (b1, b2) = (base.gx(1), base.gx(2));
    if add.w != format!("addu {b1}, {b1}, {register}") {
        return Ok(None);
    }
    let address = esc(&format!("%lo({b2})({b1})"));
    let halfword = match fm(&format!(r"lhu (\$\w+), {address}"), &load.w) {
        Some(h) => h,
        None => return Ok(None),
    };
    if load.c != format!("lw {}, %lo({b2})({b1})", halfword.gx(1)) {
        return Ok(None);
    }
    if fm(&format!(r"b(?:eqz|nez) {}, .+", esc(&halfword.gx(1))), &branch.w).is_none() {
        return Ok(None);
    }
    if read_declaration(part, header, &b2, 1, "s32").is_none() {
        return Ok(None);
    }
    let pattern = format!(r"\bif\s*\(\*\(&{b2} \+ \((?P<index>{IDENT}) \* (?P<stride>{NUMBER})\)\) [!=]= 0\)");
    let hit = match se(&pattern, part.body()) {
        Some(h) => h,
        None => return Ok(None),
    };
    let stride = int(&hit.g("stride"))?;
    if stride == 0 || !lowbit_is(stride, amount) {
        return Ok(None);
    }
    let mut o = Inline::new("u16", 2, Some(amount));
    o.declared = "s32";
    inline_scale(part, header, &BTreeSet::from([b2]), &o)
}

fn scaled_call_binding(rows: &[Row], row: usize, register: &str, following: &[Row], index: &str) -> Option<(String, Cap<'static>)> {
    let mut texts: Vec<&str> = following.iter().map(|e| e.w.as_str()).collect();
    texts.push("");
    let (hi, lo, add) = (texts[0], texts.get(1).copied().unwrap_or(""), texts.get(2).copied().unwrap_or(""));
    let base_register = if index != register { esc(register) } else { r"\$v[01]".to_string() };
    let base = fm(&format!(r"lui ({base_register}), %hi\(({IDENT})\)"), hi);
    let mut scan_limit = 4;
    let mut extra_store = String::new();
    let (table, call_start);
    let direct = match &base {
        Some(b) => lo == format!("addiu {}, {}, %lo({})", b.gx(1), b.gx(1), b.gx(2)) && add == format!("addu {register}, {index}, {}", b.gx(1)) && following.iter().all(|r| r.m == " " && r.w == r.c),
        None => false,
    };
    if direct {
        table = base.unwrap().gx(2);
        call_start = row + 4;
    } else {
        let saved_add = format!(r"addu {}, {}, (\$s[0-7])", esc(register), esc(register));
        let early_constant = fm(&format!(r"addiu (?!{},)\$a[0-3], \$zero, {NUMBER}", esc(register)), hi).is_some();
        let mut add_row = 0;
        if early_constant && fm(&saved_add, lo).is_some() && following[0].is(" ", hi, hi) {
            add_row = 1;
            scan_limit = 8;
            extra_store = r"|sh \$zero, (?:0|0x0)?\(\$s[0-7]\)".to_string();
        }
        let f = following.get(add_row)?;
        let saved = fm(&saved_add, &f.w);
        let saved = match saved {
            Some(s) if index == register && f.is(" ", &s.gx(0), &s.gx(0)) => s,
            _ => return None,
        };
        table = preloaded_base(rows, row, &saved.gx(1))?;
        call_start = row + 2 + add_row;
    }
    let mut i = call_start;
    while i < (call_start + scan_limit).min(rows.len()) {
        let r = &rows[i];
        if r.m != " " || r.w != r.c {
            return None;
        }
        if let Some(callee) = fm(&format!(r"jal ({IDENT})"), &r.w) {
            if i + 1 >= rows.len() {
                return None;
            }
            let slot = &rows[i + 1];
            let safe = format!(r"nop|sw \$\w+, {NUMBER}\(\$sp\)|addiu (?!{},)\$a[0-3], \$zero, {NUMBER}", esc(register));
            if slot.m != " " || slot.w != slot.c || fm(&safe, &slot.w).is_none() {
                return None;
            }
            return Some((table, callee));
        }
        if fm(&format!(r"(?:sw \$\w+, {NUMBER}\(\$sp\)|move \$a[0-3], \$zero{extra_store})"), &r.w).is_none() {
            return None;
        }
        if r.w.starts_with(&format!("move {register},")) {
            return None;
        }
        i += 1;
    }
    None
}

fn scaled_global_call(part: &View, header: &[char], rows: &[Row], row: usize, register: &str, amount: i128) -> R<Option<Vec<char>>> {
    if row + 2 >= rows.len() {
        return Ok(None);
    }
    let following: Vec<Row> = rows[row + 1..(row + 4).min(rows.len())].to_vec();
    let scratch_index = fm(r"\$v[01]", register).is_some();
    let argument;
    if scratch_index {
        match fm(&format!(r"lui (\$a[0-3]), %hi\(({IDENT})\)"), &following[0].w) {
            Some(b) => argument = b.gx(1),
            None => return Ok(None),
        }
    } else if fm(r"\$a[0-3]", register).is_none() {
        return Ok(None);
    } else {
        argument = register.to_string();
    }
    let (first, second) = (&following[0].w, &following[1].w);
    let delay_call = fm(&format!(r"jal ({IDENT})"), first);
    let (table, callee): (Option<String>, Cap);
    if let Some(dc) = delay_call.as_ref() {
        let add = match fm(&format!(r"addu {}, {}, (\$v[01])", esc(register), esc(register)), second) {
            Some(a) if following[..2].iter().all(|r| r.m == " " && r.w == r.c) => a,
            _ => return Ok(None),
        };
        table = preloaded_base(rows, row, &add.gx(1));
        callee = Cap { t: Cow::Owned(dc.t.to_vec()), c: dc.c.clone(), re: dc.re.clone() };
    } else {
        match scaled_call_binding(rows, row, &argument, &following, register) {
            Some((t, c)) => {
                table = Some(t);
                callee = c;
            }
            None => return Ok(None),
        }
    }
    let table = match table {
        Some(t) if !t.is_empty() => t,
        _ => return Ok(None),
    };
    let declared = read_declaration(part, header, &table, 1, "M2C_UNK").is_some()
        || ((delay_call.is_some() || scratch_index) && read_declaration(part, header, &table, 1, "s32").is_some());
    if !declared {
        return Ok(None);
    }
    let sites = calls(part, &cs(&callee.gx(1)));
    if sites.len() != 1 {
        return Ok(None);
    }
    let (start, end) = sites[0];
    let args = sl(&part.clean, start, end).to_vec();
    let last = argument.chars().last().unwrap();
    let prefix = format!(r"(?:\s*(?:{IDENT}|{NUMBER})\s*,){{{last}}}");
    let r = rg(&format!(r"{prefix}\s*\({IDENT} \* (?P<stride>{NUMBER})\) \+ (?P<base>(?&){table})\s*(?=,|$)"), 0);
    let hit = match mt_at(&r, &args, 0) {
        Some(h) => h,
        None => return Ok(None),
    };
    let stride = int(&hit.g("stride"))?;
    if stride == 0 || !lowbit_is(stride, amount) {
        return Ok(None);
    }
    let pos = start + hit.gs("base");
    Ok(Some(ed(&part.source, &[(pos, pos, "(u8 *)".to_string())])))
}

fn loaded_halfword_call_offset(source: &[char], name: &[char], header: &[char], rows: &[Row]) -> R<Option<Vec<char>>> {
    let changes: Vec<usize> = rows.iter().enumerate().filter(|(_, r)| r.m != " ").map(|(i, _)| i).collect();
    if changes.len() != 1 || changes[0] < 2 || changes[0] + 1 >= rows.len() {
        return Ok(None);
    }
    let i = changes[0];
    let step = format!(r"addiu \$a0, \$a0, ({NUMBER})");
    let (target, candidate) = (fm(&step, &rows[i].w), fm(&step, &rows[i].c));
    let nxt = &rows[i + 1];
    let callee = fm(&format!(r"jal ({IDENT})"), &nxt.w);
    let (target, candidate, callee) = match (target, candidate, callee) {
        (Some(t), Some(c), Some(k)) if nxt.m == " " && nxt.w == nxt.c => (t, c, k),
        _ => return Ok(None),
    };
    let (wanted, scaled) = (int(&target.gx(1))?, int(&candidate.gx(1))?);
    if wanted == 0 || wanted % 2 != 0 || scaled != 2 * wanted {
        return Ok(None);
    }
    let mut base: Option<Cap> = None;
    let mut j = i as isize - 1;
    let stop = (i as isize - 6).max(0);
    while j > stop {
        let ju = j as usize;
        let r = &rows[ju];
        if r.m != " " || r.w != r.c {
            return Ok(None);
        }
        base = fm(&format!(r"lw \$a0, %lo\(({IDENT})\)\(\$a0\)"), &r.w);
        if let Some(b) = &base {
            let hi = format!("lui $a0, %hi({})", b.gx(1));
            if !rows[ju - 1].is(" ", &hi, &hi) {
                return Ok(None);
            }
            break;
        }
        if fm(r"(?:lui|lw) \$a[1-3], .+", &r.w).is_none() {
            return Ok(None);
        }
        j -= 1;
    }
    let base = match base {
        Some(b) => b,
        None => return Ok(None),
    };
    let part = match view(source, name) {
        Some(p) => p,
        None => return Ok(None),
    };
    let symbol = base.gx(1);
    let declarations = &part.clean[..part.opening];
    if has(&format!(r"\b{symbol}\b"), header)
        || !has(&format!(r"\bextern [su]16\s*\*\s*{symbol}\s*;"), declarations)
        || has(&format!(r"\b{IDENT}[\s*]+{symbol}\s*(?=[=;,)\[])"), part.body())
    {
        return Ok(None);
    }
    let mut edits = vec![];
    let r = rg(&format!(r"\s*{symbol}\s*\+\s*({NUMBER})\s*(?=,|$)"), 0);
    for (start, end) in calls(&part, &cs(&callee.gx(1))) {
        let text = sl(&part.clean, start, end).to_vec();
        if let Some(arg) = mt_at(&r, &text, 0) {
            if int(&arg.gx(1))? == wanted {
                edits.push((start + arg.c[2].unwrap(), start + arg.c[3].unwrap(), (wanted / 2).to_string()));
            }
        }
    }
    Ok(if edits.len() == 1 { Some(ed(source, &edits)) } else { None })
}

fn hex_after_prefix(sym: &str) -> Option<i128> {
    // `int(sym[2:], 16)`: the symbol after its `D_`
    let rest: String = sym.chars().skip(2).collect();
    i128::from_str_radix(&rest, 16).ok()
}

fn paired_halfword_call_tables(part: &View, header: &[char], rows: &[Row]) -> R<Option<Vec<char>>> {
    let symbol = r"D_[0-9A-Fa-f]{8}";
    let mut row = 1;
    while row + 6 < rows.len() {
        let cur = row;
        row += 1;
        let r0 = &rows[cur - 1];
        if r0.m != " " || r0.w != r0.c {
            continue;
        }
        let shift = match fm(&shift_re(), &r0.w) {
            Some(s) => s,
            None => continue,
        };
        let amount = int(&shift.gx(3))?;
        if !(2 <= amount && amount <= 7) {
            continue;
        }
        let mut tables: Vec<String> = vec![];
        for position in 0..2usize {
            let start = cur + 3 * position;
            let arg = format!("$a{position}");
            let targets: Vec<&str> = rows[start..(start + 3).min(rows.len())].iter().map(|e| e.w.as_str()).collect();
            let candidates: Vec<&str> = rows[start..(start + 3).min(rows.len())].iter().map(|e| e.c.as_str()).collect();
            if targets.len() < 3 {
                break;
            }
            let base = match fm(&format!(r"lui {}, %hi\(({symbol})\)", esc(&arg)), targets[0]) {
                Some(b) if targets[1] == format!("addu {arg}, {arg}, {}", shift.gx(1)) => b,
                _ => break,
            };
            let old = match fm(&format!(r"lui {}, %hi\(({symbol})\)", esc(&arg)), candidates[0]) {
                Some(o) => o,
                None => break,
            };
            let (ob, bb) = (hex_after_prefix(&old.gx(1)), hex_after_prefix(&base.gx(1)));
            if ob.is_none() || bb.is_none() || ob.unwrap() != bb.unwrap() + 2 {
                break;
            }
            if candidates[1] != targets[1] || targets[2] != format!("lh {arg}, %lo({})({arg})", base.gx(1)) || candidates[2] != format!("lh {arg}, %lo({})({arg})", old.gx(1)) {
                break;
            }
            tables.push(base.gx(1));
        }
        if tables.len() != 2 || hex_after_prefix(&tables[0]).unwrap() + 2 != hex_after_prefix(&tables[1]).unwrap() {
            continue;
        }
        let r6 = &rows[cur + 6];
        let call = fm(&format!(r"jal ({IDENT})"), &r6.w);
        let call = match call {
            Some(c) if r6.m == " " && r6.w == r6.c => c,
            _ => continue,
        };
        let declarations: Vec<Option<(usize, usize)>> = tables.iter().map(|t| read_declaration(part, header, t, 1, "M2C_UNK")).collect();
        if declarations.iter().any(|d| d.is_none()) {
            continue;
        }
        let lookups = rg(&format!(r"\b{}\(\*\(&{} \+ (?P<offset>{IDENT})\), \*\(&{} \+ (?P=offset)\)\);", call.gx(1), tables[0], tables[1]), 0);
        let body = part.body();
        let matches = fa(&lookups, body, 0, body.len());
        if matches.len() != 1 {
            continue;
        }
        let hit = &matches[0];
        let offset = hit.g("offset");
        if !has(&format!(r"\bs32 {offset};"), body) {
            continue;
        }
        if count(&format!(r"\b{offset}\b"), body) != 4 {
            continue;
        }
        let scale = match se(&format!(r"\b{offset} = {IDENT} \* (?P<scale>{NUMBER});"), &body[..hit.s()]) {
            Some(s) => s,
            None => continue,
        };
        if int(&scale.g("scale"))? != 1i128 << (amount - 2) {
            continue;
        }
        let body_start = part.opening + 1;
        let (begin, end) = (body_start + scale.gs("scale"), body_start + scale.ge("scale"));
        let mut edits = vec![(begin, end, (1i128 << (amount - 1)).to_string())];
        for (d, t) in declarations.iter().zip(&tables) {
            let d = d.unwrap();
            edits.push((d.0, d.1, format!("extern s16 {t};")));
        }
        return Ok(Some(ed(&part.source, &edits)));
    }
    Ok(None)
}

fn rsplit_last(s: &str) -> R<String> {
    match s.rfind(' ') {
        Some(i) => Ok(s[i + 1..].to_string()),
        None => Err(Raise),
    }
}

fn idents_of(text: &str) -> BTreeSet<String> {
    let t = cs(text);
    fall(IDENT, &t, 0).iter().map(|c| c.text()).collect()
}

fn paired_call_setup(part: &View, rows: &[Row]) -> R<Vec<(String, Vec<char>)>> {
    if rows.iter().any(|r| r.m != " " && r.m != "o") {
        return Ok(vec![]);
    }
    struct Found {
        family: &'static str,
        start: usize,
        end: usize,
        whole: String,
        text: String,
    }
    let mut edits: Vec<Found> = vec![];
    let n = rows.len();
    for i in 0..n.saturating_sub(7) {
        let head = &rows[i..i + 2];
        if head.iter().any(|r| r.m != "o" || !r.w.is_empty() || fm(r"move \$s[0-7], \$zero", &r.c).is_none()) {
            continue;
        }
        let constants = &rows[i + 2..i + 5];
        let ok = constants.iter().enumerate().all(|(k, r)| r.m == " " && r.w == r.c && fm(&format!(r"addiu \$a{}, \$zero, {NUMBER}", k + 1), &r.w).is_some());
        if !ok {
            continue;
        }
        let tail = &rows[i + 5..i + 7];
        if !tail.iter().zip(head).all(|(t, h)| t.is("o", &h.c, "")) {
            continue;
        }
        for r in &rows[i + 7..(i + 14).min(n)] {
            if r.m != " " || r.w != r.c || r.w.starts_with('b') || r.w.starts_with("j ") {
                break;
            }
            if let Some(call) = fm(&format!(r"jal ({IDENT})"), &r.w) {
                let pattern = rg(
                    &format!(r"(?m)^(?P<setup>[ \t]*(?P<first>{IDENT}) = 0;\n[ \t]*(?P<second>{IDENT}) = 0;\n)(?P<call>[ \t]*{}\((?P<args>[^;()]+)\);\n)", call.gx(1)),
                    0,
                );
                for hit in fa(&pattern, &part.clean, part.opening + 1, part.end) {
                    let args: Vec<String> = hit.g("args").split(',').map(|s| s.to_string()).collect();
                    let names = idents_of(&args[0]);
                    if args.len() < 4 || names.contains(&hit.g("first")) || names.contains(&hit.g("second")) {
                        continue;
                    }
                    let mut all = true;
                    for (value, row) in args[1..4].iter().zip(constants) {
                        let vc = cs(value);
                        let vs = st(py_strip(&vc));
                        let ok = fm(NUMBER, &vs).is_some() && int(&vs)? == int(&rsplit_last(&row.w)?)?;
                        if !ok {
                            all = false;
                            break;
                        }
                    }
                    if !all {
                        continue;
                    }
                    let body = part.body();
                    let good = ["first", "second"].iter().all(|k| has(&format!(r"(?m)^    [su](?:16|32) {};", hit.g(k)), body) && !has(&format!(r"(?&)\s*{}\b", hit.g(k)), body));
                    if good {
                        edits.push(Found { family: "measured_call_zero_setup", start: hit.s(), end: hit.e(), whole: hit.text(), text: format!("{}{}", hit.g("call"), hit.g("setup")) });
                    }
                }
                break;
            }
        }
    }
    for i in 0..n.saturating_sub(3) {
        let (old, call, slot, new) = (&rows[i], &rows[i + 1], &rows[i + 2], &rows[i + 3]);
        if !old.is("o", "", &new.w) || !new.is("o", &new.w, "") {
            continue;
        }
        let load = fm(&format!(r"lbu \$s[0-7], ({NUMBER})\(\$s[0-7]\)"), &new.w);
        let callee = fm(&format!(r"jal ({IDENT})"), &call.w);
        let (load, callee) = match (load, callee) {
            (Some(l), Some(c)) if call.is(" ", &call.w, &call.w) => (l, c),
            _ => continue,
        };
        if !slot.is(" ", &slot.w, &slot.w) || fm(&format!(r"addiu \$a[1-3], \$zero, {NUMBER}"), &slot.w).is_none() {
            continue;
        }
        let pattern = rg(
            &format!(
                r"(?m)^(?P<setup>[ \t]*(?P<value>{IDENT}) = M2C_FIELD\((?P<base>{IDENT}), u8 \*, (?P<offset>{NUMBER})\);\n[ \t]*(?P<index>{IDENT}) = (?P=value) \* {NUMBER};\n)(?P<call>[ \t]*{IDENT} = {}\((?P<args>[^;{{}}]+)\);\n)",
                callee.gx(1)
            ),
            0,
        );
        for hit in fa(&pattern, &part.clean, part.opening + 1, part.end) {
            if int(&hit.g("offset"))? != int(&load.gx(1))? {
                continue;
            }
            let names = idents_of(&hit.g("args"));
            if names.contains(&hit.g("value")) || names.contains(&hit.g("index")) {
                continue;
            }
            if !has(&format!(r"\b{}\s*!=\s*NULL\)\s*\{{\s*$", hit.g("base")), &part.clean[..hit.s()]) {
                continue;
            }
            edits.push(Found { family: "measured_call_byte_load_setup", start: hit.s(), end: hit.e(), whole: hit.text(), text: format!("{}{}", hit.g("call"), hit.g("setup")) });
        }
    }
    let mut out = vec![];
    for f in &edits {
        if st(sl(&part.source, f.start, f.end)) == f.whole {
            out.push((f.family.to_string(), ed(&part.source, &[(f.start, f.end, f.text.clone())])));
        }
    }
    out.truncate(2);
    Ok(out)
}

fn sentinel_entry_step(source: &[char], name: &[char], rows: &[Row]) -> R<Option<Vec<char>>> {
    let changed: Vec<usize> = rows.iter().enumerate().filter(|(_, r)| r.m != " ").map(|(i, _)| i).collect();
    if changed.len() != 2 {
        return Ok(None);
    }
    let (old, new) = (changed[0], changed[1]);
    if old == 0 || new != old + 2 || new + 3 >= rows.len() || !rows[old].w.is_empty() || !rows[new].c.is_empty() {
        return Ok(None);
    }
    let target = match fm(r"addiu (\$s[0-7]), \1, (?:2|0x2)", &rows[new].w) {
        Some(t) => t,
        None => return Ok(None),
    };
    let t1 = esc(&target.gx(1));
    if fm(&format!(r"addiu {t1}, {t1}, (?:2|4|0x2|0x4)"), &rows[old].c).is_none() {
        return Ok(None);
    }
    if fm(&format!(r"beq \$\w+, \$\w+, {NUMBER}"), &rows[old - 1].w).is_none() {
        return Ok(None);
    }
    let sentinel = r"ori \$s[0-7], \$zero, (?:0x[fF]{4}|65535)";
    let call = fm(&format!(r"jal ({IDENT})"), &rows[new + 1].w);
    let call = match call {
        Some(c) if fm(sentinel, &rows[old + 1].w).is_some() && fm(&format!(r"lhu \$a0, (?:0|0x0)?\({t1}\)"), &rows[new + 3].w).is_some() => c,
        _ => return Ok(None),
    };
    let part = match view(source, name) {
        Some(p) if !has(r"\b(?:volatile|asm|__asm__|goto)\b", p.body()) => p,
        _ => return Ok(None),
    };
    let pat = format!(
        "{}{}{}{}{}{}{}",
        format!(r"(?m)^(?P<indent>[ \t]*)(?P<cursor>{IDENT}) = (?P<byte>\(char \*\))?(?P<base>{IDENT})"),
        r" \+ (?P<initial>1|2|0x1|0x2);\n",
        r"(?P=indent)do \{\n",
        format!(r"(?P<bodyindent>[ \t]+)(?P<call>{}\((?P<value>{IDENT}), {IDENT}\);)\n", call.gx(1)),
        r"(?P=bodyindent)(?P<load>(?P=value) = \*\(u16 \*\)(?P=cursor);)\n",
        r"(?P=bodyindent)(?P<step>(?P=cursor) \+= (?:2|0x2);)\n",
        r"(?P=indent)\} while \((?P=value) != (?:0x[Ff]{4}|65535)\);"
    );
    let lp = rg(&pat, 0);
    let body = part.body();
    let mut changes = vec![];
    for hit in fa(&lp, &part.clean, part.opening + 1, part.end) {
        let (cursor, base, value) = (hit.g("cursor"), hit.g("base"), hit.g("value"));
        let candidate_bytes = int(&hit.g("initial"))? * if hit.re.names.contains_key("byte") && hit.gi(hit.re.names["byte"]).is_some() { 1 } else { 2 };
        if candidate_bytes != int(&rsplit_last(&rows[old].c)?)? {
            continue;
        }
        if !has(&format!(r"\bu16\s*\*\s*{base}\s*(?=[,)])"), &part.clean[..part.opening]) {
            continue;
        }
        if !has(&format!(r"\bchar\s*\*\s*{cursor}\s*;"), body) || count(&format!(r"\b{cursor}\b"), body) != 4 {
            continue;
        }
        if !has(&format!(r"\bu16 {value};"), body) || st(sl(source, hit.s(), hit.e())) != hit.text() {
            continue;
        }
        let (indent, inner) = (hit.g("indent"), hit.g("bodyindent"));
        let text = format!(
            "{indent}{cursor} = (char *){base};\n{indent}do {{\n{inner}{}\n{inner}{}\n{inner}{}\n{indent}}} while ({value} != 0xFFFF);",
            hit.g("step"),
            hit.g("call"),
            hit.g("load")
        );
        changes.push((hit.s(), hit.e(), text));
    }
    Ok(if changes.len() == 1 { Some(ed(source, &changes)) } else { None })
}

fn stage_halfword_call_address(source: &[char], name: &[char], header: &[char], rows: &[Row]) -> R<Option<Vec<char>>> {
    let changed: Vec<usize> = rows.iter().enumerate().filter(|(_, r)| r.m != " ").map(|(i, _)| i).collect();
    if changed.len() != 1 || !(0 < changed[0] && changed[0] + 2 < rows.len()) {
        return Ok(None);
    }
    let at = changed[0];
    let add = format!(r"addiu \$a1, (\$\w+), -({NUMBER})");
    let (want, have) = match (fm(&add, &rows[at].w), fm(&add, &rows[at].c)) {
        (Some(w), Some(h)) => (w, h),
        _ => return Ok(None),
    };
    let wv = int(&want.gx(2))?;
    if want.gx(1) != have.gx(1) || wv % 2 != 0 || wv == 0 || int(&have.gx(2))? != 2 * wv {
        return Ok(None);
    }
    let register = esc(&want.gx(1));
    let symbol = fm(&format!(r"addiu {register}, {register}, %lo\(({IDENT})\)"), &rows[at - 1].w);
    let call = (at + 1..(at + 7).min(rows.len() - 1)).find(|&i| rows[i].w.starts_with("jal "));
    let (symbol, call) = match (symbol, call) {
        (Some(s), Some(c)) => (s, c),
        _ => return Ok(None),
    };
    let callee = fm(&format!(r"jal ({IDENT})"), &rows[call].w);
    let delay = fm(&format!(r"sh \$zero, -({NUMBER})\({register}\)"), &rows[call + 1].w);
    let (callee, delay) = match (callee, delay) {
        (Some(c), Some(d)) => (c, d),
        _ => return Ok(None),
    };
    if int(&delay.gx(1))? != wv {
        return Ok(None);
    }
    let part = match view(source, name) {
        Some(p) => p,
        None => return Ok(None),
    };
    if rows[at + 1..call].iter().any(|r| has(r"\$a1\b", &cs(&r.w))) {
        return Ok(None);
    }
    let region = &part.clean[part.opening + 1..part.end];
    let initializer = fall(&format!(r"(?m)^(?P<indent>[ \t]*)(?P<base>{IDENT})\s*=\s*&{}\s*;", symbol.gx(1)), region, 0);
    if initializer.len() != 1 {
        return Ok(None);
    }
    let init = &initializer[0];
    let base = init.g("base");
    let start = part.opening + 1;
    let preceding_raw = sl(&part.clean, start, start + init.s());
    let preceding = rstrip_ws(preceding_raw);
    let open = preceding.iter().filter(|&&c| c == '{').count();
    let closing = preceding.iter().filter(|&&c| c == '}').count();
    if open != closing || preceding.last() != Some(&';') {
        return Ok(None);
    }
    let declarations = fall(&format!(r"(?m)^(?P<indent>[ \t]*)(?P<type>short|s16|u16)\s*\*\s*{base}\s*;"), preceding_raw, 0);
    let after_init = sl(&part.clean, start + init.e(), part.end);
    let arg = fall(&format!(r"\b{}\s*\([^,;\n]+,\s*(?P<address>\(?{base}\)?\s*-\s*(?P<count>{NUMBER}))\s*,", callee.gx(1)), after_init, 0);
    let mut context = header.to_vec();
    context.push('\n');
    context.extend_from_slice(&part.clean);
    let strip_deref = rg(&format!(r"\*\s*{base}\b"), 0);
    let pointer_uses = sub(&strip_deref, after_init, &[]);
    let wsp = r"\s*(?:=(?!=)|(?:[-+*/%&|^]|<<|>>)=|\+\+|--)";
    if declarations.len() != 1 || arg.len() != 1 {
        return Ok(None);
    }
    if int(&arg[0].g("count"))? != wv
        || has(r"\b(?:goto|asm|__asm__|volatile)\b", part.body())
        || has(r"\brepair_call_address\b", &context)
        || has(&format!(r"\b{base}\b{wsp}|(?&)\s*{base}\b"), &pointer_uses)
    {
        return Ok(None);
    }
    let decl = &declarations[0];
    let absolute = start + init.e();
    let (lo, hi) = (arg[0].gs("address"), arg[0].ge("address"));
    Ok(Some(ed(
        source,
        &[
            (start + decl.e(), start + decl.e(), format!("\n{}{} *repair_call_address;", decl.g("indent"), decl.g("type"))),
            (absolute, absolute, format!("\n{}repair_call_address = {base} - {};", init.g("indent"), wv / 2)),
            (absolute + lo, absolute + hi, "repair_call_address".to_string()),
        ],
    )))
}

fn byte_index_carrier(source: &[char], name: &[char], rows: &[Row]) -> R<Option<Vec<char>>> {
    let changes: Vec<usize> = rows.iter().enumerate().filter(|(_, r)| r.m != " ").map(|(i, _)| i).collect();
    if changes.len() != 5 {
        return Ok(None);
    }
    let (shift, join, load, mask, store) = (changes[0], changes[1], changes[2], changes[3], changes[4]);
    if join != shift + 5 || (load, mask, store) != (join + 1, join + 2, join + 4) {
        return Ok(None);
    }
    let bits = match fm(&format!(r"ori \$v0, \$v0, ({NUMBER})"), &rows[mask].w) {
        Some(b) => b,
        None => return Ok(None),
    };
    if !rows[shift].is("i", "sll $v0, $v0, 5", "sll $v0, $v0, 7")
        || !rows[join].is("r", "addu $a1, $a1, $v0", "addu $v0, $v0, $a1")
        || !rows[load].is("r", "lbu $v0, ($a1)", "lbu $v1, ($v0)")
        || rows[mask].c != format!("ori $v1, $v1, {}", bits.gx(1))
        || !rows[store].is("r", "sb $v0, ($a1)", "sb $v1, ($v0)")
        || rows[join - 1].w != "sll $a1, $a1, 1"
        || rows[store - 1].w != "jr $ra"
    {
        return Ok(None);
    }
    let part = match view(source, name) {
        Some(p) => p,
        None => return Ok(None),
    };
    let sig = match se(&format!(r"\b{}\s*\(\s*s32\s+({IDENT})\s*,\s*s32\s+({IDENT})\s*\)\s*$", esc(&st(name))), &part.clean[..part.opening]) {
        Some(s) => s,
        None => return Ok(None),
    };
    let (outer, index) = (sig.gx(1), sig.gx(2));
    let pattern = rg(
        &format!(
            r"(?m)^(?P<indent>[ \t]*)do\s*\{{\s*(?P<cursor>{IDENT})\s*=\s*\(void\s*\*\)\s*\(\({outer}\s*\*\s*(?P<stride>{NUMBER})\)\s*\+\s*\((?P<base>{IDENT})\s*=\s*&(?P<symbol>{IDENT})\)\);\s*(?P=cursor)\s*=\s*\(void\s*\*\)\s*\(\(\(char\s*\*\)\s*(?P=cursor)\)\s*\+\s*\(\(s32\)\s*\({index}\s*\*\s*2\)\)\);\s*\}}\s*while\s*\(\s*0\s*\)\s*;(?=\s*\*(?P=cursor)\s*\|=\s*(?P<bits>{NUMBER})\s*;\s*\}})"
        ),
        0,
    );
    let hit = match pattern.search(&part.clean[..part.end.min(part.clean.len())], part.opening + 1) {
        Some(c) => Cap { t: Cow::Borrowed(&part.clean), c, re: pattern.clone() },
        None => return Ok(None),
    };
    if int(&hit.g("stride"))? != 160 || int(&hit.g("bits"))? != int(&bits.gx(1))? || rows[shift + 2].w != format!("addiu $v1, $v1, %lo({})", hit.g("symbol")) {
        return Ok(None);
    }
    let prefix = sl(&part.clean, part.opening + 1, hit.s());
    let pre = mt_flags(&format!(r"\s*s32\s*\*\s*{}\s*;\s*u8\s*\*\s*{}\s*;\s*", hit.g("base"), hit.g("cursor")), prefix, 0, true);
    if pre.is_none() {
        return Ok(None);
    }
    let (indent, cursor) = (hit.g("indent"), hit.g("cursor"));
    let lines = [
        format!("{cursor} = (char *)&{} + {outer} * {};", hit.g("symbol"), hit.g("stride")),
        format!("{index} *= 2;"),
        format!("{index} += (s32){cursor};"),
        format!("{cursor} = (u8 *){index};"),
    ];
    let replacement = lines.join(&format!("\n{indent}"));
    Ok(Some(ed(source, &[(hit.s(), hit.e(), format!("{indent}{replacement}"))])))
}

fn paired_record_padding(source: &[char], name: &[char], header: &[char], rows: &[Row]) -> R<Option<Vec<char>>> {
    let changes: Vec<usize> = rows.iter().enumerate().filter(|(_, r)| r.m != " ").map(|(i, _)| i).collect();
    if changes.len() != 1 {
        return Ok(None);
    }
    let at = changes[0];
    if at < 4 || at + 7 >= rows.len() {
        return Ok(None);
    }
    let (want, have) = match (fm(&shift_re(), &rows[at].w), fm(&shift_re(), &rows[at].c)) {
        (Some(w), Some(h)) => (w, h),
        _ => return Ok(None),
    };
    if want.gx(1) != have.gx(1) || want.gx(2) != have.gx(2) || want.gx(1) != want.gx(2) {
        return Ok(None);
    }
    let reg = want.gx(1);
    let steps: Vec<&str> = rows[at - 4..at].iter().map(|r| r.w.as_str()).collect();
    let seed = match fm(&format!(r"sll {}, (\$a[0-3]), 3", esc(&reg)), steps[0]) {
        Some(s) => s,
        None => return Ok(None),
    };
    let s1 = seed.gx(1);
    if steps[1..] != [format!("subu {reg}, {reg}, {s1}"), format!("sll {reg}, {reg}, 2"), format!("addu {reg}, {reg}, {s1}")] {
        return Ok(None);
    }
    let (old_shift, new_shift) = (int(&have.gx(3))?, int(&want.gx(3))?);
    if !(1 <= old_shift && old_shift < new_shift && new_shift <= 7) {
        return Ok(None);
    }
    let targets: Vec<&str> = rows[at + 1..at + 8].iter().map(|r| r.w.as_str()).collect();
    let mut tables: Vec<String> = vec![];
    for (slot, start) in [(0usize, 0usize), (1, 3)] {
        let arg = format!("$a{slot}");
        let (high, address, load) = if slot == 0 { (targets[start], targets[start + 1], targets[start + 2]) } else { (targets[3], targets[4], targets[6]) };
        let table = match fm(&format!(r"lui {}, %hi\(({IDENT})\)", esc(&arg)), high) {
            Some(t) => t,
            None => return Ok(None),
        };
        if address != format!("addu {arg}, {arg}, {reg}") || load != format!("lh {arg}, %lo({})({arg})", table.gx(1)) {
            return Ok(None);
        }
        tables.push(table.gx(1));
    }
    let call = fm(&format!(r"jal ({IDENT})"), targets[5]);
    let distinct = tables[0] != tables[1];
    let (call, part) = match (call, distinct, view(source, name)) {
        (Some(c), true, Some(p)) => (c, p),
        _ => return Ok(None),
    };
    let (first, second) = (&tables[0], &tables[1]);
    let uses = format!(r"\b{}\s*\(\s*{first}\[(?P<index>{IDENT})\]\.(?P<f0>{IDENT})\s*,\s*{second}\[(?P=index)\]\.(?P<f1>{IDENT})\s*\)", call.gx(1));
    let hit = match se(&uses, part.body()) {
        Some(h) => h,
        None => return Ok(None),
    };
    let mut edits = vec![];
    for (table, member) in tables.iter().zip([hit.g("f0"), hit.g("f1")]) {
        let declarations = fall(&format!(r"\bextern\s+(?P<type>{IDENT})\s+{table}\s*\[\s*\]\s*;"), &part.clean[..part.opening], 0);
        if declarations.len() != 1 || has(&format!(r"\b{table}\b"), header) || count(&format!(r"\b{table}\b"), &part.clean) != 2 {
            return Ok(None);
        }
        let kind = declarations[0].g("type");
        let layout = se(
            &format!(r"\btypedef\s+struct\s*\{{\s*u16\s+{member}\s*;\s*u8\s+{IDENT}\s*\[\s*(?P<pad>{NUMBER})\s*\]\s*;\s*\}}\s*{kind}\s*;"),
            &part.clean[..part.opening],
        );
        let layout = match layout {
            Some(l) => l,
            None => return Ok(None),
        };
        if int(&layout.g("pad"))? + 2 != 29i128 << old_shift || count(&format!(r"\b{kind}\b"), &part.clean) != 2 || has(&format!(r"\b{kind}\b"), header) {
            return Ok(None);
        }
        edits.push((layout.gs("pad"), layout.ge("pad"), ((29i128 << new_shift) - 2).to_string()));
    }
    Ok(Some(ed(source, &edits)))
}

fn commuted_global_stride(part: &View, header: &[char], rows: &[Row], row: usize, register: &str, amount: i128) -> R<Option<Vec<char>>> {
    if row + 4 >= rows.len() || rows.iter().filter(|r| r.m != " ").count() != 1 {
        return Ok(None);
    }
    let (high, low, add, load) = (&rows[row + 1].w, &rows[row + 2].w, &rows[row + 3].w, &rows[row + 4].w);
    let base = match fm(&format!(r"lui (?P<reg>\$\w+), %hi\((?P<symbol>{IDENT})\)"), high) {
        Some(b) => b,
        None => return Ok(None),
    };
    if base.g("reg") == register || read_declaration(part, header, &base.g("symbol"), 1, "M2C_UNK").is_none() {
        return Ok(None);
    }
    let (symbol, reg, index) = (base.g("symbol"), esc(&base.g("reg")), esc(register));
    if fm(&format!(r"addiu {reg}, {reg}, %lo\({symbol}\)"), low).is_none() {
        return Ok(None);
    }
    let address = match fm(&format!(r"addu (\$\w+), (?:{index}, {reg}|{reg}, {index})"), add) {
        Some(a) => a,
        None => return Ok(None),
    };
    if fm(&format!(r"l(?:bu?|hu?|w) \$\w+, {NUMBER}\({}\)", esc(&address.gx(1))), load).is_none() {
        return Ok(None);
    }
    let pattern = rg(&format!(r"(?m)^[ \t]*{IDENT}\s*=\s*\(M2C_FIELD\([^;\n]+\)\s*\*\s*(?P<stride>{NUMBER})\)\s*\+\s*(?P<base>(?&){symbol})\s*;"), 0);
    let hit = match pattern.search(&part.clean[..part.end.min(part.clean.len())], part.opening + 1) {
        Some(c) => Cap { t: Cow::Borrowed(&part.clean), c, re: pattern.clone() },
        None => return Ok(None),
    };
    let stride = int(&hit.g("stride"))?;
    if stride <= 0 || !lowbit_is(stride, amount) {
        return Ok(None);
    }
    Ok(Some(ed(&part.source, &[(hit.gs("base"), hit.ge("base"), format!("(s8 *)&{symbol}"))])))
}

type Out = Vec<(String, Vec<char>)>;

fn one(family: &str, c: Option<Vec<char>>) -> Option<Out> {
    c.filter(|v| !v.is_empty()).map(|v| vec![(family.to_string(), v)])
}

/// `variants(source, name, header, rows)`. `Err(())`: the Python raises (see the module doc).
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[(String, String, String)]) -> Result<Out, ()> {
    let rows: Vec<Row> = rows.iter().map(|(m, w, c)| Row { m: m.clone(), w: w.clone(), c: c.clone() }).collect();
    run(source, name, header, &rows).map_err(|_| ())
}

fn run(source: &[char], name: &[char], header: &[char], rows: &[Row]) -> R<Out> {
    let src = st(source);
    if let Some(r) = one("measured_paired_record_padding", paired_record_padding(source, name, header, rows)?) {
        return Ok(r);
    }
    if let Some(r) = one("measured_byte_index_carrier", byte_index_carrier(source, name, rows)?) {
        return Ok(r);
    }
    if src.contains("char *") {
        if let Some(r) = one("measured_sentinel_entry_step", sentinel_entry_step(source, name, rows)?) {
            return Ok(r);
        }
    }
    if let Some(r) = one("measured_loaded_halfword_call_offset", loaded_halfword_call_offset(source, name, header, rows)?) {
        return Ok(r);
    }
    if let Some(r) = one("measured_staged_halfword_call_address", stage_halfword_call_address(source, name, header, rows)?) {
        return Ok(r);
    }
    if let Some(r) = one("measured_call_byte_offset", call_byte_offset(source, name, rows)?) {
        return Ok(r);
    }
    if let Some(r) = one("measured_halfword_byte_cursor", under_scaled_halfword_cursor(source, name, rows)?) {
        return Ok(r);
    }
    if src.contains("+=") || src.contains("-=") {
        if let Some(r) = one("measured_pointer_step", loop_step(source, name, rows)?) {
            return Ok(r);
        }
    }
    if src.contains("* 2") && src.contains("u16 *") {
        if let Some(r) = one("measured_halfword_scan_scale", halfword_scans(source, name, rows)?) {
            return Ok(r);
        }
    }
    if src.contains("extern M2C_UNK D_") {
        if let Some(part) = view(source, name) {
            if let Some(r) = one("measured_paired_halfword_call_tables", paired_halfword_call_tables(&part, header, rows)?) {
                return Ok(r);
            }
        }
    }
    let shifts = word_shifts(rows)?;
    if shifts.is_empty() {
        if src.contains("M2C_FIELD(") {
            if let Some(part) = view(source, name) {
                return paired_call_setup(&part, rows);
            }
        }
        return Ok(vec![]);
    }
    let part = match view(source, name) {
        Some(p) => p,
        None => return Ok(vec![]),
    };
    for (row, register, amount) in &shifts {
        if let Some(r) = one("measured_guarded_halfword_table", guarded_halfword_table(&part, header, rows, *row, register, *amount)?) {
            return Ok(r);
        }
        if let Some(r) = one("measured_scaled_global_call", scaled_global_call(&part, header, rows, *row, register, *amount)?) {
            return Ok(r);
        }
    }
    if !src.contains("extern M2C_UNK ") {
        return Ok(vec![]);
    }
    for (row, register, amount) in &shifts {
        if *amount == 2 {
            if let Some(r) = one("measured_preloaded_word_offset", preloaded_word_offset(&part, header, rows, *row, register)?) {
                return Ok(r);
            }
        }
        if let Some(r) = one("measured_indirect_halfword_table", indirect_halfword_table(&part, header, rows, *row, register, *amount)?) {
            return Ok(r);
        }
        if let Some(r) = one("measured_float_record_scale", float_record_load(&part, header, rows, *row, register, *amount)?) {
            return Ok(r);
        }
        if let Some(r) = one("measured_commuted_global_stride", commuted_global_stride(&part, header, rows, *row, register, *amount)?) {
            return Ok(r);
        }
        if let Some(r) = one("measured_relocated_array_scale", relocated_scaled_load(&part, header, rows, *row, register, *amount)?) {
            return Ok(r);
        }
    }
    if shifts.len() > 1 {
        return repeated_word_table(&part, header, rows, &shifts);
    }
    let (row, register, amount) = (shifts[0].0, shifts[0].1.clone(), shifts[0].2);
    let bases = || -> BTreeSet<String> {
        let a = scale_bases(rows, row, &register, 1);
        let b = scale_bases(rows, row, &register, 2);
        a.intersection(&b).cloned().collect()
    };
    if rows.iter().filter(|r| r.m != " " && r.m != "r").count() == 1 && amount >= 2 {
        let b = bases();
        if !b.is_empty() {
            let candidate = if amount == 2 { inline_scale(&part, header, &b, &Inline::new("M2C_UNK", 4, None))? } else { shared_shift(&part, header, &b, amount)? };
            if let Some(r) = one("measured_duplicate_word_scale", candidate) {
                return Ok(r);
            }
        }
    }
    if amount != 2 {
        if rows.iter().filter(|r| r.m != " ").count() == 1 {
            let b = bases();
            if !b.is_empty() {
                if let Some(s) = stride(&part, header, Some(amount), &b)? {
                    return Ok(vec![("measured_word_stride".into(), ed(source, &[s]))]);
                }
            }
        }
        return Ok(vec![]);
    }
    if let Some(r) = one("measured_float_table_scale", float_table(&part, name, header, rows)?) {
        return Ok(r);
    }
    let s = match stride(&part, header, None, &BTreeSet::new())? {
        Some(s) => s,
        None => return Ok(vec![]),
    };
    let mut result = vec![("measured_word_stride".to_string(), ed(source, &[s.clone()]))];
    if let Some(stage) = stage_call(&part, rows)? {
        result.insert(0, ("measured_word_stride_call".to_string(), ed(source, &[s, stage])));
    }
    Ok(result)
}

fn rows_of(a: &str) -> Vec<(String, String, String)> {
    use super::fmt::*;
    items(a)
        .into_iter()
        .map(|r| {
            let f = items(r);
            (st(&text(f[0])), st(&text(f[1])), st(&text(f[2])))
        })
        .collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_pointer_scale.variants" => {
            let r = variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows_of(a[3])).ok()?;
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

#[allow(dead_code)]
fn unused(_: HashMap<u8, u8>, _: MULTILINE_T) {}
type MULTILINE_T = u32;
const _: u32 = MULTILINE;
#[allow(dead_code)]
fn _close_used() -> Option<usize> {
    close(&[], 0, '(', ')')
}
