//! measured_draft_shapes.py: measured MIPS repairs for byte arithmetic, a masked cursor and a recursive accumulator.
//! `variants(source, name, header, rows, asm)`; `Err(())` where the Python raises (`mips_return_paths.graph` on an empty
//! row, an `integer()` that is `None`).
use super::csource::blank;
use super::integer_repair_support::{edit, integer, view, View, IDENT, NUMBER};
use super::mips_return_paths::graph;
use super::pattern_repairs::{close, re, slice};
use super::cs;
use crate::pyre::Regex;
use crate::scan::py_isspace;

type Text = Vec<char>;
type R<T> = Result<T, ()>;
const REG: &str = r"\$[a-z][a-z0-9]*";
const SAVED: &str = r"\$s[0-7]";

/// `(marker, target, candidate)`.
pub type Row = (Text, Text, Text);

fn fullre(p: &str) -> Regex {
    re(&format!(r"(?:{p})\Z"))
}
fn named<'a>(t: &'a [char], m: &[Option<usize>], r: &Regex, n: &str) -> Option<&'a [char]> {
    let g = r.names[n];
    match (m[2 * g], m[2 * g + 1]) {
        (Some(a), Some(b)) => Some(&t[a..b]),
        _ => None,
    }
}
fn named_span(m: &[Option<usize>], r: &Regex, n: &str) -> (usize, usize) {
    let g = r.names[n];
    (m[2 * g].unwrap(), m[2 * g + 1].unwrap())
}
fn int(t: &[char]) -> R<i128> {
    integer(t).ok_or(())
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn join_lines(lines: &[Text]) -> Text {
    let mut out = vec![];
    for (i, l) in lines.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        out.extend_from_slice(l);
    }
    out
}
fn replace_all(t: &[char], old: &str, new: &str) -> Text {
    let (o, n) = (cs(old), cs(new));
    let mut out = vec![];
    let mut i = 0;
    while i < t.len() {
        if t[i..].starts_with(&o) {
            out.extend_from_slice(&n);
            i += o.len();
        } else {
            out.push(t[i]);
            i += 1;
        }
    }
    out
}

fn byte_bias_re() -> Regex {
    fullre(&format!(
        r"lbu \$v1, (?P<index>{NUMBER})\(\$a0\)\nlw \$v0, (?P<table>{NUMBER})\(\$a1\)\nlw \$a0, (?P<direct>{NUMBER})\(\$a0\)\nsll \$v1, \$v1, (?P<shift>{NUMBER})\naddu \$v1, \$v1, \$v0\nlbu \$v0, (?P<left>{NUMBER})\(\$a0\)\nlbu \$v1, (?P<right>{NUMBER})\(\$v1\)\naddiu \$v0, \$v0, -(?P<bias>{NUMBER})\naddu \$v1, \$v1, \$v0"
    ))
}

fn swapped(t: &[char]) -> Text {
    let mut out = vec![];
    let mut i = 0;
    while i < t.len() {
        if t[i] == '$' && i + 2 < t.len() + 0 && t[i + 1] == 'v' && (t[i + 2] == '0' || t[i + 2] == '1') {
            let boundary = t.get(i + 3).map_or(true, |&c| !(c.is_alphanumeric() || c == '_'));
            if boundary {
                out.extend(cs(if t[i + 2] == '0' { "$v1" } else { "$v0" }));
                i += 3;
                continue;
            }
        }
        out.push(t[i]);
        i += 1;
    }
    out
}

fn byte_bias(part: &View, rows: &[Row]) -> R<Option<Text>> {
    if rows.len() < 9 || rows.len() > 24 {
        return Ok(None);
    }
    let bias = byte_bias_re();
    let lines: Vec<Text> = rows[..9].iter().map(|r| r.1.clone()).collect();
    let joined = join_lines(&lines);
    let Some(target) = bias.match_at(&joined, 0) else { return Ok(None) };
    let tg = |n: &str| named(&joined, &target, &bias, n).unwrap().to_vec();
    let shift = int(&tg("shift"))?;
    if !(1 <= shift && shift <= 8) {
        return Ok(None);
    }
    let bias_n = int(&tg("bias"))?;
    if !(1 <= bias_n && bias_n <= 255) {
        return Ok(None);
    }
    let mut expected: Vec<Text> = vec![swapped(&rows[0].1), swapped(&rows[1].1), rows[2].1.clone(), swapped(&rows[3].1), swapped(&rows[4].1)];
    expected.push(replace_all(&rows[6].1, "($v1)", "($v0)"));
    expected.push(rows[5].1.clone());
    expected.push(swapped(&rows[7].1));
    expected.push(rows[8].1.clone());
    let got: Vec<&Text> = rows[..9].iter().map(|r| &r.2).collect();
    if got.iter().zip(&expected).any(|(a, b)| *a != b) || rows[9..].iter().any(|r| r.0 != [' ']) {
        return Ok(None);
    }
    let pat = re(&format!(
        r"(?m)^[ \t]*{IDENT}\s*=\s*(?P<rhs>(?P<indexed>M2C_FIELD\(\(\(M2C_FIELD\((?P<a>{IDENT}), u8 \*, (?P<index>{NUMBER})\) \* (?P<scale>{NUMBER})\) \+ M2C_FIELD\((?P<b>{IDENT}), s32 \*, (?P<table>{NUMBER})\)\), u8 \*, (?P<right>{NUMBER})\)) \+ \((?P<direct_byte>M2C_FIELD\(M2C_FIELD\((?P=a), void \*\*, (?P<direct>{NUMBER})\), u8 \*, (?P<left>{NUMBER})\)) - (?P<bias>{NUMBER})\));"
    ));
    let body = part.body();
    let Some(expr) = pat.search(body, 0) else { return Ok(None) };
    let eg = |n: &str| named(body, &expr, &pat, n).unwrap();
    if eg("a") == eg("b") {
        return Ok(None);
    }
    if int(eg("scale"))? != 1i128 << shift {
        return Ok(None);
    }
    for key in ["index", "table", "right", "direct", "left", "bias"] {
        if int(&tg(key))? != int(eg(key))? {
            return Ok(None);
        }
    }
    let (a, b) = (st(eg("a")), st(eg("b")));
    let sig = re(&format!(r"\(void\s*\*\s*{a},\s*void\s*\*\s*{b}\)\s*$"));
    if sig.search(slice(&part.clean, 0, part.opening), 0).is_none() {
        return Ok(None);
    }
    let start = part.opening + 1;
    // `expression['indexed'].replace(f"* {scale}", f"<< {shift}", 1)`
    let indexed = eg("indexed").to_vec();
    let needle = cs(&format!("* {}", st(eg("scale"))));
    let mut replaced = indexed.clone();
    if let Some(p) = (0..indexed.len()).find(|&i| indexed[i..].starts_with(&needle)) {
        replaced = indexed[..p].to_vec();
        replaced.extend(cs(&format!("<< {shift}")));
        replaced.extend_from_slice(&indexed[p + needle.len()..]);
    }
    let (rs, re_) = named_span(&expr, &pat, "rhs");
    let mut text = cs("(");
    text.extend(replaced);
    text.extend(cs(&format!(" - {}) + ", st(eg("bias")))));
    text.extend_from_slice(eg("direct_byte"));
    Ok(Some(edit(&part.source, &[(start + rs, start + re_, text)])))
}

fn loop_re() -> Regex {
    fullre(&format!(
        r"beqz (?P<node>{REG}), \S+\n(?:move (?P<counter>{REG}), \$zero|addu (?P<zeroed>{REG}), \$zero, \$zero)\nandi \$a0, \$a0, (?P<mask>{NUMBER})\nandi (?P<temp>{REG}), (?P<index>{REG}), (?P=mask)\nbne (?P=temp), \$a0, \S+\nnop\nlw (?P=temp), (?P<field>{NUMBER})\((?P=node)\)\nori (?P=temp), (?P=temp), (?P<flag>{NUMBER})\nj \S+\nsw (?P=temp), (?P=field)\((?P=node)\)\nlw (?P=node), (?P<next>{NUMBER})\((?P=node)\)\nbnez (?P=node), \S+\naddiu (?P=index), (?P=index), (?:0x1|1)"
    ))
}

fn loop_mask(part: &View, header: &[char], rows: &[Row], asm: &[char]) -> R<Option<Text>> {
    let local = "__repair_masked_index";
    let mut hay = part.source.clone();
    hay.extend_from_slice(header);
    if find(&hay, &cs(local)) {
        return Ok(None);
    }
    let Some((instructions, edges)) = graph(asm, &[])? else { return Ok(None) };
    let get = |k: isize| -> Option<isize> { if k < 0 { None } else { edges.iter().find(|(b, _)| *b as isize == k).map(|(_, t)| *t as isize) } };
    let lre = loop_re();
    let mut hit: Option<(Text, Vec<Option<usize>>)> = None;
    for &(branch, entry) in &edges {
        let (branch, entry) = (branch as isize, entry as isize);
        if branch - entry != 8 || entry < 3 {
            continue;
        }
        let start = entry - 3;
        let hi = ((branch + 2) as usize).min(instructions.len());
        let lo = (start as usize).min(hi);
        let norm: Vec<Text> = instructions[lo..hi]
            .iter()
            .map(|op| {
                let words: Vec<&[char]> = op.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()).collect();
                let mut out = vec![];
                for (i, w) in words.iter().enumerate() {
                    if i > 0 {
                        out.push(' ');
                    }
                    out.extend_from_slice(w);
                }
                out
            })
            .collect();
        let joined = join_lines(&norm);
        let Some(m) = lre.match_at(&joined, 0) else { continue };
        let index = named(&joined, &m, &lre, "index").unwrap();
        let counter = named(&joined, &m, &lre, "counter").or_else(|| named(&joined, &m, &lre, "zeroed"));
        if Some(index) == counter && get(entry + 1) == Some(branch - 1) && get(start).is_some() && get(start) == get(entry + 5) && get(start) == Some(branch + 2) {
            hit = Some((joined, m));
            break;
        }
    }
    let Some((joined, m)) = hit else { return Ok(None) };
    let pa = |n: &str| named(&joined, &m, &lre, n).unwrap().to_vec();
    let dollar = cs("$a0, $a0,");
    if !rows.iter().any(|(marker, target, candidate)| {
        marker.as_slice() != [' '] && find(target, &cs("andi ")) && find(target, &dollar) && !find(candidate, &dollar)
    }) {
        return Ok(None);
    }
    let sig_re = re(&format!(r"\bvoid\s+{IDENT}\(s32\s+(?P<formal>{IDENT})\)\s*$"));
    let head = slice(&part.clean, 0, part.opening);
    let Some(sig) = sig_re.search(head, 0) else { return Ok(None) };
    let formal = st(named(head, &sig, &sig_re, "formal").unwrap());
    let src_re = re(&format!(
        r"(?m)^(?P<indent>[ \t]*)if \((?P<node>{IDENT}) != NULL\) {{\s*(?P<label>{IDENT}):\s*if \(\((?P<counter>{IDENT}) & (?P<mask>{NUMBER})\) == (?P<arg>\({formal} & (?P=mask)\))\) {{\s*(?P<field>M2C_FIELD\((?P=node), s32 \*, (?P<field_at>{NUMBER})\)) = \(s32\) \((?P=field) \| (?P<flag>{NUMBER})\);\s*return;\s*}}\s*(?P=node) = M2C_FIELD\((?P=node), void \*\*, (?P<next>{NUMBER})\);\s*(?P=counter) \+= 1;\s*(?P<tail>if \((?P=node) == NULL\) {{\s*}} else {{(?P<back>\s*goto (?P=label);\s*)}})"
    ));
    let body = part.body();
    let Some(sm) = src_re.search(body, 0) else { return Ok(None) };
    let sg = |n: &str| named(body, &sm, &src_re, n).unwrap().to_vec();
    for (a, c) in [("mask", "mask"), ("field", "field_at"), ("flag", "flag"), ("next", "next")] {
        if int(&pa(a))? != int(&sg(c))? {
            return Ok(None);
        }
    }
    let start = part.opening + 1;
    let indent = sg("indent");
    let arg = sg("arg");
    let incoming = arg[1..arg.len() - 1].to_vec();
    let (ls, _) = named_span(&sm, &src_re, "label");
    let (as_, ae) = named_span(&sm, &src_re, "arg");
    let (ts, te) = named_span(&sm, &src_re, "tail");
    let mut declare = cs(&format!("\n    s32 {local};"));
    let _ = &mut declare;
    let mut assign = indent.clone();
    assign.extend(cs(&format!("    {local} = ")));
    assign.extend(incoming);
    assign.extend(cs(";\n"));
    let mut tail = cs(&format!("if ({} != NULL) {{", st(&sg("node"))));
    tail.extend(sg("back"));
    tail.push('}');
    Ok(Some(edit(
        &part.source,
        &[(start, start, declare), (start + ls, start + ls, assign), (start + as_, start + ae, cs(local)), (start + ts, start + te, tail)],
    )))
}

fn find(t: &[char], needle: &[char]) -> bool {
    needle.is_empty() || t.windows(needle.len()).any(|w| w == needle)
}

fn recursion_re() -> Regex {
    fullre(&format!(
        r"addiu \$sp, \$sp, -{NUMBER}\nsw {SAVED}, {NUMBER}\(\$sp\)\nmove (?P<context>{SAVED}), \$a0\n(?:sw {REG}, {NUMBER}\(\$sp\)\n){{2}}jal (?P<getter>{IDENT})\nsw {SAVED}, {NUMBER}\(\$sp\)\nmove (?P<count>{SAVED}), \$v0\nbeqz (?P=count), (?P<exit>\S+)\nmove \$v0, (?P=count)\nmove \$a0, (?P=context)\njal (?P<allocate>{IDENT})\nmove \$a1, (?P=count)\nmove (?P<block>{SAVED}), \$v0\nbeqz (?P=block), (?P=exit)\nmove \$v0, (?P=count)\njal (?P<self>{IDENT})\nmove \$a0, (?P=context)\naddu (?P=count), (?P=count), \$v0\njal (?P<release>{IDENT})\nmove \$a0, (?P=block)\nmove \$v0, (?P=count)"
    ))
}

fn recursive_accumulator(part: &View, name: &[char], header: &[char], rows: &[Row]) -> R<Option<Text>> {
    let target: Vec<Text> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.1.clone()).collect();
    if !(23..33).contains(&target.len()) {
        return Ok(None);
    }
    let rec = recursion_re();
    let joined = join_lines(&target[..22]);
    let Some(m) = rec.match_at(&joined, 0) else { return Ok(None) };
    let g = |n: &str| named(&joined, &m, &rec, n).unwrap().to_vec();
    if g("self") != name {
        return Ok(None);
    }
    if g("context") == g("count") || g("context") == g("block") || g("count") == g("block") {
        return Ok(None);
    }
    let (getter, allocate, release) = (g("getter"), g("allocate"), g("release"));
    let mut names = vec![name.to_vec(), getter.clone(), allocate.clone(), release.clone()];
    names.sort();
    names.dedup();
    if names.len() != 4 || !rows.iter().any(|r| r.0.as_slice() != [' ']) {
        return Ok(None);
    }
    let getter_s = st(&getter);
    if re(&format!(r"\b{getter_s}\s*\(")).search(&blank(header), 0).is_some() {
        return Ok(None);
    }
    if re(&format!(r"(?m)^[ \t]*s32 {getter_s}\(\);[ \t]*/\* extern \*/")).search(slice(&part.source, 0, part.opening), 0).is_none() {
        return Ok(None);
    }
    let name_s = st(name);
    let sig_re = re(&format!(r"\bs32\s+{name_s}\(s32\s+(?P<formal>{IDENT})\)\s*$"));
    let head = slice(&part.clean, 0, part.opening);
    let Some(sig) = sig_re.search(head, 0) else { return Ok(None) };
    let formal = st(named(head, &sig, &sig_re, "formal").unwrap());
    let closing = match close(&part.clean, part.opening, '{', '}') {
        Some(c) if c != 0 => c,
        _ => return Ok(None),
    };
    let (allocate_s, release_s) = (st(&allocate), st(&release));
    let body_re = fullre(&format!(
        r"\s*s32 (?P<sum>{IDENT});\s*s32 (?P<count>{IDENT});\s*s32 (?P<block>{IDENT});\s*s32 (?P<out>{IDENT});\s*(?P=count) = {getter_s}\(\);\s*(?P=out) = (?P=count);\s*if \((?P=count) != 0\) {{\s*(?P=block) = {allocate_s}\({formal}, (?P=count)\);\s*(?P=out) = (?P=count);\s*if \((?P=block) != 0\) {{\s*(?P=sum) = (?P=count) \+ {name_s}\({formal}\);\s*(?:(?P=out) = (?P=sum);\s*{release_s}\((?P=block)\);|{release_s}\((?P=block)\);\s*(?P=out) = (?P=sum);)\s*}}\s*}}\s*return (?P=out);\s*"
    ));
    let inner = slice(&part.clean, part.opening + 1, closing - 1);
    let Some(bm) = body_re.match_at(inner, 0) else { return Ok(None) };
    let b = |n: &str| named(inner, &bm, &body_re, n).unwrap().to_vec();
    let mut five = vec![cs(&formal), b("sum"), b("count"), b("block"), b("out")];
    five.sort();
    five.dedup();
    if five.len() != 5 {
        return Ok(None);
    }
    let (count, block) = (st(&b("count")), st(&b("block")));
    let replacement = format!(
        "\n    s32 {count};\n    s32 {block};\n\n    {count} = {getter_s}({formal});\n    if ({count} != 0) {{\n        {block} = {allocate_s}({formal}, {count});\n        if ({block} != 0) {{\n            {count} += {name_s}({formal});\n            {release_s}({block});\n        }}\n    }}\n    return {count};\n"
    );
    Ok(Some(edit(&part.source, &[(part.opening + 1, closing - 1, cs(&replacement))])))
}

/// `variants(source, name, header, rows, asm)`.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[Row], asm: &[char]) -> R<Vec<(String, Text)>> {
    if !(9..=40).contains(&rows.len()) {
        return Ok(vec![]);
    }
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    if let Some(c) = byte_bias(&part, rows)? {
        if !c.is_empty() {
            return Ok(vec![("indexed_byte_bias".to_string(), c)]);
        }
    }
    if find(part.body(), &cs("goto")) {
        if let Some(c) = loop_mask(&part, header, rows, asm)? {
            if !c.is_empty() {
                return Ok(vec![("masked_list_index".to_string(), c)]);
            }
        }
    }
    if let Some(c) = recursive_accumulator(&part, name, header, rows)? {
        if !c.is_empty() {
            return Ok(vec![("recursive_call_accumulator".to_string(), c)]);
        }
    }
    Ok(vec![])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_draft_shapes.variants" => {
            let rows: Vec<Row> = items(a[3])
                .iter()
                .map(|r| {
                    let p = items(r);
                    (text(p[0]), text(p[1]), text(p[2]))
                })
                .collect();
            Some(match variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows, &text(a[4])) {
                Err(()) => "ni".to_string(),
                Ok(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            })
        }
        _ => None,
    }
}
