//! strided_table_loop.py: spellings for a loop that walks several tables with explicit induction variables.
//! Every family (`byte_offset_variants`, `record_field_variants`, `join_increment_variants`, `sign_test_variants`,
//! `repeated_load_variants`, `loop_base_pointer_variants`, `loop_init_order_variants`, `narrow_symbol_variants`,
//! `call_result_direct_variants`) is ported and answers `[(family, new_source)]`. Handed back with `ni` (keep the Python):
//! - `probes` (takes the app's project/function dicts; not on the wire);
//! - a case where the Python raises (`int(k, 0)` on a leading-zero decimal, an IndexError/TypeError in the statement parser);
//! - `call_result_direct_variants` when two different counters both qualify (the Python walks a `set` of names, so the order
//!   its edits are applied in depends on the hash seed).
use super::csource::{blank, find, sub_with};
use super::{cs, escape, rx};
use crate::pyre::Regex;
use crate::scan::py_isspace;
use std::collections::{BTreeSet, HashMap};

const ID: &str = r"[A-Za-z_]\w*";
const NUM: &str = r"(?:0[xX][\da-fA-F]+|\d+)";
const TYPES: &str = "u8|s8|u16|s16|u32|s32|f32|u64|s64|f64";
const OFFSET: &str = "byte_offset_table_index";
const FIELDS: &str = "record_field_table_access";
const JOIN: &str = "loop_join_increment";
const SIGN_TEST: &str = "halfword_sign_test";
const REPEATED_LOAD: &str = "repeated_load_expression";
const BASE_POINTER: &str = "loop_base_pointer";
const INIT_ORDER: &str = "loop_init_order";
const NARROW: &str = "narrow_symbol_width";
const RESULT_DIRECT: &str = "call_result_direct";

fn size(kind: &str) -> usize {
    match kind {
        "u8" | "s8" => 1,
        "u16" | "s16" => 2,
        "u64" | "s64" | "f64" => 8,
        _ => 4,
    }
}

/// A pattern with `@ID@`, `@NUM@` and `@T@` (the type names) filled in.
fn re(p: &str) -> Regex {
    let q = p.replace("@ID@", ID).replace("@NUM@", NUM).replace("@T@", TYPES);
    rx(&[&cs(&q)], 0)
}
/// `re.fullmatch(p, ..)`.
fn full(p: &str) -> Regex {
    re(&format!("(?:{p})\\Z"))
}

struct Cap<'a> {
    t: &'a [char],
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
    fn g(&self, n: &str) -> Option<String> {
        self.gi(self.re.names[n])
    }
    fn gs(&self, n: &str) -> Option<usize> {
        self.c[2 * self.re.names[n]]
    }
    fn ge(&self, n: &str) -> Option<usize> {
        self.c[2 * self.re.names[n] + 1]
    }
    fn text(&self) -> String {
        self.t[self.s()..self.e()].iter().collect()
    }
}

fn search<'a>(r: &Regex, t: &'a [char], pos: usize) -> Option<Cap<'a>> {
    r.search(t, pos).map(|c| Cap { t, c, re: r.clone() })
}
fn match_at<'a>(r: &Regex, t: &'a [char], pos: usize) -> Option<Cap<'a>> {
    r.match_at(t, pos).map(|c| Cap { t, c, re: r.clone() })
}
/// `pattern.finditer(t, pos, end)`.
fn iter<'a>(r: &Regex, t: &'a [char], pos: usize, end: usize) -> Vec<Cap<'a>> {
    let t = &t[..end.min(t.len())];
    let (mut out, mut pos, mut adv) = (vec![], pos, false);
    while let Some(c) = r.search_from(t, pos, adv) {
        let (s, e) = (c[0].unwrap(), c[1].unwrap());
        adv = e == s;
        pos = e;
        out.push(Cap { t, c, re: r.clone() });
    }
    out
}
fn iter_all<'a>(r: &Regex, t: &'a [char]) -> Vec<Cap<'a>> {
    iter(r, t, 0, t.len())
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn splice(child: &[char], a: usize, b: usize, text: &str) -> Vec<char> {
    let (a, b) = (a.min(child.len()), b.min(child.len()));
    let mut out = child[..a].to_vec();
    out.extend(text.chars());
    out.extend_from_slice(&child[b..]);
    out
}
fn lstrip_len(t: &[char]) -> usize {
    t.iter().take_while(|&&c| py_isspace(c)).count()
}
fn strip(t: &str) -> String {
    let v: Vec<char> = t.chars().collect();
    super::csource::strip(&v).iter().collect()
}
fn rstrip(t: &str) -> String {
    let v: Vec<char> = t.chars().collect();
    let mut b = v.len();
    while b > 0 && py_isspace(v[b - 1]) {
        b -= 1;
    }
    v[..b].iter().collect()
}

fn target_of(asm: &[char]) -> Vec<char> {
    // re.sub(r'/\*[^\n]*?\*/', '', asm)
    let r = re(r"/\*[^\n]*?\*/");
    super::csource::sub(&r, asm, &[])
}

type Externs = Vec<(String, (String, bool))>;

fn externs(clean: &[char]) -> Externs {
    let r = re(r"\bextern\s+(?P<type>@T@)\s+(?P<name>@ID@)\s*(?P<array>\[[^\]]*\])?\s*;");
    let mut out: Externs = vec![];
    for m in iter_all(&r, clean) {
        let (name, val) = (m.g("name").unwrap(), (m.g("type").unwrap(), m.g("array").is_some()));
        match out.iter_mut().find(|(n, _)| *n == name) {
            Some(slot) => slot.1 = val,
            None => out.push((name, val)),
        }
    }
    out
}
fn ext<'a>(e: &'a Externs, name: &str) -> Option<&'a (String, bool)> {
    e.iter().find(|(n, _)| n == name).map(|(_, v)| v)
}

fn aliases(clean: &[char]) -> Vec<(String, String)> {
    let r = re(
        r"(?:\binline\s+|\bstatic\s+)+(?:@T@)\s*\*\s*(?P<fn>@ID@)\s*\(\s*(?:long|s32|int)\s+(?P<arg>@ID@)\s*\)\s*\{\s*return\s*\(\s*&\s*(?P<sym>@ID@)\s*\)\s*\+\s*(?P=arg)\s*;\s*\}",
    );
    let mut out: Vec<(String, String)> = vec![];
    for m in iter_all(&r, clean) {
        let (f, sym) = (m.g("fn").unwrap(), m.g("sym").unwrap());
        match out.iter_mut().find(|(n, _)| *n == f) {
            Some(slot) => slot.1 = sym,
            None => out.push((f, sym)),
        }
    }
    out
}

/// `int(k, 0)` for a NUM match; `None` where Python raises (a decimal with leading zeros) or the value is huge.
fn int0(k: &str) -> Option<i128> {
    if !k.is_ascii() {
        return None;
    }
    if let Some(h) = k.strip_prefix("0x").or_else(|| k.strip_prefix("0X")) {
        return i128::from_str_radix(h, 16).ok();
    }
    if k.len() > 1 && k.starts_with('0') {
        return if k.chars().all(|c| c == '0') { Some(0) } else { None };
    }
    k.parse().ok()
}

type Steps = Vec<(String, BTreeSet<i128>)>;

/// `_steps(clean)`; `None` where Python raises.
fn steps(clean: &[char]) -> Option<Steps> {
    let r = re(r"\b(?P<v>@ID@)\s*\+=\s*(?P<k>@NUM@)\s*;");
    let mut out: Steps = vec![];
    for m in iter_all(&r, clean) {
        let (v, k) = (m.g("v").unwrap(), int0(&m.g("k").unwrap())?);
        match out.iter_mut().find(|(n, _)| *n == v) {
            Some(slot) => {
                slot.1.insert(k);
            }
            None => out.push((v, BTreeSet::from([k]))),
        }
    }
    Some(out)
}

fn unscaled_sum(target: &[char], sym: &str, ks: &BTreeSet<i128>) -> bool {
    for k in ks {
        let step = format!("(?:{k}|0[xX]{k:x})");
        let first = re(&format!(r"\blui\s+(\$\w+),\s*%hi\({sym}\)\s*\n\s*addu\s+\1,\s*\1,\s*(\$s\d+)\s*\n"));
        for m in iter_all(&first, target) {
            let r2 = m.gi(2).unwrap();
            let e = st(&escape(&cs(&r2)));
            if search(&re(&format!(r"\baddiu\s+{e},\s*{e},\s*{step}\b")), target, 0).is_some() {
                return true;
            }
        }
        let second = re(&format!(r"\blui\s+(\$\w+),\s*%hi\({sym}\)\s*\n\s*addiu\s+\1,\s*\1,\s*%lo\({sym}\)"));
        for m in iter_all(&second, target) {
            let m1 = m.gi(1).unwrap();
            let base = st(&escape(&cs(&m1)));
            let addr = re(&format!(r"\baddu\s+\$\w+,\s*({base}|\$s\d+),\s*({base}|\$s\d+)\s*\n"));
            for add in iter_all(&addr, target) {
                let (a1, a2) = (add.gi(1).unwrap(), add.gi(2).unwrap());
                let other = if a1 == m1 { a2 } else { a1 };
                if other != m1 {
                    let o = st(&escape(&cs(&other)));
                    if search(&re(&format!(r"\baddiu\s+{o},\s*{o},\s*{step}\b")), target, 0).is_some() {
                        return true;
                    }
                }
            }
        }
    }
    false
}

fn apply_edits_desc(source: &[char], edits: &[(usize, usize, String)]) -> Vec<char> {
    let mut child = source.to_vec();
    for (a, b, text) in edits.iter().rev() {
        child = splice(&child, *a, *b, text);
    }
    child
}

/// `byte_offset_variants(source, name, arch, asm)`. `None`: Python raises (see the module doc).
pub fn byte_offset_variants(source: &[char], name: &[char], arch: &[char], asm: &[char]) -> Option<Vec<(String, Vec<char>)>> {
    let span = match (st(arch) == "mips", find(source, name)) {
        (true, Some(s)) => s,
        _ => return Some(vec![]),
    };
    let clean = blank(source);
    let body = &clean[span.0..span.1];
    let (externs, aliases, steps) = (externs(&clean), aliases(&clean), steps(body)?);
    let target = target_of(asm);
    let mut edits: Vec<(usize, usize, String)> = vec![];
    for (sym, (kind, is_array)) in &externs {
        if size(kind) < 2 {
            continue;
        }
        for (v, ks) in &steps {
            let index = format!(r"(?P<w>\(\s*)?(?:\(\s*(?:s32|u32|int|long)\s*\)\s*)?{v}\b(?(w)\s*\))");
            let mut forms = vec![
                format!(r"\(\s*&\s*{sym}\s*\)\s*\+\s*{index}"),
                format!(r"(?<![\w)\]])\b{v}\s*\+\s*\(\s*&\s*{sym}\s*\)"),
            ];
            if *is_array {
                forms.push(format!(r"(?<![\w&]){sym}\s*\+\s*{index}"));
                forms.push(format!(r"(?<![\w)\]])\b{v}\s*\+\s*{sym}\b"));
            }
            for (f, ts) in &aliases {
                if ts == sym {
                    forms.push(format!(r"\b{f}\s*\(\s*{v}\s*\)"));
                }
            }
            let mut hits = vec![];
            for form in &forms {
                let r = re(form);
                for m in iter_all(&r, body) {
                    hits.push((m.s(), m.e()));
                }
            }
            if !hits.is_empty() && unscaled_sum(&target, sym, ks) {
                let replacement = format!("(({kind} *) (((s8 *) (&{sym})) + {v}))");
                for (a, b) in hits {
                    edits.push((span.0 + a, span.0 + b, replacement.clone()));
                }
            }
        }
    }
    if edits.is_empty() {
        return Some(vec![]);
    }
    edits.sort();
    for w in edits.windows(2) {
        if w[1].0 < w[0].1 {
            return Some(vec![]);
        }
    }
    Some(vec![(OFFSET.into(), apply_edits_desc(source, &edits))])
}

// ---------------------------------------------------------------------------------------------------------------

fn core() -> String {
    r"\(\s*(?P<t>@T@)\s*\*\s*\)\s*\(\s*\(\s*\(\s*(?:s8|u8|char)\s*\*\s*\)\s*\(\s*&\s*(?P<sym>@ID@)\s*\)\s*\)\s*\+\s*(?P<v>@ID@)\s*\)".to_string()
}

/// `_balanced(m)`: the end of a match whose leading parentheses are all closed inside it.
fn balanced(m: &Cap) -> Option<usize> {
    let open = m.g("open").unwrap();
    let close = m.g("close").unwrap();
    let opened = open.matches('(').count();
    let closers: Vec<usize> = close.chars().enumerate().filter(|(_, c)| *c == ')').map(|(i, _)| i + 1).collect();
    if opened > closers.len() {
        return None;
    }
    Some(m.gs("close").unwrap() + if opened > 0 { closers[opened - 1] } else { 0 })
}

type Deref = (usize, usize, String, String, String);

fn derefs(body: &[char], externs: &Externs) -> Vec<Deref> {
    let raw = re(&format!(r"\*\s*(?P<open>(?:\(\s*)*){}(?P<close>(?:\s*\))*)", core()));
    let byte = re(r"\*\s*(?P<open>(?:\(\s*)*)(?:\(\s*&\s*(?P<s1>@ID@)\s*\)|(?P<s2>@ID@))\s*\+\s*(?P<v>@ID@)(?P<close>(?:\s*\))*)");
    let mut found: Vec<Deref> = vec![];
    for m in iter_all(&raw, body) {
        if let Some(end) = balanced(&m) {
            found.push((m.s(), end, m.g("t").unwrap(), m.g("sym").unwrap(), m.g("v").unwrap()));
        }
    }
    for m in iter_all(&byte, body) {
        let sym = m.g("s1").or_else(|| m.g("s2")).unwrap();
        if let Some((kind, _)) = ext(externs, &sym) {
            if size(kind) == 1 {
                if let Some(end) = balanced(&m) {
                    found.push((m.s(), end, kind.clone(), sym.clone(), m.g("v").unwrap()));
                }
            }
        }
    }
    found.sort();
    found
}

fn address(sym: &str) -> Option<i64> {
    let c: Vec<char> = sym.chars().collect();
    if c.len() < 8 {
        return None;
    }
    let tail = &c[c.len() - 8..];
    if tail.iter().all(|x| x.is_ascii_hexdigit()) {
        i64::from_str_radix(&st(tail), 16).ok()
    } else {
        None
    }
}

fn load_type(target: &[char], sym: &str, kind: &str) -> String {
    let r = re(&format!(r"\b(lbu|lb|lhu|lh)\s+\$\w+,\s*%lo\({sym}\)"));
    let mut seen: Vec<String> = vec![];
    for m in iter_all(&r, target) {
        let g = m.gi(1).unwrap();
        if !seen.contains(&g) {
            seen.push(g);
        }
    }
    if seen.len() == 1 {
        match seen[0].as_str() {
            "lbu" => "u8",
            "lb" => "s8",
            "lhu" => "u16",
            _ => "s16",
        }
        .to_string()
    } else {
        kind.to_string()
    }
}

type Groups = Vec<(String, Vec<(String, (i64, String))>)>;

fn neighbours(clean: &[char], groups: &Groups) -> HashMap<String, (i64, String)> {
    let declared: Vec<(String, i64)> = externs(clean).into_iter().filter_map(|(s, _)| address(&s).map(|a| (s, a))).collect();
    let mut found = HashMap::new();
    for (v, symbols) in groups {
        let low = symbols.iter().map(|(_, (a, _))| *a).min().unwrap();
        let close: Vec<(i64, String)> = declared
            .iter()
            .filter(|(sym, a)| low - 0x10 <= *a && *a < low && !symbols.iter().any(|(s, _)| s == sym))
            .map(|(s, a)| (*a, s.clone()))
            .collect();
        if let Some(m) = close.into_iter().max() {
            found.insert(v.clone(), m);
        }
    }
    found
}

struct RecordGroups {
    span: (usize, usize),
    hits: Vec<Deref>,
    neighbours: HashMap<String, (i64, String)>,
    groups: Groups,
}

fn record_groups(source: &[char], name: &[char], asm: &[char]) -> RecordGroups {
    let span = find(source, name).unwrap();
    let clean = blank(source);
    let body = &clean[span.0..span.1];
    let target = target_of(asm);
    let hits = derefs(body, &externs(&clean));
    let mut groups: Groups = vec![];
    for (_, _, kind, sym, v) in &hits {
        if let Some(a) = address(sym) {
            let gi = match groups.iter().position(|(n, _)| n == v) {
                Some(i) => i,
                None => {
                    groups.push((v.clone(), vec![]));
                    groups.len() - 1
                }
            };
            if !groups[gi].1.iter().any(|(s, _)| s == sym) {
                groups[gi].1.push((sym.clone(), (a, load_type(&target, sym, kind))));
            }
        }
    }
    let nb = neighbours(&clean, &groups);
    let filtered: Groups = groups
        .into_iter()
        .filter(|(_, symbols)| {
            let addrs: Vec<i64> = symbols.iter().map(|(_, (a, _))| *a).collect();
            symbols.len() >= 2
                && addrs.iter().max().unwrap() - addrs.iter().min().unwrap() <= 0x20
                && symbols.iter().all(|(sym, _)| search(&re(&format!(r"%lo\({sym}\)")), &target, 0).is_some())
        })
        .collect();
    RecordGroups { span, hits, neighbours: nb, groups: filtered }
}

type Choice = (Vec<String>, Option<(i64, String)>);

fn record_child(source: &[char], g: &RecordGroups, chosen: &HashMap<String, Choice>) -> Option<Vec<char>> {
    let span = g.span;
    let (mut typedefs, mut edits) = (String::new(), vec![]);
    let src_s = st(source);
    for (v, symbols0) in &g.groups {
        let (names, below) = &chosen[v];
        let symbols: Vec<&(String, (i64, String))> = symbols0.iter().filter(|(s, _)| names.contains(s)).collect();
        let mut base = symbols.iter().map(|(_, (a, _))| *a).min().unwrap();
        let mut base_name: Option<String> = None;
        if let Some((a, n)) = below {
            base = *a;
            base_name = Some(n.clone());
        }
        let mut fields: Vec<(i64, String)> = vec![];
        let mut vals: Vec<(i64, String)> = symbols.iter().map(|(_, (a, k))| (*a, k.clone())).collect();
        vals.sort();
        for (a, kind) in vals {
            if (a - base) % size(&kind) as i64 != 0 {
                return None;
            }
            match fields.iter().find(|(o, _)| *o == a - base) {
                Some((_, k)) => {
                    if *k != kind {
                        return None;
                    }
                }
                None => fields.push((a - base, kind)),
            }
        }
        let record = format!("DecompRecord{base:08X}");
        if src_s.contains(&record) {
            return None;
        }
        let base_symbol = match base_name {
            Some(n) => n,
            None => symbols.iter().find(|(_, (a, _))| *a == base).map(|(s, _)| s.clone())?,
        };
        fields.sort();
        let (mut fields_c, mut at) = (String::new(), 0i64);
        for (offset, kind) in &fields {
            if *offset > at {
                fields_c += &format!(" u8 pad{at:x}[{}];", offset - at);
            }
            fields_c += &format!(" {kind} f{offset:x};");
            at = offset + size(kind) as i64;
        }
        typedefs += &format!("typedef struct {{{fields_c} }} {record};\n");
        for (a, b, _, sym, counter) in &g.hits {
            if counter == v {
                if let Some((_, (addr, _))) = symbols.iter().find(|(s, _)| s == sym) {
                    let offset = addr - base;
                    edits.push((span.0 + a, span.0 + b, format!("((({record} *) (((s8 *) (&{base_symbol})) + {v}))->f{offset:x})")));
                }
            }
        }
    }
    edits.sort();
    let mut child = source.to_vec();
    for (a, b, text) in edits.iter().rev() {
        child = splice(&child, *a, *b, text);
    }
    let mut out = child[..span.0.min(child.len())].to_vec();
    out.extend(typedefs.chars());
    out.extend_from_slice(&child[span.0.min(child.len())..]);
    Some(out)
}

/// `record_field_variants(source, name, arch, asm)`.
pub fn record_field_variants(source: &[char], name: &[char], arch: &[char], asm: &[char]) -> Vec<(String, Vec<char>)> {
    if st(arch) != "mips" || find(source, name).is_none() {
        return vec![];
    }
    let g = record_groups(source, name, asm);
    if g.groups.is_empty() {
        return vec![];
    }
    let mut options: Vec<(String, Vec<Choice>)> = vec![];
    for (v, symbols) in &g.groups {
        let mut ordered: Vec<(String, i64)> = symbols.iter().map(|(s, (a, _))| (s.clone(), *a)).collect();
        ordered.sort_by_key(|(_, a)| *a);
        let ordered: Vec<String> = ordered.into_iter().map(|(s, _)| s).collect();
        let mut subsets: Vec<Vec<String>> = vec![ordered.clone()];
        let n = ordered.len();
        let trims = [ordered[1.min(n)..].to_vec(), if n >= 2 { ordered[1..n - 1].to_vec() } else { vec![] }];
        for trimmed in trims {
            if trimmed.len() >= 2 && !subsets.contains(&trimmed) {
                subsets.push(trimmed);
            }
        }
        let mut opts: Vec<Choice> = subsets.iter().map(|s| (s.clone(), None)).collect();
        if let Some(nb) = g.neighbours.get(v) {
            opts.extend(subsets.iter().map(|s| (s.clone(), Some(nb.clone()))));
        }
        options.push((v.clone(), opts));
    }
    let mut out: Vec<(String, Vec<char>)> = vec![];
    let mut seen: Vec<Vec<char>> = vec![];
    let mut picks = vec![0usize; options.len()];
    loop {
        let chosen: HashMap<String, Choice> = options.iter().zip(&picks).map(|((v, o), p)| (v.clone(), o[*p].clone())).collect();
        if let Some(child) = record_child(source, &g, &chosen) {
            if !child.is_empty() && !seen.contains(&child) {
                seen.push(child.clone());
                out.push((FIELDS.into(), child));
            }
        }
        if out.len() >= 16 {
            break;
        }
        // itertools.product: the last counter varies fastest
        let mut i = options.len();
        loop {
            if i == 0 {
                return out;
            }
            i -= 1;
            picks[i] += 1;
            if picks[i] < options[i].1.len() {
                break;
            }
            picks[i] = 0;
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------------------------

#[derive(Debug)]
enum E {
    Bail,
    Raise,
}
type R<T> = Result<T, E>;

#[derive(Clone, PartialEq, Debug)]
enum Node {
    If(String, Vec<Node>, Option<Vec<Node>>),
    Do0(Vec<Node>),
    Goto(String),
    Label(String),
    Simple(String),
    Raw(String),
}

fn close(clean: &[char], i: usize) -> R<usize> {
    let mut depth = 0i64;
    for k in i..clean.len() {
        depth += (clean[k] == '{') as i64 - (clean[k] == '}') as i64;
        if depth == 0 {
            return Ok(k + 1);
        }
    }
    Err(E::Bail)
}
fn paren(clean: &[char], i: usize) -> R<usize> {
    let mut depth = 0i64;
    for k in i..clean.len() {
        depth += (clean[k] == '(') as i64 - (clean[k] == ')') as i64;
        if depth == 0 {
            return Ok(k + 1);
        }
    }
    Err(E::Bail)
}

struct Parser<'a> {
    source: &'a [char],
    clean: &'a [char],
}

impl<'a> Parser<'a> {
    fn skip(&self, at: usize) -> usize {
        let mut a = at;
        while a < self.clean.len() && py_isspace(self.clean[a]) {
            a += 1;
        }
        a
    }
    fn ch(&self, at: usize) -> R<char> {
        self.clean.get(at).copied().ok_or(E::Raise)
    }
    fn block(&self, i: usize) -> R<(Vec<Node>, usize)> {
        let end = close(self.clean, i)?;
        let (nodes, _) = self.statements(i + 1, end - 1)?;
        Ok((nodes, end))
    }
    fn src(&self, a: usize, b: usize) -> String {
        st(&self.source[a.min(self.source.len())..b.min(self.source.len())])
    }
    fn statements(&self, mut at: usize, end: usize) -> R<(Vec<Node>, usize)> {
        let mut nodes = vec![];
        let clean = self.clean;
        let if_re = re(r"if\s*\(");
        let do_re = re(r"do\b\s*\{");
        let goto_re = re(r"goto\s+(@ID@)\s*;");
        let label_re = re(r"(?!case\b|default\b)(@ID@)\s*:(?!:)");
        let loop_re = re(r"(?:for|while|switch)\s*\(");
        let tail_re = re(r"\s*while\s*\(([^()]*)\)\s*;");
        let else_re = re(r"\s*else\b\s*");
        loop {
            let start = self.skip(at);
            at = start;
            if at >= end {
                return Ok((nodes, at));
            }
            let rest = &clean[at..end];
            if let Some(kw) = match_at(&if_re, rest, 0) {
                let cond_end = paren(clean, at + kw.e() - 1)?;
                let cond = self.src(at + kw.e() - 1, cond_end);
                at = self.skip(cond_end);
                if self.ch(at)? != '{' {
                    return Err(E::Bail);
                }
                let (then, a2) = self.block(at)?;
                at = a2;
                let mut other = None;
                if let Some(f) = match_at(&else_re, clean, at) {
                    at = f.e();
                    if self.ch(at)? == '{' {
                        let (o, a3) = self.block(at)?;
                        other = Some(o);
                        at = a3;
                    } else if match_at(&if_re, &clean[at..], 0).is_some() {
                        let (chained, a3) = self.until_one(at, end)?;
                        other = Some(vec![chained]);
                        at = a3;
                    } else {
                        return Err(E::Bail);
                    }
                }
                nodes.push(Node::If(cond, then, other));
            } else if match_at(&do_re, rest, 0).is_some() {
                at = self.skip(at + 2);
                let (body, a2) = self.block(at)?;
                at = a2;
                let tail = match match_at(&tail_re, clean, at) {
                    Some(t) => t,
                    None => return Err(E::Bail),
                };
                at = tail.e();
                nodes.push(if strip(&tail.gi(1).unwrap()) == "0" { Node::Do0(body) } else { Node::Raw(self.src(start, at)) });
            } else if let Some(g) = match_at(&goto_re, rest, 0) {
                nodes.push(Node::Goto(g.gi(1).unwrap()));
                at += g.e();
            } else if let Some(l) = match_at(&label_re, rest, 0) {
                nodes.push(Node::Label(l.gi(1).unwrap()));
                at += l.e();
            } else if match_at(&loop_re, rest, 0).is_some() || rest[0] == '{' {
                at = self.opaque(at)?;
                nodes.push(Node::Raw(self.src(start, at)));
            } else {
                let stop = self.simple_end(at, end)?;
                nodes.push(Node::Simple(strip(&self.src(at, stop))));
                at = stop;
            }
        }
    }
    fn until_one(&self, at: usize, end: usize) -> R<(Node, usize)> {
        let if_re = re(r"if\s*\(");
        let kw = match match_at(&if_re, &self.clean[at..end.max(at)], 0) {
            Some(k) => k,
            None => return Err(E::Raise),
        };
        let cond_end = paren(self.clean, at + kw.e() - 1)?;
        let cond = self.src(at + kw.e() - 1, cond_end);
        let mut at = self.skip(cond_end);
        if self.ch(at)? != '{' {
            return Err(E::Bail);
        }
        let (then, a2) = self.block(at)?;
        at = a2;
        let mut other = None;
        if let Some(f) = match_at(&re(r"\s*else\b\s*"), self.clean, at) {
            at = f.e();
            if self.ch(at)? == '{' {
                let (o, a3) = self.block(at)?;
                other = Some(o);
                at = a3;
            } else {
                return Err(E::Bail);
            }
        }
        Ok((Node::If(cond, then, other), at))
    }
    fn opaque(&self, at: usize) -> R<usize> {
        let head = re(r"(?:for|while|switch)\s*\(");
        let mut at = at;
        if let Some(h) = match_at(&head, self.clean, at) {
            // Python: `at + head.end() - 1` where `head.end()` is already absolute (it matched at `at`).
            at = self.skip(paren(self.clean, at + h.e() - 1)?);
        }
        if self.ch(at)? != '{' {
            return Err(E::Bail);
        }
        close(self.clean, at)
    }
    fn simple_end(&self, at: usize, end: usize) -> R<usize> {
        let mut depth = 0i64;
        for k in at..end {
            let c = self.clean[k];
            depth += "({[".contains(c) as i64;
            depth -= ")}]".contains(c) as i64;
            if c == ';' && depth <= 0 {
                return Ok(k + 1);
            }
        }
        Err(E::Raise) // the Python returns None here and its next `match(clean, None)` raises TypeError
    }
}

fn mentions(node: &Node, r: &Regex) -> bool {
    let has = |s: &str| r.search(&cs(s), 0).is_some();
    match node {
        Node::Simple(t) | Node::Raw(t) | Node::Goto(t) | Node::Label(t) => has(t),
        Node::Do0(b) => b.iter().any(|n| mentions(n, r)),
        Node::If(c, then, other) => {
            has(c) || then.iter().any(|n| mentions(n, r)) || other.as_ref().map_or(false, |o| o.iter().any(|n| mentions(n, r)))
        }
    }
}

fn tailed(nodes: &[Node], label: &str, step: &str) -> Option<Vec<Node>> {
    let lab = re(&format!(r"\b{label}\b"));
    let out: Vec<Node> = nodes.to_vec();
    for (index, node) in out.iter().enumerate() {
        if let Node::Do0(body) = node {
            let (before, rest) = (&out[..index], &out[index + 1..]);
            let last = match body.last() {
                Some(Node::If(_, _, None)) => body.last().unwrap(),
                _ => return None,
            };
            if body[..body.len() - 1].iter().any(|n| mentions(n, &lab)) {
                return None;
            }
            let (gc, gt) = match last {
                Node::If(c, t, _) => (c, t),
                _ => unreachable!(),
            };
            let arm = tailed(gt, label, step);
            let other = tailed(rest, label, step);
            if arm.is_none() || other.is_none() || rest.is_empty() {
                return None;
            }
            let mut res = before.to_vec();
            res.extend_from_slice(&body[..body.len() - 1]);
            res.push(Node::If(gc.clone(), arm.unwrap(), other));
            return Some(res);
        }
        if let Node::Goto(l) = node {
            if l == label && index != out.len() - 1 {
                return None;
            }
        }
    }
    let last = out.last()?;
    let init = &out[..out.len() - 1];
    match last {
        Node::Goto(l) if l == label => {
            return if !init.iter().any(|n| mentions(n, &lab)) { Some(init.to_vec()) } else { None };
        }
        Node::Simple(s) if s == step => {
            return if !init.iter().any(|n| mentions(n, &lab)) { Some(init.to_vec()) } else { None };
        }
        Node::If(c, t, Some(o)) => {
            let (arm, other) = (tailed(t, label, step), tailed(o, label, step));
            if arm.is_none() || (other.is_none() && !o.is_empty()) {
                return None;
            }
            if init.iter().any(|n| mentions(n, &lab)) {
                return None;
            }
            let mut res = init.to_vec();
            res.push(Node::If(c.clone(), arm.unwrap(), other));
            return Some(res);
        }
        _ => {}
    }
    None
}

fn print(nodes: &[Node], indent: usize) -> R<Vec<String>> {
    let pad = " ".repeat(indent);
    let mut lines = vec![];
    for node in nodes {
        match node {
            Node::Simple(t) | Node::Raw(t) => {
                for (n, line) in t.split('\n').enumerate() {
                    lines.push(if n == 0 { format!("{pad}{}", strip(line)) } else { format!("{pad}{}", rstrip(line)) });
                }
            }
            Node::If(cond, then, other) => {
                let (mut cond, mut then, mut other) = (cond.clone(), then.clone(), other.clone());
                if then.is_empty() && other.as_ref().map_or(false, |o| !o.is_empty()) {
                    let inner: String = {
                        let c: Vec<char> = cond.chars().collect();
                        if c.len() >= 2 { c[1..c.len() - 1].iter().collect() } else { String::new() }
                    };
                    cond = format!("(!({inner}))");
                    then = other.take().unwrap();
                }
                lines.push(format!("{pad}if {cond}"));
                lines.push(format!("{pad}{{"));
                lines.extend(print(&then, indent + 2)?);
                lines.push(format!("{pad}}}"));
                if let Some(o) = other {
                    if !o.is_empty() {
                        lines.push(format!("{pad}else"));
                        lines.push(format!("{pad}{{"));
                        lines.extend(print(&o, indent + 2)?);
                        lines.push(format!("{pad}}}"));
                    }
                }
            }
            Node::Do0(b) => {
                lines.push(format!("{pad}do"));
                lines.push(format!("{pad}{{"));
                lines.extend(print(b, indent + 2)?);
                lines.push(format!("{pad}}}"));
                lines.push(format!("{pad}while (0);"));
            }
            _ => return Err(E::Bail),
        }
    }
    Ok(lines)
}

/// `join_increment_variants(source, name, arch, asm)`. `None`: the Python raises.
pub fn join_increment_variants(source: &[char], name: &[char], arch: &[char], _asm: &[char]) -> Option<Vec<(String, Vec<char>)>> {
    let span = match (st(arch) == "mips", find(source, name)) {
        (true, Some(s)) => s,
        _ => return Some(vec![]),
    };
    let clean = blank(source);
    let parser = Parser { source, clean: &clean };
    let loops = re(r"\bdo\s*\{");
    let tail_re = re(r"\s*while\s*\((?!\s*0\s*\))[^;]*\)\s*;");
    let step_re = full(r"@ID@\s*\+=\s*@NUM@\s*;");
    let sub = &clean[span.0..span.1];
    for lp in iter_all(&loops, sub) {
        let brace = span.0 + lp.e() - 1;
        let attempt = (|| -> R<Option<Vec<(String, Vec<char>)>>> {
            let (body, after) = parser.block(brace)?;
            if match_at(&tail_re, &clean, after).is_none() {
                return Ok(None);
            }
            let mut owner = None;
            for (i, node) in body.iter().enumerate() {
                if let Node::If(_, _, Some(o)) = node {
                    if o.len() == 2 && matches!(o[0], Node::Label(_)) {
                        let second = match &o[1] {
                            Node::Simple(t) | Node::Raw(t) | Node::Goto(t) | Node::Label(t) => t.clone(),
                            Node::If(c, _, _) => c.clone(),
                            Node::Do0(_) => return Err(E::Raise),
                        };
                        if step_re.search(&cs(&second), 0).is_some() {
                            owner = Some(i);
                            break;
                        }
                    }
                }
            }
            let owner = match owner {
                Some(o) => o,
                None => return Ok(None),
            };
            let (guard_c, guard_then, guard_other) = match &body[owner] {
                Node::If(c, t, Some(o)) => (c.clone(), t.clone(), o.clone()),
                _ => unreachable!(),
            };
            let label = match &guard_other[0] {
                Node::Label(l) => l.clone(),
                _ => unreachable!(),
            };
            let step = match &guard_other[1] {
                Node::Simple(t) | Node::Raw(t) => t.clone(),
                _ => unreachable!(),
            };
            let then = tailed(&guard_then, &label, &step);
            let rest = &body[owner + 1..];
            let r1 = re(&format!(r"\b{label}\b|\bgoto\b"));
            let r2 = re(&format!(r"\b{label}\b|\bgoto\b|\bcontinue\b"));
            let then = match then {
                Some(t) => t,
                None => return Ok(None),
            };
            if then.iter().any(|n| mentions(n, &r1))
                || body[..owner].iter().chain(rest.iter()).any(|n| mentions(n, &r2))
                || rest.is_empty()
                || rest.iter().any(|n| !matches!(n, Node::Simple(_)))
            {
                return Ok(None);
            }
            let line_start = super::csource::rfind_char(&clean, '\n', brace) + 1; // rfind('\n', 0, brace) + 1
            let line = &source[line_start as usize..brace];
            let indent = lstrip_len(line) + 2;
            let mut nodes: Vec<Node> = body[..owner].to_vec();
            nodes.push(Node::If(guard_c, then, None));
            nodes.push(Node::Simple(step));
            nodes.extend_from_slice(rest);
            let text = print(&nodes, indent)?.join("\n") + "\n";
            let start = brace + 1;
            let closing = after - 1;
            let r = super::csource::rfind_char(source, '\n', closing) + 1;
            let mut child = source[..start].to_vec();
            child.push('\n');
            child.extend(text.chars());
            child.extend_from_slice(&source[r as usize..]);
            Ok(Some(vec![(JOIN.to_string(), child)]))
        })();
        match attempt {
            Ok(Some(v)) => return Some(v),
            Ok(None) | Err(E::Bail) => continue,
            Err(E::Raise) => return None,
        }
    }
    Some(vec![])
}

// ---------------------------------------------------------------------------------------------------------------

/// `sign_test_variants(source, name, arch, asm)`.
pub fn sign_test_variants(source: &[char], name: &[char], arch: &[char], asm: &[char]) -> Vec<(String, Vec<char>)> {
    let span = match (st(arch) == "mips", find(source, name)) {
        (true, Some(s)) => s,
        _ => return vec![],
    };
    let target = target_of(asm);
    if search(&re(r"\bsll\s+(\$\w+),\s*\$\w+,\s*(?:0x10|16)\s*\n\s*(?:bgez|bltz)\s+\1\b"), &target, 0).is_none() {
        return vec![];
    }
    let clean = blank(source);
    let pattern = re(r"\bif\s*\(\s*\(?\s*(?P<x>@ID@)\s*&\s*(?:0x8000|32768)\s*\)?\s*\)");
    let c = &clean[..span.1.min(clean.len())];
    match search(&pattern, c, span.0) {
        None => vec![],
        Some(h) => {
            let mut out = source[..h.s()].to_vec();
            out.extend(format!("if ((s16) {} < 0)", h.g("x").unwrap()).chars());
            out.extend_from_slice(&source[h.e()..]);
            vec![(SIGN_TEST.into(), out)]
        }
    }
}

/// `repeated_load_variants(source, name, arch, asm='')`.
pub fn repeated_load_variants(source: &[char], name: &[char], arch: &[char]) -> Vec<(String, Vec<char>)> {
    let span = match (st(arch) == "mips", find(source, name)) {
        (true, Some(s)) => s,
        _ => return vec![],
    };
    let clean = blank(source);
    let pattern = re(
        r"(?P<t>@ID@)\s*=\s*(?P<cast>\((?:u8|s8|u16|s16|u32|s32)\)\s*)?\((?P<load>[^;{}=]*(?:\*|->)[^;{}=]*)\)\s*;\s*(?P<use>[^;{}]*;)",
    );
    let call = re(r"\b(?!u8\b|s8\b|u16\b|s16\b|u32\b|s32\b)\w+\s*\(");
    for hit in iter(&pattern, &clean, span.0, span.1) {
        let t = hit.g("t").unwrap();
        let usev = cs(&hit.g("use").unwrap());
        let uses = iter_all(&re(&format!(r"\b{t}\b")), &usev).len();
        let load = hit.g("load").unwrap();
        if search(&call, &cs(&load), 0).is_some() || load.matches('(').count() != load.matches(')').count() {
            continue;
        }
        let bad = re(&format!(
            r"\b{t}\s*(?:[-+*/&|^]|<<|>>)?=(?!=)|\+\+\s*{t}\b|\b{t}\s*\+\+|(?:^|[(,=!&|^+\-*/<>?:])\s*&\s*{t}\b"
        ));
        if uses < 2 || search(&bad, &usev, 0).is_some() {
            continue;
        }
        let tail = &clean[hit.e()..span.1];
        if let Some(later) = search(&re(&format!(r"\b{t}\b")), tail, 0) {
            if match_at(&re(&format!(r"{t}\s*=(?!=)")), &clean, hit.e() + later.s()).is_none() {
                continue;
            }
        }
        let cast = hit.g("cast");
        let load_s = match &cast {
            None => format!("({load})"),
            Some(c) => format!("({} ({load}))", strip(c)),
        };
        let (us, ue) = (hit.gs("use").unwrap(), hit.ge("use").unwrap());
        let seg = &source[us..ue];
        let r = re(&format!(r"\b{t}\b"));
        let new_use = sub_with(&r, seg, |_, _| load_s.chars().collect());
        let mut out = source[..hit.s()].to_vec();
        out.extend(new_use);
        out.extend_from_slice(&source[ue..]);
        return vec![(REPEATED_LOAD.into(), out)];
    }
    vec![]
}

// ---------------------------------------------------------------------------------------------------------------

fn sum_re() -> Regex {
    re(
        r"\(\s*(?P<t>@T@)\s*\*\s*\)\s*\(\s*\(\s*\(\s*(?:s8|u8|char)\s*\*\s*\)\s*(?:\(\s*&\s*(?P<s1>@ID@)\s*\)|(?&)\s*(?P<s2>@ID@)|\(\s*(?P<s3>@ID@)\s*\)|(?P<s4>@ID@))\s*\)\s*\+\s*(?P<v>@ID@)\s*\)",
    )
}

fn step_regs(target: &[char]) -> BTreeSet<String> {
    let r = re(r"\baddiu\s+(\$s\d+),\s*(\$s\d+),\s*(?:0x[\da-fA-F]+|\d+)\b");
    iter_all(&r, target).into_iter().filter(|m| m.gi(1) == m.gi(2)).map(|m| m.gi(1).unwrap()).collect()
}

/// `loop_base_pointer_variants(source, name, arch, asm)`. `None`: the Python raises.
pub fn loop_base_pointer_variants(source: &[char], name: &[char], arch: &[char], asm: &[char]) -> Option<Vec<(String, Vec<char>)>> {
    let span = match (st(arch) == "mips", find(source, name)) {
        (true, Some(s)) => s,
        _ => return Some(vec![]),
    };
    let clean = blank(source);
    let body = &clean[span.0..span.1];
    let target = target_of(asm);
    let steps = step_regs(&target);
    let externs = externs(&clean);
    let sum = sum_re();
    let mut uses: Vec<((String, String, String), Vec<(usize, usize)>)> = vec![];
    for m in iter_all(&sum, body) {
        let sym = m.g("s1").or_else(|| m.g("s2")).or_else(|| m.g("s3")).or_else(|| m.g("s4")).unwrap();
        if ext(&externs, &sym).is_some() {
            let key = (sym, m.g("v").unwrap(), m.g("t").unwrap());
            match uses.iter_mut().find(|(k, _)| *k == key) {
                Some(slot) => slot.1.push((m.s(), m.e())),
                None => uses.push((key, vec![(m.s(), m.e())])),
            }
        }
    }
    let lp = search(&re(r"\bdo\s*\{"), body, 0);
    for ((sym, v, kind), hits) in &uses {
        let lp = match &lp {
            Some(l) if hits.len() >= 2 => l,
            _ => continue,
        };
        if hits.iter().any(|h| h.0 < lp.s()) {
            continue;
        }
        let hoist = match search(&re(&format!(r"\blui\s+(\$s\d+),\s*%hi\({sym}\)\s*\n\s*addiu\s+\1,\s*\1,\s*%lo\({sym}\)")), &target, 0) {
            Some(h) => h,
            None => continue,
        };
        let base = hoist.gi(1).unwrap();
        if steps.contains(&base) {
            continue;
        }
        let addr = re(r"\baddu\s+\$\w+,\s*(\$s\d+),\s*(\$s\d+)\s*\n");
        let add = iter_all(&addr, &target).into_iter().find(|m| {
            let (a, b) = (m.gi(1).unwrap(), m.gi(2).unwrap());
            (base == a || base == b) && (steps.contains(&a) || steps.contains(&b))
        });
        let add = match add {
            Some(a) => a,
            None => continue,
        };
        let local = format!("decomp_base_{sym}");
        if st(source).contains(&local) {
            continue;
        }
        let counter_first = add.gi(1).unwrap() != base;
        let (etype, is_array) = ext(&externs, sym).unwrap().clone();
        let pointer = format!("{etype} *");
        let value = if is_array { sym.clone() } else { format!("&{sym}") };
        let text = if counter_first { format!("(({kind} *) ({v} + (u32) {local}))") } else { format!("(({kind} *) ((u32) {local} + {v}))") };
        let mut child = source.to_vec();
        for (a, b) in hits.iter().rev() {
            child = splice(&child, span.0 + a, span.0 + b, &text);
        }
        let at = span.0 + lp.s();
        child = splice(&child, at, at, &format!("{local} = {value};\n    "));
        let brace = child[span.0.min(child.len())..].iter().position(|&c| c == '{').map(|p| p + span.0)?;
        child = splice(&child, brace + 1, brace + 1, &format!("\n  {pointer}{local};"));
        return Some(vec![(BASE_POINTER.into(), child)]);
    }
    Some(vec![])
}

/// `_preloop(target)`: (register, kind, symbol) of the register initializations before the first loop's label.
fn preloop(target: &[char]) -> Option<Vec<(String, &'static str, Option<String>)>> {
    let lines: Vec<String> = target.split(|&c| c == '\n').map(|l| strip(&st(l))).filter(|l| !l.is_empty()).collect();
    let label = full(r"\.?L\w+:");
    let mut labels: Vec<(String, usize)> = vec![];
    for (i, line) in lines.iter().enumerate() {
        if label.search(&cs(line), 0).is_some() {
            let k = line[..line.len() - 1].to_string();
            match labels.iter_mut().find(|(n, _)| *n == k) {
                Some(s) => s.1 = i,
                None => labels.push((k, i)),
            }
        }
    }
    let jump = re(r"\b(?:b\w+|j)\s+(?:[^,\s]+,\s*)*(\.?L\w+)\s*$");
    let mut head = None;
    for (i, line) in lines.iter().enumerate() {
        if let Some(m) = search(&jump, &cs(line), 0) {
            let l = m.gi(1).unwrap();
            let at = labels.iter().find(|(n, _)| *n == l).map_or(usize::MAX, |(_, p)| *p);
            if at < i {
                head = Some(at);
                break;
            }
        }
    }
    let head = head?;
    let jal = re(r"jal\b");
    let start = (0..head).filter(|&i| match_at(&jal, &cs(&lines[i]), 0).is_some()).max().map_or(-1i64, |x| x as i64) + 2;
    let (z, sy, cp, lab) = (
        full(r"(?:addu|or)\s+(\$s\d+),\s*\$zero,\s*\$zero|move\s+(\$s\d+),\s*\$zero"),
        full(r"lui\s+(\$s\d+),\s*%hi\(([^()]+)\)"),
        full(r"(?:addu|or)\s+(\$s\d+),\s*(\$s\d+),\s*\$zero|move\s+(\$s\d+),\s*(\$s\d+)"),
        re(r"\.?L\w+:"),
    );
    let mut out = vec![];
    let mut i = start.max(0) as usize;
    while i < head {
        let line = cs(&lines[i]);
        if let Some(m) = match_at(&z, &line, 0) {
            out.push((m.gi(1).or_else(|| m.gi(2)).unwrap(), "zero", None));
        } else if let Some(m) = match_at(&sy, &line, 0) {
            out.push((m.gi(1).unwrap(), "sym", m.gi(2)));
            i += 1;
        } else if let Some(m) = match_at(&cp, &line, 0) {
            out.push((m.gi(1).or_else(|| m.gi(3)).unwrap(), "copy", None));
        } else if match_at(&lab, &line, 0).is_some() {
        } else {
            return None;
        }
        i += 1;
    }
    Some(out)
}

/// `loop_init_order_variants(source, name, arch, asm)`. `None`: the Python raises.
pub fn loop_init_order_variants(source: &[char], name: &[char], arch: &[char], asm: &[char]) -> Option<Vec<(String, Vec<char>)>> {
    let span = match (st(arch) == "mips", find(source, name)) {
        (true, Some(s)) => s,
        _ => return Some(vec![]),
    };
    let clean = blank(source);
    let order = preloop(&target_of(asm));
    let lp = search(&re(r"\bdo\s*\{"), &clean[span.0..span.1], 0);
    let (order, lp) = match (order, lp) {
        (Some(o), Some(l)) if o.len() >= 3 => (o, l),
        _ => return Some(vec![]),
    };
    let at = span.0 + lp.s();
    let block = match search(&re(r"(?:\s*@ID@\s*=\s*(?:0|(?&)?@ID@)\s*;)+\s*$"), &clean[span.0..at], 0) {
        Some(b) => b,
        None => return Some(vec![]),
    };
    let start = span.0 + block.s();
    let sub = &clean[start..at];
    let stmt_re = re(r"(?P<v>@ID@)\s*=\s*(?P<e>0|(?&)?@ID@)\s*;");
    let stmts = iter_all(&stmt_re, sub);
    if stmts.len() != order.len() {
        return Some(vec![]);
    }
    let counter = search(&re(r"\bwhile\s*\(\s*(?P<v>@ID@)\s*<"), &clean[at..span.1], 0).map(|c| c.g("v").unwrap());
    let st_steps = steps(&clean[at..span.1])?;
    let mut zero_idx: Vec<usize> = (0..stmts.len()).filter(|&i| stmts[i].g("e").unwrap() == "0").collect();
    zero_idx.sort_by_key(|&i| {
        let v = stmts[i].g("v").unwrap();
        let mx = st_steps.iter().find(|(n, _)| *n == v).map_or(0, |(_, s)| *s.iter().max().unwrap());
        (Some(&v) != counter.as_ref(), -mx)
    });
    let built: Vec<String> = order.iter().filter(|(_, k, _)| *k == "sym").map(|(_, _, s)| s.clone().unwrap()).collect();
    let lstrip_amp = |s: String| s.trim_start_matches('&').to_string();
    let mut by_symbol: Vec<(String, usize)> = vec![];
    for i in 0..stmts.len() {
        let e = stmts[i].g("e").unwrap();
        if e != "0" {
            let k = lstrip_amp(e);
            match by_symbol.iter_mut().find(|(n, _)| *n == k) {
                Some(s) => s.1 = i,
                None => by_symbol.push((k, i)),
            }
        }
    }
    let mut zeros = zero_idx.into_iter();
    let mut copies = (0..stmts.len()).filter(|&i| {
        let e = stmts[i].g("e").unwrap();
        e != "0" && !built.contains(&lstrip_amp(e))
    });
    let mut chosen: Vec<usize> = vec![];
    for (_, kind, sym) in &order {
        let item = match *kind {
            "zero" => zeros.next(),
            "sym" => by_symbol.iter().find(|(n, _)| Some(n) == sym.as_ref()).map(|(_, i)| *i),
            _ => copies.next(),
        };
        match item {
            Some(i) if !chosen.contains(&i) => chosen.push(i),
            _ => return Some(vec![]),
        }
    }
    let lead = sub.iter().take_while(|&&c| py_isspace(c)).filter(|&&c| c != '\n').collect::<String>();
    let indent = if lead.is_empty() { "    ".to_string() } else { lead };
    let mut text = String::new();
    for &i in &chosen {
        text += &format!("\n{indent}{}", st(&source[start + stmts[i].s()..start + stmts[i].e()]));
    }
    text += &format!("\n{indent}");
    let mut child = source[..start].to_vec();
    child.extend(text.chars());
    child.extend_from_slice(&source[at..]);
    Some(if child != source { vec![(INIT_ORDER.into(), child)] } else { vec![] })
}

// ---------------------------------------------------------------------------------------------------------------

fn accesses(target: &[char], sym: &str) -> BTreeSet<String> {
    let lines: Vec<Vec<char>> = target.split(|&c| c == '\n').map(|l| cs(&strip(&st(l)))).filter(|l| !l.is_empty()).collect();
    let memory = full(r"(lbu|lb|lhu|lh|lw|sb|sh|sw)\s+\$\w+,\s*(?:%lo\([^()]+\)|0x[\da-fA-F]+|\d+)?\((\$\w+)\)");
    let lui = full(&format!(r"lui\s+(\$\w+),\s*%hi\({}\)", st(&escape(&cs(sym)))));
    let addu = full(r"addu\s+(\$\w+),\s*(\$\w+),\s*(\$\w+)");
    let lo = re(r"%lo\(([^()]+)\)");
    let mut seen = BTreeSet::new();
    for (i, line) in lines.iter().enumerate() {
        let m = match match_at(&lui, line, 0) {
            Some(m) => m,
            None => continue,
        };
        let base = m.gi(1).unwrap();
        let mut registers: BTreeSet<String> = BTreeSet::from([base.clone()]);
        let saved = base.starts_with("$s");
        let follow: &[Vec<char>] = if saved { &lines[i + 1..] } else { &lines[i + 1..(i + 9).min(lines.len())] };
        for f in follow {
            if let Some(add) = match_at(&addu, f, 0) {
                if registers.contains(&add.gi(2).unwrap()) || registers.contains(&add.gi(3).unwrap()) {
                    registers.insert(add.gi(1).unwrap());
                }
                continue;
            }
            if let Some(access) = match_at(&memory, f, 0) {
                if registers.contains(&access.gi(2).unwrap()) {
                    let symbolic = search(&lo, f, 0);
                    if symbolic.as_ref().map_or(true, |s| s.gi(1).unwrap() == sym) {
                        seen.insert(access.gi(1).unwrap());
                        if !saved {
                            break;
                        }
                    }
                }
            }
        }
    }
    seen
}

/// `narrow_symbol_variants(source, name, arch, asm)`.
pub fn narrow_symbol_variants(source: &[char], name: &[char], arch: &[char], asm: &[char]) -> Vec<(String, Vec<char>)> {
    let span = match (st(arch) == "mips", find(source, name)) {
        (true, Some(s)) => s,
        _ => return vec![],
    };
    let clean = blank(source);
    let body = &clean[span.0..span.1];
    let target = target_of(asm);
    let mut changes: Vec<(String, (String, String))> = vec![];
    for (sym, (kind, _)) in &externs(&clean) {
        if size(kind) != 4 || kind == "f32" || search(&re(&format!(r"\b{sym}\b")), body, 0).is_none() {
            continue;
        }
        let seen = accesses(&target, sym);
        let mut types: BTreeSet<&str> = BTreeSet::new();
        for op in &seen {
            match op.as_str() {
                "lbu" | "sb" => types.insert("u8"),
                "lb" => types.insert("s8"),
                "lhu" | "sh" => types.insert("u16"),
                "lh" => types.insert("s16"),
                _ => false,
            };
        }
        if !seen.is_empty() && !seen.contains("lw") && !seen.contains("sw") && types.len() == 1 {
            let new = types.iter().next().unwrap().to_string();
            match changes.iter_mut().find(|(n, _)| n == sym) {
                Some(s) => s.1 = (kind.clone(), new),
                None => changes.push((sym.clone(), (kind.clone(), new))),
            }
        }
    }
    if changes.is_empty() {
        return vec![];
    }
    let mut child = source.to_vec();
    for (sym, (old, new)) in &changes {
        let r1 = re(&format!(r"(\bextern\s+){old}(\s+{sym}\s*(?:\[[^\]]*\])?\s*;)"));
        child = sub_with(&r1, &child, |t, m| {
            let mut o: Vec<char> = t[m[2].unwrap()..m[3].unwrap()].to_vec();
            o.extend(new.chars());
            o.extend_from_slice(&t[m[4].unwrap()..m[5].unwrap()]);
            o
        });
        let r2 = re(&format!(
            r"\(\s*{old}\s*\*\s*\)(\s*\(\s*\(\s*\(\s*(?:s8|u8|char)\s*\*\s*\)\s*\(\s*&\s*{sym}\s*\))"
        ));
        child = sub_with(&r2, &child, |t, m| {
            let mut o: Vec<char> = format!("({new} *)").chars().collect();
            o.extend_from_slice(&t[m[2].unwrap()..m[3].unwrap()]);
            o
        });
    }
    if child != source { vec![(NARROW.into(), child)] } else { vec![] }
}

/// `call_result_direct_variants(source, name, arch, asm='')`. `None`: the Python raises, or two counters qualify (module doc).
pub fn call_result_direct_variants(source: &[char], name: &[char], arch: &[char]) -> Option<Vec<(String, Vec<char>)>> {
    let span = match (st(arch) == "mips", find(source, name)) {
        (true, Some(s)) => s,
        _ => return Some(vec![]),
    };
    let clean = blank(source);
    let body = &clean[span.0..span.1];
    let counters = steps(body)?;
    let externs = externs(&clean);
    let pattern = re(r"(?P<v>@ID@)\s*=\s*(?P<call>@ID@\s*\([^;{}]*\))\s*;\s*(?P<g>@ID@)\s*=\s*(?P=v)\s*;");
    let found: Vec<Cap> =
        iter_all(&pattern, body).into_iter().filter(|m| counters.iter().any(|(n, _)| *n == m.g("v").unwrap()) && ext(&externs, &m.g("g").unwrap()).is_some()).collect();
    let mut vs: Vec<String> = vec![];
    for m in &found {
        let v = m.g("v").unwrap();
        if !vs.contains(&v) {
            vs.push(v);
        }
    }
    let mut edits: Vec<(usize, usize, String)> = vec![];
    let mut qualifying = 0;
    for v in &vs {
        let mine: Vec<&Cap> = found.iter().filter(|m| m.g("v").unwrap() == *v).collect();
        let start = mine.iter().map(|m| m.s()).min().unwrap();
        let assign = re(&format!(r"{v}\s*=(?!=)"));
        let ok = iter_all(&re(&format!(r"\b{v}\b")), &body[start..]).iter().all(|mention| {
            let p = start + mention.s();
            mine.iter().any(|m| m.gs("g").unwrap() <= p && p < m.e()) || match_at(&assign, body, p).is_some()
        });
        if ok {
            qualifying += 1;
            for m in &mine {
                edits.push((span.0 + m.s(), span.0 + m.e(), format!("{} = {};", m.g("g").unwrap(), m.g("call").unwrap())));
            }
        }
    }
    if qualifying > 1 {
        return None;
    }
    if edits.is_empty() {
        return Some(vec![]);
    }
    let mut child = source.to_vec();
    for (a, b, text) in edits.iter().rev() {
        child = splice(&child, *a, *b, text);
    }
    Some(vec![(RESULT_DIRECT.into(), child)])
}

fn pairs(v: &[(String, Vec<char>)]) -> String {
    use super::fmt::*;
    list(v, |(f, t)| tuple(&[s(&cs(f)), s(t)]))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let (src, nm, ar) = (text(a.first()?), text(a.get(1)?), text(a.get(2)?));
    match name {
        "strided_table_loop.byte_offset_variants" => Some(pairs(&byte_offset_variants(&src, &nm, &ar, &text(a[3]))?)),
        "strided_table_loop.record_field_variants" => Some(pairs(&record_field_variants(&src, &nm, &ar, &text(a[3])))),
        "strided_table_loop.join_increment_variants" => Some(pairs(&join_increment_variants(&src, &nm, &ar, &text(a[3]))?)),
        "strided_table_loop.sign_test_variants" => Some(pairs(&sign_test_variants(&src, &nm, &ar, &text(a[3])))),
        "strided_table_loop.repeated_load_variants" => Some(pairs(&repeated_load_variants(&src, &nm, &ar))),
        "strided_table_loop.loop_base_pointer_variants" => Some(pairs(&loop_base_pointer_variants(&src, &nm, &ar, &text(a[3]))?)),
        "strided_table_loop.loop_init_order_variants" => Some(pairs(&loop_init_order_variants(&src, &nm, &ar, &text(a[3]))?)),
        "strided_table_loop.narrow_symbol_variants" => Some(pairs(&narrow_symbol_variants(&src, &nm, &ar, &text(a[3])))),
        "strided_table_loop.call_result_direct_variants" => Some(pairs(&call_result_direct_variants(&src, &nm, &ar)?)),
        _ => None,
    }
}
