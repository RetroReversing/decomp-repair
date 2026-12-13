//! measured_kmc_flow.py: recover source boundaries behind small KMC scheduling differences. `variants` is the public
//! entry; every private helper is also answered by `dispatch` (`measured_kmc_flow._name`) so each can be diffed alone.
//! The module's compiled patterns are the Python's, expanded and copied as constants below (generated from the Python
//! module's `re.Pattern.pattern`). `Ni` (keep the Python) is returned where Python raises: an integer literal
//! `integer()` or `int()` rejects or that does not fit an `i128`, or a non-ASCII hexadecimal digit in an instruction.
use super::csource::{strip, sub_with};
use super::integer_abi;
use super::integer_repair_support::{edit, integer, locals_for, plain_repair_view, view, View, IDENT, NUMBER};
use super::mips::normalized_integer_lines;
use super::parameter_shape_repairs::{params as shape_params, signature as shape_signature};
use super::pattern_repairs::{close, contains, py_int, re, re_m, rstrip, slice, slice_from, Edit};
use super::{cs, escape, goto_structure_repairs};
use crate::pyre::Regex;
use std::collections::{BTreeMap, BTreeSet};

type T = Vec<char>;
type Row = (T, T, T);

/// Python raised (or the value is out of reach): keep the Python.
#[derive(Debug)]
pub struct Ni;
type R<X> = Result<X, Ni>;

fn t(s: &str) -> T {
    s.chars().collect()
}
fn st(x: &[char]) -> String {
    x.iter().collect()
}
fn esc(x: &[char]) -> String {
    st(&escape(x))
}
/// `re.search(r'/[*/]', text)`.
fn has_comment(x: &[char]) -> bool {
    x.windows(2).any(|w| w[0] == '/' && (w[1] == '*' || w[1] == '/'))
}
fn is_mark(m: &[char], c: char) -> bool {
    m.len() == 1 && m[0] == c
}
fn eq(x: &[char], s: &str) -> bool {
    x.iter().copied().eq(s.chars())
}
fn starts(x: &[char], s: &str) -> bool {
    x.starts_with(&t(s))
}
fn replace_all(x: &[char], old: &str, new: &str) -> T {
    st(x).replace(old, new).chars().collect()
}
/// `integer(text)`; Python raises where this is `None`.
fn int(x: &[char]) -> R<i128> {
    integer(x).ok_or(Ni)
}
/// `int(text)` of decimal digits.
fn dec(x: &[char]) -> R<i128> {
    py_int(x, 10).ok_or(Ni)
}
fn norm(lines: &[&[char]]) -> R<Vec<T>> {
    let v: Vec<T> = lines.iter().map(|l| l.to_vec()).collect();
    normalized_integer_lines(&v).ok_or(Ni)
}
fn norm_owned(lines: Vec<T>) -> R<Vec<T>> {
    normalized_integer_lines(&lines).ok_or(Ni)
}
fn lines_eq(x: &[T], want: &[&str]) -> bool {
    x.len() == want.len() && x.iter().zip(want).all(|(a, b)| eq(a, b))
}
fn join_lines(x: &[T]) -> T {
    let mut out = vec![];
    for (i, l) in x.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        out.extend_from_slice(l);
    }
    out
}
fn cat(a: &[char], sep: &str, b: &[char]) -> T {
    let mut out = a.to_vec();
    out.extend(sep.chars());
    out.extend_from_slice(b);
    out
}

/// A regex match over `t` (Python's `re.Match`): group texts and spans by name or number.
struct Hit<'a> {
    t: &'a [char],
    c: Vec<Option<usize>>,
    rx: Regex,
}
impl<'a> Hit<'a> {
    fn start(&self) -> usize {
        self.c[0].unwrap()
    }
    fn end(&self) -> usize {
        self.c[1].unwrap()
    }
    fn k(&self, n: &str) -> usize {
        self.rx.names[n]
    }
    fn gi(&self, k: usize) -> &'a [char] {
        &self.t[self.c[2 * k].unwrap()..self.c[2 * k + 1].unwrap()]
    }
    fn g(&self, n: &str) -> &'a [char] {
        self.gi(self.k(n))
    }
    fn sp(&self, n: &str) -> (usize, usize) {
        let k = self.k(n);
        (self.c[2 * k].unwrap(), self.c[2 * k + 1].unwrap())
    }
    fn st(&self, n: &str) -> usize {
        self.sp(n).0
    }
    fn en(&self, n: &str) -> usize {
        self.sp(n).1
    }
    fn whole(&self) -> &'a [char] {
        &self.t[self.start()..self.end()]
    }
    fn groups(&self) -> Vec<Option<&'a [char]>> {
        (1..=self.rx.groups).map(|k| self.c[2 * k].map(|a| &self.t[a..self.c[2 * k + 1].unwrap()])).collect()
    }
}

/// A pattern written over several lines: a raw string keeps a trailing backslash, so it is dropped here.
fn pat(p: &str) -> String {
    p.replace("\\\n", "")
}
fn hit<'a>(rx: &Regex, t: &'a [char], c: Vec<Option<usize>>) -> Hit<'a> {
    Hit { t, c, rx: rx.clone() }
}
/// `re.fullmatch(p, x)`.
fn fm<'a>(p: &str, x: &'a [char]) -> Option<Hit<'a>> {
    let r = re(&format!("(?:{})\\Z", pat(p)));
    r.match_at(x, 0).map(|c| hit(&r, x, c))
}
/// `re.match(p, x)`.
fn mt<'a>(p: &str, x: &'a [char]) -> Option<Hit<'a>> {
    let r = re(&pat(p));
    r.match_at(x, 0).map(|c| hit(&r, x, c))
}
/// `re.search(p, x)`.
fn se<'a>(p: &str, x: &'a [char]) -> Option<Hit<'a>> {
    let r = re(&pat(p));
    r.search(x, 0).map(|c| hit(&r, x, c))
}
/// `pattern.search(x, pos, endpos)`.
fn se_in<'a>(p: &str, x: &'a [char], pos: usize, end: usize) -> Option<Hit<'a>> {
    let r = re(&pat(p));
    r.search(&x[..end.min(x.len())], pos).map(|c| hit(&r, x, c))
}
/// `pattern.finditer(x, pos, endpos)`.
fn fi<'a>(p: &str, x: &'a [char], pos: usize, end: usize) -> Vec<Hit<'a>> {
    let r = re(&pat(p));
    super::pattern_repairs::finditer(&r, x, pos, end).into_iter().map(|c| hit(&r, x, c)).collect()
}
/// `re.finditer(p, x)`.
fn fa<'a>(p: &str, x: &'a [char]) -> Vec<Hit<'a>> {
    fi(p, x, 0, x.len())
}
/// `len(re.findall(p, x))`.
fn count(p: &str, x: &[char]) -> usize {
    re(&pat(p)).find_all(x).len()
}
fn found(p: &str, x: &[char]) -> bool {
    se(p, x).is_some()
}
/// `pattern.sub(f, x)` with a per-match closure.
fn sub_fn(p: &str, x: &[char], f: impl FnMut(&[char], &[Option<usize>]) -> T) -> T {
    sub_with(&re(&pat(p)), x, f)
}
/// `re.sub(rf'\b{word}\b', replacement, text)`.
fn sub_word(word: &[char], replacement: &str, x: &[char]) -> T {
    let r = t(replacement);
    sub_fn(&format!(r"\b{}\b", st(word)), x, |_, _| r.clone())
}
fn idents(x: &[char]) -> Vec<T> {
    re(IDENT).find_all(x).into_iter().map(|m| x[m[0].unwrap()..m[1].unwrap()].to_vec()).collect()
}
fn mpart(rows: &[Row], i: usize) -> &T {
    &rows[i].0
}

fn text_between(source: &[char], a: usize, b: usize) -> T {
    slice(source, a, b).to_vec()
}
fn body_of(part: &View) -> T {
    part.body().to_vec()
}
fn clean_before_opening(part: &View) -> &[char] {
    slice(&part.clean, 0, part.opening)
}
fn changes_of(rows: &[Row]) -> Vec<(usize, &T, &T)> {
    rows.iter().enumerate().filter(|(_, r)| !is_mark(&r.0, ' ')).map(|(i, r)| (i, &r.1, &r.2)).collect()
}
fn out_edit(source: &[char], edits: Vec<Edit>) -> Option<T> {
    Some(edit(source, &edits))
}
// GENERATED constants: the module's compiled patterns, expanded (IDENT/NUMBER substituted).
const BYTE_GUARD_RETURN: &str = r####"\bif\s*\(\s*(?P<load>\*\s*\(\s*(?:u8|unsigned\s+char)\s*\*\s*\)\s*\(\s*\(\s*char\s*\*\s*\)\s*[A-Za-z_]\w*\s*\+\s*(?P<offset>(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*)\s*\))\s*==\s*0\s*\)\s*return\s+(?P<comparison>[A-Za-z_]\w*\s*<=\s*\*\s*\(\s*(?:u8|unsigned\s+char)\s*\*\s*\)\s*\(\s*\(\s*char\s*\*\s*\)\s*[A-Za-z_]\w*\s*\+\s*(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*\s*\))\s*;\s*goto\s+(?P<label>[A-Za-z_]\w*)\s*;(?=\s*\}\s*$)"####;
const BYTE_PAIR_SCAN: &str = r####"\s*s32 (?P<cursor>[A-Za-z_]\w*);\s*s32 (?P<index>[A-Za-z_]\w*);\s*u16 (?P<packed>[A-Za-z_]\w*);\s*(?P=cursor) = 1;\s*(?P=index) = 1 & 0xFF;\s*(?P<loop>[A-Za-z_]\w*):\s*(?P=packed) = M2C_FIELD\(\(\((?P=index) \* 2\) \+ (?P<base>[A-Za-z_]\w*)\), u16 \*, (?P<field>(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*)\);\s*if \(\((?P=packed) & 0xFF\) != \((?P<low>[A-Za-z_]\w*) & 0xFF\)\) \{\s*(?P=cursor) \+= 1;\s*goto (?P<next>[A-Za-z_]\w*);\s*\}\s*if \(\((?P=packed) >> 8\) != \((?P<high>[A-Za-z_]\w*) & 0xFF\)\) \{\s*(?P=cursor) \+= 1;\s*(?P=next):\s*(?P=index) = (?P=cursor) & 0xFF;\s*if \(\(u32\) \((?P=cursor) & 0xFF\) >= (?P<limit>(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*)\) \{\s*return 0;\s*\}\s*goto (?P=loop);\s*\}\s*return 1;\s*"####;
const BYTE_PAIR_TARGET: &str = r####"addiu \$a3, \$zero, 1\nandi \$a1, \$a1, 255\nandi \$a2, \$a2, 255\nandi \$v0, \$a3, 255\nsll \$v0, \$v0, 1\naddu \$v0, \$v0, \$a0\nlhu \$v1, (?P<field>(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*)\(\$v0\)\nandi \$v0, \$v1, 255\nbnel \$v0, \$a1, (?P<next>(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*)\naddiu \$a3, \$a3, 1\nsrl \$v0, \$v1, 8\nbnel \$v0, \$a2, (?P=next)\naddiu \$a3, \$a3, 1\nj [^\n]+\naddiu \$v0, \$zero, 1\nandi \$v0, \$a3, 255\nsltiu \$v0, \$v0, (?P<limit>(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*)\nbnez \$v0, (?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*\nandi \$v0, \$a3, 255\nmove \$v0, \$zero\njr \$ra\nnop"####;
const CALL_SOURCE: &str = r####"(?P<lead>(?P<base>[A-Za-z_]\w*) = \*M2C_FIELD\([A-Za-z_]\w*, s32 \*\*, (?P<field>(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*)\);)(?P<address>\s*(?P<addr>[A-Za-z_]\w*) = \(\([A-Za-z_]\w* & 0xFF\) \* 4\) \+ (?P=base);)(?P<store>\s*M2C_FIELD\((?P=addr), s32 \*, (?P<out>(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*)\) = )(?P<call>[A-Za-z_]\w*)\((?P<input>[A-Za-z_]\w*) \+ (?P<arg>(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*), 0\);"####;
const FLOAT: &str = r####"lui \$at, %hi\((?P<first>[A-Za-z_]\w*)\)\nldc1 \$f2, %lo\((?P=first)\)\(\$at\)\nmtc1 \$a0, \$f0\nnop\ncvt\.d\.w \$f0, \$f0\nmul\.d \$f0, \$f0, \$f2\nlui \$at, %hi\((?P<second>[A-Za-z_]\w*)\)\nldc1 \$f2, %lo\((?P=second)\)\(\$at\)\ncvt\.s\.d \$f12, \$f0\ncvt\.d\.s \$f12, \$f12\nmul\.d \$f12, \$f12, \$f2\naddiu \$sp, \$sp, -24\nsw \$ra, 16\(\$sp\)\njal (?P<call>[A-Za-z_]\w*)\ncvt\.s\.d \$f12, \$f12\nlui \$at, (?P<scale>\d+)\nmtc1 \$at, \$f2\nnop\nmul\.s \$f12, \$f0, \$f2\ntrunc\.w\.s \$f0, \$f12\nmfc1 \$v0, \$f0\nnop\nlw \$ra, 16\(\$sp\)\njr \$ra\naddiu \$sp, \$sp, 24"####;
const FLOAT_PAIR: &str = r####"(?m)^(?P<indent>[ \t]*)(?P<cursor>[A-Za-z_]\w*) = &(?P<table>[A-Za-z_]\w*)\[(?P<index>[A-Za-z_]\w*)\];\s*(?P<first_store>(?P<stack>[A-Za-z_]\w*)\[0\] = \(\*\(f32 \*\)\(\(char \*\)\(\*(?P=cursor)\) \+ (?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*\)\);)\s*(?P<temp>[A-Za-z_]\w*) = (?P<load>\(\*\(f32 \*\)\(\(char \*\)\(\*(?P=cursor)\) \+ (?P<field>(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*)\)\));\s*(?P=stack)\[2\] = 0;\s*(?P=stack)\[1\] = (?P=temp);"####;
const FLOAT_RANGES: &str = r####"\b(?P<x>[A-Za-z_]\w*)\s*=\s*(?P<xmax>[A-Za-z_]\w*)\s*-\s*(?P<xmin>[A-Za-z_]\w*)\s*;\s*(?P<y>[A-Za-z_]\w*)\s*=\s*(?P<ymax>[A-Za-z_]\w*)\s*-\s*(?P<ymin>[A-Za-z_]\w*)\s*;\s*if\s*\(\s*(?P=y)\s*<\s*(?P=x)\s*\)\s*\{\s*do\s*\{\s*(?P<out>[A-Za-z_]\w*)\s*=\s*(?P=x)\s*;\s*\}\s*while\s*\(0\)\s*;\s*\}\s*else\s*\{\s*(?P=out)\s*=\s*(?P=y)\s*;\s*\}"####;
const FLOAT_SOURCE: &str = r####"\s*return \(s32\) \((?P<call>[A-Za-z_]\w*)\(\(f32\) \(\(f64\) \(f32\) \(\(f64\) (?P<arg>[A-Za-z_]\w*) \* (?P<first>[A-Za-z_]\w*)\) \* (?P<second>[A-Za-z_]\w*)\)\) \* (?P<scale>\d{1,10}(?:\.\d{1,10})?[fF])\);\s*"####;
const FLOAT_SUM_UPDATE: &str = r####"\b(?P<sum>[A-Za-z_]\w*)[ \t]*\+=[ \t]*(?P<square>[A-Za-z_]\w*)[ \t]*;"####;
const GUARDED_STORE: &str = r####"(?m)^(?P<indent>[ \t]+)if \(\(\(s32\) (?P<key>[A-Za-z_]\w*) >= (?P<low>(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*)\) && \(\((?P<value>[A-Za-z_]\w*) = (?P<first>(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*), \(\(\(s32\) (?P=key) < (?P<mid>(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*)\) != 0\)\) \|\| \((?P=value) = (?P<second>(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*), \(\(\(s32\) (?P=key) < (?P<high>(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*)\) != 0\)\)\)\) \{\n[ \t]+(?P<field>M2C_FIELD\([A-Za-z_]\w*, s16 \*, (?P<offset>(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*)\)) = (?P=value);\n(?P=indent)\}"####;
const INDIRECT_CALL: &str = r####"lw \$s0, (?P<field>\d+)\(\$s2\)\naddiu \$a1, \$zero, (?P<mode>\d+)\nmove \$a2, \$s5\nlw \$v0, (?P<slot>\d+)\(\$s0\)\nsubu \$s3, \$s3, \$s1\njalr \$v0\nmove \$a0, \$s0"####;
const INDIRECT_SOURCE: &str = r####"(?P<update>(?P<left>[A-Za-z_]\w*) -= (?P<right>[A-Za-z_]\w*);)(?P<gap>\s*)(?P<call>M2C_FIELD\((?P<base>[A-Za-z_]\w*), M2C_UNK \(\*\*\)\(void \*, M2C_UNK, s32\), (?P<slot>(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*)\)\((?P=base), (?P<mode>(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*), [A-Za-z_]\w*\);)"####;
const INITIAL_RECORD: &str = r####"(?m)^(?P<indent>[ \t]*)(?P<pointer>[A-Za-z_]\w*)\s*=\s*M2C_FIELD\([A-Za-z_]\w*, void \*\*, (?P<slot>(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*)\);\s*[A-Za-z_]\w*\s*=\s*1;\s*if\s*\((?P=pointer)\s*!=\s*NULL\)\s*\{\s*[A-Za-z_]\w*\s*=\s*\*\(u32 \*\)\(\(s8 \*\)(?P=pointer)\s*\+\s*(?P<word>(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*)\);\s*if\s*\(M2C_FIELD\((?P=pointer), u8 \*, (?P<byte>(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*)\)\s*!=\s*(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*\)"####;
const LIMIT_SOURCE: &str = r####"(?P<literal>\s*M2C_FIELD\((?P<dst>[A-Za-z_]\w*), s16 \*, (?P<field>(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*)\) = (?P<value>(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*);)(?P<coordinates>\s*M2C_FIELD\((?P=dst), s16 \*, 0\) = \(s16\) \(M2C_FIELD\((?P<src>[A-Za-z_]\w*), s16 \*, (?P<src0>(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*)\) \* 2\);\s*M2C_FIELD\((?P=dst), s16 \*, 2\) = \(s16\) \(M2C_FIELD\((?P=src), s16 \*, (?P<src1>(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*)\) \* 2\);)"####;
const LINK_FIELDS: &str = r####"(?m)^(?P<indent>[ \t]*)(?P<old>[A-Za-z_]\w*) = (?P<load>M2C_FIELD\((?P<anchor>[A-Za-z_]\w*), void \*\*, 0\));\s*if \((?P=old) != NULL\) \{\s*M2C_FIELD\((?P=old), void \*\*, 4\) = (?P<node>[A-Za-z_]\w*);\s*\}\s*(?P<before>M2C_FIELD\((?P=node), void \*\*, 4\) = (?P=anchor);)\s*M2C_FIELD\((?P=node), void \*\*, 0\) = (?P<reload>\(void \*\) (?P=load));\s*M2C_FIELD\((?P=anchor), void \*\*, 0\) = (?P=node);"####;
const MOVE_LIMIT: &str = r####"lh \$v0, (?P<src0>\d+)\(\$a1\)\nsll \$v0, \$v0, 1\nsh \$v0, \(\$a0\)\nlh \$v0, (?P<src1>\d+)\(\$a1\)\naddiu \$a2, \$zero, (?P<literal>\d+)\nsh \$a2, (?P<dst>\d+)\(\$a0\)\nsh \$zero, \d+\(\$a0\)\nsll \$v0, \$v0, 1\nsh \$v0, 2\(\$a0\)"####;
const NONNULL_RESULT: &str = r####"(?m)^(?P<indent>[ \t]*)(?P<result>[A-Za-z_]\w*)\s*=\s*(?P<callee>[A-Za-z_]\w*)\((?P<record>[A-Za-z_]\w*),\s*[A-Za-z_]\w*\);\s*M2C_FIELD\((?P=record), void \*\*, (?P<slot>(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*)\)\s*=\s*(?P=result);\s*if\s*\((?P=result)\s*!=\s*NULL\)\s*\{"####;
const PACKED_CHANNELS: &str = r####"(?m)^(?P<indent>[ \t]*)(?P<red>[A-Za-z_]\w*)\s*=\s*\((?P<value>[A-Za-z_]\w*)\s*>>\s*1\)\s*<<\s*16\s*;\s*(?P<blue>[A-Za-z_]\w*)\s*=\s*\(255[Uu]?\s*-\s*(?P=value)\)\s*\|\s*64[Uu]?\s*;\s*(?P=value)\s*=\s*(?P=red)\s*\|\s*(?P<alpha>[A-Za-z_]\w*)\s*;\s*(?P=alpha)\s*=\s*0x7[fF]800000[Uu]?\s*;\s*(?P=red)\s*>>=\s*1\s*;\s*(?P=value)\s*\|=\s*(?P=blue)\s*;\s*(?P=blue)\s*>>=\s*1\s*;\s*(?P<out>[A-Za-z_]\w*)->[A-Za-z_]\w*\s*=\s*(?P=value)\s*;\s*(?P=out)->[A-Za-z_]\w*\s*=\s*\((?P<order>(?P=blue)\s*\|\s*(?P=alpha))\)\s*\|\s*(?P<last>(?P=red))\s*;"####;
const RECORD_RESET: &str = r####"(?m)^(?P<indent>[ \t]*)(?P<load>[A-Za-z_]\w* = M2C_FIELD\((?P<record>[A-Za-z_]\w*), s32 \*, 0\);)\s*(?P<zeroes>M2C_FIELD\((?P=record), s8 \*, 0x18\) = 0;\s*M2C_FIELD\((?P=record), u8 \*, 0x19\) = 0U;\s*M2C_FIELD\((?P=record), s8 \*, 0x1[Cc]\) = 0;\s*M2C_FIELD\((?P=record), s8 \*, 0x1[Dd]\) = 0;\s*M2C_FIELD\((?P=record), s16 \*, 0x14\) = 0;\s*M2C_FIELD\((?P=record), s32 \*, 0x10\) = 0;)\s*(?P<reset>M2C_FIELD\((?P=record), f32 \*, 0x[Cc]\) = 1\.0f;)"####;
const RELOC_STORE: &str = r####"lui \$at, %hi\((?P<slot>[A-Za-z_]\w*)\)\nsw \$v0, %lo\((?P=slot)\)\(\$at\)"####;
const SCALED_FIELD: &str = r####"(?m)^(?P<indent>[ \t]*)(?P<dest>[A-Za-z_]\w*\s*->\s*[A-Za-z_]\w*)\s*=\s*(?P<scale>\(\s*(?P<local>[A-Za-z_]\w*)\s*\*\s*5[uU]?\s*\)\s*<<\s*5)\s*;"####;
const SHADE_CLAMP: &str = r####"(?m)^(?P<indent>[ \t]*)if \((?P<shade>[A-Za-z_]\w*) != 0xFF\) \{(?P<clamp>\s*if \((?P<sum>[A-Za-z_]\w*) >= 0\) \{\s*(?P=shade) \+= 0x10;\s*if \((?P=sum) >= 0x100\) \{\s*(?P=shade) = 0xFF;\s*\}\s*\} else \{\s*(?P=shade) = 0;\s*\})\s*[A-Za-z_]\w* = M2C_FIELD\([A-Za-z_]\w*, void \*\*, 0x10\);\s*(?P=shade) = (?P<mask>(?P=shade) & 0xFF);"####;
const STAGED_CALL: &str = r####"lw \$v0, (?P<field>\d+)\(\$s2\)\naddiu \$a0, \$s1, (?P<arg>\d+)\nlw \$s0, \(\$v0\)\njal (?P<call>[A-Za-z_]\w*)\nmove \$a1, \$zero\naddu \$s0, \$s3, \$s0\nlw \$v1, \d+\(\$s0\)\nsw \$v0, (?P<out>\d+)\(\$s0\)"####;
const TABLE_GUARD: &str = r####"\s*s32\s+(?P<offset>[A-Za-z_]\w*);\s*s32\s+(?P<result>[A-Za-z_]\w*);\s*(?P=offset)\s*=\s*(?P<index>[A-Za-z_]\w*)\s*\*\s*(?:0x[Ee]8|232);\s*(?P=result)\s*=\s*1;\s*if\s*\(M2C_FIELD\(\((?P<base>[A-Za-z_]\w*)\s*\+\s*\(\*\((?P<table>[A-Za-z_]\w*)\s*\+\s*(?P=offset)\)\s*\*\s*2\)\),\s*s16 \*,\s*(?P<field>(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*)\)\s*==\s*0\)\s*\{\s*(?P=result)\s*=\s*1;\s*if\s*\(\((?P<call>[A-Za-z_]\w*)\((?P=base),\s*(?P=index)\)\s*<<\s*0x10\)\s*==\s*0\)\s*\{\s*(?P=result)\s*=\s*\*\((?P=table)\s*\+\s*(?P=offset)\)\s*==\s*0;\s*\}\s*\}\s*return\s+(?P=result);\s*"####;
const TABLE_GUARD_TARGET: &str = r####"lui \$v0, %hi\((?P<table>[A-Za-z_]\w*)\)\naddu \$v0, \$v0, \$s0\nlbu \$v0, %lo\((?P=table)\)\(\$v0\)\nsll \$v0, \$v0, 1\naddu \$v0, \$a0, \$v0\nlh \$v0, (?P<field>(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*)\(\$v0\)\nbnez \$v0, (?P<exit>(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*)\naddiu \$v0, \$zero, 1\njal (?P<call>[A-Za-z_]\w*)\nnop\nsll \$v0, \$v0, 16\nbnez \$v0, (?P=exit)\naddiu \$v0, \$zero, 1\nlui \$v0, %hi\((?P=table)\)\naddu \$v0, \$v0, \$s0\nlbu \$v0, %lo\((?P=table)\)\(\$v0\)\nsltiu \$v0, \$v0, 1"####;
const VOLATILE_TABLE: &str = r####"\b(?P<dst>[A-Za-z_]\w*)\s*=\s*\((?P<type>[A-Za-z_]\w*)\s*\*\)\(\(u32\)\((?P<index>[A-Za-z_]\w*)\s*\*\s*sizeof\((?P=type)\)\)\s*\+\s*\(u32\)(?P<base>[A-Za-z_]\w*)\);"####;

type Out = R<Option<T>>;

/// `_guarded_constant_stores(source, name, rows)`.
pub fn guarded_constant_stores(source: &[char], name: &[char], rows: &[Row]) -> Out {
    let changes = changes_of(rows);
    if !(3..=8).contains(&changes.len()) || changes.iter().any(|(i, _, _)| !is_mark(&rows[*i].0, 'r')) {
        return Ok(None);
    }
    let Some(part) = view(source, name) else { return Ok(None) };
    let hits = fi(GUARDED_STORE, &part.clean, part.opening + 1, part.end);
    if hits.len() != 1 {
        return Ok(None);
    }
    let h = &hits[0];
    if !(int(h.g("low"))? < int(h.g("mid"))? && int(h.g("mid"))? < int(h.g("high"))?) {
        return Ok(None);
    }
    let local = esc(h.g("value"));
    let decls = fi(&format!(r"(?m)^[ \t]*s16[ \t]+{local};[ \t]*\n"), &part.clean, part.opening + 1, h.start());
    if decls.len() != 1 || count(&format!(r"\b{local}\b"), part.body()) != 4 || has_comment(slice(source, h.start(), h.end())) {
        return Ok(None);
    }
    let mut stores = vec![];
    for (_, op, _) in &changes {
        if let Some(s) = fm(&format!(r"sh (\$\w+), ({NUMBER})\(\$\w+\)"), op) {
            if int(s.gi(2))? == int(h.g("offset"))? {
                stores.push(s.gi(1).to_vec());
            }
        }
    }
    if stores.len() != 1 {
        return Ok(None);
    }
    let mut loads: BTreeSet<i128> = BTreeSet::new();
    for (_, op, _) in &changes {
        if let Some(l) = fm(&format!(r"addiu {}, \$zero, ({NUMBER})", esc(&stores[0])), op) {
            loads.insert(int(l.gi(1))?);
        }
    }
    let want: BTreeSet<i128> = [int(h.g("first"))?, int(h.g("second"))?].into_iter().collect();
    if loads != want || loads.len() != 2 {
        return Ok(None);
    }
    let (indent, key, low, mid, high, field, first, second) = (
        st(h.g("indent")), st(h.g("key")), st(h.g("low")), st(h.g("mid")), st(h.g("high")), st(h.g("field")),
        st(h.g("first")), st(h.g("second")),
    );
    let d = &decls[0];
    if has_comment(slice(source, d.start(), d.end())) {
        return Ok(None);
    }
    let body = format!(
        "{indent}if ((s32) {key} >= {low}) {{\n{indent}    if ((s32) {key} < {mid}) {{\n{indent}        {field} = {first};\n\
         {indent}    }} else if ((s32) {key} < {high}) {{\n{indent}        {field} = {second};\n{indent}    }}\n{indent}}}"
    );
    Ok(out_edit(source, vec![(d.start(), d.end(), vec![]), (h.start(), h.end(), t(&body))]))
}

/// `_early_float_load(source, name, header, rows)`.
pub fn early_float_load(source: &[char], name: &[char], header: &[char], rows: &[Row]) -> Out {
    let changes = changes_of(rows);
    if changes.len() != 4 {
        return Ok(None);
    }
    let (read_at, read, gap1) = changes[0];
    let (_, sub, gap2) = changes[1];
    let (_, gap3, late_read) = changes[2];
    let (_, gap4, late_sub) = changes[3];
    if read_at == 0 || [gap1, gap2, gap3, gap4].iter().any(|g| !g.is_empty()) || read != late_read || sub != late_sub {
        return Ok(None);
    }
    let slot = NUMBER;
    let Some(load) = fm(&format!(r"lwc1 (?P<value>\$f\d+), (?P<offset>{slot})\((?P<base>\$\w+)\)"), read) else { return Ok(None) };
    let (value, base) = (esc(load.g("value")), esc(load.g("base")));
    let bind = fm(&format!(r"lw (?P<child>\$\w+), (?P<offset>{slot})\({base}\)"), &rows[read_at - 1].1);
    let store_at = changes[3].0 + 1;
    let Some(bind) = bind else { return Ok(None) };
    if store_at >= rows.len() || fm(&format!(r"sub\.s {value}, {value}, \$f\d+"), sub).is_none() {
        return Ok(None);
    }
    let Some(out) = fm(&format!(r"swc1 {value}, ({slot})\({}\)", esc(bind.g("child"))), &rows[store_at].1) else { return Ok(None) };
    let sh = cat(source, "", header);
    let Some(part) = view(source, name) else { return Ok(None) };
    if bind.g("child") == load.g("base") || contains(&sh, "__repair_parent_float") {
        return Ok(None);
    }
    let pattern = format!(
        r"(?m)^(?P<indent>[ \t]+)(?P<child>{IDENT}) = M2C_FIELD\((?P<parent>{IDENT}), void \*\*, (?P<link>{slot})\);\n\
(?P<stores>(?:(?P=indent)M2C_FIELD\((?:(?P=parent)|(?P=child)), s(?:8|16|32) \*, {slot}\) = (?:{slot}|{IDENT});\n)+)\
(?P=indent)M2C_FIELD\((?P=child), f32 \*, (?P<out>{slot})\) = \(f32\) \((?P<read>M2C_FIELD\((?P=parent), f32 \*, (?P<in>{slot})\)) - \d+(?:\.\d+)?[fF]\);"
    );
    let mut hits = vec![];
    for h in fi(&pattern, &part.clean, part.opening + 1, part.end) {
        if (int(h.g("link"))?, int(h.g("out"))?, int(h.g("in"))?) == (int(bind.g("offset"))?, int(out.gi(1))?, int(load.g("offset"))?) {
            hits.push(h);
        }
    }
    if hits.len() != 1 {
        return Ok(None);
    }
    let h = &hits[0];
    if has_comment(slice(source, h.start(), h.end())) {
        return Ok(None);
    }
    let local = "__repair_parent_float";
    let mut e: Vec<Edit> = vec![(part.opening + 1, part.opening + 1, t(&format!("\n    f32 {local};")))];
    let ss = h.st("stores");
    e.push((ss, ss, t(&format!("{}{local} = {};\n", st(h.g("indent")), st(h.g("read"))))));
    let (a, b) = h.sp("read");
    e.push((a, b, t(local)));
    Ok(out_edit(source, e))
}

/// `_float_scale_carrier(source, name, rows)`.
pub fn float_scale_carrier(source: &[char], name: &[char], rows: &[Row]) -> Out {
    let changes: Vec<(&T, &T)> = changes_of(rows).into_iter().map(|(_, a, b)| (a, b)).collect();
    if !(4..=8).contains(&changes.len()) || rows.iter().any(|r| !is_mark(&r.0, ' ') && !is_mark(&r.0, 'r')) {
        return Ok(None);
    }
    let loads = format!(r"lwc1 (?P<reg>\$f\d+), (?P<address>%lo\((?P<table>{IDENT})\)\(\$\w+\))");
    let mut tables = vec![];
    for (target, current) in &changes {
        if let (Some(m), Some(o)) = (fm(&loads, target), fm(&loads, current)) {
            if m.g("address") == o.g("address") && m.g("reg") != o.g("reg") {
                tables.push(m);
            }
        }
    }
    if tables.len() != 2 || tables[0].groups() != tables[1].groups()
        || !changes.iter().any(|(a, b)| starts(a, "mul.s ") && starts(b, "mul.s "))
    {
        return Ok(None);
    }
    let Some(part) = view(source, name) else { return Ok(None) };
    let table = st(tables[0].g("table"));
    if !found(&format!(r"\bextern f32 {table}\[\];"), clean_before_opening(&part)) {
        return Ok(None);
    }
    let pattern = format!(r"(?m)^(?P<indent>[ \t]+)(?P<acc>{IDENT}) = (?P<load>{table}\[{IDENT}\]) \* (?P<factor>{IDENT});");
    let top = fi(&pattern, &part.clean, part.opening + 1, part.end);
    if top.len() != 2 {
        return Ok(None);
    }
    let (first, second) = (&top[0], &top[1]);
    let (acc, factor, coeff) = (first.g("acc"), first.g("factor"), second.g("acc"));
    let distinct: BTreeSet<&[char]> = [acc, factor, coeff].into_iter().collect();
    if second.g("factor") != coeff || distinct.len() != 3
        || [acc, coeff].iter().any(|l| !found(&format!(r"(?m)^[ \t]*f32 {};", st(l)), part.body()))
    {
        return Ok(None);
    }
    let tail = format!(r"\n(?P<indent>[ \t]+){} = {} \* {};", st(acc), st(coeff), st(factor));
    let r = re(&tail);
    let Some(fc) = r.match_at(&part.clean, second.end()) else { return Ok(None) };
    let fin = hit(&r, &part.clean, fc);
    if found(&format!(r"\b{}\b", st(coeff)), slice(&part.clean, fin.end(), part.end)) {
        return Ok(None);
    }
    let (acc, factor, coeff) = (st(acc), st(factor), st(coeff));
    let e = vec![
        (first.start(), first.end(), t(&format!("{}{acc} = {};\n{}{acc} *= {factor};", st(first.g("indent")), st(first.g("load")), st(first.g("indent"))))),
        (second.start(), fin.end(), t(&format!(
            "{}{acc} = {};\n{}{acc} *= {coeff};\n{}{acc} *= {factor};",
            st(second.g("indent")), st(second.g("load")), st(fin.g("indent")), st(fin.g("indent"))
        ))),
    ];
    Ok(out_edit(source, e))
}

/// `_byte_subtraction_carrier(source, name, rows)`.
pub fn byte_subtraction_carrier(source: &[char], name: &[char], rows: &[Row]) -> Out {
    let changes = changes_of(rows);
    if !(3..=14).contains(&changes.len()) || rows.iter().any(|r| !is_mark(&r.0, ' ') && !is_mark(&r.0, 'r')) {
        return Ok(None);
    }
    let sub = r"subu (\$\w+), (\$\w+), (\$\w+)";
    let moved: Vec<(usize, Hit)> =
        changes.iter().filter_map(|(i, a, b)| fm(sub, a).filter(|_| fm(sub, b).is_some()).map(|w| (*i, w))).collect();
    if moved.len() != 1 {
        return Ok(None);
    }
    let Some(part) = view(source, name) else { return Ok(None) };
    let (pos, want) = (&moved[0].0, &moved[0].1);
    let pos = *pos;
    let bgez = format!("bgez {}, ", st(want.gi(1)));
    if !rows[(pos + 1).min(rows.len())..(pos + 6).min(rows.len())].iter().any(|r| starts(&r.1, &bgez)) {
        return Ok(None);
    }
    let load = format!(r"lbu (\$\w+), ({NUMBER})\((\$\w+)\)");
    let mut loads: BTreeMap<T, (i128, T)> = BTreeMap::new();
    for r in &rows[pos.saturating_sub(12)..pos] {
        if let Some(h) = fm(&load, &r.1) {
            loads.insert(h.gi(1).to_vec(), (int(h.gi(2))?, h.gi(3).to_vec()));
        }
    }
    let (w2, w3) = (want.gi(2).to_vec(), want.gi(3).to_vec());
    if !loads.contains_key(&w2) || !loads.contains_key(&w3) || loads[&w2].1 == loads[&w3].1 {
        return Ok(None);
    }
    let byte_read = |base: &str, offset: &str| format!(r"\*\(\(u8 \*\) \(\(\(char \*\) {base}\) \+ {offset}\)\)");
    let right = byte_read(&format!("(?P<right_base>{IDENT})"), &format!("(?P<right_offset>{NUMBER})"));
    let left = byte_read(&format!("(?P<left_base>{IDENT})"), &format!("(?P<left_offset>{NUMBER})"));
    let pattern = format!(
        r"(?m)^(?P<indent>[ \t]+)(?P<result>{IDENT}) = (?P<right>{right});\n\
(?P=indent)(?P<pointer>{IDENT}) = \(void \*\) \((?P<left>{left})\);\s*\
(?P=result) = \(u32\) (?P=pointer) - (?P=result);"
    );
    let mut hits = vec![];
    for h in fi(&pattern, &part.clean, part.opening + 1, part.end) {
        if int(h.g("left_offset"))? == loads[&w2].0 && int(h.g("right_offset"))? == loads[&w3].0 {
            hits.push(h);
        }
    }
    if hits.len() != 1 {
        return Ok(None);
    }
    let h = &hits[0];
    let (result, pointer) = (h.g("result"), h.g("pointer"));
    let distinct: BTreeSet<&[char]> = [result, pointer, h.g("left_base"), h.g("right_base")].into_iter().collect();
    if distinct.len() != 4
        || !found(&format!(r"(?m)^[ \t]*(?:short|s16|s32) {};", st(result)), part.body())
        || !found(&format!(r"(?m)^[ \t]*void \*{};", st(pointer)), part.body())
        || found(&format!(r"\b{}\b", st(pointer)), slice(&part.clean, h.end(), part.end))
        || has_comment(slice(source, h.start(), h.end()))
    {
        return Ok(None);
    }
    let indent = st(h.g("indent"));
    let new = format!("{indent}{} = {};\n{indent}{} -= {};", st(result), st(h.g("left")), st(result), st(h.g("right")));
    Ok(out_edit(source, vec![(h.start(), h.end(), t(&new))]))
}

/// `_inline_interpolated_product(source, name, rows)`.
pub fn inline_interpolated_product(source: &[char], name: &[char], rows: &[Row]) -> Out {
    let add = r"add\.s (\$f\d+), (\$f\d+), (\$f\d+)";
    let mul = r"mul\.s (\$f\d+), (\$f\d+), (\$f\d+)";
    let mut witnesses = 0;
    for index in 0..rows.len().saturating_sub(1) {
        let (a_mark, a_target, a_current) = (&rows[index].0, &rows[index].1, &rows[index].2);
        if !is_mark(a_mark, 'r') {
            continue;
        }
        let mut following = index + 1;
        let (marker, branch, current) = (&rows[following].0, &rows[following].1, &rows[following].2);
        if is_mark(marker, ' ') && branch == current && (starts(branch, "beq ") || starts(branch, "bne ")) {
            following += 1;
        }
        if following >= rows.len() {
            continue;
        }
        let (m_mark, m_target, m_current) = (&rows[following].0, &rows[following].1, &rows[following].2);
        if !is_mark(m_mark, 'r') {
            continue;
        }
        let (a, b, c, d) = (fm(add, a_target), fm(add, a_current), fm(mul, m_target), fm(mul, m_current));
        if let (Some(a), Some(b), Some(c), Some(d)) = (a, b, c, d) {
            let (ag, bg, cg, dg) = (a.groups(), b.groups(), c.groups(), d.groups());
            if ag[1..] == bg[1..] && a.gi(1) != b.gi(1) && cg[..2] == dg[..2] && c.gi(3) == a.gi(1) && d.gi(3) == b.gi(1) {
                witnesses += 1;
            }
        }
    }
    if witnesses != 1 || rows.iter().any(|r| !is_mark(&r.0, ' ') && !is_mark(&r.0, 'r')) {
        return Ok(None);
    }
    let Some(part) = view(source, name) else { return Ok(None) };
    let table = format!(r"(?P<table>{IDENT})\[(?P<index>{IDENT})\]");
    let interpolation = format!(
        r"\(\s*\(\s*1\.0[fF]\s*-\s*(?P<mix>{IDENT})\s*\)\s*\*\s*{table}\s*\+\s*(?P=mix)\s*\*\s*(?P=table)\[(?P=index)\s*\+\s*1\]\s*\)"
    );
    let pattern = format!(
        r"(?m)^(?P<indent>[ \t]+)(?P<temp>{IDENT})\s*=\s*(?P<blend>{interpolation});\n(?P=indent)(?P<dst>{IDENT})\s*=\s*(?P<gain>{IDENT})\s*\*\s*(?P=temp);"
    );
    let matches = fi(&pattern, &part.clean, part.opening + 1, part.end);
    if matches.len() != 1 {
        return Ok(None);
    }
    let h = &matches[0];
    let names: BTreeSet<&[char]> = [h.g("temp"), h.g("dst"), h.g("gain"), h.g("mix")].into_iter().collect();
    let mut floats: BTreeSet<T> = BTreeSet::new();
    for d in fa(&format!(r"\bf32\s+({IDENT}(?:\s*,\s*{IDENT})*)\s*;"), part.body()) {
        for var in d.gi(1).split(|&c| c == ',') {
            floats.insert(strip(var).to_vec());
        }
    }
    let temp = st(h.g("temp"));
    if names.len() != 4 || !names.iter().all(|n| floats.contains(*n)) || has_comment(slice(source, h.start(), h.end()))
        || !matches!(rstrip(slice(&part.clean, 0, h.start())).last(), Some(';' | '{' | '}'))
        || found(&format!(r"(?&)\s*{temp}\b|\bgoto\b|\bvolatile\s+f32"), part.body())
    {
        return Ok(None);
    }
    // A later read must follow a fresh assignment whose block has not ended.
    let tail = slice(&part.clean, h.end(), part.end);
    let mut active = false;
    let mut scopes: Vec<bool> = vec![];
    for tok in fa(&format!(r"[{{}}]|\b{temp}\b"), tail) {
        let w = tok.whole();
        if w[0] == '{' {
            scopes.push(active);
        } else if w[0] == '}' {
            active = scopes.pop().unwrap_or(false);
        } else if mt(r"\s*=(?!=)", slice_from(tail, tok.end())).is_some() {
            active = matches!(rstrip(slice(tail, 0, tok.start())).last(), Some(';' | '{' | '}'));
        } else if !active {
            return Ok(None);
        }
    }
    let new = format!("{}{} = {}*{};", st(h.g("indent")), st(h.g("dst")), st(h.g("gain")), st(h.g("blend")));
    Ok(out_edit(source, vec![(h.start(), h.end(), t(&new))]))
}

/// `_collapse_identical_assignments(source, name, header, rows)`: `[(family, text)]`.
pub fn collapse_identical_assignments(source: &[char], name: &[char], header: &[char], rows: &[Row]) -> R<Vec<(T, T)>> {
    if !rows.iter().any(|(_, target, actual)| target.is_empty() && fm(r"move \$\w+, \$zero", actual).is_some()) {
        return Ok(vec![]);
    }
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let shape = format!(
        r"(?m)^(?P<indent>[ \t]+)if\s*\((?P<test>{IDENT}(?:\s*\|\|\s*{IDENT})?)\)\s*\{{\s*\
(?P<wrapped>do\s*\{{\s*)?(?P<dst>{IDENT})\s*=\s*(?P<value>{NUMBER});\
(?(wrapped)\s*\}}\s*while\s*\(0\);)\s*\}}\s*else\s*\{{\s*\
(?P=dst)\s*=\s*(?P=value);\s*\}}"
    );
    let locals: BTreeSet<T> =
        fa(&format!(r"(?m)^[ \t]*(?:register\s+)?(?:f32|[su](?:8|16|32))\s+({IDENT})\s*;"), part.body()).iter().map(|h| h.gi(1).to_vec()).collect();
    let macros: BTreeSet<T> = fa(&format!(r"(?m)^\s*#\s*define\s+({IDENT})\b"), &cat(&part.clean, "\n", header)).iter().map(|h| h.gi(1).to_vec()).collect();
    let mut edits: Vec<Edit> = vec![];
    for h in fi(&shape, &part.clean, part.opening + 1, part.end) {
        let mut names: BTreeSet<T> = idents(h.g("test")).into_iter().collect();
        names.insert(h.g("dst").to_vec());
        if names.is_subset(&locals)
            && names.is_disjoint(&macros)
            && !names.iter().any(|n| found(&format!(r"\bvolatile\b[^;\n]*\b{}\b\s*(?:[;=,])", st(n)), part.body()))
            && matches!(rstrip(slice(&part.clean, 0, h.start())).last(), Some('{' | '}' | ';'))
            && !has_comment(slice(source, h.start(), h.end()))
        {
            edits.push((h.start(), h.end(), t(&format!("{}{} = {};", st(h.g("indent")), st(h.g("dst")), st(h.g("value"))))));
        }
    }
    if !(1..=3).contains(&edits.len()) {
        return Ok(vec![]);
    }
    let mut groups: Vec<Vec<Edit>> = vec![edits.clone()];
    if edits.len() > 1 {
        groups.extend(edits.iter().map(|e| vec![e.clone()]));
    }
    Ok(groups.iter().map(|g| (t("measured_identical_branch_assignments"), edit(source, g))).collect())
}

/// `_byte_guard_return(source, name, header, rows)`.
pub fn byte_guard_return(source: &[char], name: &[char], header: &[char], rows: &[Row]) -> Out {
    let changed: Vec<usize> = (0..rows.len()).filter(|&i| !is_mark(&rows[i].0, ' ')).collect();
    if changed.len() != 2 || changed.iter().any(|&i| !is_mark(&rows[i].0, 'r')) {
        return Ok(None);
    }
    let (i, j) = (changed[0], changed[1]);
    let (new_load, load, new_branch, branch) = (&rows[i].1, &rows[i].2, &rows[j].1, &rows[j].2);
    if j != i + 1 {
        return Ok(None);
    }
    let field = fm(&format!(r"lbu \$v0, ({NUMBER}\(\$\w+\))"), load);
    let exit_target = fm(&format!(r"bnez \$v0, ({NUMBER})"), branch);
    let (Some(field), Some(exit_target)) = (field, exit_target) else { return Ok(None) };
    let Some(new_reg) = fm(&format!(r"lbu (\$(?!v0\b)\w+), {}", esc(field.gi(1))), new_load) else { return Ok(None) };
    if !eq(new_branch, &format!("bnez {}, {}", st(new_reg.gi(1)), st(exit_target.gi(1)))) {
        return Ok(None);
    }
    let Some(part) = view(source, name) else { return Ok(None) };
    if !found(&format!(r"\b(?:s32|int)\s+{}\s*\([^{{}};]*\)\s*$", esc(name)), clean_before_opening(&part)) {
        return Ok(None);
    }
    let Some(h) = se_in(BYTE_GUARD_RETURN, &part.clean, part.opening + 1, part.end) else { return Ok(None) };
    let fg = field.gi(1);
    let before = &fg[..fg.iter().position(|&c| c == '(').unwrap_or(fg.len())];
    if int(h.g("offset"))? != int(before)? {
        return Ok(None);
    }
    let label = h.g("label");
    let upto = h.start().saturating_sub(part.opening + 1);
    if !found(&format!(r"(?<![\w:]){}\s*:\s*return\s+0\s*;", esc(label)), slice(part.body(), 0, upto)) {
        return Ok(None);
    }
    let local = "__repair_guard_result";
    if contains(source, local) || contains(header, local) || has_comment(slice(source, h.start(), h.end())) {
        return Ok(None);
    }
    let new = format!(
        "{{ int {local} = {}; if ({local} == 0) {local} = {}; else goto {}; return {local}; }}",
        st(h.g("load")), st(h.g("comparison")), st(label)
    );
    Ok(out_edit(source, vec![(h.start(), h.end(), t(&new))]))
}

/// `_in_place_float_ranges(source, name, header, rows)`.
pub fn in_place_float_ranges(source: &[char], name: &[char], header: &[char], rows: &[Row]) -> Out {
    let changed: Vec<(&T, &T)> = changes_of(rows).into_iter().map(|(_, a, b)| (a, b)).collect();
    if changed.len() != 3 || rows.iter().any(|r| !is_mark(&r.0, ' ') && !is_mark(&r.0, 'r')) {
        return Ok(None);
    }
    let target: Vec<&T> = changed.iter().map(|c| c.0).collect();
    let current: Vec<&T> = changed.iter().map(|c| c.1).collect();
    let sub = fm(r"sub\.s (\$f\d+), \1, (\$f\d+)", target[0]);
    let old = fm(r"sub\.s (\$f\d+), (\$f\d+), (\$f\d+)", current[0]);
    let (Some(sub), Some(old)) = (sub, old) else { return Ok(None) };
    if sub.groups() != old.groups()[1..].to_vec() || old.gi(1) == sub.gi(1) {
        return Ok(None);
    }
    let Some(comparison) = fm(&format!(r"c\.lt\.s (\$f\d+), {}", esc(sub.gi(1))), target[1]) else { return Ok(None) };
    let Some(store) = fm(&format!(r"swc1 {}, (?P<out>%lo\((?P<symbol>{IDENT})\)\(\$\w+\))", esc(sub.gi(1))), target[2]) else { return Ok(None) };
    if !eq(current[1], &format!("c.lt.s {}, {}", st(comparison.gi(1)), st(old.gi(1))))
        || !eq(current[2], &format!("swc1 {}, {}", st(old.gi(1)), st(store.g("out"))))
    {
        return Ok(None);
    }
    let Some(part) = plain_repair_view(source, name, header) else { return Ok(None) };
    let Some(h) = se_in(FLOAT_RANGES, &part.clean, part.opening + 1, part.end) else { return Ok(None) };
    let names: Vec<&[char]> = ["x", "y", "xmax", "ymax", "xmin", "ymin", "out"].iter().map(|k| h.g(k)).collect();
    let set: BTreeSet<&[char]> = names.iter().copied().collect();
    if set.len() != names.len() || h.g("out") != store.g("symbol") || has_comment(slice(source, h.start(), h.end())) {
        return Ok(None);
    }
    let prefix = slice(&part.clean, part.opening + 1, h.start());
    let suffix = slice(&part.clean, h.end(), part.end);
    for local in &names[..6] {
        let l = st(local);
        if !found(&format!(r"\bf32\s+{l}\s*;"), prefix) || found(&format!(r"(?&)\s*{l}\b"), prefix) || found(&format!(r"\b{l}\b"), suffix) {
            return Ok(None);
        }
    }
    let (xmax, ymax, xmin, ymin, out) = (st(names[2]), st(names[3]), st(names[4]), st(names[5]), st(names[6]));
    let new = format!("{xmax} -= {xmin};\n  {ymax} -= {ymin};\n  if ({ymax} < {xmax}) {{ {out} = {xmax}; }} else {{ {out} = {ymax}; }}");
    Ok(out_edit(source, vec![(h.start(), h.end(), t(&new))]))
}

/// `_float_sum_destination(source, name, header, rows)`.
pub fn float_sum_destination(source: &[char], name: &[char], header: &[char], rows: &[Row]) -> Out {
    let changes: Vec<(&T, &T)> = changes_of(rows).into_iter().map(|(_, a, b)| (a, b)).collect();
    if changes.len() != 5 || rows.iter().any(|r| !is_mark(&r.0, ' ') && !is_mark(&r.0, 'r')) {
        return Ok(None);
    }
    let mut squares: Vec<(T, T)> = vec![];
    for (target, current) in &changes[..3] {
        let new = fm(r"mul\.s (\$f\d+), (\$f\d+), \2", target);
        let old = fm(r"mul\.s (\$f\d+), (\$f\d+), \2", current);
        let (Some(new), Some(old)) = (new, old) else { return Ok(None) };
        if new.gi(2) != old.gi(2) || new.gi(1) == old.gi(1) {
            return Ok(None);
        }
        squares.push((new.gi(1).to_vec(), old.gi(1).to_vec()));
    }
    let ((first, of), (second, os), (third, ot)) = (&squares[0], &squares[1], &squares[2]);
    let (f, s2, th) = (st(first), st(second), st(third));
    let distinct: BTreeSet<&T> = [first, second, third].into_iter().collect();
    if distinct.len() != 3 || of != third || os != first || ot != second || f != "$f12"
        || !(eq(changes[3].0, &format!("add.s {f}, {f}, {s2}")) && eq(changes[3].1, &format!("add.s {f}, {f}, {th}"))
            && eq(changes[4].0, &format!("add.s {f}, {f}, {th}")) && eq(changes[4].1, &format!("add.s {f}, {f}, {s2}")))
    {
        return Ok(None);
    }
    let Some(part) = plain_repair_view(source, name, header) else { return Ok(None) };
    let matches = fi(FLOAT_SUM_UPDATE, &part.clean, part.opening + 1, part.end);
    if matches.len() != 1 {
        return Ok(None);
    }
    let h = &matches[0];
    let (total, square) = (h.g("sum"), h.g("square"));
    if total == square || has_comment(slice(source, h.start(), h.end())) {
        return Ok(None);
    }
    let mut locals: BTreeSet<T> = BTreeSet::new();
    for d in fa(&format!(r"\bf32\s+{IDENT}(?:\s*,\s*{IDENT})*\s*;"), part.body()) {
        for l in idents(d.whole()).into_iter().skip(1) {
            locals.insert(l);
        }
    }
    let sq = st(square);
    if !locals.contains(total) || !locals.contains(square) || count(&format!(r"\b{sq}\b"), part.body()) != 3 {
        return Ok(None);
    }
    let prefix = slice(&part.clean, part.opening + 1, h.start());
    if !found(&format!(r"\b{sq}\s*=\s*({IDENT})\s*\*\s*\1\s*;"), prefix) {
        return Ok(None);
    }
    let tot = st(total);
    Ok(out_edit(source, vec![(h.start(), h.end(), t(&format!("{{ {sq} = {tot} + {sq}; {tot} = {sq}; }}")))]))
}

fn swap_v(op: &[char]) -> T {
    sub_fn(r"\$v[01]\b", op, |text, m| {
        let d = text[m[1].unwrap() - 1];
        t(if d == '0' { "$v1" } else { "$v0" })
    })
}

/// `_packed_color_channels(source, name, header, rows)`.
pub fn packed_color_channels(source: &[char], name: &[char], header: &[char], rows: &[Row]) -> Out {
    let changes = changes_of(rows);
    if changes.len() != 9 || changes.iter().any(|(i, _, _)| !is_mark(&rows[*i].0, 'r')) {
        return Ok(None);
    }
    let base = changes[0].0;
    let want = [0usize, 1, 2, 3, 4, 5, 7, 8, 9];
    if changes.iter().zip(want).any(|((i, _, _), w)| i - base != w) {
        return Ok(None);
    }
    let target = norm_owned(changes.iter().map(|c| c.1.clone()).collect())?;
    let current = norm_owned(changes.iter().map(|c| c.2.clone()).collect())?;
    let expected = [
        "srl $v0, $a0, 1", "sll $v0, $v0, 16", "addiu $v1, $zero, 255", "subu $v1, $v1, $a0", "ori $v1, $v1, 64",
        "or $a0, $v0, $a1", "srl $v0, $v0, 1", "or $a0, $a0, $v1", "srl $v1, $v1, 1",
    ];
    let swapped: Vec<T> = expected.iter().map(|op| swap_v(&t(op))).collect();
    if !lines_eq(&target, &expected) || current != swapped {
        return Ok(None);
    }
    let Some(part) = plain_repair_view(source, name, header) else { return Ok(None) };
    let matches = fi(PACKED_CHANNELS, &part.clean, part.opening + 1, part.end);
    if matches.len() != 1 {
        return Ok(None);
    }
    let h = &matches[0];
    let (red, blue, alpha, value) = (h.g("red"), h.g("blue"), h.g("alpha"), h.g("value"));
    let prefix = slice(&part.clean, part.opening + 1, h.start());
    let mut locals: BTreeSet<T> = BTreeSet::new();
    for d in fa(&format!(r"\bu32\s+({IDENT}(?:\s*,\s*{IDENT})*)\s*(?:;|=)"), prefix) {
        locals.extend(idents(d.gi(1)));
    }
    let four: BTreeSet<&[char]> = [red, blue, alpha, value].into_iter().collect();
    if four.len() != 4 || !four.iter().all(|n| locals.contains(*n)) || has_comment(slice(source, h.start(), h.end())) {
        return Ok(None);
    }
    let start = h.en("indent");
    let end = part.clean[start..h.end()].iter().position(|&c| c == ';').map(|p| p + start + 1).ok_or(Ni)?;
    let e = vec![
        (start, end, t(&format!("do {{ {} }} while (0);", st(&source[start..end])))),
        (h.st("order"), h.en("order"), t(&format!("{} | {}", st(red), st(alpha)))),
        (h.st("last"), h.en("last"), blue.to_vec()),
    ];
    Ok(out_edit(source, e))
}

/// `_scaled_field_store(source, name, header, rows)`.
pub fn scaled_field_store(source: &[char], name: &[char], header: &[char], rows: &[Row]) -> Out {
    let mut matches = vec![];
    for i in 2..rows.len().saturating_sub(2) {
        let window = &rows[i - 2..i + 3];
        let marks = [' ', ' ', 'r', ' ', 'r'];
        if window.iter().zip(marks).any(|(r, m)| !is_mark(&r.0, m)) {
            continue;
        }
        let target = norm_owned(window.iter().map(|r| r.1.clone()).collect())?;
        let current = norm_owned(window.iter().map(|r| r.2.clone()).collect())?;
        if !lines_eq(&target[..3], &["sll $v0, $a0, 2", "addu $v0, $v0, $a0", "sll $a0, $v0, 5"]) {
            continue;
        }
        if let Some(store) = fm(&format!(r"sw \$a0, ({NUMBER}\(\$s[0-7]\))"), &target[4]) {
            if eq(&current[2], "sll $v0, $v0, 5") && eq(&current[4], &format!("sw $v0, {}", st(store.gi(1))))
                && (starts(&target[3], "beqz ") || starts(&target[3], "bnez "))
            {
                matches.push(i);
            }
        }
    }
    if matches.len() != 1 {
        return Ok(None);
    }
    let Some(part) = view(source, name) else { return Ok(None) };
    let hits = fi(SCALED_FIELD, &part.clean, part.opening + 1, part.end);
    if hits.len() != 1 {
        return Ok(None);
    }
    let h = &hits[0];
    let local = h.g("local");
    let l = st(local);
    let unqualified = sub_fn(&format!(r"(?:->|\.)\s*{l}\b"), part.body(), |_, _| vec![]);
    let mut toks: BTreeSet<T> = idents(h.g("dest")).into_iter().collect();
    toks.insert(local.to_vec());
    let tokens = toks.iter().map(|x| st(x)).collect::<Vec<_>>().join("|");
    let mut decl_ok = false;
    for decl in locals_for(&part) {
        if eq(decl.type_(&part), "u32") && decl.name(&part) == local {
            decl_ok = true;
        }
    }
    let ctx = cat(header, "\n", &part.clean);
    if re_m(&format!(r"^\s*#\s*define\s+(?:{tokens})\b")).search(&ctx, 0).is_some()
        || count(&format!(r"\b{l}\b"), &unqualified) != 3
        || !decl_ok
        || !found(&format!(r"\b{l}\s*=\s*[^;]+;"), slice(&part.clean, part.opening + 1, h.start()))
        || has_comment(slice(source, h.start(), h.end()))
    {
        return Ok(None);
    }
    let new = format!("{}{{ {l} = {}; {} = {l}; }}", st(h.g("indent")), st(h.g("scale")), st(h.g("dest")));
    Ok(out_edit(source, vec![(h.start(), h.end(), t(&new))]))
}

fn row_is(r: &Row, m: &str, l: &str, rr: &str) -> bool {
    eq(&r.0, m) && eq(&r.1, l) && eq(&r.2, rr)
}

/// `_link_pointer_reload(source, name, rows)`.
pub fn link_pointer_reload(source: &[char], name: &[char], rows: &[Row]) -> Out {
    let changed: Vec<usize> = (0..rows.len()).filter(|&i| !is_mark(&rows[i].0, ' ')).collect();
    if changed.len() != 2 {
        return Ok(None);
    }
    let (first, last) = (changed[0], changed[1]);
    let (earlier, later) = (&rows[first], &rows[last]);
    if first < 3 || last != first + 2 || !row_is(earlier, "o", "", "sw $a1, 4($v1)") {
        return Ok(None);
    }
    if !(eq(&later.0, "o") && later.1 == earlier.2 && later.2.is_empty())
        || !row_is(&rows[first + 1], " ", "lw $v0, ($a1)", "lw $v0, ($a1)")
        || !row_is(&rows[first - 1], " ", "sw $v1, 4($v0)", "sw $v1, 4($v0)")
    {
        return Ok(None);
    }
    let Some(part) = view(source, name) else { return Ok(None) };
    let hits = fi(LINK_FIELDS, &part.clean, part.opening + 1, part.end);
    if hits.len() != 1 {
        return Ok(None);
    }
    let h = &hits[0];
    let (old, anchor, node) = (h.g("old"), h.g("anchor"), h.g("node"));
    let set: BTreeSet<&[char]> = [old, anchor, node].into_iter().collect();
    let o = st(old);
    if set.len() != 3 || count(&format!(r"\b{o}\b"), part.body()) != 4 || !found(&format!(r"\bvoid\s*\*\s*{o}\s*;"), part.body())
        || has_comment(slice(source, h.start(), h.end()))
    {
        return Ok(None);
    }
    let start = h.st("before");
    let (a, b) = h.sp("reload");
    Ok(out_edit(source, vec![(start, start, t(&format!("{o} = {};\n{}", st(h.g("load")), st(h.g("indent"))))), (a, b, old.to_vec())]))
}

/// `_stage_record_float_reset(source, name, rows)`.
pub fn stage_record_float_reset(source: &[char], name: &[char], rows: &[Row]) -> Out {
    let changed: Vec<usize> = (0..rows.len()).filter(|&i| !is_mark(&rows[i].0, ' ')).collect();
    if changed.len() != 2 {
        return Ok(None);
    }
    let (first, last) = (changed[0], changed[1]);
    let load = "lw $a0, ($s0)";
    if last != first + 3 || !row_is(&rows[first], "o", "", load) || !row_is(&rows[last], "o", load, "") {
        return Ok(None);
    }
    let lines: Vec<T> = rows[(first + 1).min(rows.len())..(last + 7).min(rows.len())].iter().map(|r| r.1.clone()).collect();
    let target = norm_owned(lines)?;
    if !lines_eq(&target, &[
        "lui $at, 16256", "mtc1 $at, $f0", load, "sb $zero, 24($s0)", "sb $zero, 25($s0)", "sb $zero, 28($s0)",
        "sb $zero, 29($s0)", "sh $zero, 20($s0)", "sw $zero, 16($s0)",
    ]) {
        return Ok(None);
    }
    let Some(part) = view(source, name) else { return Ok(None) };
    let hits = fi(RECORD_RESET, &part.clean, part.opening + 1, part.end);
    if hits.len() != 1 {
        return Ok(None);
    }
    let h = &hits[0];
    if has_comment(slice(source, h.start(), h.end())) {
        return Ok(None);
    }
    let indent = st(h.g("indent"));
    let new = format!("{indent}{}\n{indent}{}\n{indent}{}", st(h.g("reset")), st(h.g("load")), st(h.g("zeroes")));
    Ok(out_edit(source, vec![(h.start(), h.end(), t(&new))]))
}

/// `_volatile_table_base(source, name, header, rows)`.
pub fn volatile_table_base(source: &[char], name: &[char], header: &[char], rows: &[Row]) -> Out {
    let changed: Vec<usize> = (0..rows.len()).filter(|&i| !is_mark(&rows[i].0, ' ')).collect();
    if changed.len() != 2 {
        return Ok(None);
    }
    let (first, last) = (changed[0], changed[1]);
    let shift = "sll $v1, $v0, 1";
    if last != first + 3 || !row_is(&rows[first], "o", "", shift) || !row_is(&rows[last], "o", shift, "") {
        return Ok(None);
    }
    let lines: Vec<T> = rows[(first + 1).min(rows.len())..(last + 4).min(rows.len())].iter().map(|r| r.1.clone()).collect();
    let target = norm_owned(lines)?;
    if target.len() != 6 {
        return Ok(None);
    }
    let Some(hi) = fm(&format!(r"lui \$a0, %hi\(({IDENT})\)"), &target[0]) else { return Ok(None) };
    let lw = format!("lw $a0, %lo({})($a0)", st(hi.gi(1)));
    if !lines_eq(&target[1..], &[&lw, shift, "addu $v1, $v1, $v0", "sll $v1, $v1, 2", "addu $v1, $v1, $a0"]) {
        return Ok(None);
    }
    let Some(part) = view(source, name) else { return Ok(None) };
    let hits = fi(VOLATILE_TABLE, &part.clean, part.opening + 1, part.end);
    if hits.len() != 1 {
        return Ok(None);
    }
    let h = &hits[0];
    let (dst, record, index, base) = (st(h.g("dst")), st(h.g("type")), st(h.g("index")), st(h.g("base")));
    let (staged_base, offset) = ("__repair_table_base", "__repair_table_offset");
    let context = cat(header, "\n", clean_before_opening(&part));
    let upto = h.start().saturating_sub(part.opening + 1);
    if !eq(h.g("base"), &st(hi.gi(1)))
        || !found(&format!(r"\bextern\s+{record}\s*\*\s*volatile\s+{base}\s*;"), &context)
        || !found(&format!(r"\bu32\s+{index}\b"), slice(part.body(), 0, upto))
        || [staged_base, offset].iter().any(|l| contains(source, l) || contains(header, l))
        || has_comment(slice(source, h.start(), h.end()))
    {
        return Ok(None);
    }
    let new = format!(
        "{{ {record} *{staged_base} = {base}; u32 {offset} = {index} * sizeof({record}); {dst} = ({record} *)({offset} + (u32){staged_base}); }}"
    );
    Ok(out_edit(source, vec![(h.start(), h.end(), t(&new))]))
}

/// `_nonnull_call_result(source, name, header, rows)`.
pub fn nonnull_call_result(source: &[char], name: &[char], header: &[char], rows: &[Row]) -> Out {
    let changes: Vec<usize> = (0..rows.len()).filter(|&i| !is_mark(&rows[i].0, ' ')).collect();
    if changes.len() != 4 {
        return Ok(None);
    }
    let first = changes[0];
    if changes != (first..first + 4).collect::<Vec<_>>() || first < 2 {
        return Ok(None);
    }
    let (mv, branch, store, delayed) = (&rows[first], &rows[first + 1], &rows[first + 2], &rows[first + 3]);
    if !row_is(mv, "o", "", "move $a1, $v0") || !(eq(&delayed.0, "o") && delayed.1 == mv.2 && delayed.2.is_empty()) {
        return Ok(None);
    }
    let guard = fm(&format!(r"beqz \$v0, ({NUMBER})"), &branch.1);
    let field = fm(&format!(r"sw \$v0, ({NUMBER})\(\$s\d+\)"), &store.1);
    let (Some(guard), Some(field)) = (guard, field) else { return Ok(None) };
    if !(eq(&branch.0, "r") && eq(&branch.2, &format!("beqz $a1, {}", st(guard.gi(1))))) {
        return Ok(None);
    }
    if !(eq(&store.0, "r") && store.2 == replace_all(&store.1, "$v0", "$a1")) {
        return Ok(None);
    }
    let call = fm(&format!(r"jal ({IDENT})"), &rows[first - 2].1);
    let part = view(source, name);
    let local = "__repair_nonnull_result";
    let (Some(part), Some(call)) = (part, call) else { return Ok(None) };
    if contains(source, local) || contains(header, local) {
        return Ok(None);
    }
    let mut hits = vec![];
    for h in fi(NONNULL_RESULT, &part.clean, part.opening + 1, part.end) {
        if h.g("callee") == call.gi(1) && int(h.g("slot"))? == int(field.gi(1))? {
            hits.push(h);
        }
    }
    if hits.len() != 1 {
        return Ok(None);
    }
    let h = &hits[0];
    let Some(end) = close(&part.clean, h.end() - 1, '{', '}').filter(|&e| e != 0) else { return Ok(None) };
    let result = st(h.g("result"));
    let body = slice(source, h.end(), end - 1).to_vec();
    let pointer_field = format!(r"(\bM2C_FIELD\(\s*){result}\b");
    if count(&pointer_field, &body) != 3 || count(&format!(r"\b{result}\b"), &body) != 3
        || found(r"/[*/]|\b(?:goto|case|default)\b", slice(source, h.start(), end))
    {
        return Ok(None);
    }
    let mut fixed = t(&format!("\n{}    void *{local} = {result};", st(h.g("indent"))));
    let rep = t(local);
    fixed.extend(sub_fn(&pointer_field, &body, |text, m| {
        let mut o = text[m[2].unwrap()..m[3].unwrap()].to_vec();
        o.extend_from_slice(&rep);
        o
    }));
    Ok(out_edit(source, vec![(h.end(), end - 1, fixed)]))
}

/// `_initial_record_pointer(source, name, header, rows)`.
pub fn initial_record_pointer(source: &[char], name: &[char], header: &[char], rows: &[Row]) -> Out {
    if rows.len() < 7 || rows[..7].iter().zip([' ', 'r', ' ', 'r', ' ', 'r', 'r']).any(|(r, m)| !is_mark(&r.0, m)) {
        return Ok(None);
    }
    let target = norm_owned(rows[..7].iter().map(|r| r.1.clone()).collect())?;
    let current = norm_owned(rows[..7].iter().map(|r| r.2.clone()).collect())?;
    let load = fm(&format!(r"lw \$v0, ({NUMBER})\(\$a3\)"), &target[1]);
    let byte = fm(&format!(r"lbu \$v1, ({NUMBER})\(\$v0\)"), &target[5]);
    let word = fm(&format!(r"lw \$a0, ({NUMBER})\(\$v0\)"), &target[6]);
    let (Some(load), Some(byte), Some(word)) = (load, byte, word) else { return Ok(None) };
    if !starts(&target[3], "beqz $v0, ") {
        return Ok(None);
    }
    let mut expected = target.clone();
    for i in [1usize, 3, 5, 6] {
        expected[i] = replace_all(&target[i], "$v0", "$a1");
    }
    if expected != current {
        return Ok(None);
    }
    let part = view(source, name);
    let local = "__repair_initial_record";
    let Some(part) = part else { return Ok(None) };
    if contains(source, local) || contains(header, local) {
        return Ok(None);
    }
    let hits = fi(INITIAL_RECORD, &part.clean, part.opening + 1, part.end);
    if hits.len() != 1 {
        return Ok(None);
    }
    let h = &hits[0];
    for (key, m) in [("slot", &load), ("byte", &byte), ("word", &word)] {
        if int(h.g(key))? != int(m.gi(1))? {
            return Ok(None);
        }
    }
    let pointer = st(h.g("pointer"));
    let prefix = slice(&part.clean, part.opening + 1, h.start());
    let mut tail = slice(&part.clean, h.end(), part.end).to_vec();
    let refs = format!(r"\b{pointer}\b");
    if count(&refs, prefix) != 1 || !found(&format!(r"(?m)^[ \t]*void\s*\*\s*{pointer}\s*;"), prefix)
        || found(r"\bgoto\b", part.body()) || has_comment(slice(source, h.start(), h.end()))
    {
        return Ok(None);
    }
    // Every later use must be in the store immediately following its own reload.
    let reload_and_store = format!(
        r"(?m)^[ \t]*{pointer} = M2C_FIELD\({IDENT}, void \*\*, {NUMBER}\);\s*(?:{IDENT} = [^;{{}}]+;\s*)*M2C_FIELD\({pointer}, u32 \*, {NUMBER}\) = [^;{{}}]+;"
    );
    let found_all: Vec<(usize, usize, T)> = fa(&reload_and_store, &tail).iter().map(|r| (r.start(), r.end(), r.whole().to_vec())).collect();
    for (s0, e0, whole) in found_all.into_iter().rev() {
        if !matches!(rstrip(slice(&tail, 0, s0)).last(), Some('{' | '}' | ';')) {
            return Ok(None);
        }
        let statement: T = match whole.iter().position(|&c| c == ';') {
            Some(p) => whole[p + 1..].to_vec(),
            None => vec![],
        };
        let field_reads = count(&format!(r"\bM2C_FIELD\(\s*{pointer}\s*,"), &statement);
        if field_reads != count(&refs, &statement) {
            return Ok(None);
        }
        if found(r"\b(?:case|default|if|else|switch|while|for)\b|:", &statement) {
            return Ok(None);
        }
        let mut nt = slice(&tail, 0, s0).to_vec();
        nt.extend_from_slice(slice_from(&tail, e0));
        tail = nt;
    }
    if found(&refs, &tail) {
        return Ok(None);
    }
    let fixed = sub_word(&t(&pointer), local, slice(source, h.start(), h.end()));
    let new = format!("{}void *{local};\n{}", st(h.g("indent")), st(&fixed));
    Ok(out_edit(source, vec![(h.start(), h.end(), t(&new))]))
}

/// `_shade_clamp_storage(source, name, header, rows)`.
pub fn shade_clamp_storage(source: &[char], name: &[char], header: &[char], rows: &[Row]) -> Out {
    let target = norm_owned(rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.1.clone()).collect())?;
    let current = norm_owned(rows.iter().filter(|r| !r.2.is_empty()).map(|r| r.2.clone()).collect())?;
    if target.len() != current.len() {
        return Ok(None);
    }
    let mut witnesses = 0;
    for i in 0..target.len().saturating_sub(13) {
        if eq(&target[i], "lbu $v1, 16($v0)") && eq(&current[i], "lbu $a0, 16($v0)")
            && eq(&target[i + 3], "addiu $v0, $v1, 16") && eq(&current[i + 3], "addiu $a2, $a0, 16")
            && starts(&target[i + 4], "bltz $v0, ") && current[i + 4] == replace_all(&target[i + 4], "$v0", "$a2")
            && eq(&target[i + 5], "slti $v0, $v0, 256") && eq(&current[i + 5], "slti $v0, $a2, 256")
            && eq(&target[i + 12], "andi $v1, $v1, 255") && eq(&current[i + 12], "andi $a0, $a0, 255")
        {
            witnesses += 1;
        }
    }
    if witnesses != 1 {
        return Ok(None);
    }
    let part = view(source, name);
    let local = "__repair_clamped_shade";
    let Some(part) = part else { return Ok(None) };
    if contains(source, local) || contains(header, local) {
        return Ok(None);
    }
    let hits = fi(SHADE_CLAMP, &part.clean, part.opening + 1, part.end);
    if hits.len() != 1 {
        return Ok(None);
    }
    let h = &hits[0];
    let shade = st(h.g("shade"));
    let prefix = slice(&part.clean, part.opening + 1, h.start());
    if !found(&format!(r"(?m)^[ \t]*s32 {shade};"), prefix) || found(&format!(r"(?&)\s*\(*\s*{shade}\b"), part.body())
        || has_comment(slice(source, h.start(), h.end()))
    {
        return Ok(None);
    }
    let (start, end) = h.sp("clamp");
    let clamp = sub_word(&t(&shade), local, slice(source, start, end));
    let declaration = format!("\n{}    s32 {local} = {shade};", st(h.g("indent")));
    let mut rep = t(&declaration);
    rep.extend(clamp);
    let (ms, me) = h.sp("mask");
    Ok(out_edit(source, vec![(start, end, rep), (ms, me, t(&format!("{local} & 0xff")))]))
}

/// `_unsigned_table_guard(source, name, header, rows)`.
pub fn unsigned_table_guard(source: &[char], name: &[char], header: &[char], rows: &[Row]) -> Out {
    if !(29..=38).contains(&rows.len()) {
        return Ok(None);
    }
    let target = join_lines(&norm_owned(rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.1.clone()).collect())?);
    let Some(witness) = se(TABLE_GUARD_TARGET, &target) else { return Ok(None) };
    let table = st(witness.g("table"));
    let signed = t(&format!("lb $v0, %lo({table})($v0)"));
    let unsigned = t(&format!("lbu $v0, %lo({table})($v0)"));
    if rows.iter().filter(|r| r.1 == unsigned && r.2 == signed).count() != 2 {
        return Ok(None);
    }
    let Some(mut part) = view(source, name) else { return Ok(None) };
    let Some(end) = close(&part.clean, part.opening, '{', '}').filter(|&e| e != 0) else { return Ok(None) };
    part.end = end;
    let body = part.body().to_vec();
    let Some(draft) = fm(TABLE_GUARD, &body) else { return Ok(None) };
    if draft.g("table") != witness.g("table").to_vec().as_slice() || draft.g("call") != witness.g("call") {
        return Ok(None);
    }
    if int(draft.g("field"))? != int(witness.g("field"))? {
        return Ok(None);
    }
    let (base, index, offset) = (st(draft.g("base")), st(draft.g("index")), st(draft.g("offset")));
    let prefix = clean_before_opening(&part);
    if !found(&format!(r"\bs32\s+{}\(s32\s+{base},\s*s16\s+{index}\)\s*$", esc(name)), prefix) {
        return Ok(None);
    }
    let Some(decl) = se(&format!(r"\bextern\s+(?P<type>char)\s+{table}\s*\[\s*\]\s*;"), prefix) else { return Ok(None) };
    if count(&format!(r"\b{table}\b"), &part.clean) != 3 || found(&format!(r"\b{table}\b"), header)
        || has_comment(slice(source, part.opening + 1, end - 1))
    {
        return Ok(None);
    }
    let (field, call) = (st(draft.g("field")), st(draft.g("call")));
    let fixed = format!(
        "\n    s32 {offset} = {index} * 0xE8;\n    if (M2C_FIELD((({}){})({base} + ({table}[{offset}] << 1)), s16 *, {field}) != 0 ||\n        ({call}({base}, {index}) << 0x10) != 0) return 1;\n    return *({table} + {offset}) == 0;\n",
        "", ""
    );
    // the Python spells `((s32)(u32){base} + ...)`: rebuild it exactly.
    let fixed = {
        let _ = fixed;
        format!(
            "\n    s32 {offset} = {index} * 0xE8;\n    if (M2C_FIELD(((s32)(u32){base} + ({table}[{offset}] << 1)), s16 *, {field}) != 0 ||\n        ({call}({base}, {index}) << 0x10) != 0) return 1;\n    return *({table} + {offset}) == 0;\n"
        )
    };
    let (a, b) = decl.sp("type");
    Ok(out_edit(source, vec![(a, b, t("u8")), (part.opening + 1, end - 1, t(&fixed))]))
}

/// `_byte_pair_scan(source, name, header, rows)`.
pub fn byte_pair_scan(source: &[char], name: &[char], header: &[char], rows: &[Row]) -> Out {
    if !(21..=26).contains(&rows.len()) || rows.iter().all(|r| is_mark(&r.0, ' ')) {
        return Ok(None);
    }
    let target = join_lines(&norm_owned(rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.1.clone()).collect())?);
    let witness = fm(BYTE_PAIR_TARGET, &target);
    let part = view(source, name);
    let (Some(witness), Some(mut part)) = (witness, part) else { return Ok(None) };
    let Some(end) = close(&part.clean, part.opening, '{', '}').filter(|&e| e != 0) else { return Ok(None) };
    part.end = end;
    let body = part.body().to_vec();
    let Some(draft) = fm(BYTE_PAIR_SCAN, &body) else { return Ok(None) };
    for k in ["field", "limit"] {
        if int(draft.g(k))? != int(witness.g(k))? {
            return Ok(None);
        }
    }
    let ks = ["base", "low", "high", "index", "packed", "cursor"];
    let set: BTreeSet<&[char]> = ks.iter().map(|k| draft.g(k)).collect();
    if set.len() != 6 {
        return Ok(None);
    }
    let (base, low, high, index, packed) = (st(draft.g("base")), st(draft.g("low")), st(draft.g("high")), st(draft.g("index")), st(draft.g("packed")));
    let prefix = clean_before_opening(&part);
    let Some(signature) = se(&format!(r"\bs32 {}\(s32 {base}, s32 {low}, s32 {high}\)\s*$", esc(name)), prefix) else { return Ok(None) };
    let word = format!(r"\b{}\b", esc(name));
    if count(&word, &part.clean) != 1 || found(&word, header) || has_comment(slice(source, part.opening + 1, end - 1)) {
        return Ok(None);
    }
    let (field, limit, n) = (st(draft.g("field")), st(draft.g("limit")), st(name));
    let fixed = format!(
        "s32 {n}(s32 {base}, u8 {low}, u8 {high}) {{\n    u8 {index} = 1;\n    u16 {packed};\n    do {{\n        {packed} = M2C_FIELD(((({index}) * 2) + {base}), u16 *, {field});\n        if (({packed} & 0xff) != {low}) {{ {index}++; continue; }}\n        if (({packed} >> 8) != {high}) {{ {index}++; continue; }}\n        return 1;\n    }} while ({index} < {limit});\n    return 0;\n}}"
    );
    Ok(out_edit(source, vec![(signature.start(), end, t(&fixed))]))
}

/// `_stage_volatile_float_pair(source, name, header, rows)`.
pub fn stage_volatile_float_pair(source: &[char], name: &[char], header: &[char], rows: &[Row]) -> Out {
    let mut load: Option<T> = None;
    for i in 0..rows.len().saturating_sub(4) {
        if rows[i + 2..i + 5].iter().zip(['r', ' ', 'r']).any(|(r, m)| !is_mark(&r.0, m)) {
            continue;
        }
        let target = norm_owned(rows[i..i + 5].iter().map(|r| r.1.clone()).collect())?;
        let current = norm_owned(rows[i..i + 5].iter().map(|r| r.2.clone()).collect())?;
        let l = fm(&format!(r"lwc1 \$f0, (?P<field>{NUMBER})\(\$v0\)"), &target[2]);
        let first = fm(&format!(r"swc1 \$f0, (?P<slot>{NUMBER})\(\$sp\)"), &target[0]);
        let (Some(l), Some(first)) = (l, first) else { continue };
        if fm(r"lw \$v0, \(\$s[0-7]\)", &target[1]).is_none() {
            continue;
        }
        let slot = dec(first.g("slot"))?;
        let want3 = format!("sw $zero, {}($sp)", slot + 8);
        let want4 = format!("swc1 $f0, {}($sp)", slot + 4);
        if eq(&target[3], &want3) && eq(&target[4], &want4)
            && current[2] == replace_all(&target[2], "$f0", "$f2") && current[3] == target[3]
            && current[4] == replace_all(&target[4], "$f0", "$f2")
        {
            load = Some(l.g("field").to_vec());
            break;
        }
    }
    let Some(load_field) = load else { return Ok(None) };
    let part = view(source, name);
    let (local_base, local_float) = ("__repair_float_table", "__repair_loaded_float");
    let Some(part) = part else { return Ok(None) };
    if [local_base, local_float].iter().any(|l| contains(source, l) || contains(header, l)) {
        return Ok(None);
    }
    let hits = fi(FLOAT_PAIR, &part.clean, part.opening + 1, part.end);
    if hits.len() != 1 {
        return Ok(None);
    }
    let h = &hits[0];
    let ks = ["cursor", "table", "index", "stack", "temp"];
    let (cursor, table, index, stack, temp) = (st(h.g("cursor")), st(h.g("table")), st(h.g("index")), st(h.g("stack")), st(h.g("temp")));
    let set: BTreeSet<&[char]> = ks.iter().map(|k| h.g(k)).collect();
    if int(h.g("field"))? != int(&load_field)? || set.len() != 5
        || !found(&format!(r"(?m)^[ \t]*void \*volatile \*{cursor};"), part.body())
        || !found(&format!(r"(?m)^[ \t]*volatile f32 {stack}\[4\];"), part.body())
        || !found(&format!(r"(?m)^[ \t]*f32 {temp};"), part.body())
        || !found(&format!(r"\bextern void \*{table}\[\];"), &cat(header, "\n", clean_before_opening(&part)))
        || has_comment(slice(source, h.start(), h.end()))
    {
        return Ok(None);
    }
    let indent = st(h.g("indent"));
    let new = format!(
        "{indent}{{ void *volatile *{local_base} = {table}; {cursor} = {local_base} + {index}; }}\n{indent}{}\n{indent}{{ f32 {local_float} = {}; {temp} = {local_float}; {stack}[2] = 0; {stack}[1] = {local_float}; }}",
        st(h.g("first_store")), st(h.g("load"))
    );
    Ok(out_edit(source, vec![(h.start(), h.end(), t(&new))]))
}

/// `_parameter_store_widths(source, name, header, rows)`.
pub fn parameter_store_widths(source: &[char], name: &[char], header: &[char], rows: &[Row]) -> Out {
    let changed: Vec<usize> = (0..rows.len()).filter(|&i| !is_mark(&rows[i].0, ' ')).collect();
    if changed.len() != 4 || !(0 < changed[0] && changed[0] < 24) {
        return Ok(None);
    }
    let first = changed[0];
    if changed != (first..first + 4).collect::<Vec<_>>() {
        return Ok(None);
    }
    if rows[..first].iter().any(|r| mt(r"(?:b\w*|j\w*)\s", &r.1).is_some()) {
        return Ok(None);
    }
    let target: Vec<&T> = changed.iter().map(|&i| &rows[i].1).collect();
    let current: Vec<&T> = changed.iter().map(|&i| &rows[i].2).collect();
    if current != [target[2], target[3], target[0], target[1]] {
        return Ok(None);
    }
    let copies = [fm(r"move \$(s[0-7]), \$a([0-3])", target[1]), fm(r"move \$(s[0-7]), \$a([0-3])", target[3])];
    let (Some(c0), Some(c1)) = (&copies[0], &copies[1]) else { return Ok(None) };
    if c0.gi(2) == c1.gi(2) {
        return Ok(None);
    }
    for (op, copy) in [target[0], target[2]].into_iter().zip([c0, c1]) {
        let saved = st(copy.gi(1));
        if fm(&format!(r"sw \${saved}, {NUMBER}\(\$sp\)"), op).is_none() {
            return Ok(None);
        }
        let store = format!(r"sb \${saved}, {NUMBER}\(\$[a-z0-9]+\)");
        let n = rows[(first + 4).min(rows.len())..].iter().filter(|r| is_mark(&r.0, ' ') && fm(&store, &r.1).is_some()).count();
        if n != 1 {
            return Ok(None);
        }
    }
    let Some(sig) = shape_signature(source, name) else { return Ok(None) };
    let (clean, opening, end, start, paren) = (&sig.clean, sig.opening, sig.end, sig.start, sig.paren);
    let params = shape_params(clean, start, paren);
    let indexes = [dec(c0.gi(2))? as usize, dec(c1.gi(2))? as usize];
    let commas = slice(clean, start + 1, paren).iter().filter(|&&c| c == ',').count();
    if params.len() != commas + 1 || *indexes.iter().max().unwrap() >= params.len() {
        return Ok(None);
    }
    let (narrow, wide) = (&params[indexes[0]], &params[indexes[1]]);
    if !eq(strip(&narrow.2), "u8") || !eq(strip(&wide.2), "s32") {
        return Ok(None);
    }
    let declaration = format!(r"\b{}\s*\(", esc(name));
    if count(&declaration, clean) != 1 || found(&declaration, header) {
        return Ok(None);
    }
    let body = slice(clean, opening, end);
    for p in [&narrow.3, &wide.3] {
        let uses = fa(&format!(r"(?<![\w.>]){}\b", esc(p)), body);
        if uses.len() != 1 || !found(&format!(r"{IDENT}->{IDENT}\s*=\s*$"), slice(body, 0, uses[0].start())) {
            return Ok(None);
        }
        if mt(r"\s*;", slice_from(body, uses[0].end())).is_none() {
            return Ok(None);
        }
    }
    Ok(out_edit(source, vec![(narrow.0, narrow.1, t("s32 ")), (wide.0, wide.1, t("u8 "))]))
}

/// `_delay_stack_formal_copy(source, name, rows)`.
pub fn delay_stack_formal_copy(source: &[char], name: &[char], rows: &[Row]) -> Out {
    if rows.is_empty() {
        return Ok(None);
    }
    let Some(frame) = fm(&format!(r"addiu \$sp, \$sp, -({NUMBER})"), &rows[0].1) else { return Ok(None) };
    let target: Vec<(&T, &T)> = rows[..rows.len().min(64)].iter().filter(|r| !r.1.is_empty()).map(|r| (&r.0, &r.1)).collect();
    let calls: Vec<usize> = (0..target.len()).filter(|&i| fm(&format!(r"jal {IDENT}"), target[i].1).is_some()).collect();
    if calls.len() < 2 {
        return Ok(None);
    }
    let (first, second) = (calls[0], calls[1]);
    if second + 4 >= target.len() {
        return Ok(None);
    }
    if fm(r"sll \$v0, \$v0, (?:24|0x18)", target[second + 2].1).is_none() {
        return Ok(None);
    }
    if fm(&format!(r"beqz \$v0, {NUMBER}"), target[second + 3].1).is_none() {
        return Ok(None);
    }
    let (mark, insn) = target[second + 4];
    let Some(copy) = fm(r"move \$(s[0-7]), \$(s[0-7])", insn) else { return Ok(None) };
    if is_mark(mark, ' ') || copy.gi(1) == copy.gi(2) {
        return Ok(None);
    }
    let src = st(copy.gi(2));
    let load = format!(r"lw \${src}, ({NUMBER})\(\$sp\)");
    let mut loads = vec![];
    for (i, (_, left)) in target[..first].iter().enumerate() {
        if let Some(h) = fm(&load, left) {
            loads.push((i, int(h.gi(1))?));
        }
    }
    if loads.len() != 1 {
        return Ok(None);
    }
    let (load_index, slot) = loads[0];
    let overwrite = format!(r"(?!s[bhwd]\s)\w+ \${src},");
    if target[(load_index + 1).min(target.len())..(second + 4).min(target.len())].iter().any(|(_, left)| mt(&overwrite, left).is_some()) {
        return Ok(None);
    }
    let offset = slot - int(frame.gi(1))?;
    if offset < 16 || offset % 4 != 0 {
        return Ok(None);
    }
    let Some(sig) = shape_signature(source, name) else { return Ok(None) };
    let (clean, opening, end, start, paren) = (&sig.clean, sig.opening, sig.end, sig.start, sig.paren);
    let params = shape_params(clean, start, paren);
    let commas = slice(clean, start + 1, paren).iter().filter(|&&c| c == ',').count();
    let pi = (offset / 4) as usize;
    if params.len() != commas + 1 || pi >= params.len() {
        return Ok(None);
    }
    let integer_type = r"(?:[su](?:8|16|32)|int|unsigned(?:\s+int)?)";
    if params.iter().any(|p| fm(&format!(r"{integer_type}|void\s*\*"), strip(&p.2)).is_none()) {
        return Ok(None);
    }
    let (kind, formal) = (&params[pi].2, st(&params[pi].3));
    if !["s32", "u32", "int", "unsigned", "unsigned int"].iter().any(|k| eq(strip(kind), k)) {
        return Ok(None);
    }
    let callee_word = st(target[first].1).split_whitespace().nth(1).map(|s| s.to_string()).unwrap_or_default();
    let callee = esc(&t(&callee_word));
    let body = slice(clean, opening + 1, end);
    let Some(call) = se(&format!(r"(?m)^[ \t]*{callee}\s*\([^();{{}}]*\)\s*;[ \t]*\n"), body) else { return Ok(None) };
    if found(r"[{{}}]|\b(?:if|goto|switch|for|while|return)\b", slice(body, 0, call.end())) {
        return Ok(None);
    }
    let assignments = fa(
        &format!(r"(?m)^(?P<indent>[ \t]*)(?P<local>{IDENT})\s*=\s*{formal}\s*;[ \t]*\n"),
        slice(body, 0, call.start()),
    );
    if assignments.len() != 1 {
        return Ok(None);
    }
    let a = &assignments[0];
    let local = st(a.g("local"));
    if local == formal
        || !found(&format!(r"(?m)^[ \t]*(?:register\s+)?{integer_type}\s+{local}\s*;"), slice(body, 0, a.start()))
    {
        return Ok(None);
    }
    if found(&format!(r"\b{local}\b"), slice(body, a.end(), call.end()))
        || found(&format!(r"(?&)\s*\(*\s*(?:{local}|{formal})\b"), body)
        || count(&format!(r"\b{formal}\b"), body) != 1
    {
        return Ok(None);
    }
    let at = opening + 1;
    let original = slice(source, at + a.start(), at + a.end()).to_vec();
    if fm(&format!(r"[ \t]*{local}\s*=\s*{formal}\s*;[ \t]*\n"), &original).is_none() {
        return Ok(None);
    }
    Ok(out_edit(source, vec![(at + a.start(), at + a.end(), vec![]), (at + call.end(), at + call.end(), original)]))
}

/// `_split_saved_flag_mask(source, name, rows)`.
pub fn split_saved_flag_mask(source: &[char], name: &[char], rows: &[Row]) -> Out {
    let target: Vec<(&T, &T)> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| (&r.0, &r.1)).collect();
    let mut witness: Option<(T, i128, i128)> = None;
    for index in 0..target.len().min(64) {
        let (mark, insn) = target[index];
        if index < 4 || !(is_mark(mark, '<') || is_mark(mark, 'o')) {
            continue;
        }
        let copy = fm(r"move \$(s[0-7]), \$(s[0-7])", insn);
        let guard = fm(&format!(r"jal ({IDENT})"), target[index - 4].1);
        let (Some(copy), Some(guard)) = (copy, guard) else { continue };
        if copy.gi(1) == copy.gi(2)
            || fm(&format!(r"beqz \$v0, {NUMBER}"), target[index - 1].1).is_none()
            || fm(r"sll \$v0, \$v0, (?:24|0x18)", target[index - 2].1).is_none()
        {
            continue;
        }
        let mut masks: Vec<(usize, i128)> = vec![];
        for register in [copy.gi(2), copy.gi(1)] {
            let mut hits = vec![];
            let lo = (index + 1).min(target.len());
            let hi = (index + 64).min(target.len());
            for (i, (_, op)) in target[lo..hi].iter().enumerate() {
                if let Some(m) = fm(&format!(r"andi \$v[01], \${}, ({NUMBER})", st(register)), op) {
                    hits.push((i, int(m.gi(1))?));
                }
            }
            if hits.len() != 1 || ![1, 2, 4, 8].contains(&hits[0].1) {
                break;
            }
            masks.push(hits[0]);
        }
        if masks.len() == 2 && masks[0].0 < masks[1].0 && masks[0].1 != masks[1].1 {
            if witness.is_some() {
                return Ok(None);
            }
            witness = Some((guard.gi(1).to_vec(), masks[0].1, masks[1].1));
        }
    }
    let Some((callee, first, second)) = witness else { return Ok(None) };
    let Some(part) = view(source, name) else { return Ok(None) };
    if found(r"\bgoto\b|(?m:^[ \t]*[A-Za-z_]\w*\s*:)", part.body()) {
        return Ok(None);
    }
    let (clean, opening, end) = (&part.clean, part.opening, part.end);
    let shape = format!(
        r"(?m)^(?P<indent>[ \t]*)(?P<name>{IDENT})\s*=\s*{IDENT}\s*;\s*\n[ \t]*if\s*\(\s*\(\s*{}\s*\([^();{{}}]*\)\s*<<\s*(?:24|0x18)\s*\)\s*!=\s*0\s*\)\s*\{{[ \t]*\n(?P<inner>[ \t]*){IDENT}\s*=",
        esc(&callee)
    );
    let Some(h) = se_in(&shape, clean, opening + 1, end) else { return Ok(None) };
    let pre = slice(clean, opening + 1, h.start());
    if pre.iter().filter(|&&c| c == '{').count() != pre.iter().filter(|&&c| c == '}').count() {
        return Ok(None);
    }
    let local = st(h.g("name"));
    let Some(declaration) = se(&format!(r"(?m)^(?P<indent>[ \t]*)(?:u32|unsigned\s+int)\s+{local}\s*;[ \t]*\n"), pre) else { return Ok(None) };
    if count(&format!(r"(?<![\w.>]){local}\b"), part.body()) != 4 {
        return Ok(None);
    }
    let entry = h.st("inner");
    let Some(brace) = (h.start()..entry).rev().find(|&i| clean[i] == '{') else { return Ok(None) };
    let Some(closing) = close(clean, brace, '{', '}').filter(|&e| e != 0) else { return Ok(None) };
    let region = slice(clean, entry, closing);
    let tests = fa(&format!(r"if\s*\(\s*(?P<local>{local})\s*&\s*(?P<mask>{NUMBER})\s*\)"), region);
    let masks: Vec<i128> = tests.iter().map(|m| int(m.g("mask"))).collect::<R<Vec<_>>>()?;
    if masks != [first, second] {
        return Ok(None);
    }
    let split = "__repair_mask_flags";
    if found(&format!(r"\b{split}\b"), clean) {
        return Ok(None);
    }
    let (s0, s1) = tests[1].sp("local");
    let at = opening + 1 + declaration.end();
    Ok(out_edit(source, vec![
        (at, at, t(&format!("{}u32 {split};\n", st(declaration.g("indent"))))),
        (entry, entry, t(&format!("{}do {{ {split} = {local}; }} while (0);\n", st(h.g("inner"))))),
        (entry + s0, entry + s1, t(split)),
    ]))
}

/// `_capture_loop_float_before_setup(source, name, header, rows)`.
pub fn capture_loop_float_before_setup(source: &[char], name: &[char], header: &[char], rows: &[Row]) -> Out {
    let mut symbols: BTreeSet<T> = BTreeSet::new();
    for w in rows.windows(6) {
        let (a, b, hi, lo, c, d) = (&w[0], &w[1], &w[2], &w[3], &w[4], &w[5]);
        let high = fm(&format!(r"lui \$at, %hi\(({IDENT})\)"), &hi.1);
        let cursor = fm(&format!(r"addiu (\$\w+), \$sp, ({NUMBER})"), &c.1);
        let counter = fm(r"move (\$\w+), \$zero", &d.1);
        let (Some(high), Some(cursor), Some(counter)) = (high, cursor, counter) else { continue };
        if cursor.gi(1) == counter.gi(1) || hi.1 != hi.2 || lo.1 != lo.2 || !a.1.is_empty() || !b.1.is_empty()
            || !c.2.is_empty() || !d.2.is_empty() || a.2 != c.1 || b.2 != d.1
            || fm(&format!(r"lwc1 \$f\d+, %lo\({}\)\(\$at\)", esc(high.gi(1))), &lo.1).is_none()
        {
            continue;
        }
        symbols.insert(high.gi(1).to_vec());
    }
    if symbols.len() != 1 {
        return Ok(None);
    }
    let Some(part) = view(source, name) else { return Ok(None) };
    let symbol = st(symbols.iter().next().unwrap());
    let capture = "__repair_loop_float";
    let context = cat(header, "\n", clean_before_opening(&part));
    if count(&format!(r"\bextern\s+(?:f32|float)\s+{symbol}\s*;"), &context) != 1 {
        return Ok(None);
    }
    let both = cat(&context, "", part.body());
    if found(&format!(r"\b(?:volatile|const\s+volatile)\b[^;\n]*\b{symbol}\b|\b{capture}\b"), &both) {
        return Ok(None);
    }
    let start_loop = format!(r"(?m)^(?P<indent>[ \t]*)(?P<out>{IDENT})\s*=\s*(?P<array>{IDENT});\s*{IDENT}\s*=\s*0\s*;\s*do\s*\{{");
    let mut choices: Vec<Vec<Edit>> = vec![];
    for h in fi(&start_loop, &part.clean, part.opening + 1, part.end) {
        let (array, out) = (st(h.g("array")), st(h.g("out")));
        let prefix = slice(&part.clean, part.opening + 1, h.start());
        if !found(&format!(r"(?m)^[ \t]*{IDENT}\s+{array}\s*\[\s*{NUMBER}\s*\]\s*;"), prefix) {
            continue;
        }
        if count(&format!(r"\b{array}\b"), prefix) != 1 {
            continue;
        }
        let Some(end) = close(&part.clean, h.end() - 1, '{', '}').filter(|&e| e != 0) else { continue };
        let body = slice(&part.clean, h.end(), end - 1);
        let refs = fa(&format!(r"(?<![\w.>]){symbol}\b"), body);
        if refs.len() < 2 || found(r"\b(?:goto|return|if|switch|for|while)\b|[{}]", body) {
            continue;
        }
        if found(&format!(r"\b{IDENT}\s*\(|(?&)\s*{symbol}\b|\b{symbol}\s*[-+*/|&^]?=(?!=)"), body) {
            continue;
        }
        let mut all_ok = true;
        for stmt in body.split(|&c| c == ';') {
            let stmt = strip(stmt);
            if stmt.is_empty() {
                continue;
            }
            let ok = fm(&format!(r"(?:\+\+{IDENT}|{IDENT}\+\+)"), stmt).is_some()
                || mt(&format!(r"({IDENT}(?:->{IDENT})?)\s*[-+*/|&^]?=(?!=)"), stmt).is_some_and(|a| {
                    let g = a.gi(1);
                    g != t(&out).as_slice() && (!g.windows(2).any(|w| w == ['-', '>']) || starts(g, &format!("{out}->")))
                });
            if !ok {
                all_ok = false;
                break;
            }
        }
        if !all_ok {
            continue;
        }
        let tail = slice(&part.clean, end, part.end);
        let mut test = mt(&format!(r"\s*while\s*\(\s*{IDENT}\s*<\s*{IDENT}\s*\)\s*;"), tail);
        if test.is_none() {
            test = mt(&format!(r"\s*while\s*\(\s*({IDENT})\(\s*{IDENT}\s*,\s*{IDENT}\s*\)\s*\)\s*;"), tail);
            let Some(tm) = &test else { continue };
            if !found(
                &format!(
                    r"\binline\s+static\s+int\s+{}\s*\(\s*s32\s+({IDENT})\s*,\s*s32\s+({IDENT})\s*\)\s*\{{\s*return\s+\1\s*<\s*\2\s*;\s*\}}",
                    st(tm.gi(1))
                ),
                &context,
            ) {
                continue;
            }
        }
        let mut e: Vec<Edit> = vec![(h.start(), h.start(), t(&format!("{}f32 {capture} = {symbol};\n", st(h.g("indent")))))];
        for r in &refs {
            e.push((h.end() + r.start(), h.end() + r.end(), t(capture)));
        }
        choices.push(e);
    }
    if choices.len() == 1 {
        Ok(out_edit(source, choices.remove(0)))
    } else {
        Ok(None)
    }
}

/// `_reversed_repeated_product(source, name, header, rows)`.
pub fn reversed_repeated_product(source: &[char], name: &[char], header: &[char], rows: &[Row]) -> Out {
    let multiply = r"(?P<opcode>multu?)\s+(?P<left>\$\w+),\s*(?P<right>\$\w+)";
    let mut ok = false;
    for (_, target, actual) in rows {
        let (l, r) = (fm(multiply, target), fm(multiply, actual));
        if let (Some(l), Some(r)) = (l, r) {
            if l.g("opcode") == r.g("opcode") && l.g("left") != l.g("right") && l.g("left") == r.g("right") && l.g("right") == r.g("left") {
                ok = true;
                break;
            }
        }
    }
    if !ok {
        return Ok(None);
    }
    let Some(part) = view(source, name) else { return Ok(None) };
    let context = cat(header, "\n", source);
    let macros: BTreeSet<T> = fa(&format!(r"(?m)^\s*#\s*define\s+({IDENT})"), &context).iter().map(|h| h.gi(1).to_vec()).collect();
    let mips = t("mips");
    let u32t = t("u32");
    if macros.contains(&u32t) || integer_abi::scalar(&u32t, &context, Some(&mips), &[]) != Some((32, false)) {
        return Ok(None);
    }
    let mut locals: BTreeSet<T> = BTreeSet::new();
    for decl in locals_for(&part) {
        if super::call_lifetime_repairs::block_path(&part, decl.start) == [part.opening]
            && matches!(integer_abi::scalar(decl.type_(&part), &context, Some(&mips), &[]), Some((32, false)) | Some((32, true)))
        {
            locals.insert(decl.name(&part).to_vec());
        }
    }
    let product = format!(r"\(\s*u32\s*\)\s*\(\s*(?P<expr>(?P<a>{IDENT})\s*\*\s*(?P<b>{IDENT}))\s*\)\s*\)\s*>>\s*(?P<shift>{NUMBER})");
    let mut groups: Vec<((T, T), Vec<(usize, usize)>)> = vec![];
    for h in fi(&product, &part.clean, part.opening + 1, part.end.saturating_sub(1)) {
        let (a, b) = (h.g("a").to_vec(), h.g("b").to_vec());
        let allowed = locals.iter().filter(|l| !macros.contains(*l)).cloned().collect::<BTreeSet<_>>();
        let shift = int(h.g("shift"))?;
        if a == b || !(allowed.contains(&a) && allowed.contains(&b)) || !(0 < shift && shift < 32) {
            continue;
        }
        match groups.iter_mut().find(|g| g.0 == (a.clone(), b.clone())) {
            Some(g) => g.1.push(h.sp("expr")),
            None => groups.push(((a, b), vec![h.sp("expr")])),
        }
    }
    let repeated: Vec<_> = groups.iter().filter(|g| g.1.len() >= 2).collect();
    if repeated.len() != 1 {
        return Ok(None);
    }
    let ((a, b), spans) = repeated[0];
    let new = t(&format!("{} * {}", st(b), st(a)));
    Ok(out_edit(source, spans.iter().map(|&(s, e)| (s, e, new.clone())).collect()))
}

/// `_moved_pair(rows, changes)`: the normalised pair of lines that moved, or `None`.
fn moved_pair(rows: &[Row], changes: &[(usize, &T, &T)]) -> R<Option<Vec<T>>> {
    if changes.len() != 4 {
        return Ok(None);
    }
    let (a, c0, old0) = changes[0];
    let (b, c1, old1) = changes[1];
    let (c, want0, right0) = changes[2];
    let (d, want1, right1) = changes[3];
    if b != a + 1 || c <= b || d != c + 1 || !right0.is_empty() || !right1.is_empty() || !c0.is_empty() || !c1.is_empty()
        || want0 != old0 || want1 != old1
    {
        return Ok(None);
    }
    let moved = norm(&[want0, want1])?;
    if fm(RELOC_STORE, &join_lines(&moved)).is_some() {
        // The target delays the first slot's store until after the next call's argument setup.
        let setup: Vec<&T> = rows[(b + 1).min(rows.len())..c.min(rows.len())].iter().map(|r| &r.1).collect();
        if a < 2 || d + 1 >= rows.len() || setup.len() != 2 || !eq(setup[0], "move $a0, $s0")
            || fm(r"addiu \$a1, \$zero, \d+", setup[1]).is_none() || !starts(&rows[a - 2].1, "jal ")
            || rows[a - 2].1 != rows[d + 1].1
        {
            return Ok(None);
        }
    }
    Ok(Some(moved))
}

fn late_limit(part: &View, name: &[char], target: &Hit) -> R<Option<T>> {
    let signature = se(&format!(r"\bvoid\s+{}\(void \*({IDENT}), void \*({IDENT})\)\s*$", esc(name)), clean_before_opening(part));
    let body = part.body().to_vec();
    let stores = mt(LIMIT_SOURCE, &body);
    let (Some(signature), Some(stores)) = (signature, stores) else { return Ok(None) };
    if signature.groups() != vec![Some(stores.g("dst")), Some(stores.g("src"))] {
        return Ok(None);
    }
    for key in ["src0", "src1"] {
        if int(stores.g(key))? != dec(target.g(key))? {
            return Ok(None);
        }
    }
    if int(stores.g("field"))? != dec(target.g("dst"))? || int(stores.g("value"))? != dec(target.g("literal"))? {
        return Ok(None);
    }
    let start = part.opening + 1;
    let coordinates = slice(&part.source, start + stores.st("coordinates"), start + stores.en("coordinates")).to_vec();
    let literal = slice(&part.source, start + stores.st("literal"), start + stores.en("literal")).to_vec();
    let mut rep = coordinates;
    rep.extend(literal);
    Ok(out_edit(&part.source, vec![(start, start + stores.end(), rep)]))
}

fn staged_conversion(part: &View, name: &[char], header: &[char], target: &Hit) -> R<Option<T>> {
    let body = part.body().to_vec();
    let source = fm(FLOAT_SOURCE, &body);
    let signature = se(&format!(r"\bs32\s+{}\(s32 ({IDENT})\)\s*$", esc(name)), clean_before_opening(part));
    let local = "__repair_float_stage";
    let (Some(source), Some(signature)) = (source, signature) else { return Ok(None) };
    if signature.gi(1) != source.g("arg") || contains(&part.source, local) || contains(header, local) {
        return Ok(None);
    }
    if ["first", "second", "call"].iter().any(|k| source.g(k) != target.g(k)) || source.g("call") == name {
        return Ok(None);
    }
    let scale = source.g("scale");
    let value: f64 = st(&scale[..scale.len() - 1]).parse().map_err(|_| Ni)?;
    let bits = (value as f32).to_bits() as i128;
    let want = dec(target.g("scale"))?.checked_mul(65536);
    if want != Some(bits) {
        return Ok(None);
    }
    let (arg, first, second, call, sc) = (st(source.g("arg")), st(source.g("first")), st(source.g("second")), st(source.g("call")), st(scale));
    let fixed = format!(
        "\n    f32 {local};\n\n    {local} = (f32)((f64){arg} * {first});\n    {local} = (f32)((f64){local} * {second});\n    {local} = {call}({local});\n    {local} *= {sc};\n    return (s32){local};\n"
    );
    Ok(out_edit(&part.source, vec![(part.opening + 1, part.end - 1, t(&fixed))]))
}

fn call_rotation(rows: &[Row], changes: &[(usize, &T, &T)], target: &Hit) -> bool {
    let (a, b, c) = (changes[0].0, changes[1].0, changes[2].0);
    b == a + 2 && c == b + 2
        && changes[0].1.is_empty() && eq(changes[0].2, "lw $s0, ($v0)")
        && eq(changes[1].1, "lw $s0, ($v0)") && eq(changes[1].2, "move $a1, $zero")
        && eq(changes[2].1, "move $a1, $zero") && changes[2].2.is_empty()
        && eq(&rows[b + 1].1, &format!("jal {}", st(target.g("call"))))
}

fn indirect_rotation(rows: &[Row], changes: &[(usize, &T, &T)], target: &Hit) -> R<bool> {
    let sub = "subu $s3, $s3, $s1";
    let load = format!("lw $v0, {}($s0)", st(target.g("slot")));
    let (a, b, c, d) = (changes[0].0, changes[1].0, changes[2].0, changes[3].0);
    let f = norm(&[changes[0].1, changes[0].2])?;
    let s = norm(&[changes[1].1, changes[1].2])?;
    let th = norm(&[changes[2].1, changes[2].2])?;
    let fo = norm(&[changes[3].1, changes[3].2])?;
    Ok(b == a + 2 && c == b + 2 && d == c + 1 && d + 1 < rows.len()
        && lines_eq(&f, &["", sub]) && lines_eq(&s, &["", &load]) && lines_eq(&th, &[&load, ""]) && lines_eq(&fo, &[sub, ""])
        && eq(&rows[d + 1].1, "jalr $v0"))
}

fn staged_call(part: &View, header: &[char], target: &Hit) -> R<Option<T>> {
    let local = "__repair_call_result";
    let body = part.body().to_vec();
    let matches = fa(CALL_SOURCE, &body);
    if matches.len() != 1 || contains(&part.source, local) || contains(header, local) {
        return Ok(None);
    }
    let m = &matches[0];
    let distinct: BTreeSet<&[char]> = ["addr", "base", "input", "call"].iter().map(|k| m.g(k)).collect();
    if m.g("call") != target.g("call") || distinct.len() != 4 {
        return Ok(None);
    }
    for k in ["field", "arg", "out"] {
        if int(m.g(k))? != dec(target.g(k))? {
            return Ok(None);
        }
    }
    let start = part.opening + 1;
    let address_start = start + m.st("address");
    let addr = m.g("address");
    let ws: T = addr.iter().take_while(|&&c| crate::scan::py_isspace(c)).copied().collect();
    let call = slice(&part.source, start + m.st("call"), start + m.end()).to_vec();
    let mut ins = ws;
    ins.extend(t(&format!("{local} = ")));
    ins.extend(call);
    Ok(out_edit(&part.source, vec![
        (start, start, t(&format!("\n    s32 {local};"))),
        (address_start, address_start, ins),
        (start + m.st("call"), start + m.end(), t(&format!("{local};"))),
    ]))
}

fn after_indirect_call(part: &View, target: &Hit) -> R<Option<T>> {
    let body = part.body().to_vec();
    let matches = fa(INDIRECT_SOURCE, &body);
    if matches.len() != 1 {
        return Ok(None);
    }
    let m = &matches[0];
    let (left, right) = (m.g("left"), m.g("right"));
    if int(m.g("slot"))? != dec(target.g("slot"))? || int(m.g("mode"))? != dec(target.g("mode"))? || left == right {
        return Ok(None);
    }
    for local in [left, right] {
        let l = st(local);
        if !found(&format!(r"\bs32\s+{l}\s*;"), slice(&body, 0, m.start())) || found(&format!(r"(?&)\s*{l}\b"), &body) {
            return Ok(None);
        }
    }
    let start = part.opening + 1;
    let mut rep = slice(&part.source, start + m.st("call"), start + m.en("call")).to_vec();
    rep.extend_from_slice(m.g("gap"));
    rep.extend_from_slice(slice(&part.source, start + m.st("update"), start + m.en("update")));
    Ok(out_edit(&part.source, vec![(start + m.start(), start + m.end(), rep)]))
}

fn truthy(v: Option<T>) -> Option<T> {
    v.filter(|x| !x.is_empty())
}

type Variants = R<Vec<(T, T)>>;

fn one(family: &str, v: Option<T>) -> Option<Vec<(T, T)>> {
    truthy(v).map(|x| vec![(t(family), x)])
}

/// `variants(source, name, header, rows)`: `[(family, text)]`.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[Row]) -> Variants {
    macro_rules! tryf {
        ($family:expr, $call:expr) => {
            if let Some(v) = one($family, $call?) {
                return Ok(v);
            }
        };
    }
    tryf!("arithmetic_operand_order", reversed_repeated_product(source, name, header, rows));
    let choices = collapse_identical_assignments(source, name, header, rows)?;
    if !choices.is_empty() {
        return Ok(choices);
    }
    tryf!("measured_inline_interpolated_product", inline_interpolated_product(source, name, rows));
    tryf!("measured_byte_subtraction_carrier", byte_subtraction_carrier(source, name, rows));
    tryf!("measured_float_scale_carrier", float_scale_carrier(source, name, rows));
    tryf!("measured_early_float_field_load", early_float_load(source, name, header, rows));
    tryf!("guarded_constant_stores", guarded_constant_stores(source, name, rows));
    tryf!("measured_byte_guard_return", byte_guard_return(source, name, header, rows));
    tryf!("measured_in_place_float_ranges", in_place_float_ranges(source, name, header, rows));
    tryf!("measured_float_sum_destination", float_sum_destination(source, name, header, rows));
    tryf!("measured_packed_color_channels", packed_color_channels(source, name, header, rows));
    tryf!("measured_scaled_field_store", scaled_field_store(source, name, header, rows));
    tryf!("measured_link_pointer_reload", link_pointer_reload(source, name, rows));
    tryf!("measured_record_float_reset", stage_record_float_reset(source, name, rows));
    tryf!("measured_volatile_table_base", volatile_table_base(source, name, header, rows));
    tryf!("measured_nonnull_call_result", nonnull_call_result(source, name, header, rows));
    tryf!("measured_initial_record_pointer", initial_record_pointer(source, name, header, rows));
    tryf!("measured_shade_clamp_storage", shade_clamp_storage(source, name, header, rows));
    tryf!("measured_unsigned_table_guard", unsigned_table_guard(source, name, header, rows));
    tryf!("measured_byte_pair_scan", byte_pair_scan(source, name, header, rows));
    let masked = super::masked_lookup_switch::candidate(source, name, header, rows).ok_or(Ni)?;
    if let Some(v) = one("measured_masked_lookup_switch", masked) {
        return Ok(v);
    }
    tryf!("measured_capture_loop_float", capture_loop_float_before_setup(source, name, header, rows));
    tryf!("measured_volatile_float_pair", stage_volatile_float_pair(source, name, header, rows));
    tryf!("measured_split_saved_flag_mask", split_saved_flag_mask(source, name, rows));
    tryf!("measured_delay_stack_formal_copy", delay_stack_formal_copy(source, name, rows));
    tryf!("measured_parameter_store_widths", parameter_store_widths(source, name, header, rows));
    if !(23..=125).contains(&rows.len()) {
        return Ok(vec![]);
    }
    let changes = changes_of(rows);
    if ![3, 4, 6].contains(&changes.len()) {
        return Ok(vec![]);
    }
    let moved = moved_pair(rows, &changes)?;
    if let Some(m) = &moved {
        if fm(RELOC_STORE, &join_lines(m)).is_some() {
            let result: Vec<T> = goto_structure_repairs::variants(source, name)
                .into_iter()
                .filter(|(family, _)| eq(family, "goto_forward_else"))
                .map(|(_, fixed)| fixed)
                .collect();
            return Ok(if result.len() == 1 { vec![(t("measured_split_store_tail"), result[0].clone())] } else { vec![] });
        }
    }
    let target = join_lines(&norm_owned(rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.1.clone()).collect())?);
    enum Build {
        StagedCall,
        PostIndirect,
        LateLimit,
        StagedConversion,
    }
    let mut chosen: Option<(&str, Hit, Build)> = None;
    if changes.len() == 3 {
        if let Some(call) = se(STAGED_CALL, &target) {
            if call_rotation(rows, &changes, &call) {
                chosen = Some(("measured_staged_call_result", call, Build::StagedCall));
            }
        }
    }
    if chosen.is_none() && changes.len() == 4 {
        if let Some(ind) = se(INDIRECT_CALL, &target) {
            if indirect_rotation(rows, &changes, &ind)? {
                chosen = Some(("measured_post_indirect_call_update", ind, Build::PostIndirect));
            }
        }
    }
    if chosen.is_none() {
        if let (Some(m), Some(limit)) = (&moved, se(MOVE_LIMIT, &target)) {
            let expected = [format!("addiu $a2, $zero, {}", st(limit.g("literal"))), format!("sh $a2, {}($a0)", st(limit.g("dst")))];
            if m.len() != 2 || !eq(&m[0], &expected[0]) || !eq(&m[1], &expected[1]) {
                return Ok(vec![]);
            }
            chosen = Some(("measured_late_halfword_limit", limit, Build::LateLimit));
        }
    }
    if chosen.is_none() && changes.len() == 6 {
        if let Some(conv) = fm(FLOAT, &target) {
            if !changes.iter().any(|(_, l, r)| eq(l, "cvt.s.d $f12, $f0") && eq(r, "cvt.s.d $f0, $f0")) {
                return Ok(vec![]);
            }
            chosen = Some(("measured_staged_float_conversion", conv, Build::StagedConversion));
        }
    }
    let Some((family, witness, build)) = chosen else { return Ok(vec![]) };
    let Some(mut part) = view(source, name) else { return Ok(vec![]) };
    let Some(end) = close(&part.clean, part.opening, '{', '}').filter(|&e| e != 0) else { return Ok(vec![]) };
    part.end = end;
    let fixed = match build {
        Build::StagedCall => staged_call(&part, header, &witness)?,
        Build::PostIndirect => after_indirect_call(&part, &witness)?,
        Build::LateLimit => late_limit(&part, name, &witness)?,
        Build::StagedConversion => staged_conversion(&part, name, header, &witness)?,
    };
    Ok(match truthy(fixed) {
        Some(f) => vec![(t(family), f)],
        None => vec![],
    })
}

/// The answers of `moddiff`: `measured_kmc_flow.variants` and each private helper by its Python name.
pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{items, list, opt, s, text, tuple};
    let rows_of = |x: &str| -> Vec<Row> {
        items(x)
            .into_iter()
            .map(|r| {
                let p = items(r);
                (text(p[0]), text(p[1]), text(p[2]))
            })
            .collect()
    };
    let answer = |r: Out| -> String {
        match r {
            Err(Ni) => "ni".to_string(),
            Ok(v) => opt(v, |x| s(&x)),
        }
    };
    let (src, nm) = (text(a[0]), text(a[1]));
    Some(match name.strip_prefix("measured_kmc_flow.")? {
        "variants" => match variants(&src, &nm, &text(a[2]), &rows_of(a[3])) {
            Err(Ni) => "ni".to_string(),
            Ok(v) => list(&v, |(f, x)| tuple(&[s(f), s(x)])),
        },
        "_collapse_identical_assignments" => match collapse_identical_assignments(&src, &nm, &text(a[2]), &rows_of(a[3])) {
            Err(Ni) => "ni".to_string(),
            Ok(v) => list(&v, |(f, x)| tuple(&[s(f), s(x)])),
        },
        "_guarded_constant_stores" => answer(guarded_constant_stores(&src, &nm, &rows_of(a[2]))),
        "_early_float_load" => answer(early_float_load(&src, &nm, &text(a[2]), &rows_of(a[3]))),
        "_float_scale_carrier" => answer(float_scale_carrier(&src, &nm, &rows_of(a[2]))),
        "_byte_subtraction_carrier" => answer(byte_subtraction_carrier(&src, &nm, &rows_of(a[2]))),
        "_inline_interpolated_product" => answer(inline_interpolated_product(&src, &nm, &rows_of(a[2]))),
        "_byte_guard_return" => answer(byte_guard_return(&src, &nm, &text(a[2]), &rows_of(a[3]))),
        "_in_place_float_ranges" => answer(in_place_float_ranges(&src, &nm, &text(a[2]), &rows_of(a[3]))),
        "_float_sum_destination" => answer(float_sum_destination(&src, &nm, &text(a[2]), &rows_of(a[3]))),
        "_packed_color_channels" => answer(packed_color_channels(&src, &nm, &text(a[2]), &rows_of(a[3]))),
        "_scaled_field_store" => answer(scaled_field_store(&src, &nm, &text(a[2]), &rows_of(a[3]))),
        "_link_pointer_reload" => answer(link_pointer_reload(&src, &nm, &rows_of(a[2]))),
        "_stage_record_float_reset" => answer(stage_record_float_reset(&src, &nm, &rows_of(a[2]))),
        "_volatile_table_base" => answer(volatile_table_base(&src, &nm, &text(a[2]), &rows_of(a[3]))),
        "_nonnull_call_result" => answer(nonnull_call_result(&src, &nm, &text(a[2]), &rows_of(a[3]))),
        "_initial_record_pointer" => answer(initial_record_pointer(&src, &nm, &text(a[2]), &rows_of(a[3]))),
        "_shade_clamp_storage" => answer(shade_clamp_storage(&src, &nm, &text(a[2]), &rows_of(a[3]))),
        "_unsigned_table_guard" => answer(unsigned_table_guard(&src, &nm, &text(a[2]), &rows_of(a[3]))),
        "_byte_pair_scan" => answer(byte_pair_scan(&src, &nm, &text(a[2]), &rows_of(a[3]))),
        "_stage_volatile_float_pair" => answer(stage_volatile_float_pair(&src, &nm, &text(a[2]), &rows_of(a[3]))),
        "_parameter_store_widths" => answer(parameter_store_widths(&src, &nm, &text(a[2]), &rows_of(a[3]))),
        "_delay_stack_formal_copy" => answer(delay_stack_formal_copy(&src, &nm, &rows_of(a[2]))),
        "_split_saved_flag_mask" => answer(split_saved_flag_mask(&src, &nm, &rows_of(a[2]))),
        "_capture_loop_float_before_setup" => answer(capture_loop_float_before_setup(&src, &nm, &text(a[2]), &rows_of(a[3]))),
        "_reversed_repeated_product" => answer(reversed_repeated_product(&src, &nm, &text(a[2]), &rows_of(a[3]))),
        _ => return None,
    })
}
