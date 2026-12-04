//! measured_kmc_input.py: measured KMC repairs for input cursors, indexed records, and call arguments.
//! `resolve` (a Python callable `name -> int | None`) is passed as a table of `(name, value)` pairs (`None`: no resolver,
//! as Python's `resolve=None`); the Python-side stand-in in the generator is `dict(table).get`. A Python exception or a
//! decimal beyond `i128` is `ni`.
use super::csource::blank;
use super::integer_repair_support::{edit, integer, view, View, IDENT, NUMBER};
use super::large_stack_drafts::shape_pattern;
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{close, finditer, re, slice};
use super::{cs, escape};
use crate::pyre::Regex;
use crate::scan::py_isspace;

type Text = Vec<char>;
type Hit = Vec<Option<usize>>;
type R<T> = Result<T, ()>;
type Resolve<'a> = Option<&'a [(Text, i128)]>;

fn pat(p: &str) -> String {
    p.replace("@I", IDENT).replace("@N", NUMBER)
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn words(t: &[char]) -> Text {
    t.split(|c| py_isspace(*c)).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(&' ')
}
fn has(hay: &[char], s: &str) -> bool {
    super::pattern_repairs::contains(hay, s)
}
fn is(t: &[char], s: &str) -> bool {
    t.iter().copied().eq(s.chars())
}

struct Cap<'a> {
    t: &'a [char],
    m: Hit,
    rx: Regex,
}
impl<'a> Cap<'a> {
    fn new(rx: &Regex, t: &'a [char], m: Hit) -> Cap<'a> {
        Cap { t, m, rx: rx.clone() }
    }
    fn opt(&self, name: &str) -> Option<&'a [char]> {
        let k = self.rx.names[name];
        Some(&self.t[self.m[2 * k]?..self.m[2 * k + 1]?])
    }
    fn n(&self, name: &str) -> &'a [char] {
        self.opt(name).unwrap_or(&[])
    }
    fn span(&self, name: &str) -> (usize, usize) {
        let k = self.rx.names[name];
        (self.m[2 * k].unwrap(), self.m[2 * k + 1].unwrap())
    }
    fn end(&self) -> usize {
        self.m[1].unwrap()
    }
}
fn fullmatch<'a>(p: &str, t: &'a [char]) -> Option<Cap<'a>> {
    let rx = re(&format!("(?:{})\\Z", pat(p)));
    rx.match_at(t, 0).map(|m| Cap::new(&rx, t, m))
}
fn search<'a>(p: &str, t: &'a [char]) -> Option<Cap<'a>> {
    let rx = re(&pat(p));
    rx.search(t, 0).map(|m| Cap::new(&rx, t, m))
}
fn shape_full<'a>(tpl: &str, nums: &[&str], t: &'a [char]) -> Option<Cap<'a>> {
    let rx = re(&format!("(?:{})\\Z", shape_pattern(tpl, nums)));
    rx.match_at(t, 0).map(|m| Cap::new(&rx, t, m))
}
fn num(t: &[char]) -> R<i128> {
    integer(t).ok_or(())
}
fn dec(t: &[char]) -> R<i128> {
    st(t).parse::<i128>().map_err(|_| ())
}

const CURSOR_TARGET: &str = r"lbu \$v0, \(\$a1\)\naddiu \$a1, \$a1, 1\nsb \$v0, (?P<first>\d+)\(\$a0\)\nlbu \$v0, \(\$a1\)\naddiu \$a1, \$a1, 1\nsb \$v0, (?P<second>\d+)\(\$a0\)\nlbu \$v0, \(\$a1\)\n(?:sb \$v0, (?P<byte>\d+)\(\$a0\)\njr \$ra\naddiu \$v0, \$a1, 1|lui \$at, %hi\((?P<scale>@I)\)\nldc1 \$f2, %lo\((?P=scale)\)\(\$at\)\nmtc1 \$v0, \$f0\nnop\ncvt\.s\.w \$f0, \$f0\n(?P<negative>neg\.s \$f0, \$f0\n)?cvt\.d\.s \$f0, \$f0\nmul\.d \$f0, \$f0, \$f2\naddiu \$v0, \$a1, 1\ncvt\.s\.d \$f0, \$f0\njr \$ra\nswc1 \$f0, (?P<float>\d+)\(\$a0\))";
const CURSOR_DRAFT: &str = r"void \*(?P<local>@I); (?P=local) = (?P<input>@I) \+ 1; M2C_FIELD\((?P<object>@I), u8 \*, (?P<first>@N)\) = \(u8\) M2C_FIELD\((?P=input), u8 \*, 0\); M2C_FIELD\((?P=object), u8 \*, (?P<second>@N)\) = \(u8\) M2C_FIELD\((?P=input), u8 \*, 1\); (?:M2C_FIELD\((?P=object), u8 \*, (?P<byte>@N)\) = \(u8\) M2C_FIELD\((?P=local), u8 \*, 1\);|M2C_FIELD\((?P=object), f32 \*, (?P<float>@N)\) = \(f32\) \(\(f64\) (?P<negative>-)?\(f32\) M2C_FIELD\((?P=local), u8 \*, 1\) \* (?P<scale>@I)\);) return (?P=local) \+ 1 \+ 1;";
const WRAPPER_TARGET: &str = r"move \$s0, \$a0\n(?:sw [^\n]+\n|move [^\n]+\n){5,7}jal (?P<get>@I)\nmove \$s6, \$a3\nlw \$a1, (?P<field>\d+)\(\$v0\)\nmove \$a0, \$s0\nmove \$a2, \$fp\nandi \$a3, \$s6, 255\naddiu \$v1, \$a1, 8\n(?:[^\n]+\n){5,14}jal (?P<draw>@I)\nsw \$s5, 32\(\$sp\)";
const WRAPPER_DRAFT: &str = "
    void *@cursor; void *@context; @context = @get();
    @cursor = M2C_FIELD(@context, void **, @field);
    M2C_FIELD(@context, void **, @field) = (void *) (@cursor + 8);
    M2C_FIELD(@cursor, s32 *, 0) = @word;
    M2C_FIELD(@cursor, s32 *, 4) = -1;
    @draw(@first, @second, @third, @fourth & 0xFF, (s32) @fifth, (s32) @sixth, (s32) @seventh, (s32) @eighth, (s32) @ninth);
";
const RECORD_TARGET: &str = r"jal (?P<prepare>@I)\nmove \$s0, \$a0\nlui \$v1, %hi\((?P<record>@I)\)\nlw \$v1, %lo\((?P=record)\)\(\$v1\)\nsb \$s0, (?P<index>\d+)\(\$v1\)\nlui \$a0, %hi\((?P<table>@I)\)\nlw \$a0, %lo\((?P=table)\)\(\$a0\)\nlui \$v0, %hi\((?P<first>@I)\)\naddiu \$v0, \$v0, %lo\((?P=first)\)\nsw \$v0, (?P<left>\d+)\(\$v1\)\nlui \$v0, %hi\((?P<second>@I)\)\naddiu \$v0, \$v0, %lo\((?P=second)\)\nsw \$v0, (?P<right>\d+)\(\$v1\)\nlui \$v1, %hi\((?P=record)\)\nlw \$v1, %lo\((?P=record)\)\(\$v1\)\naddu \$a0, \$a0, \$s0\nlbu \$v0, (?P<byte>\d+)\(\$a0\)\nsb \$v0, (?P<copied>\d+)\(\$v1\)\nlui \$v1, %hi\((?P=record)\)\nlw \$v1, %lo\((?P=record)\)\(\$v1\)\nlbu \$a0, (?P=index)\(\$v1\)\nmove \$v0, \$zero\nsb \$a0, (?P<backup>\d+)\(\$v1\)";
const RECORD_DRAFT: &str = "
    @prepare();
    M2C_FIELD(@record, u8 *, @index) = @argument;
    M2C_FIELD(@record, M2C_UNK **, @left) = &@first;
    M2C_FIELD(@record, M2C_UNK **, @right) = &@second;
    M2C_FIELD(@record, u8 *, @copied) = (u8) M2C_FIELD((M2C_FIELD(&@owner, s32 *, @address) + @argument), u8 *, @byte);
    M2C_FIELD(@record, u8 *, @backup) = (u8) M2C_FIELD(@record, u8 *, @index);
    return 0;
";
const MASK_HEAD: &str = "
    s32 @index; s32 @bits; void *@entry;
    @index = @slot & 0xFF;
    @entry = (void *)(@global); @entry = (void *)((char *)@entry + (s32)((@index * @stride)));
    @bits = (@pressed & M2C_FIELD(@entry, s32 *, @first)) != 0;
";
const MASK_ARM: &str = "
    if (@pressed & M2C_FIELD(@entry, s32 *, @field)) { @bits |= @flag; }
";
const MASK_CALL: &str = "@call(@index, @bits, @pressed, @entry);";
const MASK_TARGET: &str = r"lui \$v1, %hi\((?P<global>@I)\)\nlw \$v1, %lo\((?P=global)\)\(\$v1\)\nandi \$a0, \$a0, 255\nsll \$v0, \$a0, 3\nsubu \$v0, \$v0, \$a0\nsll \$v0, \$v0, 3\nsw \$ra, \d+\(\$sp\)\naddu \$a3, \$v1, \$v0\nlw \$v0, (?P<first>\d+)\(\$a3\)\nmove \$a2, \$a1\nlw \$v1, (?P<second>\d+)\(\$a3\)\nand \$v0, \$a2, \$v0\nand \$v1, \$a2, \$v1\nbeqz \$v1, \d+\nsltu \$a1, \$zero, \$v0";
const MASK_ALIAS: &str = r"lw \$v0, (?P<guard>\d+)\(\$a3\)\nand \$v0, \$a2, \$v0\n(?:[^\n]+\n){0,4}move \$v1, \$a3\n(?:[^\n]+\n){0,4}lw \$v0, (?P<first>\d+)\(\$v1\)\n(?:[^\n]+\n){1,5}lw \$v0, (?P<second>\d+)\(\$v1\)\n(?:[^\n]+\n){1,5}lw \$v0, (?P<third>\d+)\(\$v1\)";

fn has_change(changes: &[(Text, Text)], l: &str, r: &str) -> bool {
    changes.iter().any(|(a, b)| is(a, l) && is(b, r))
}

/// `variants(source, name, header, rows, resolve=None)`. `None`: Python would raise.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[(Text, Text, Text)], resolve: Resolve) -> Option<Vec<(Text, Text)>> {
    if !(10..=80).contains(&rows.len()) {
        return Some(vec![]);
    }
    let mut changes: Vec<(Text, Text)> = vec![];
    for (marker, left, right) in rows {
        if !is(marker, " ") {
            let n = normalized_integer_lines(&[left.clone(), right.clone()])?;
            changes.push((n[0].clone(), n[1].clone()));
        }
    }
    let lefts: Vec<Text> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.1.clone()).collect();
    let target: Text = normalized_integer_lines(&lefts)?.join(&'\n');
    #[derive(Clone, Copy, PartialEq)]
    enum K {
        Cursor,
        Wrapper,
        Record,
        Mask,
    }
    let (family, kind, hit);
    let c = fullmatch(CURSOR_TARGET, &target);
    let w;
    let r;
    let m;
    if c.is_some() && has_change(&changes, "addiu $a1, $a1, 1", "") && has_change(&changes, "addiu $v0, $a1, 1", "addiu $v0, $a1, 3") {
        (family, kind, hit) = ("measured_three_byte_input_cursor", K::Cursor, c.unwrap());
    } else if {
        w = search(WRAPPER_TARGET, &target);
        w.is_some() && has_change(&changes, "move $s0, $a0", "move $s5, $a0") && has_change(&changes, "move $s6, $a3", "move $fp, $a3")
    } {
        (family, kind, hit) = ("measured_narrow_forwarded_call_argument", K::Wrapper, w.unwrap());
    } else if {
        r = if resolve.is_some() { search(RECORD_TARGET, &target) } else { None };
        r.is_some() && has_change(&changes, "", "andi $s0, $s0, 255")
    } {
        (family, kind, hit) = ("measured_indexed_callback_record", K::Record, r.unwrap());
    } else if {
        m = search(MASK_TARGET, &target);
        m.is_some() && has_change(&changes, "move $v1, $a3", "")
    } {
        (family, kind, hit) = ("measured_mask_word_inputs", K::Mask, m.unwrap());
    } else {
        return Some(vec![]);
    }
    let Some(mut part) = view(source, name) else { return Some(vec![]) };
    let Some(end) = close(&part.clean, part.opening, '{', '}').filter(|&e| e != 0) else { return Some(vec![]) };
    part.end = end;
    let body = words(slice(&part.clean, part.opening + 1, end.saturating_sub(1)));
    let fixed = match kind {
        K::Cursor => cursor(&part, name, header, &body, &hit),
        K::Wrapper => wrapper(&part, name, header, &body, &hit),
        K::Record => record(&part, name, header, &body, &hit, resolve.unwrap()),
        K::Mask => mask(&part, name, header, &body, &hit, &target),
    }
    .ok()?;
    Some(fixed.map(|f| vec![(cs(family), f)]).unwrap_or_default())
}

fn signature<'a>(part: &'a View, name: &[char], header: &[char], result: &str, arguments: &str) -> Option<Cap<'a>> {
    let e = st(&escape(name));
    let rx = re(&pat(&format!(r"\b{result}\s*{e}\({arguments}\)\s*$")));
    let m = rx.search(slice(&part.clean, 0, part.opening), 0)?;
    let mut ctx = slice(&part.clean, 0, m[0].unwrap()).to_vec();
    ctx.extend_from_slice(slice(&part.clean, part.end, part.clean.len()));
    ctx.extend(blank(header));
    if re(&format!(r"\b{e}\b")).search(&ctx, 0).is_none() {
        return Some(Cap::new(&rx, &part.clean, m));
    }
    None
}

fn body_edit(part: &View, text: &str, mut changes: Vec<(usize, usize, Text)>) -> Text {
    changes.push((part.opening + 1, part.end - 1, cs(&format!("\n{text}\n"))));
    edit(&part.source, &changes)
}

fn offsets(draft: &Cap, hit: &Cap, keys: &[&str]) -> R<bool> {
    for k in keys {
        if num(draft.n(k))? != dec(hit.n(k))? {
            return Ok(false);
        }
    }
    Ok(true)
}

fn cursor(part: &View, name: &[char], header: &[char], body: &[char], hit: &Cap) -> R<Option<Text>> {
    let draft = {
        let rx = re(&format!("(?:{})\\Z", pat(CURSOR_DRAFT)));
        rx.match_at(body, 0).map(|m| Cap::new(&rx, body, m))
    };
    let sig = signature(part, name, header, r"void\s*\*", r"void \*(@I), (?P<type>void) \*(@I)");
    let form = if hit.opt("byte").is_some() { "byte" } else { "float" };
    let (Some(draft), Some(sig)) = (draft, sig) else { return Ok(None) };
    let g = |k: usize| &part.clean[sig.m[2 * k].unwrap()..sig.m[2 * k + 1].unwrap()];
    if g(1) != draft.n("object") || g(3) != draft.n("input") || draft.opt(form).is_none() {
        return Ok(None);
    }
    if !offsets(&draft, hit, &["first", "second", form])? || draft.opt("scale") != hit.opt("scale") || draft.opt("negative").is_some() != hit.opt("negative").is_some() {
        return Ok(None);
    }
    let mut roles = vec![draft.n("object").to_vec(), draft.n("input").to_vec(), draft.n("local").to_vec()];
    roles.sort();
    roles.dedup();
    if roles.len() != 3 {
        return Ok(None);
    }
    let (obj, cur) = (st(draft.n("object")), st(draft.n("input")));
    let mut lines: Vec<String> = ["first", "second"].iter().map(|k| format!("    M2C_FIELD({obj}, u8 *, {}) = (u8) *{cur}++;", st(draft.n(k)))).collect();
    if form == "byte" {
        lines.push(format!("    M2C_FIELD({obj}, u8 *, {}) = (u8) *{cur}++;", st(draft.n("byte"))));
    } else {
        let neg = st(draft.n("negative"));
        lines.push(format!("    M2C_FIELD({obj}, f32 *, {}) = (f32) ((f64) {neg}(f32) *{cur}++ * {});", st(draft.n("float")), st(draft.n("scale"))));
    }
    lines.push(format!("    return {cur};"));
    let ts = sig.span("type");
    Ok(Some(body_edit(part, &lines.join("\n"), vec![(ts.0, ts.1, cs("u8"))])))
}

fn wrapper(part: &View, name: &[char], header: &[char], body: &[char], hit: &Cap) -> R<Option<Text>> {
    let draft = shape_full(WRAPPER_DRAFT, &["field", "word"], body);
    let args = format!(r"s32 (@I), M2C_UNK (@I), M2C_UNK (@I), (?P<type>s32) (@I){}", r", u8 (@I)".repeat(5));
    let sig = signature(part, name, header, "void", &args);
    let (Some(draft), Some(sig)) = (draft, sig) else { return Ok(None) };
    let keys = ["first", "second", "third", "fourth", "fifth", "sixth", "seventh", "eighth", "ninth"];
    let groups: Vec<usize> = vec![1, 2, 3, 5, 6, 7, 8, 9, 10];
    for (k, g) in keys.iter().zip(&groups) {
        if part.clean[sig.m[2 * g].unwrap()..sig.m[2 * g + 1].unwrap()] != *draft.n(k) {
            return Ok(None);
        }
    }
    if draft.n("get") != hit.n("get") || draft.n("draw") != hit.n("draw") || !offsets(&draft, hit, &["field"])? {
        return Ok(None);
    }
    let (first, fourth, get) = (st(draft.n("first")), st(draft.n("fourth")), st(draft.n("get")));
    if re(&format!(r"\bvoid\s*\*{get}\(\);")).search(slice(&part.clean, 0, part.opening), 0).is_none() {
        return Ok(None);
    }
    let raw = slice(&part.source, part.opening + 1, part.end - 1);
    let fixed = replace_all(&replace_all(raw, &cs(&format!("{get}();")), &cs(&format!("{get}({first});"))), &cs(&format!("{fourth} & 0xFF")), &cs(&fourth));
    let ts = sig.span("type");
    Ok(Some(edit(&part.source, &[(ts.0, ts.1, cs("u8")), (part.opening + 1, part.end - 1, fixed)])))
}

fn replace_all(t: &[char], from: &[char], to: &[char]) -> Text {
    let mut out = vec![];
    let mut i = 0;
    while i < t.len() {
        if !from.is_empty() && t[i..].starts_with(from) {
            out.extend_from_slice(to);
            i += from.len();
        } else {
            out.push(t[i]);
            i += 1;
        }
    }
    out
}

fn lookup(table: &[(Text, i128)], name: &[char]) -> Option<i128> {
    table.iter().rev().find(|(n, _)| n == name).map(|(_, v)| *v)
}

fn record(part: &View, name: &[char], header: &[char], body: &[char], hit: &Cap, resolve: &[(Text, i128)]) -> R<Option<Text>> {
    let draft = shape_full(RECORD_DRAFT, &["index", "left", "right", "copied", "address", "byte", "backup"], body);
    let mut ctx = part.clean.clone();
    ctx.extend(blank(header));
    let Some(draft) = draft else { return Ok(None) };
    if ["__repair_record", "__repair_table"].iter().any(|t| has(&ctx, t)) {
        return Ok(None);
    }
    let sig = signature(part, name, header, "s32", r"(?P<type>u8) (@I)");
    let base = lookup(resolve, draft.n("owner"));
    let table = hit.n("table");
    let Some(sig) = sig else { return Ok(None) };
    if sig.m[4].map(|s| &part.clean[s..sig.m[5].unwrap()]) != Some(draft.n("argument")) {
        return Ok(None);
    }
    let Some(base) = base else { return Ok(None) };
    if lookup(resolve, table) != Some(base + num(draft.n("address"))?) || table == draft.n("owner") || table == draft.n("record") {
        return Ok(None);
    }
    if ["prepare", "record", "first", "second"].iter().any(|k| draft.n(k) != hit.n(k)) || !offsets(&draft, hit, &["index", "left", "right", "copied", "byte", "backup"])? {
        return Ok(None);
    }
    let prefix = slice(&part.clean, 0, part.opening);
    let rec = st(draft.n("record"));
    if re(&format!(r"\bextern void\s*\*{rec}\s*;")).search(prefix, 0).is_none() {
        return Ok(None);
    }
    let t = st(table);
    let mut declaration = vec![];
    if re(&format!(r"\b{t}\b")).search(&ctx, 0).is_some() {
        let mut both = prefix.to_vec();
        both.extend(blank(header));
        if re(&format!(r"\bextern char\s*\*{t}\s*;")).search(&both, 0).is_none() {
            return Ok(None);
        }
    } else {
        let s = sig.m[0].unwrap();
        declaration.push((s, s, cs(&format!("extern char *{t};\n\n"))));
    }
    let (record_v, lookup_v) = ("__repair_record", "__repair_table");
    let (root, index, arg) = (rec.clone(), st(draft.n("index")), st(draft.n("argument")));
    let fixed = format!(
        "    char *{record_v};
    char *{lookup_v};
    {}();
    {record_v} = {root};
    M2C_FIELD({record_v}, u8 *, {index}) = {arg};
    {lookup_v} = {t};
    M2C_FIELD({record_v}, M2C_UNK **, {}) = &{};
    M2C_FIELD({record_v}, M2C_UNK **, {}) = &{};
    M2C_FIELD({root}, u8 *, {}) = (u8) M2C_FIELD(({lookup_v} + {arg}), u8 *, {});
    M2C_FIELD({root}, u8 *, {}) = (u8) M2C_FIELD({root}, u8 *, {index});
    return 0;",
        st(draft.n("prepare")),
        st(draft.n("left")),
        st(draft.n("first")),
        st(draft.n("right")),
        st(draft.n("second")),
        st(draft.n("copied")),
        st(draft.n("byte")),
        st(draft.n("backup")),
    );
    let ts = sig.span("type");
    declaration.push((ts.0, ts.1, cs("s32")));
    Ok(Some(body_edit(part, &fixed, declaration)))
}

fn mask(part: &View, name: &[char], header: &[char], body: &[char], hit: &Cap, target: &[char]) -> R<Option<Text>> {
    let head_rx = re(&shape_pattern(MASK_HEAD, &["stride", "first"]));
    let Some(hm) = head_rx.match_at(body, 0) else { return Ok(None) };
    let draft = Cap::new(&head_rx, body, hm);
    let Some(alias) = search(MASK_ALIAS, target) else { return Ok(None) };
    if draft.n("global") != hit.n("global") || num(draft.n("stride"))? != 56 {
        return Ok(None);
    }
    let arm_rx = re(&shape_pattern(MASK_ARM, &["field", "flag"]));
    let arms: Vec<Cap> = finditer(&arm_rx, body, draft.end(), body.len()).into_iter().map(|m| Cap::new(&arm_rx, body, m)).collect();
    let call_rx = re(&format!("(?:{})\\Z", shape_pattern(MASK_CALL, &[])));
    let tail = if let Some(last) = arms.last() {
        let rest = super::csource::strip(slice(body, last.end(), body.len()));
        call_rx.match_at(rest, 0).map(|m| (Cap::new(&call_rx, rest, m), rest))
    } else {
        None
    };
    let sig = signature(part, name, header, "void", r"s32 (@I), s32 (@I)");
    let (Some((tail, tail_text)), Some(sig)) = (tail, sig) else { return Ok(None) };
    let g = |k: usize| &part.clean[sig.m[2 * k].unwrap()..sig.m[2 * k + 1].unwrap()];
    if g(1) != draft.n("slot") || g(2) != draft.n("pressed") {
        return Ok(None);
    }
    if arms.len() != 13 || num(draft.n("first"))? != dec(hit.n("first"))? || num(arms[0].n("field"))? != dec(hit.n("second"))? {
        return Ok(None);
    }
    for (a, key) in arms[8..12].iter().zip(["guard", "first", "second", "third"]) {
        if num(a.n("field"))? != dec(alias.n(key))? {
            return Ok(None);
        }
    }
    let mut prevs = vec![draft.end()];
    prevs.extend(arms[..12].iter().map(|a| a.end()));
    for (p, a) in prevs.iter().zip(&arms) {
        if !super::csource::strip(slice(body, *p, a.m[0].unwrap())).is_empty() {
            return Ok(None);
        }
    }
    for key in ["entry", "bits", "pressed"] {
        if arms.iter().any(|a| a.n(key) != draft.n(key)) || tail.n(key) != draft.n(key) {
            return Ok(None);
        }
    }
    let mut jal = cs("jal ");
    jal.extend_from_slice(tail.n("call"));
    jal.extend(cs("\nnop"));
    if tail.n("index") != draft.n("index") || !target.windows(jal.len()).any(|w| w == &jal[..]) {
        return Ok(None);
    }
    let mut ctx = part.clean.clone();
    ctx.extend(blank(header));
    let (base, local, first, second) = ("__repair_base", "__repair_alias", "__repair_first", "__repair_second");
    if [base, local, first, second].iter().any(|t| has(&ctx, t)) {
        return Ok(None);
    }
    let (entry, index, bits, pressed) = (st(draft.n("entry")), st(draft.n("index")), st(draft.n("bits")), st(draft.n("pressed")));
    let mut fixed = format!(
        "    s32 {index};
    s32 {bits};
    void *{base};
    void *{entry};
    void *{local};
    u32 {first}, {second};

    {base} = (void *){};
    {index} = {} & 0xFF;
    {entry} = (void *)((u8 *){base} + {index} * {});
    {first} = M2C_FIELD({entry}, u32 *, {});
    {second} = M2C_FIELD({entry}, u32 *, {});
    if ({pressed} & {first}) {bits} = 1; else {bits} = 0;",
        st(draft.n("global")),
        st(draft.n("slot")),
        st(draft.n("stride")),
        st(draft.n("first")),
        st(arms[0].n("field")),
    );
    for (position, arm) in arms.iter().enumerate() {
        let pointer = if (9..=11).contains(&position) { local } else { entry.as_str() };
        let cond = if position == 0 { second.to_string() } else { format!("M2C_FIELD({pointer}, s32 *, {})", st(arm.n("field"))) };
        fixed.push_str(&format!("\n    if ({pressed} & {cond}) {{\n        {bits} |= {};", st(arm.n("flag"))));
        if position == 8 {
            fixed.push_str(&format!(" {local} = {entry};\n    }} else {local} = {entry};"));
        } else {
            fixed.push_str("\n    }");
        }
    }
    fixed.push_str(&format!("\n    {}", st(tail_text)));
    Ok(Some(body_edit(part, &fixed, vec![])))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_kmc_input.variants" => {
            let rows: Vec<(Text, Text, Text)> = items(a[3]).iter().map(|p| { let it = items(p); (text(it[0]), text(it[1]), text(it[2])) }).collect();
            let resolve: Option<Vec<(Text, i128)>> = if a[4] == "none" {
                None
            } else {
                Some(items(a[4]).iter().map(|p| { let it = items(p); (text(it[0]), int(it[1]) as i128) }).collect())
            };
            Some(variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows, resolve.as_deref()).map_or("ni".into(), |v| list(&v, |(f, t)| tuple(&[s(f), s(t)]))))
        }
        _ => None,
    }
}
