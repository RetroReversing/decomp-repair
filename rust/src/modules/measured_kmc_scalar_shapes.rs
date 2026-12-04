//! measured_kmc_scalar_shapes.py: short KMC drafts repaired when the linked diff identifies the lost C value.
//! `variants(source, name, header, rows, resolve, flags)`; `resolve` is a symbol-to-address map (Python: `dict.get`, or
//! `None` for no resolver), `rows` the diff rows `(mark, target, candidate)`. `ni` where Python's `int`/`integer` raises.
use super::csource::blank;
use super::integer_repair_support::{edit, integer, view, View, IDENT, NUMBER};
use super::large_stack_drafts::shape;
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{close, group, re, re_m, slice, span};
use super::wave3_m_util::fullmatch;
use super::{cs, escape};
use crate::pyre::Regex;
use crate::scan::py_isspace;
use std::collections::HashSet;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;
type R<T> = Result<T, ()>;
type Row = (Text, Text, Text);
type Resolve<'a> = Option<&'a [(Text, i128)]>;

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn fm(p: &str, t: &[char]) -> Option<Caps> {
    re(&format!(r"(?:{p})\Z")).match_at(t, 0)
}

fn words(t: &[char]) -> Text {
    let mut out = vec![];
    for (i, w) in t.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()).enumerate() {
        if i > 0 {
            out.push(' ');
        }
        out.extend_from_slice(w);
    }
    out
}

fn t(t: &[char]) -> String {
    t.iter().collect()
}

fn lookup(resolve: &[(Text, i128)], key: &[char]) -> Option<i128> {
    resolve.iter().find(|(k, _)| k == key).map(|(_, v)| *v)
}

/// `integer(text)` (`Err`: Python raises or the value is huge).
fn int(text: &[char]) -> R<i128> {
    integer(text).ok_or(())
}

/// `int(text)` of an all-digit group.
fn dec(text: &[char]) -> R<i128> {
    t(text).parse::<i128>().map_err(|_| ())
}

fn norm1(line: &[char]) -> R<Text> {
    Ok(normalized_integer_lines(&[line.to_vec()]).ok_or(())?.remove(0))
}

const MASKS: &str = r"lw \$v0, (\d+)\(\$a0\)\nandi \$a1, \$a1, 65535\nsll \$a1, \$a1, ([1-8])\nandi \$a2, \$a2, 65535\nsll \$a2, \$a2, ([1-9]\d*)\naddu \$v0, \$a1, \$v0\nsh \$a2, (\d+)\(\$v0\)\nlw \$v0, \1\(\$a0\)\nandi \$a3, \$a3, 65535\nsll \$a3, \$a3, ([1-9]\d*)\naddu \$a1, \$a1, \$v0\njr \$ra\nsh \$a3, (\d+)\(\$a1\)";
const SQRT: &str = "bltz $a0, 32\nmove $v0, $zero\nmtc1 $a0, $f0\nnop\ncvt.s.w $f0, $f0\nsqrt.s $f0, $f0\ntrunc.w.s $f2, $f0\nmfc1 $v0, $f2\njr $ra\nnop";

fn unsigned_store() -> String {
    format!(r"lui \$v0, %hi\(({IDENT})\)\nlw \$v0, %lo\(\1\)\(\$v0\)\nandi \$a0, \$a0, 255\nsll \$a0, \$a0, 1\naddu \$a0, \$a0, \$v0\nori \$v0, \$zero, 65535\njr \$ra\nsh \$v0, (\d+)\(\$a0\)")
}

fn clear_loop() -> String {
    format!(r"move \$v1, \$zero\nlui \$a0, %hi\(({IDENT})\)\naddiu \$a0, \$a0, %lo\(\1\)\nandi \$v0, \$v1, 65535\nsll \$v0, \$v0, 2\naddu \$v0, \$v0, \$a0\nsw \$zero, \(\$v0\)\naddiu \$v1, \$v1, 1\nandi \$v0, \$v1, 65535\nsltiu \$v0, \$v0, (\d+)\nbnel \$v0, \$zero, 16\nandi \$v0, \$v1, 65535\njr \$ra\nnop")
}

fn pointer_table() -> String {
    format!(r"beqz \$a0, 32\naddiu \$v0, \$zero, 1\nsll \$v0, \$a0, 2\nlui \$at, %hi\(({IDENT})\)\naddu \$at, \$at, \$v0\nlw \$v0, %lo\(\1\)\(\$at\)\naddu \$v0, \$v0, \$a1\nlbu \$v0, \(\$v0\)\njr \$ra\nandi \$v0, \$v0, 255")
}

fn case_byte() -> String {
    format!(r"addiu \$v0, \$a0, -(\d+)\nandi \$v0, \$v0, 255\nsltiu \$v0, \$v0, (\d+)\nbnez \$v0, 28\nmove \$v1, \$a0\nj ({IDENT})\+36\nandi \$v0, \$v1, 255\naddiu \$v0, \$a0, (\d+)\nandi \$v0, \$v0, 255\njr \$ra\nnop")
}

struct Shape {
    re: Regex,
}

impl Shape {
    fn new(template: &str, numbers: &[&str]) -> Shape {
        Shape { re: shape(template, numbers) }
    }
    fn matches(&self, text: &[char]) -> Option<Named> {
        self.re.match_at(text, 0).map(|caps| Named { caps, names: self.re.names.clone() })
    }
}

struct Named {
    caps: Caps,
    names: std::collections::HashMap<String, usize>,
}

impl Named {
    fn get<'a>(&self, text: &'a [char], key: &str) -> &'a [char] {
        group(text, &self.caps, self.names[key])
    }
}

fn part_for(source: &[char], name: &[char]) -> Option<View> {
    let mut part = view(source, name)?;
    let end = close(&part.clean, part.opening, '{', '}')?;
    if end == 0 {
        return None;
    }
    part.end = end;
    Some(part)
}

fn head<'a>(part: &'a View) -> &'a [char] {
    &part.clean[..part.opening]
}

type Built = R<Option<Text>>;

fn shared_mask(part: &View, name: &[char], header: &[char], evidence: &[char], ev: &Caps) -> Built {
    let helper = cs("__repair_shared_halfword_mask");
    let template = "
    s32 @off;
    @off = (@index & 0xFFFF) * @scale;
    M2C_FIELD((@off + M2C_FIELD(@obj, s32 *, @base)), s16 *, @first) = (s16) ((@x & 0xFFFF) << @left);
    M2C_FIELD((@off + M2C_FIELD(@obj, s32 *, @base)), s16 *, @second) = (s16) ((@y & 0xFFFF) << @right);
";
    let sh = Shape::new(template, &["scale", "base", "first", "second", "left", "right"]);
    let body = words(part.body());
    let m = sh.matches(&body);
    let sig = re(&format!(r"\bvoid\s+{}\(void \*({IDENT}), s32 ({IDENT}), s32 ({IDENT}), s32 ({IDENT})\)\s*$", esc(name))).search(head(part), 0);
    let (Some(m), Some(sig)) = (m, sig) else { return Ok(None) };
    let h = head(part);
    for (k, key) in ["obj", "index", "x", "y"].iter().enumerate() {
        if group(h, &sig, k + 1) != m.get(&body, key) {
            return Ok(None);
        }
    }
    let mut both: Text = part.source.clone();
    both.extend_from_slice(header);
    if both.windows(helper.len()).any(|w| w == &helper[..]) {
        return Ok(None);
    }
    // evidence groups: base 1, scale 2, left 3, first 4, right 5, second 6
    for (key, g) in [("base", 1), ("first", 4), ("second", 6), ("left", 3), ("right", 5)] {
        if int(m.get(&body, key))? != dec(group(evidence, ev, g))? {
            return Ok(None);
        }
    }
    let scale = dec(group(evidence, ev, 2))?;
    if int(m.get(&body, "scale"))? != 1i128.checked_shl(scale as u32).ok_or(())? {
        return Ok(None);
    }
    let start = part.opening + 1;
    let src_body = slice(&part.source, start, part.end - 1);
    let place = re(&format!(r"\b{}\s*=", esc(m.get(&body, "off")))).search(part.body(), 0).ok_or(())?;
    let p = place[0].unwrap();
    let mut fixed = cs("\n    s32 ");
    fixed.extend_from_slice(&helper);
    fixed.push(';');
    fixed.extend_from_slice(&src_body[..p.min(src_body.len())]);
    fixed.extend_from_slice(&helper);
    fixed.extend(cs(" = 0xFFFF;\n    "));
    let tail = &src_body[p.min(src_body.len())..];
    let needle = cs("0xFFFF");
    let mut i = 0;
    while i < tail.len() {
        if tail[i..].starts_with(&needle) {
            fixed.extend_from_slice(&helper);
            i += needle.len();
        } else {
            fixed.push(tail[i]);
            i += 1;
        }
    }
    Ok(Some(edit(&part.source, &[(start, part.end - 1, fixed)])))
}

fn early_sqrt(part: &View, name: &[char], header: &[char]) -> Built {
    let sig = re(&format!(r"\bs32\s+{}\(s32 ({IDENT})\)\s*$", esc(name))).search(head(part), 0);
    let sh = Shape::new(
        "
    s32 @result;
    @result = 0;
    if (@input >= 0) { @result = (s32) sqrtf((f32) @input); }
    return @result;
",
        &[],
    );
    let body = words(part.body());
    let m = sh.matches(&body);
    let (Some(sig), Some(m)) = (sig, m) else { return Ok(None) };
    let arg = group(head(part), &sig, 1);
    let needle = cs("__builtin_sqrtf");
    if m.get(&body, "input") != arg || header.windows(needle.len()).any(|w| w == &needle[..]) {
        return Ok(None);
    }
    let a = t(arg);
    let fixed = cs(&format!("\n    if ({a} < 0) return 0;\n    return (s32)__builtin_sqrtf((f32){a});\n"));
    Ok(Some(edit(&part.source, &[(part.opening + 1, part.end - 1, fixed)])))
}

fn unsigned_store_fix(part: &View, name: &[char], evidence: &[char], ev: &Caps) -> Built {
    let Some(sig) = re(&format!(r"\bvoid\s+{}\(s32 ({IDENT})\)\s*$", esc(name))).search(head(part), 0) else { return Ok(None) };
    let base = group(evidence, ev, 1);
    let pat = format!(
        r"\s*M2C_FIELD\(\(\(\({} & 0xFF\) \* 2\) \+ {}\), (s16) \*, ({NUMBER})\) = ({NUMBER});\s*",
        esc(group(head(part), &sig, 1)),
        esc(base)
    );
    let body = part.body();
    let Some(s) = fm(&pat, body) else { return Ok(None) };
    if int(group(body, &s, 2))? != dec(group(evidence, ev, 2))? || int(group(body, &s, 3))? != 65535 {
        return Ok(None);
    }
    let start = part.opening + 1;
    let (a, b) = span(&s, 1);
    Ok(Some(edit(&part.source, &[(start + a, start + b, cs("u16"))])))
}

fn word_clear(part: &View, name: &[char], resolve: Resolve, evidence: &[char], ev: &Caps) -> Built {
    let pat = format!(
        r"\s*s32 ({IDENT});\s*\1 = 0;\s*do \{{\s*(\*)\(\(\(\1 & 0xFFFF\) \* 4\) \+ \(\(char \*\)&({IDENT}) \+ ({NUMBER})\)\) = 0;\s*\1 \+= 1;\s*\}} while \(\(u32\) \(\1 & 0xFFFF\) < ({NUMBER})\);\s*"
    );
    let body = part.body();
    let Some(s) = fm(&pat, body) else { return Ok(None) };
    let Some(resolve) = resolve else { return Ok(None) };
    if re(&format!(r"\bvoid\s+{}\(void\)\s*$", esc(name))).search(head(part), 0).is_none() {
        return Ok(None);
    }
    let Some(base) = lookup(resolve, group(body, &s, 3)) else { return Ok(None) };
    let sum = base + int(group(body, &s, 4))?;
    if Some(sum) != lookup(resolve, group(evidence, ev, 1)) || int(group(body, &s, 5))? != dec(group(evidence, ev, 2))? {
        return Ok(None);
    }
    let start = part.opening + 1 + span(&s, 2).1;
    Ok(Some(edit(&part.source, &[(start, start, cs("(s32 *)"))])))
}

fn pointer_table_fix(part: &View, name: &[char], header: &[char], evidence: &[char], ev: &Caps) -> Built {
    let base = group(evidence, ev, 1);
    let b = esc(base);
    let sig = re(&format!(r"\bs32\s+{}\(s32 ({IDENT}), s32 ({IDENT})\)\s*$", esc(name))).search(head(part), 0);
    let sh = Shape::new(
        "
    u8 @value;
    @value = 1;
    if (@first != 0) { @value = *(u8 *)(*(@table + (@first * 4)) + @second); }
    return @value & 0xFF;
",
        &[],
    );
    let joined = words(part.body());
    let m = sh.matches(&joined);
    let decl = re_m(&format!(r"^\s*extern (char) {b}\[\];")).search(head(part), 0);
    let (Some(sig), Some(m), Some(decl)) = (sig, m, decl) else { return Ok(None) };
    let h = head(part);
    let (first, second) = (m.get(&joined, "first"), m.get(&joined, "second"));
    if group(h, &sig, 1) != first || group(h, &sig, 2) != second || m.get(&joined, "table") != base {
        return Ok(None);
    }
    let mut all = part.clean.clone();
    all.extend(blank(header));
    if re(&format!(r"\b{b}\b")).find_all(&all).len() != 2 {
        return Ok(None);
    }
    let body = part.body();
    let pat = format!(r"\*\(u8 \*\)\(\*\({b} \+ \({} \* 4\)\) \+ {}\)", esc(first), esc(second));
    let Some(found) = re(&pat).search(body, 0) else { return Ok(None) };
    let start = part.opening + 1;
    let mut r = base.to_vec();
    r.push('[');
    r.extend_from_slice(first);
    r.extend(cs("]["));
    r.extend_from_slice(second);
    r.push(']');
    let (ds, de) = span(&decl, 1);
    Ok(Some(edit(&part.source, &[(ds, de, cs("u8 *")), (start + found[0].unwrap(), start + found[1].unwrap(), r)])))
}

fn case_byte_fix(part: &View, name: &[char], header: &[char], evidence: &[char], ev: &Caps) -> Built {
    let sig = re(&format!(r"\bs32\s+{}\((s32) ({IDENT})\)\s*$", esc(name))).search(head(part), 0);
    let sh = Shape::new(
        "
    if ((u32) ((@arg - @start) & 0xFF) >= @count) { goto @label; }
    return (@arg + @adjust) & 0xFF;
    @label: { return @arg & 0xFF; }
",
        &["start", "count", "adjust"],
    );
    let joined = words(part.body());
    let m = sh.matches(&joined);
    let (Some(sig), Some(m)) = (sig, m) else { return Ok(None) };
    let h = head(part);
    if group(h, &sig, 2) != m.get(&joined, "arg") {
        return Ok(None);
    }
    let mut scope = blank(header);
    scope.extend_from_slice(&part.clean[..sig[0].unwrap()]);
    scope.extend_from_slice(&part.clean[part.end.min(part.clean.len())..]);
    if re(&format!(r"\b{}\b", esc(name))).search(&scope, 0).is_some() {
        return Ok(None);
    }
    // evidence groups: start 1, count 2, name 3, adjust 4
    for (key, g) in [("start", 1), ("count", 2), ("adjust", 4)] {
        if int(m.get(&joined, key))? != dec(group(evidence, ev, g))? {
            return Ok(None);
        }
    }
    let (arg, st, ct, adj) = (t(m.get(&joined, "arg")), t(m.get(&joined, "start")), t(m.get(&joined, "count")), t(m.get(&joined, "adjust")));
    let fixed = cs(&format!(
        "\n    if ((u8)({arg} - {st}) < {ct}) {{\n        return (u8)({arg} + {adj});\n    }}\n    return (u8){arg};\n"
    ));
    let (ts, te) = span(&sig, 1);
    Ok(Some(edit(&part.source, &[(ts, te, cs("char")), (part.opening + 1, part.end - 1, fixed)])))
}

fn pointer_search_loop(part: &View, name: &[char], header: &[char], target: &[char], load: &Caps, load_text: &[char]) -> Option<Text> {
    let body = words(part.body());
    let template = |op: &str| {
        "
    s32 @test;
    s32 @index;
    s32 @found;
    void *@entry;
    @index = 0;
    @found = 0;
    do {
        @entry = *(((@index & 0xFFFF) * 4) + ((char *)&@base + @offset));
        if ((@entry != NULL) && (M2C_FIELD(@entry, s32 *, 4) == @arg)) { @found = 1; }
        @index += 1;
        @test = @found & 0xFF;
    } while ((@test == 0) & ((u32) (@index & 0xFFFF) < 0x800U));
    if (@test != 0) {
        M2C_FIELD(@entry, u8 *, 2) = (u8) (M2C_FIELD(@entry, u8 *, 2) OP 1);
    }
    return M2C_FIELD(@entry, u8 *, 2);
    "
        .replace("OP", op)
    };
    let mut found = None;
    for op in ["+", "-"] {
        let sh = Shape::new(&template(op), &["offset"]);
        if let Some(m) = sh.matches(&body) {
            found = Some((op, m));
            break;
        }
    }
    let (op, m) = found?;
    let lg = |g: usize| group(load_text, load, g);
    // load groups: result 1, star 2, index 3, base 4, offset 5
    if m.get(&body, "base") != lg(4) || m.get(&body, "index") != lg(3) || m.get(&body, "offset") != lg(5) || m.get(&body, "entry") != lg(1) {
        return None;
    }
    let arg = m.get(&body, "arg");
    if re(&format!(r"\bu8\s+{}\s*\(\s*s32\s+{}\s*\)\s*$", esc(name), esc(arg))).search(head(part), 0).is_none() {
        return None;
    }
    let keys = ["test", "index", "found", "entry", "base", "arg"];
    let vals: Vec<Text> = keys.iter().map(|k| m.get(&body, k).to_vec()).collect();
    let uniq: HashSet<&Text> = vals.iter().collect();
    if uniq.len() != keys.len() {
        return None;
    }
    let mut hay = part.source.clone();
    hay.push('\n');
    hay.extend_from_slice(header);
    let macros: HashSet<Text> = re_m(&format!(r"^\s*#\s*define\s+({IDENT})\b")).find_all(&hay).iter().map(|c| group(&hay, c, 1).to_vec()).collect();
    if vals.iter().any(|v| macros.contains(v)) {
        return None;
    }
    let original = slice(&part.source, part.opening + 1, part.end - 1);
    for mark in ["/*", "//", "#"] {
        let n = cs(mark);
        if original.windows(n.len()).any(|w| w == &n[..]) {
            return None;
        }
    }
    let tg = t(target);
    let delta = if op == "+" { "1" } else { "-1" };
    if !tg.contains("sltiu $v0, $v0, 2048") || !tg.contains(&format!("addiu $v0, $v0, {delta}")) {
        return None;
    }
    let g = |k: &str| t(m.get(&body, k));
    let (entry, index, found_v, base, offset, arg) = (g("entry"), g("index"), g("found"), g("base"), g("offset"), g("arg"));
    let new_body = format!(
        "
    void *{entry};
    u16 {index};
    s32 {found_v};
    {found_v} = 0;
    {index} = 0;
    do {{
        {entry} = *(void **)((char *)&{base} + {offset} + {index} * 4);
        if ({entry} != NULL && M2C_FIELD({entry}, s32 *, 4) == {arg})
            {found_v} = 1;
        {index} += 1;
    }} while (({found_v} & 0xFF) == 0 && {index} < 0x800);
    if (({found_v} & 0xFF) != 0)
        M2C_FIELD({entry}, u8 *, 2) = (u8) (M2C_FIELD({entry}, u8 *, 2) {op} 1);
    return M2C_FIELD({entry}, u8 *, 2);
"
    );
    Some(edit(&part.source, &[(part.opening + 1, part.end - 1, cs(&new_body))]))
}

fn loop_pointer_table(source: &[char], name: &[char], header: &[char], rows: &[Row], resolve: Resolve) -> R<Vec<(String, Text)>> {
    let Some(resolve) = resolve else { return Ok(vec![]) };
    let lefts: Vec<Text> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.1.clone()).collect();
    let target = join_nl(&normalized_integer_lines(&lefts).ok_or(())?);
    let evid = re(&format!(
        r"lui \$t1, %hi\(({IDENT})\)\naddiu \$t1, \$t1, %lo\(\1\)\nandi \$v0, \$a2, 65535\nsll \$v0, \$v0, 2\naddu \$v0, \$v0, \$t1\nlw \$a1, \(\$v0\)\nbeql \$a1, \$zero, \d+\naddiu \$a2, \$a2, 1\nlw \$v0, 4\(\$a1\)\nbeql \$v0, \$a0, \d+\naddiu \$t0, \$zero, 1"
    ))
    .search(&target, 0);
    let mut changes: Vec<(Text, Text)> = vec![];
    for r in rows.iter().filter(|r| r.0 != [' ']) {
        let n = normalized_integer_lines(&[r.1.clone(), r.2.clone()]).ok_or(())?;
        changes.push((n[0].clone(), n[1].clone()));
    }
    let want = (cs("lw $a1, ($v0)"), cs("lb $a1, ($v0)"));
    let Some(evid) = evid else { return Ok(vec![]) };
    if !changes.contains(&want) || changes.len() != 3 {
        return Ok(vec![]);
    }
    let Some(part) = part_for(source, name) else { return Ok(vec![]) };
    let body = part.body();
    let load_re = re(&format!(
        r"({IDENT}) = (\*)\(\(\(({IDENT}) & 0xFFFF\) \* 4\) \+ \(\(char \*\)&({IDENT}) \+ ({NUMBER})\)\);"
    ));
    let Some(load) = load_re.search(body, 0) else { return Ok(vec![]) };
    let result = group(body, &load, 1);
    let index = group(body, &load, 3);
    let whole = group(body, &load, 0);
    if re(&format!(r"\bvoid \*{}\s*;", esc(result))).search(body, 0).is_none()
        || re(&format!(r"\bdo\s*\{{[^{{}}]*{}", esc(whole))).search(body, 0).is_none()
        || re(&format!(r"\b{}\s*\+=\s*1;", esc(index))).search(body, 0).is_none()
        || re(&format!(r"\b{}\s*!=\s*NULL", esc(result))).search(body, 0).is_none()
    {
        return Ok(vec![]);
    }
    let Some(base) = lookup(resolve, group(body, &load, 4)) else { return Ok(vec![]) };
    let sum = base + int(group(body, &load, 5))?;
    if Some(sum) != lookup(resolve, group(&target, &evid, 1)) {
        return Ok(vec![]);
    }
    let pos = part.opening + 1 + span(&load, 2).1;
    let mut out = vec![("measured_masked_pointer_search".to_string(), edit(source, &[(pos, pos, cs("(void **)"))]))];
    if let Some(l) = pointer_search_loop(&part, name, header, &target, &load, body) {
        out.push(("measured_masked_pointer_loop".to_string(), l));
    }
    Ok(out)
}

fn join_nl(lines: &[Text]) -> Text {
    let mut out = vec![];
    for (k, l) in lines.iter().enumerate() {
        if k > 0 {
            out.push('\n');
        }
        out.extend_from_slice(l);
    }
    out
}

/// `variants(source, name, header, rows, *, resolve, flags)`; `Err(())`: `ni`.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[Row], resolve: Resolve, flags: &[Text]) -> R<Vec<(String, Text)>> {
    if rows.len() == 29 {
        return loop_pointer_table(source, name, header, rows, resolve);
    }
    if ![8, 10, 11, 13, 14].contains(&rows.len()) {
        return Ok(vec![]);
    }
    let changes: Vec<&Row> = rows.iter().filter(|r| r.0 != [' ']).collect();
    if changes.is_empty() {
        return Ok(vec![]);
    }
    let lefts: Vec<Text> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.1.clone()).collect();
    let target = join_nl(&normalized_integer_lines(&lefts).ok_or(())?);
    #[derive(PartialEq)]
    enum Kind {
        Mask,
        Sqrt,
        Store,
        Clear,
        Table,
        Case,
    }
    let mut chosen: Option<(&str, Kind, Caps)> = None;
    if changes.len() == 2 {
        if let Some(m) = fm(MASKS, &target) {
            let mut ok = true;
            for (register, c) in [2, 3].iter().zip(&changes) {
                if !c.2.is_empty() || norm1(&c.1)? != cs(&format!("andi $a{register}, $a{register}, 65535")) {
                    ok = false;
                    break;
                }
            }
            if ok {
                chosen = Some(("measured_shared_halfword_mask", Kind::Mask, m));
            }
        }
    }
    let flag = |f: &str| flags.iter().any(|x| *x == cs(f));
    if chosen.is_none() {
        if target == cs(SQRT) && flag("-ffast-math") && !flag("-fno-fast-math") {
            chosen = Some(("measured_early_integer_sqrt", Kind::Sqrt, vec![]));
        } else if let Some(m) = fm(&unsigned_store(), &target) {
            if changes.len() == 1 {
                let n = normalized_integer_lines(&[changes[0].1.clone(), changes[0].2.clone()]).ok_or(())?;
                if n == vec![cs("ori $v0, $zero, 65535"), cs("addiu $v0, $zero, -1")] {
                    chosen = Some(("measured_indexed_unsigned_halfword_store", Kind::Store, m));
                }
            }
        }
    }
    if chosen.is_none() {
        if let Some(m) = fm(&clear_loop(), &target) {
            if changes.len() == 1 && changes[0].1 == cs("sw $zero, ($v0)") && changes[0].2 == cs("sb $zero, ($v0)") {
                chosen = Some(("measured_word_clear_loop", Kind::Clear, m));
            }
        }
    }
    if chosen.is_none() {
        if let Some(m) = fm(&pointer_table(), &target) {
            let b = t(group(&target, &m, 1));
            if changes.len() == 1 && changes[0].1 == cs(&format!("lw $v0, %lo({b})($at)")) && changes[0].2 == cs(&format!("lb $v0, %lo({b})($at)")) {
                chosen = Some(("measured_byte_pointer_table", Kind::Table, m));
            }
        }
    }
    if chosen.is_none() && changes.len() == 4 {
        if let Some(m) = fm(&case_byte(), &target) {
            if group(&target, &m, 3) == name {
                chosen = Some(("measured_narrow_case_byte", Kind::Case, m));
            }
        }
    }
    let Some((family, kind, ev)) = chosen else { return Ok(vec![]) };
    let Some(part) = part_for(source, name) else { return Ok(vec![]) };
    let built = match kind {
        Kind::Mask => shared_mask(&part, name, header, &target, &ev)?,
        Kind::Sqrt => early_sqrt(&part, name, header)?,
        Kind::Store => unsigned_store_fix(&part, name, &target, &ev)?,
        Kind::Clear => word_clear(&part, name, resolve, &target, &ev)?,
        Kind::Table => pointer_table_fix(&part, name, header, &target, &ev)?,
        Kind::Case => case_byte_fix(&part, name, header, &target, &ev)?,
    };
    Ok(match built {
        Some(f) if !f.is_empty() => vec![(family.to_string(), f)],
        _ => vec![],
    })
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_kmc_scalar_shapes.variants" => {
            let rows: Vec<Row> = items(a[3])
                .iter()
                .map(|r| {
                    let p = items(r);
                    (text(p[0]), text(p[1]), text(p[2]))
                })
                .collect();
            let resolve: Option<Vec<(Text, i128)>> = if a[4] == "none" {
                None
            } else {
                Some(items(a[4]).iter().map(|kv| {
                    let p = items(kv);
                    (text(p[0]), p[1].parse::<i128>().unwrap())
                }).collect())
            };
            let flags: Vec<Text> = items(a[5]).iter().map(|f| text(f)).collect();
            Some(match variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows, resolve.as_deref(), &flags) {
                Ok(r) => list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
                Err(()) => "ni".into(),
            })
        }
        _ => None,
    }
}
