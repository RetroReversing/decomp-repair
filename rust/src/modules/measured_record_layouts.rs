//! measured_record_layouts.py: measured KMC record scans and repeated layout stores.
//! A Python exception (`int` refusing a literal, `str.index` failing) or a value beyond `i128` is `ni`.
use super::csource::blank;
use super::integer_repair_support::{calls, edit, integer, view, View, IDENT, NUMBER};
use super::mips_return_paths::graph;
use super::passthrough_argument_repairs::entry_a0_reaches;
use super::pattern_repairs::{close, finditer, re, re_m, slice};
use super::{cs, escape};
use crate::pyre::Regex;
use crate::scan::py_isspace;

type Text = Vec<char>;
type Hit = Vec<Option<usize>>;
type Row = (Text, Text, Text);
type R<T> = Result<T, ()>;

fn pat(p: &str) -> String {
    p.replace("@I", IDENT).replace("@N", NUMBER)
}
fn full(p: &str) -> Regex {
    re(&format!("(?:{})\\Z", pat(p)))
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn is(t: &[char], s: &str) -> bool {
    t.iter().copied().eq(s.chars())
}
fn has(hay: &[char], s: &str) -> bool {
    super::pattern_repairs::contains(hay, s)
}
fn words(t: &[char]) -> Text {
    t.split(|c| py_isspace(*c)).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(&' ')
}
/// A matched pattern with its named groups.
struct Cap<'a> {
    t: &'a [char],
    m: Hit,
    rx: Regex,
}
impl<'a> Cap<'a> {
    fn new(rx: &Regex, t: &'a [char], m: Hit) -> Cap<'a> {
        Cap { t, m, rx: rx.clone() }
    }
    fn n(&self, name: &str) -> &'a [char] {
        let k = self.rx.names[name];
        &self.t[self.m[2 * k].unwrap()..self.m[2 * k + 1].unwrap()]
    }
    fn span(&self, name: &str) -> (usize, usize) {
        let k = self.rx.names[name];
        (self.m[2 * k].unwrap(), self.m[2 * k + 1].unwrap())
    }
    fn i(&self, name: &str) -> R<i128> {
        integer(self.n(name)).ok_or(())
    }
}
fn fullmatch<'a>(p: &str, t: &'a [char]) -> Option<Cap<'a>> {
    let rx = full(p);
    rx.match_at(t, 0).map(|m| Cap::new(&rx, t, m))
}
fn num(t: &[char]) -> R<i128> {
    integer(t).ok_or(())
}
fn g<'a>(t: &'a [char], m: &Hit, k: usize) -> &'a [char] {
    &t[m[2 * k].unwrap()..m[2 * k + 1].unwrap()]
}

const RECORD_SCAN: &str = r"andi \$a1, \$a1, (?P<mask>@N)\nsll \$v0, \$a1, (?P<shift1>@N)\nlw \$v1, (?P<table>@N)\(\$a0\)\naddu \$v0, \$v0, \$a1\nsll \$v0, \$v0, (?P<shift2>@N)\naddu \$t1, \$v1, \$v0\nlbu \$v0, (?P<count>@N)\(\$t1\)\nlw \$a1, (?P<records>@N)\(\$t1\)\nbeqz \$v0, \S+\n(?:move \$t0, \$zero|addu \$t0, \$zero, \$zero)\naddiu \$a0, \$a1, (?P<value>@N)\nlw \$v0, (?:0x0|0)?\(\$a1\)\nbnel \$v0, \$a2, \S+\naddiu \$t0, \$t0, (?P<one>@N)\nlb \$v0, -(?P<flag>@N)\(\$a0\)\nbnel \$v0, \$zero, \S+\naddiu \$t0, \$t0, (?P=one)\nj \S+\nsw \$a3, (?:0x0|0)?\(\$a0\)\naddiu \$a0, \$a0, (?P<step>@N)\nlbu \$v1, (?P=count)\(\$t1\)\nandi \$v0, \$t0, (?P=mask)\nsltu \$v0, \$v0, \$v1\nbnez \$v0, \S+\naddiu \$a1, \$a1, (?P=step)\njr \$ra\nnop";

fn record_scan(part: &View, name: &[char], header: &[char], asm: &[char]) -> R<Option<Text>> {
    let mut both = part.source.clone();
    both.extend_from_slice(header);
    if has(&both, "__repair_scan_") {
        return Ok(None);
    }
    let Some((instructions, edges)) = graph(asm, &[])? else { return Ok(None) };
    let mut edges = edges.clone();
    edges.sort();
    if edges != [(8, 25), (12, 19), (15, 19), (17, 25), (23, 11)] {
        return Ok(None);
    }
    let joined: Text = instructions.iter().map(|r| words(r)).collect::<Vec<_>>().join(&'\n');
    let Some(target) = fullmatch(RECORD_SCAN, &joined) else { return Ok(None) };
    if target.i("one")? != 1 || !["shift1", "shift2"].iter().try_fold(true, |a, k| target.i(k).map(|v| a && (0..=8).contains(&v)))? {
        return Ok(None);
    }
    let e = st(&escape(name));
    let sig_rx = re(&pat(&format!(r"\bvoid\s+{e}\(void \*(@I), s32 (@I), s32 (@I), s32 (@I)\)\s*$")));
    let Some(sig) = sig_rx.search(slice(&part.clean, 0, part.opening), 0) else { return Ok(None) };
    let Some(end) = close(&part.clean, part.opening, '{', '}').filter(|&c| c != 0) else { return Ok(None) };
    let sg: Vec<Text> = (1..=4).map(|k| g(&part.clean, &sig, k).to_vec()).collect();
    let (obj, entry_index, key, value) = (st(&sg[0]), st(&sg[1]), st(&sg[2]), st(&sg[3]));
    let body = r"\s*(?P<type>s32|char) \*(?P<record>@I);\s*s32 (?P<i>@I);\s*void \*(?P<entry>@I);\s*void \*(?P<cell>@I);\s*(?P<lookup>(?P=entry) = M2C_FIELD\(<<OBJ>>, s32 \*, (?P<table>@N)\) \+ \(\(<<IDX>> & (?P<mask>@N)\) \* (?P<stride>@N)\);)\s*(?P<records_line>(?P=record) = M2C_FIELD\((?P=entry), s32 \*\*, (?P<records>@N)\);)\s*(?P=i) = 0;\s*if \((?P<limit>M2C_FIELD\((?P=entry), u8 \*, (?P<count>@N)\)) != 0\) \{\s*(?P=cell) = (?P=record) \+ (?P<value>@N);\s*(?P<loop>@I):\s*if \(\*(?P=record) != <<KEY>>\) \{\s*(?P=i) \+= 1;\s*goto (?P<advance>@I);\s*\}\s*if \((?P<flag_expr>M2C_FIELD\((?P=cell), s8 \*, -(?P<flag>@N)\)) != 0\) \{\s*(?P=i) \+= 1;\s*(?P=advance):\s*(?P=cell) \+= (?P<step>@N);\s*(?P=record) \+= (?P=step);\s*if \(\(u32\) \((?P=i) & (?P=mask)\) >= \(u8\) (?P=limit)\) \{\s*\} else \{\s*goto (?P=loop);\s*\}\s*\} else \{\s*(?P<store>M2C_FIELD\((?P=cell), s32 \*, (?:0x0|0)\) = <<VAL>>;)\s*\}\s*\}\s*"
        .replace("<<OBJ>>", &obj)
        .replace("<<IDX>>", &entry_index)
        .replace("<<KEY>>", &key)
        .replace("<<VAL>>", &value);
    let inner = slice(&part.clean, part.opening + 1, end - 1);
    let Some(source) = fullmatch(&body, inner) else { return Ok(None) };
    let stride = ((1i128 << target.i("shift1")?) + 1) << target.i("shift2")?;
    let mut roles: Vec<Text> = ["record", "i", "entry", "cell"].iter().map(|k| source.n(k).to_vec()).collect();
    roles.extend(sg.iter().cloned());
    roles.sort();
    roles.dedup();
    if roles.len() != 8 || source.n("loop") == source.n("advance") || source.i("stride")? != stride {
        return Ok(None);
    }
    for k in ["table", "mask", "records", "count", "value", "flag", "step"] {
        if source.i(k)? != target.i(k)? {
            return Ok(None);
        }
    }
    let (record, i, entry, cell) = (st(source.n("record")), st(source.n("i")), st(source.n("entry")), st(source.n("cell")));
    let (limit, step, mask) = (st(source.n("limit")), st(source.n("step")), st(source.n("mask")));
    let replacement = format!(
        "
    s32 __repair_scan_key;
    char *{record};
    s32 {i};
    void *{entry};
    void *{cell};

    {lookup}
    __repair_scan_key = {key};
    {records_line}
    {i} = 0;
    if ({limit} == 0) goto __repair_scan_done;
    {cell} = {record} + {value_s};
__repair_scan_loop:
    if (*(s32 *){record} == __repair_scan_key) goto __repair_scan_flag;
    {i} += 1;
    goto __repair_scan_advance;
__repair_scan_flag:
    if ({flag_expr} == 0) goto __repair_scan_store;
    {i} += 1;
    goto __repair_scan_advance;
__repair_scan_store:
    {store}
    return;
__repair_scan_advance:
    {cell} += {step};
    {record} += {step};
    if ((u32)({i} & {mask}) < (u8){limit}) goto __repair_scan_loop;
__repair_scan_done:
    return;
",
        lookup = st(source.n("lookup")),
        records_line = st(source.n("records_line")),
        value_s = st(source.n("value")),
        flag_expr = st(source.n("flag_expr")),
        store = st(source.n("store")),
    );
    Ok(Some(edit(&part.source, &[(part.opening + 1, end - 1, cs(&replacement))])))
}

fn stage_layout(part: &View, name: &[char], header: &[char], rows: &[Row], asm: &[char]) -> R<Option<Text>> {
    let mut both = part.source.clone();
    both.extend_from_slice(header);
    if has(&both, "__repair_layout_") {
        return Ok(None);
    }
    let changes: Vec<usize> = (0..rows.len()).filter(|&i| !is(&rows[i].0, " ")).collect();
    if changes.len() != 2 && changes.len() != 3 {
        return Ok(None);
    }
    let (read, moved) = (changes[0], changes[1]);
    if moved != read + 3 || !(2 <= read && read + 6 < rows.len()) || !rows[read].2.is_empty() || !rows[moved].1.is_empty() {
        return Ok(None);
    }
    let field = fullmatch(r"lw \$v0, (?P<in>@N)\(\$v1\)", &rows[read].1);
    let offset = fullmatch(r"lw \$v1, (?P<base>@N)\(\$a0\)", &rows[read - 1].1);
    let reset = fullmatch(r"sw \$zero, %lo\((?P<symbol>@I)\)\(\$at\)", &rows[read + 2].1);
    let add = fullmatch(r"addiu \$v0, \$v0, (?P<add>@N)", &rows[moved + 1].1);
    let output = fullmatch(r"sw \$v0, (?P<out>@N)\(\$v1\)", &rows[moved + 2].1);
    let (Some(field), Some(offset), Some(reset), Some(add), Some(output)) = (field, offset, reset, add, output) else { return Ok(None) };
    let mut hi = cs("lui $at, %hi(");
    hi.extend_from_slice(reset.n("symbol"));
    hi.push(')');
    if rows[moved].2 != rows[read].1 || rows[read + 1].1 != hi {
        return Ok(None);
    }
    let target: Vec<&Text> = rows.iter().map(|r| &r.1).filter(|t| !t.is_empty()).collect();
    let mut literals = vec![];
    for row in &target {
        if let Some(c) = fullmatch(r"addiu \$a1, \$zero, (?P<n>@N)", row) {
            literals.push(c.i("n"));
        }
    }
    if literals.len() != 1 {
        return Ok(None);
    }
    let literal = literals[0].clone()?;
    if target.iter().filter(|r| r.starts_with(&cs("sw $a1, "))).count() != 3
        || target.iter().filter(|r| is(r, "subu $v0, $a1, $v0") || is(r, "subu $a1, $a1, $v0")).count() != 2
    {
        return Ok(None);
    }
    let e = st(&escape(name));
    let Some(sm) = fullmatch_search(&pat(&format!(r"\bvoid\s+{e}\(void \*(@I)\)\s*$")), slice(&part.clean, 0, part.opening)) else { return Ok(None) };
    let arg = st(g(&part.clean, &sm, 1));
    let block = part.body();
    let begin = part.opening + 1;
    let seq_rx = re_m(&pat(&format!(
        r"^(?P<pad>[ \t]*)(?P<ptr>@I) = M2C_FIELD\({arg}, void \*\*, (?P<base>@N)\);\n(?P=pad)M2C_FIELD\(&@I, s32 \*, @N\) = 0;\n(?P=pad)M2C_FIELD\((?P=ptr), s32 \*, (?P<out>@N)\) = \(s32\) \((?P<field>M2C_FIELD\((?P=ptr), s32 \*, (?P<in>@N)\)) \+ (?P<add>@N)\);"
    )));
    let Some(sq) = seq_rx.search(block, 0) else { return Ok(None) };
    let sequence = Cap::new(&seq_rx, block, sq);
    for (k, r) in [("base", offset.i("base")?), ("out", output.i("out")?), ("in", field.i("in")?), ("add", add.i("add")?)] {
        if sequence.i(k)? != r {
            return Ok(None);
        }
    }
    let use_rx = re(&pat(r"(?: = |\(s32\) \()(?P<num>@N)(?=;| - M2C_FIELD\()"));
    let mut uses: Vec<(usize, usize, usize, Text)> = vec![];
    for m in finditer(&use_rx, block, 0, block.len()) {
        let k = use_rx.names["num"];
        let (a, b) = (m[2 * k].unwrap(), m[2 * k + 1].unwrap());
        if num(&block[a..b])? == literal {
            uses.push((m[0].unwrap(), a, b, block[a..b].to_vec()));
        }
    }
    if uses.len() != 4 {
        return Ok(None);
    }
    let pad = st(sequence.n("pad"));
    let init_at = begin + block[..uses[0].0].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    let seq_start = sequence.m[0].unwrap();
    let Some(nl) = block[seq_start..].iter().position(|&c| c == '\n') else { return Err(()) };
    let stage_at = begin + seq_start + nl + 1;
    let fs = sequence.span("field");
    let mut edits = vec![
        (begin, begin, cs(&format!("\n{pad}s32 __repair_layout_limit;\n{pad}s32 __repair_layout_field;"))),
        (init_at, init_at, cs(&format!("{pad}__repair_layout_limit = {};\n", st(&uses[0].3)))),
        (stage_at, stage_at, cs(&format!("{pad}__repair_layout_field = {};\n", st(sequence.n("field"))))),
        (begin + fs.0, begin + fs.1, cs("__repair_layout_field")),
    ];
    for u in &uses {
        edits.push((begin + u.1, begin + u.2, cs("__repair_layout_limit")));
    }
    if changes.len() == 3 {
        let shift = changes[2];
        let load = fullmatch(r"lw \$a1, (?P<n>@N)\(\$v0\)", &rows[shift].1);
        let swapped = replace_all(&rows[shift].1, &cs("$a1"), &cs("$a0"));
        let call = fullmatch(r"jal (?P<n>@I)", &rows[shift - 1].1);
        let (Some(load), true) = (load, rows[shift].2 == swapped && rows[shift - 1].1 == rows[shift - 1].2) else { return Ok(None) };
        let Some(call) = call else { return Ok(None) };
        let callee = call.n("n").to_vec();
        let cs_ = st(&callee);
        let sites = calls(part, &callee);
        let proto_rx = re_m(&pat(&format!(r"^[ \t]*M2C_UNK {cs_}\((?P<arg>s32)\);[ \t]*/\* extern \*/")));
        let proto = proto_rx.search(slice(&part.source, 0, part.opening), 0);
        let (true, Some(proto)) = (sites.len() == 1, proto) else { return Ok(None) };
        if re(&format!(r"\b{cs_}\b")).search(&blank(header), 0).is_some() || !entry_a0_reaches(asm, &callee, &[])? {
            return Ok(None);
        }
        let (call_at, call_end) = sites[0];
        let cf = fullmatch(&format!(r"M2C_FIELD\(M2C_FIELD\({arg}, void \*\*, (?P<a>@N)\), s32 \*, (?P<b>@N)\)"), slice(&part.clean, call_at, call_end));
        let previous = fullmatch(r"lw \$v0, (?P<n>@N)\(\$a0\)", &rows[shift - 2].1);
        let (Some(cf), Some(previous)) = (cf, previous) else { return Ok(None) };
        if cf.i("a")? != previous.i("n")? || cf.i("b")? != load.i("n")? {
            return Ok(None);
        }
        let ps = (proto[2].unwrap(), proto[3].unwrap());
        edits.push((ps.0, ps.1, cs("void *, s32")));
        edits.push((call_at, call_at, cs(&format!("{arg}, "))));
    }
    Ok(Some(edit(&part.source, &edits)))
}

fn fullmatch_search(p: &str, t: &[char]) -> Option<Hit> {
    re(p).search(t, 0)
}

fn replace_all(t: &[char], from: &[char], to: &[char]) -> Text {
    let mut out = vec![];
    let mut i = 0;
    while i < t.len() {
        if t[i..].starts_with(from) {
            out.extend_from_slice(to);
            i += from.len();
        } else {
            out.push(t[i]);
            i += 1;
        }
    }
    out
}

fn next_record_field(source: &[char], name: &[char], rows: &[Row]) -> R<Option<Text>> {
    if !has(source, "__repair_record_") {
        return Ok(None);
    }
    let changed: Vec<usize> = (0..rows.len()).filter(|&i| !is(&rows[i].0, " ")).collect();
    if changed.len() != 1 || changed[0] + 1 >= rows.len() {
        return Ok(None);
    }
    let index = changed[0];
    let (mark, target, candidate) = (&rows[index].0, &rows[index].1, &rows[index].2);
    let load = fullmatch(r"(?P<head>lhu \$\w+, )(?P<offset>@N)\((?P<base>\$\w+)\)", target);
    let Some(load) = load.filter(|_| is(mark, "i")) else { return Ok(None) };
    let eh = st(&escape(load.n("head")));
    let eb = st(&escape(load.n("base")));
    let actual = fullmatch(&format!(r"{eh}(?P<n>@N)\({eb}\)"), candidate);
    let step = fullmatch(&format!(r"addiu \$\w+, {eb}, (?P<n>@N)"), &rows[index + 1].1);
    let (Some(actual), Some(step)) = (actual, step) else { return Ok(None) };
    let Some(part) = view(source, name) else { return Ok(None) };
    let stride = step.i("n")?;
    if !(2..=4096).contains(&stride) || load.i("offset")? != stride || actual.i("n")? != 2 * stride {
        return Ok(None);
    }
    let hex = format!("{:X}", stride);
    let rx = re(&pat(&format!(
        r"\b(?P<ptr>@I)\s*\+=\s*(?P<count>@N)\s*;\s*if\s*\(\(\((?P<record>__repair_record_(?P=ptr))\s*\*\)\s*(?P=ptr)\)\s*->(?P<field>field_{hex})\s*!=\s*0\s*\)"
    )));
    let declarations = slice(&part.clean, 0, part.opening);
    let mut edits = vec![];
    for m in finditer(&rx, &part.clean, part.opening + 1, part.end) {
        let hit = Cap::new(&rx, &part.clean, m);
        let (ptr, record) = (st(hit.n("ptr")), st(hit.n("record")));
        if 2 * hit.i("count")? != stride || re(&format!(r"\bextern\s+u16\s*\*\s*{ptr}\s*;")).search(declarations, 0).is_none() {
            continue;
        }
        let layout = re(&format!(r"typedef struct\s*\{{([^{{}}]+)\}}\s*{record}\s*;")).search(declarations, 0);
        if let Some(l) = layout {
            let inner = g(declarations, &l, 1);
            if re(r"\s*unsigned short field_0\s*;").match_at(inner, 0).is_some() && re(&format!(r"\bunsigned short field_{hex}\s*;")).search(inner, 0).is_some() {
                let f = hit.span("field");
                edits.push((f.0, f.1, cs("field_0")));
            }
        }
    }
    Ok(if edits.len() == 1 { Some(edit(source, &edits)) } else { None })
}

/// `variants(source, name, header, rows, asm)`. `None`: Python would raise.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[Row], asm: &[char]) -> Option<Vec<(Text, Text)>> {
    if let Some(f) = next_record_field(source, name, rows).ok()? {
        return Some(vec![(cs("next_record_field_after_advance"), f)]);
    }
    if !(25..=72).contains(&rows.len()) || !has(source, "M2C_FIELD") {
        return Some(vec![]);
    }
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if has(asm, "bnel") {
        if let Some(f) = record_scan(&part, name, header, asm).ok()? {
            return Some(vec![(cs("record_scan_byte_cursors"), f)]);
        }
    }
    if let Some(f) = stage_layout(&part, name, header, rows, asm).ok()? {
        return Some(vec![(cs("staged_layout_constant_and_load"), f)]);
    }
    Some(vec![])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_record_layouts.variants" => {
            let rows: Vec<Row> = items(a[3]).iter().map(|p| { let it = items(p); (text(it[0]), text(it[1]), text(it[2])) }).collect();
            let asm = if a[4] == "none" { vec![] } else { text(a[4]) };
            Some(variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows, &asm).map_or("ni".into(), |v| list(&v, |(f, t)| tuple(&[s(f), s(t)]))))
        }
        _ => None,
    }
}
