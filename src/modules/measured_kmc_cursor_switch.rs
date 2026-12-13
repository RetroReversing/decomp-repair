//! measured_kmc_cursor_switch.py: KMC drafts recovered where the diff exposes a cursor step or a split value lifetime.
//! `variants(source, name, header, rows)`: `rows` are the diff rows `(tag, wanted, have)`. Complete; `Err(())` (answered `ni`)
//! only where the Python raises (a hex number or `integer` literal Python's `int` reads in its own way, a non-ASCII digit
//! captured by `\d`).
use super::csource::blank;
use super::integer_repair_support::{edit, integer, view, View, IDENT, NUMBER};
use super::large_stack_drafts::shape;
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{close, finditer, re, rstrip, slice};
use super::wave3_m_util::{fullmatch, strip, Caps};
use super::{cs, escape};
use crate::pyre::Regex;

type Text = Vec<char>;
type R<T> = Result<T, ()>;
type Row = (Text, Text, Text);

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn e(t: &str) -> String {
    escape(&cs(t)).iter().collect()
}
fn ee(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// A match with its text and pattern, so groups are read by name.
struct Mt<'a> {
    t: &'a [char],
    c: Caps,
    re: Regex,
}
impl<'a> Mt<'a> {
    fn k(&self, n: &str) -> usize {
        *self.re.names.get(n).unwrap()
    }
    fn get(&self, n: &str) -> &'a [char] {
        let k = self.k(n);
        &self.t[self.c[2 * k].unwrap()..self.c[2 * k + 1].unwrap()]
    }
    fn span(&self, n: &str) -> (usize, usize) {
        let k = self.k(n);
        (self.c[2 * k].unwrap(), self.c[2 * k + 1].unwrap())
    }
    fn start(&self) -> usize {
        self.c[0].unwrap()
    }
    fn end(&self) -> usize {
        self.c[1].unwrap()
    }
}
fn search<'a>(p: &str, t: &'a [char]) -> Option<Mt<'a>> {
    let r = re(p);
    let c = r.search(t, 0)?;
    Some(Mt { t, c, re: r })
}
fn matchat<'a>(p: &str, t: &'a [char]) -> Option<Mt<'a>> {
    let r = re(p);
    let c = r.match_at(t, 0)?;
    Some(Mt { t, c, re: r })
}
fn full<'a>(p: &str, t: &'a [char]) -> Option<Mt<'a>> {
    let r = super::rx(&[&cs("(?:"), &cs(p), &cs(r")\Z")], 0);
    let c = r.match_at(t, 0)?;
    Some(Mt { t, c, re: r })
}
fn grp<'a>(t: &'a [char], c: &Caps, n: usize) -> &'a [char] {
    &t[c[2 * n].unwrap()..c[2 * n + 1].unwrap()]
}

/// `int(text)` of a `\d+` capture: ASCII digits only (anything else is Python's own reading: `ni`).
fn pint(t: &[char]) -> R<i128> {
    if t.is_empty() || !t.iter().all(|c| c.is_ascii_digit()) {
        return Err(());
    }
    st(t).parse::<i128>().map_err(|_| ())
}
fn num(t: &[char]) -> R<i128> {
    integer(t).ok_or(())
}

// ---------------------------------------------------------------------------------------------------- _cursor_advance_order

fn cursor_advance_order(source: &[char], name: &[char], rows: &[Row]) -> R<Option<Text>> {
    let step = format!(r"addiu (?P<reg>\$\w+), (?P=reg), (?P<stride>{NUMBER})");
    let mut strides: Vec<i128> = vec![];
    for k in 0..rows.len().saturating_sub(2) {
        let (first, middle, last) = (&rows[k], &rows[k + 1], &rows[k + 2]);
        if first.0 != cs("r") || last.0 != cs("r") || middle.0 != cs(" ") || (first.1.clone(), first.2.clone()) != (last.2.clone(), last.1.clone())
            || middle.1 != middle.2
        {
            continue;
        }
        let (Some(a), Some(b), Some(c)) = (full(&step, &first.1), full(&step, &middle.1), full(&step, &last.1)) else { continue };
        let regs = [a.get("reg"), b.get("reg"), c.get("reg")];
        if regs[0] == regs[1] || regs[0] == regs[2] || regs[1] == regs[2] {
            continue;
        }
        let amounts = [num(a.get("stride"))?, num(b.get("stride"))?, num(c.get("stride"))?];
        if amounts[0] == amounts[1] && amounts[1] == amounts[2] && !strides.contains(&amounts[0]) {
            strides.push(amounts[0]);
        }
    }
    if strides.len() != 1 {
        return Ok(None);
    }
    let Some(part) = view(source, name) else { return Ok(None) };
    let pointer = |label: &str| format!(r"(?P<{label}>{IDENT}) = \(s32 \*\) \(\(\(u8 \*\) (?P={label})\) \+ (?P<{label}_step>{NUMBER})\);");
    let pattern = format!(
        r"(?m)^(?P<indent>[ \t]+){}\n(?P=indent)(?P<scalar>{IDENT}) \+= (?P<scalar_step>{NUMBER});\n(?P=indent){}",
        pointer("first"),
        pointer("last")
    );
    let r = re(&pattern);
    let mut hits = vec![];
    for c in finditer(&r, &part.clean, part.opening + 1, part.end) {
        let m = Mt { t: &part.clean, c, re: re(&pattern) };
        let mut ok = true;
        for key in ["first_step", "scalar_step", "last_step"] {
            if num(m.get(key))? != strides[0] {
                ok = false;
            }
        }
        if ok {
            hits.push(m);
        }
    }
    if hits.len() != 1 {
        return Ok(None);
    }
    let hit = &hits[0];
    let names = [hit.get("first"), hit.get("scalar"), hit.get("last")];
    let body = part.body();
    let comment = re(r"/[*/]").search(slice(source, hit.start(), hit.end()), 0).is_some();
    if names[0] == names[1]
        || names[0] == names[2]
        || names[1] == names[2]
        || comment
        || [names[0], names[2]].iter().any(|v| re(&format!(r"(?m)^[ \t]*s32 \*{};", ee(v))).search(body, 0).is_none())
        || re(&format!(r"(?m)^[ \t]*(?:u8 \*|[su]32 ){};", ee(names[1]))).search(body, 0).is_none()
    {
        return Ok(None);
    }
    let offset = hit.span("first").0;
    let last = hit.span("last").0;
    let first_end = offset + source[offset..].iter().position(|&c| c == '\n').unwrap();
    Ok(Some(edit(
        source,
        &[(offset, first_end, source[last..hit.end()].to_vec()), (last, hit.end(), source[offset..first_end].to_vec())],
    )))
}

// ------------------------------------------------------------------------------------------- _separate_label_loop_cursor

fn separate_label_loop_cursor(source: &[char], name: &[char], header: &[char], rows: &[Row]) -> R<Option<Text>> {
    let changes: Vec<(&Text, &Text)> = rows.iter().filter(|r| r.0 != cs(" ")).map(|r| (&r.1, &r.2)).collect();
    if !(4 <= changes.len() && changes.len() <= 16) || rows.iter().any(|r| r.0 != cs(" ") && r.0 != cs("r")) {
        return Ok(None);
    }
    let incoming = r"move (\$\w+), (\$\w+)";
    let mut moved: Vec<(Text, Text)> = vec![];
    for (want, have) in &changes {
        let (Some(a), Some(b)) = (full(incoming, want), full(incoming, have)) else { continue };
        let (a1, a2) = (grp(want, &a.c, 1), grp(want, &a.c, 2));
        let (b1, b2) = (grp(have, &b.c, 1), grp(have, &b.c, 2));
        if a2 == b2 && a2 != &cs("$zero")[..] && a1 != b1 {
            moved.push((a1.to_vec(), b1.to_vec()));
        }
    }
    if moved.len() != 1 {
        return Ok(None);
    }
    let Some(part) = view(source, name) else { return Ok(None) };
    let (wanted, staged) = (ee(&moved[0].0), ee(&moved[0].1));
    let mut stride: Vec<Text> = vec![];
    for (left, right) in &changes {
        let Some(a) = full(&format!(r"addiu {wanted}, {wanted}, ({NUMBER})"), left) else { continue };
        let a1 = grp(left, &a.c, 1);
        if full(&format!(r"addiu {staged}, {staged}, {}", ee(a1)), right).is_some() {
            stride.push(a1.to_vec());
        }
    }
    if stride.len() != 1 {
        return Ok(None);
    }
    let local = "__repair_first_loop_cursor";
    let mut both = source.to_vec();
    both.extend_from_slice(header);
    if st(&both).contains(local) {
        return Ok(None);
    }
    let start_p = format!(r"(?m)^(?P<indent>[ \t]+)(?P<cursor>{IDENT})\s*=\s*(?P<base>{IDENT});\n[ \t]*(?P<label>{IDENT}):");
    let start = re(&start_p);
    let clean = &part.clean;
    let mut possible: Vec<Text> = vec![];
    for fc in finditer(&start, clean, part.opening + 1, part.end) {
        let first = Mt { t: clean, c: fc, re: re(&start_p) };
        let (cursor, label) = (first.get("cursor"), first.get("label"));
        let mut later: Option<Mt> = None;
        for lc in finditer(&start, clean, first.end(), part.end) {
            let l = Mt { t: clean, c: lc, re: re(&start_p) };
            if l.get("cursor") == cursor && l.get("base") == first.get("base") {
                later = Some(l);
                break;
            }
        }
        let Some(later) = later else { continue };
        let body = part.body();
        let goto = finditer(&re(&format!(r"\bgoto\s+{}\s*;", ee(label))), body, 0, body.len());
        if goto.len() != 1 {
            continue;
        }
        let tail = part.opening + 1 + goto[0][1].unwrap();
        let cur = ee(cursor);
        if !(first.end() < tail && tail < later.start()) || re(&format!(r"\b{cur}\b")).search(slice(clean, tail, later.start()), 0).is_some() {
            continue;
        }
        let declarations = re(&format!(r"(?m)^[ \t]*void\s*\*\s*{cur};[ \t]*\n"));
        let bind = finditer(&declarations, clean, part.opening + 1, first.start());
        if bind.len() != 1 {
            continue;
        }
        let lp = slice(clean, first.end(), tail);
        let steps = finditer(&re(&format!(r"\b{cur}\s*\+=\s*({NUMBER});")), lp, 0, lp.len());
        if steps.len() != 1 {
            continue;
        }
        if num(grp(lp, &steps[0], 1))? != num(&stride[0])? || re(&format!(r"(?&)\s*{cur}\b")).search(lp, 0).is_some() {
            continue;
        }
        if re(&format!(r"\bgoto\s+(?!{}\b){IDENT}|(?m:^[ \t]*{IDENT}:)", ee(label))).search(lp, 0).is_some() {
            continue;
        }
        let read = re(&format!(r"(?<![.>\w]){cur}\b"));
        let mut edits: Vec<(usize, usize, Text)> =
            finditer(&read, clean, first.start(), tail).iter().map(|m| (m[0].unwrap(), m[1].unwrap(), cs(local))).collect();
        let b_end = bind[0][1].unwrap();
        edits.push((b_end, b_end, cs(&format!("{}void *{local};\n", st(first.get("indent"))))));
        possible.push(edit(source, &edits));
    }
    Ok(if possible.len() == 1 { possible.pop() } else { None })
}

// ---------------------------------------------------------------------------------------------------------------- sources

const SWAP: &str = r"addiu \$sp, \$sp, -24\nsw \$ra, 16\(\$sp\)\nlw \$v1, (?P<pending>\d+)\(\$a0\)\nbeqz \$v1, 32\nmove \$a1, \$a0\nlw \$v0, (?P<current>\d+)\(\$a0\)\nsw \$v1, (?P=current)\(\$a0\)\nsw \$v0, (?P=pending)\(\$a0\)\njal (?P<call>IDENT_)\nlw \$a0, (?P=current)\(\$a1\)\nlw \$ra, 16\(\$sp\)\njr \$ra\naddiu \$sp, \$sp, 24";
const SWAP_SOURCE: &str = "
    s32 @saved;
    s32 @next;
    @next = M2C_FIELD(@obj, s32 *, @pending);
    if (@next != 0) {
        @saved = M2C_FIELD(@obj, s32 *, @current);
        M2C_FIELD(@obj, s32 *, @current) = @next;
        M2C_FIELD(@obj, s32 *, @pending) = @saved;
    }
    @call(M2C_FIELD(@obj, s32 *, @current), @obj);
";
const CURSOR: &str = r"addiu \$sp, \$sp, -32\nsw \$s1, 20\(\$sp\)\nmove \$s1, \$a0\nsw \$s0, 16\(\$sp\)\nmove \$s0, \$a1\nsw \$ra, 24\(\$sp\)\nlbu \$a0, \(\$s0\)\njal (?P<call>IDENT_)\naddiu \$s0, \$s0, 1\nmove \$v1, \$v0\nsb \$v1, (?P<field>\d+)\(\$s1\)\nlbu \$a0, \(\$s0\)\naddiu \$v0, \$s0, 1\naddu \$v1, \$v1, \$a0\nsb \$v1, (?P=field)\(\$s1\)\nlw \$ra, 24\(\$sp\)\nlw \$s1, 20\(\$sp\)\nlw \$s0, 16\(\$sp\)\njr \$ra\naddiu \$sp, \$sp, 32";
const CURSOR_SOURCE: &str = "
    s8 @value;
    @value = @call(M2C_FIELD(@input, u8 *, 0));
    M2C_FIELD(@obj, s8 *, @field) = @value;
    M2C_FIELD(@obj, s8 *, @field) = (s8) (@value + M2C_FIELD(@input, u8 *, 1));
    return @input + 1 + 1;
";
const SWITCH: &str = r"addiu \$v1, \$zero, 1\naddiu \$v0, \$zero, 1\nbeq \$a2, \$v0, 68\nsllv \$v1, \$v1, \$a1\nslti \$v0, \$a2, 2\nbeql \$v0, \$zero, 44\naddiu \$v0, \$zero, 2\nbeql \$a2, \$zero, 60\nnor \$v0, \$zero, \$v1\nj (?P<name>IDENT_)\+72\nnop\nbeql \$a2, \$v0, 72\nxor \$a0, \$a0, \$v1\nj (?P=name)\+72\nnop\nj (?P=name)\+72\nand \$a0, \$a0, \$v0\nor \$a0, \$a0, \$v1\njr \$ra\nmove \$v0, \$a0";
const SWITCH_SOURCE: &str = "
    s32 @mask;
    s32 @value;
    @value = @input;
    @mask = 1 << @bit;
    switch (@mode) {
    case 0: @value &= ~@mask; break;
    case 2: @value ^= @mask; break;
    case 1: @value |= @mask; break;
    }
    return @value;
";
const ELSE_CALL: &str = r"lui \$v0, %hi\((?P<flag>IDENT_)\)\nlbu \$v0, %lo\((?P=flag)\)\(\$v0\)\nbnez \$v0, 108\naddiu \$a0, \$zero, 1\njal (?P<prepare>IDENT_)\naddiu \$a1, \$s0, (?P<first>\d+)\naddiu \$a0, \$s0, (?P<second>\d+)\njal (?P<other>IDENT_)\nmove \$s0, \$v0\nlui \$a1, %hi\((?P<table>IDENT_)\)\naddiu \$a1, \$a1, %lo\((?P=table)\)\njal (?P<finish>IDENT_)\nmove \$a0, \$s0\nj (?P<name>IDENT_)\+116\nnop\njal (?P<call>IDENT_)\nnop\nlw \$ra, 20\(\$sp\)\nlw \$s0, 16\(\$sp\)\njr \$ra\naddiu \$sp, \$sp, 24$";
const EARLY_CALL: &str = r"beqz \$v0, (?P<next>\d+)\naddiu \$a0, \$zero, (?P<code>\d+)\nlui \$v0, %hi\((?P<global>IDENT_)\)\nlw \$v0, %lo\((?P=global)\)\(\$v0\)\nlhu \$v1, (?P<field>\d+)\(\$v0\)\naddiu \$v0, \$zero, (?P<guard>\d+)\nbeq \$v1, \$v0, (?P=next)\naddiu \$a0, \$zero, (?P=code)\njal (?P<call>IDENT_)\nnop\nj (?P<name>IDENT_)\+\d+\nnop";

fn id(p: &str) -> String {
    p.replace("IDENT_", IDENT)
}

fn else_source() -> String {
    format!(
        r"if \((?P<flag>{IDENT}) == 0\) \{{\s*(?P<handle>{IDENT}) = (?P<prepare>{IDENT})\(1, (?P<input>{IDENT}) \+ (?P<first>{NUMBER})\);\s*(?P<other>{IDENT})\((?P=input) \+ (?P<second>{NUMBER})\);\s*(?P<finish>{IDENT})\((?P=handle), &(?P<table>{IDENT})\);(?P<tail>\s*return;\s*\}}\s*(?P<call>{IDENT})\(1\);)\s*$"
    )
}
fn early_source() -> String {
    format!(
        r"^\s*(?:(?:s32 |void \*){IDENT};\s*)*if \(\(\({IDENT} != 0\) \|\| \({IDENT} != 0\) \|\| \({IDENT} != 0\)\) && \(M2C_FIELD\(M2C_FIELD\(&{IDENT}, void \*\*, {NUMBER}\), u16 \*, (?P<field>{NUMBER})\) != (?P<guard>{NUMBER})\)\) \{{\s*(?P<call>{IDENT})\((?P<arg>{NUMBER})\);\s*return;\s*\}}"
    )
}

/// `_prototype`: the `(ret, args)` spans of the callee's declaration before the function.
fn prototype(part: &View, header: &[char], callee: &[char], parameter_types: &str, result_type: &str) -> Option<((usize, usize), (usize, usize))> {
    let c = ee(callee);
    let head = slice(&part.clean, 0, part.opening);
    let d = search(&format!(r"(?m)^[ \t]*(?P<ret>{result_type})\s+{c}\((?P<args>{parameter_types})\);"), head)?;
    let mut all = part.clean.clone();
    all.extend(blank(header));
    if re(&format!(r"\b{c}\b")).find_all(&all).len() != 2 {
        return None;
    }
    Some((d.span("ret"), d.span("args")))
}

fn swap(part: &View, name: &[char], header: &[char], target: &Mt, body: &Mt) -> R<Option<Text>> {
    let base = "__repair_swap_base";
    let call = target.get("call");
    let head = slice(&part.clean, 0, part.opening);
    let Some(sig) = search(&format!(r"\bvoid\s+{}\(void \*({IDENT})\)\s*$", ee(name)), head) else { return Ok(None) };
    let mut both = part.source.clone();
    both.extend_from_slice(header);
    if grp(head, &sig.c, 1) != body.get("obj") || body.get("call") != call || call == name || st(&both).contains(base) {
        return Ok(None);
    }
    for key in ["pending", "current"] {
        if num(body.get(key))? != pint(target.get(key))? {
            return Ok(None);
        }
    }
    let Some((_, args)) = prototype(part, header, call, r"s32, void \*", "M2C_UNK|s32|void") else { return Ok(None) };
    let (obj, saved, next) = (body.get("obj"), body.get("saved"), body.get("next"));
    if obj == saved || obj == next || saved == next {
        return Ok(None);
    }
    let current = format!("M2C_FIELD({base}, s32 *, {})", st(body.get("current")));
    let pending = format!("M2C_FIELD({base}, s32 *, {})", st(body.get("pending")));
    let (next_value, saved, obj, call) = (st(next), st(saved), st(obj), st(call));
    let fixed = format!(
        "
    void *{base} = {obj};
    s32 {saved};
    s32 {next_value};

    {next_value} = {pending};
    if ({next_value} != 0) {{
        {saved} = {current};
        {current} = {next_value};
        {pending} = {saved};
    }}
    {call}({current});
"
    );
    Ok(Some(edit(&part.source, &[(args.0, args.1, cs("s32")), (part.opening + 1, part.end - 1, cs(&fixed))])))
}

fn cursor(part: &View, name: &[char], header: &[char], target: &Mt, body: &Mt) -> R<Option<Text>> {
    let (obj, cur, value, call) = (body.get("obj"), body.get("input"), body.get("value"), body.get("call"));
    let head = slice(&part.clean, 0, part.opening);
    let Some(sig) = search(&format!(r"\bvoid\s*\*\s*{}\(void \*({IDENT}),\s*(?P<type>void \*)({IDENT})\)\s*$", ee(name)), head) else {
        return Ok(None);
    };
    let distinct = {
        let all = [name, obj, cur, value, call];
        (0..5).all(|i| (i + 1..5).all(|j| all[i] != all[j]))
    };
    if (grp(head, &sig.c, 1), grp(head, &sig.c, 3)) != (obj, cur) || call != target.get("call") {
        return Ok(None);
    }
    if num(body.get("field"))? != pint(target.get("field"))? || !distinct {
        return Ok(None);
    }
    let mut hay = slice(&part.clean, 0, sig.start()).to_vec();
    hay.extend_from_slice(slice(&part.clean, part.end, part.clean.len()));
    hay.extend(blank(header));
    if re(&format!(r"\b{}\b", ee(name))).search(&hay, 0).is_some() {
        return Ok(None);
    }
    let Some((ret, args)) = prototype(part, header, call, "u8", "s8") else { return Ok(None) };
    let (obj, cursor, value, call, f) = (st(obj), st(cur), st(value), st(call), st(body.get("field")));
    let field = format!("M2C_FIELD({obj}, s8 *, {f})");
    let fixed = format!(
        "
    int {value} = {call}(*{cursor}++);
    {field} = {value};
    {value} += *{cursor};
    {field} = {value};
    return {cursor} + 1;
"
    );
    Ok(Some(edit(
        &part.source,
        &[(ret.0, ret.1, cs("int")), (args.0, args.1, cs("int")), (sig.span("type").0, sig.span("type").1, cs("u8 *")), (part.opening + 1, part.end - 1, cs(&fixed))],
    )))
}

fn switch(part: &View, name: &[char], body: &Mt) -> R<Option<Text>> {
    let head = slice(&part.clean, 0, part.opening);
    let Some(sig) = search(&format!(r"\bs32\s+{}\(s32 ({IDENT}), s32 ({IDENT}), s32 ({IDENT})\)\s*$", ee(name)), head) else { return Ok(None) };
    let (mask, value) = (body.get("mask"), body.get("value"));
    let roles = ["input", "bit", "mode"];
    let all = [mask, value, body.get("input"), body.get("bit"), body.get("mode")];
    let distinct = (0..5).all(|i| (i + 1..5).all(|j| all[i] != all[j]));
    if (1..=3).any(|k| grp(head, &sig.c, k) != body.get(roles[k - 1])) || !distinct {
        return Ok(None);
    }
    let pb = part.body();
    let Some(position) = search(&format!(r"(?m)^(?P<indent>[ \t]*){}\s*=", ee(value)), pb) else { return Ok(None) };
    let Some(shift) = search(&format!(r"\b{}\s*=\s*(?P<literal>1)\s*<<", ee(mask)), pb) else { return Ok(None) };
    let start = part.opening + 1;
    let lit = shift.span("literal");
    let mut ins = position.get("indent").to_vec();
    ins.extend(cs(&format!("{} = 1;\n", st(mask))));
    Ok(Some(edit(&part.source, &[(start + position.start(), start + position.start(), ins), (start + lit.0, start + lit.1, mask.to_vec())])))
}

fn else_call(part: &View, header: &[char], target: &Mt, body: &Mt) -> R<Option<Text>> {
    let pb = part.body();
    let prefix = &pb[..body.start()];
    let count = |c: char| prefix.iter().filter(|&&x| x == c).count();
    if !rstrip(prefix).ends_with(&[';']) || count('{') != count('}') {
        return Ok(None);
    }
    for key in ["flag", "prepare", "other", "finish", "table", "call"] {
        if body.get(key) != target.get(key) {
            return Ok(None);
        }
    }
    for key in ["first", "second"] {
        if num(body.get(key))? != pint(target.get(key))? {
            return Ok(None);
        }
    }
    let callee = target.get("call");
    let Some((_, args)) = prototype(part, header, callee, "M2C_UNK|s32|int", "M2C_UNK|s32|void") else { return Ok(None) };
    let start = part.opening + 1;
    let tail = body.span("tail");
    let text = format!("\n    }} else {{\n        {}();\n    }}", st(callee));
    Ok(Some(edit(&part.source, &[(args.0, args.1, cs("void")), (start + tail.0, start + tail.1, cs(&text))])))
}

fn early_call(source: &[char], name: &[char], header: &[char], rows: &[Row]) -> R<Vec<(Text, Text)>> {
    if !(30 <= rows.len() && rows.len() <= 160) {
        return Ok(vec![]);
    }
    let mut changes: Vec<Vec<Text>> = vec![];
    for r in rows.iter().filter(|r| r.0 != cs(" ")) {
        changes.push(normalized_integer_lines(&[r.1.clone(), r.2.clone()]).ok_or(())?);
    }
    if changes.len() != 1 || changes[0][0] != cs("nop") {
        return Ok(vec![]);
    }
    let lefts: Vec<Text> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.1.clone()).collect();
    let target = join(&normalized_integer_lines(&lefts).ok_or(())?);
    let Some(ev) = search(&id(EARLY_CALL), &target) else { return Ok(vec![]) };
    if ev.get("name") != name || ev.get("call") == name || changes[0][1] != cs(&format!("addiu $a0, $zero, {}", st(ev.get("code")))) {
        return Ok(vec![]);
    }
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let pb = part.body();
    let Some(draft) = matchat(&early_source(), pb) else { return Ok(vec![]) };
    if draft.get("call") != ev.get("call") || num(draft.get("arg"))? != pint(ev.get("code"))? {
        return Ok(vec![]);
    }
    for key in ["field", "guard"] {
        if num(draft.get(key))? != pint(ev.get(key))? {
            return Ok(vec![]);
        }
    }
    let Some((_, args)) = prototype(&part, header, ev.get("call"), "M2C_UNK|s32|int", "M2C_UNK|s32|void") else { return Ok(vec![]) };
    let start = part.opening + 1;
    let arg = draft.span("arg");
    let fixed = edit(source, &[(args.0, args.1, cs("void")), (start + arg.0, start + arg.1, vec![])]);
    Ok(vec![(cs("measured_guard_exit_without_inferred_argument"), fixed)])
}

fn join(lines: &[Text]) -> Text {
    let mut out = vec![];
    for (i, l) in lines.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        out.extend_from_slice(l);
    }
    out
}

/// `variants(source, name, header, rows)`.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[Row]) -> R<Vec<(Text, Text)>> {
    if let Some(fixed) = cursor_advance_order(source, name, rows)? {
        if !fixed.is_empty() {
            return Ok(vec![(cs("measured_cursor_advance_order"), fixed)]);
        }
    }
    if let Some(fixed) = separate_label_loop_cursor(source, name, header, rows)? {
        if !fixed.is_empty() {
            return Ok(vec![(cs("measured_label_loop_cursor"), fixed)]);
        }
    }
    if ![14, 20, 21, 33].contains(&rows.len()) {
        return early_call(source, name, header, rows);
    }
    let changes: Vec<(&Text, &Text)> = rows.iter().filter(|r| r.0 != cs(" ")).map(|r| (&r.1, &r.2)).collect();
    let lefts: Vec<Text> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.1.clone()).collect();
    let target = join(&normalized_integer_lines(&lefts).ok_or(())?);
    let has = |l: &str, r: &str| changes.iter().any(|(a, b)| **a == cs(l) && **b == cs(r));
    #[derive(PartialEq)]
    enum Kind {
        Swap,
        Cursor,
        Switch,
        Else,
    }
    let swap_re = id(SWAP);
    let cursor_re = id(CURSOR);
    let switch_re = id(SWITCH);
    let else_re = id(ELSE_CALL);
    let (family, kind, m): (&str, Kind, Mt) = if let Some(m) = full(&swap_re, &target).filter(|_| changes.len() == 7 && has("", "move $a1, $a0")) {
        ("measured_swap_then_field_call", Kind::Swap, m)
    } else if let Some(m) = full(&cursor_re, &target).filter(|_| changes.len() == 5 && has("addiu $s0, $s0, 1", "")) {
        ("measured_two_byte_call_cursor", Kind::Cursor, m)
    } else if let Some(m) = full(&switch_re, &target).filter(|m| {
        m.get("name") == name && changes.len() == 9 && has("addiu $v1, $zero, 1", "") && has("sllv $v1, $v1, $a1", "sllv $v1, $v0, $a1")
    }) {
        ("measured_switch_mask_initializer", Kind::Switch, m)
    } else if let Some(m) = (if changes.len() == 1 && *changes[0].0 == cs("nop") && *changes[0].1 == cs("addiu $a0, $zero, 1") {
        search(&else_re, &target).filter(|m| m.get("name") == name)
    } else {
        None
    }) {
        ("measured_guarded_no_argument_call", Kind::Else, m)
    } else {
        return early_call(source, name, header, rows);
    };
    let Some(mut part) = view(source, name) else { return Ok(vec![]) };
    let Some(end) = close(&part.clean, part.opening, '{', '}') else { return Ok(vec![]) };
    part.end = end;
    let pb = part.body().to_vec();
    let fixed = match kind {
        Kind::Else => match search(&else_source(), &pb) {
            Some(body) => else_call(&part, header, &m, &body)?,
            None => None,
        },
        _ => {
            let joined: Text = {
                let mut w = vec![];
                for x in pb.split(|c| crate::scan::py_isspace(*c)).filter(|x| !x.is_empty()) {
                    if !w.is_empty() {
                        w.push(' ');
                    }
                    w.extend_from_slice(x);
                }
                w
            };
            let (template, numbers): (&str, &[&str]) = match kind {
                Kind::Swap => (SWAP_SOURCE, &["pending", "current"]),
                Kind::Cursor => (CURSOR_SOURCE, &["field"]),
                _ => (SWITCH_SOURCE, &[]),
            };
            let r = shape(template, numbers);
            match r.match_at(&joined, 0) {
                Some(c) => {
                    let body = Mt { t: &joined, c, re: r };
                    match kind {
                        Kind::Swap => swap(&part, name, header, &m, &body)?,
                        Kind::Cursor => cursor(&part, name, header, &m, &body)?,
                        _ => switch(&part, name, &body)?,
                    }
                }
                None => None,
            }
        }
    };
    let _ = (strip, fullmatch);
    Ok(match fixed {
        Some(f) if !f.is_empty() => vec![(cs(family), f)],
        _ => vec![],
    })
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_kmc_cursor_switch.variants" => {
            let rows: Vec<Row> = items(a[3])
                .iter()
                .map(|r| {
                    let p = items(r);
                    (text(p[0]), text(p[1]), text(p[2]))
                })
                .collect();
            Some(variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows).map_or("ni".into(), |v| list(&v, |(f, t)| tuple(&[s(f), s(t)]))))
        }
        _ => None,
    }
}
