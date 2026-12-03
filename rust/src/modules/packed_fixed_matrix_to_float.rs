//! packed_fixed_matrix_to_float.py: the SDK's 16.16 fixed-point matrix read back as floats, and the two words each pair converts held in locals.
//! `words` (symbol -> value) is data, passed as a list of pairs. A Python exception (`close` returning `None` in a comparison) is `Err(())`: `ni`.
use super::csource::{blank, find, strip};
use super::integer_repair_support::{edit, view, IDENT};
use super::measured_stack_drafts::lines_of;
use super::pattern_repairs::{close, finditer, re, re_m, Edit};
use super::wave3_m_util::grp;
use super::{cs, escape, rx};
use crate::pyre::{Regex, IGNORECASE};
use crate::scan::py_isspace;

type Text = Vec<char>;
type R<T> = Result<T, ()>;
const MATRIX_FAMILY: &str = "packed_fixed_matrix_to_float";
const PAIR_FAMILY: &str = "conversion_operand_pair";
const ONE_65536TH: i128 = 0x37800000;
const MASK: &str = r"(?:\(0xFFFF0000 >> 16\)|0xFFFF)";
const ZERO: &str = r"(?:0x0|0)?";
const FREG: &str = r"\$f\w+";
const LABEL: &str = r"\.L\w+";

fn tx(t: &[char]) -> String {
    t.iter().collect()
}
fn esc(t: &str) -> String {
    tx(&escape(&cs(t)))
}
fn target_re() -> Regex {
    let p = format!(
        r"move \$t0, \$a1\naddiu \$t1, \$t0, (?:0x20|32)\nmove \$t3, \$zero\nlui \$t4, {MASK}\n(?:lui \$at, %hi\((?P<symbol>{IDENT})\)\nlwc1 (?P<scale>{FREG}), %lo\((?P=symbol)\)\(\$at\)\n|lui \$at, (?:\(0x37800000 >> 16\)|0x3780)\nmtc1 \$at, (?P<inline>{FREG})\n)move \$t2, \$a0\n(?P<outer>{LABEL}):\nmove \$a3, \$zero\nmove \$a2, \$t2\n(?P<inner>{LABEL}):\nlw \$v1, {ZERO}\(\$t0\)\nlw \$a1, {ZERO}\(\$t1\)\naddiu \$t1, \$t1, (?:0x4|4)\nand \$a0, \$v1, \$t4\nsrl \$v0, \$a1, (?:0x10|16)\nor \$a0, \$a0, \$v0\nsll \$v1, \$v1, (?:0x10|16)\nmtc1 \$a0, (?P<first>{FREG})\ncvt\.s\.w (?P=first), (?P=first)\nmul\.s (?P=first), (?P=first), {FREG}\nand \$v1, \$v1, \$t4\nandi \$a1, \$a1, 0xFFFF\nor \$v1, \$v1, \$a1\nmtc1 \$v1, (?P<second>{FREG})\ncvt\.s\.w (?P=second), (?P=second)\nmul\.s (?P=second), (?P=second), {FREG}\naddiu \$t0, \$t0, (?:0x4|4)\naddiu \$a3, \$a3, (?:0x1|1)\nslti \$v0, \$a3, (?:0x2|2)\nswc1 (?P=first), {ZERO}\(\$a2\)\nswc1 (?P=second), (?:0x4|4)\(\$a2\)\nbnez \$v0, (?P=inner)\naddiu \$a2, \$a2, (?:0x8|8)\naddiu \$t3, \$t3, (?:0x1|1)\nslti \$v0, \$t3, (?:0x4|4)\nbnez \$v0, (?P=outer)\naddiu \$t2, \$t2, (?:0x10|16)\njr \$ra\nnop"
    );
    rx(&[&cs(&format!("(?:{p})\\Z"))], IGNORECASE)
}

/// `target_scale(asm)`: `None` when `asm` is not this routine; else the pool symbol ('' when built inline).
pub fn target_scale(asm: &[char]) -> R<Option<Text>> {
    let rows = lines_of(asm).ok_or(())?;
    let kept: Vec<Text> = rows
        .iter()
        .filter(|l| !(l.starts_with(&cs("glabel ")) || l.starts_with(&cs("endlabel "))))
        .map(|l| l.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(&' '))
        .collect();
    let joined: Text = kept.join(&'\n');
    let sw = re_m(r"^addu (\$\w+), (\$\w+), \$zero$");
    let mut lines: Text = vec![];
    let mut last = 0;
    for m in sw.find_all(&joined) {
        lines.extend_from_slice(&joined[last..m[0].unwrap()]);
        lines.extend("move ".chars());
        lines.extend_from_slice(grp(&joined, &m, 1).unwrap());
        lines.extend(", ".chars());
        lines.extend_from_slice(grp(&joined, &m, 2).unwrap());
        last = m[1].unwrap();
    }
    lines.extend_from_slice(&joined[last..]);
    let r = target_re();
    Ok(r.match_at(&lines, 0).map(|c| r.names.get("symbol").and_then(|&k| grp(&lines, &c, k)).map(|x| x.to_vec()).unwrap_or_default()))
}

/// `recover(source, name, asm, words=None)`.
pub fn recover(source: &[char], name: &[char], asm: &[char], words: Option<&[(Text, i128)]>) -> R<Option<Text>> {
    let Some(symbol) = target_scale(asm)? else { return Ok(None) };
    if !symbol.is_empty() {
        if let Some(w) = words.filter(|w| !w.is_empty()) {
            let v = w.iter().find(|(k, _)| *k == symbol).map_or(ONE_65536TH, |x| x.1);
            if v != ONE_65536TH {
                return Ok(None);
            }
        }
    }
    let Some(part) = view(source, name) else { return Ok(None) };
    let marker = cs("__repair_fixed_");
    if source.windows(marker.len()).any(|w| w == marker.as_slice()) {
        return Ok(None);
    }
    let sp = format!(
        r"\bvoid\s+{}\s*\(\s*(?:[\w ]+?[ *]+)(?P<matrix>{IDENT})(?:\s*\[\d*\])*\s*,\s*(?:[\w ]+?[ *]+)(?P<fixed>{IDENT})\s*\)\s*$",
        esc(&tx(name))
    );
    let sr = re(&sp);
    let head = &part.clean[..part.opening];
    let signature = sr.search(head, 0);
    let start = part.opening + 1;
    let Some(end) = part.clean[start..part.end].iter().rposition(|&c| c == '}').map(|i| i + start) else { return Ok(None) };
    let body = &part.clean[start..end];
    let ci = |p: &str| rx(&[&cs(p)], IGNORECASE);
    let Some(sig) = signature else { return Ok(None) };
    if ci(r"0xFFFF0000\b").search(body, 0).is_none() || ci(r"0xFFFF\b").search(body, 0).is_none() {
        return Ok(None);
    }
    let matrix = tx(grp(head, &sig, sr.names["matrix"]).unwrap());
    let fixed = tx(grp(head, &sig, sr.names["fixed"]).unwrap());
    let written = format!(
        "\n    float (*__repair_fixed_rows)[4] = (float (*)[4]) {matrix};\n    int __repair_fixed_row, __repair_fixed_pair;\n    unsigned int *__repair_fixed_integer, *__repair_fixed_fraction;\n    unsigned int __repair_fixed_whole, __repair_fixed_part;\n    unsigned int __repair_fixed_first, __repair_fixed_second;\n\n    __repair_fixed_integer = (unsigned int *) {fixed};\n    __repair_fixed_fraction = __repair_fixed_integer + 8;\n\n    for (__repair_fixed_row = 0; __repair_fixed_row < 4; __repair_fixed_row++) {{\n        for (__repair_fixed_pair = 0; __repair_fixed_pair < 2; __repair_fixed_pair++) {{\n            __repair_fixed_whole = *__repair_fixed_integer;\n            __repair_fixed_part = *__repair_fixed_fraction++;\n            __repair_fixed_first = (__repair_fixed_whole & 0xFFFF0000) | (__repair_fixed_part >> 16);\n            __repair_fixed_second = ((__repair_fixed_whole << 16) & 0xFFFF0000) | (__repair_fixed_part & 0xFFFF);\n            __repair_fixed_rows[__repair_fixed_row][__repair_fixed_pair * 2] = (float) (int) __repair_fixed_first * (1.0f / 65536.0f);\n            __repair_fixed_rows[__repair_fixed_row][__repair_fixed_pair * 2 + 1] = (float) (int) __repair_fixed_second * (1.0f / 65536.0f);\n            __repair_fixed_integer++;\n        }}\n    }}\n"
    );
    let e: Vec<Edit> = vec![(start, end, cs(&written))];
    Ok(Some(edit(source, &e)))
}

fn plain_names(expression: &[char], body: &[char], clean: &[char]) -> bool {
    let cast = re(r"\(\s*(?:s8|u8|s16|u16|s32|u32|int|unsigned(?:\s+int)?)\s*\)");
    let mut text: Text = vec![];
    let mut last = 0;
    for m in cast.find_all(expression) {
        text.extend_from_slice(&expression[last..m[0].unwrap()]);
        text.push(' ');
        last = m[1].unwrap();
    }
    text.extend_from_slice(&expression[last..]);
    let pure = re(&format!(r"(?:\s|{IDENT}|0[xX][0-9a-fA-F]+[uUlL]*|\d+[uUlL]*|<<|>>|[&|^+\-~()])*\Z"));
    if pure.match_at(&text, 0).is_none() {
        return false;
    }
    if re(r"\+\+|--|(?:^|[(|^+\-~<>&])\s*&(?![&])").search(strip(&text), 0).is_some() {
        return false;
    }
    let mut names: Vec<String> = vec![];
    for m in re(r"(?<![\w.])[A-Za-z_]\w*").find_all(&text) {
        let n = tx(&text[m[0].unwrap()..m[1].unwrap()]);
        if !names.contains(&n) {
            names.push(n);
        }
    }
    for item in &names {
        let declared = re(&format!(
            r"(?<![\w.>])(?:s8|u8|s16|u16|s32|u32|int|unsigned|signed|char|short|long)(?:\s+(?:int|char|short|long))?\s+(?:{IDENT}\s*,\s*)*{item}\s*(?=[;,)=\[])"
        ))
        .search(clean, 0)
        .is_some();
        if !declared || re(&format!(r"(?:[=(,{{;?:]|return)\s*&\s*{item}\b")).search(body, 0).is_some() {
            return false;
        }
    }
    !names.is_empty()
}

/// `pairs(source, name)`.
pub fn pairs(source: &[char], name: &[char]) -> R<Vec<Text>> {
    let Some(span) = find(source, name) else { return Ok(vec![]) };
    let clean = blank(source);
    let Some(opening) = clean[span.0..].iter().position(|&c| c == '{').map(|i| i + span.0) else { return Ok(vec![]) };
    if opening >= span.1 {
        return Ok(vec![]);
    }
    let body = &clean[opening..span.1];
    let st = re_m(r"^(?P<indent>[ \t]*)(?P<text>[^\n;{}=]+=(?!=)[^\n;{}]+;)[ \t]*$");
    let (gi, gt) = (st.names["indent"], st.names["text"]);
    let conv = re(r"\(\s*(?:f32|float)\s*\)\s*\(\s*(?P<kind>s32|u32|int)\s*\)\s*(?=\()");
    let gk = conv.names["kind"];
    let statements = finditer(&st, &clean, opening, span.1);
    let mut found = vec![];
    for w in statements.windows(2) {
        let (first, second) = (&w[0], &w[1]);
        if !strip(&clean[first[1].unwrap()..second[0].unwrap()]).is_empty() {
            continue;
        }
        let mut sites: Vec<(usize, usize, Text)> = vec![];
        for hit in [first, second] {
            let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
            let cv = finditer(&conv, &clean, hs, he);
            if cv.len() != 1 {
                break;
            }
            let begin = cv[0][1].unwrap();
            let stop = close(&clean, begin, '(', ')').ok_or(())?;
            if stop > he || !plain_names(&source[begin..stop], body, &clean) {
                break;
            }
            sites.push((begin, stop, grp(&clean, &cv[0], gk).unwrap().to_vec()));
        }
        if sites.len() != 2 {
            continue;
        }
        let ftext = grp(&clean, first, gt).unwrap();
        let wr = re(&format!(r"\s*({IDENT})\s*(?:[-+*/|&^]|<<|>>)?="));
        if let Some(wm) = wr.match_at(ftext, 0) {
            let id = tx(grp(ftext, &wm, 1).unwrap());
            if re(&format!(r"(?<![\w.]){id}\b")).search(&source[sites[1].0..sites[1].1], 0).is_some() {
                continue;
            }
        }
        let mut names: Vec<String> = vec![];
        for _ in &sites {
            let mut local = format!("staged_word{}", names.len());
            while re(&format!(r"\b{local}\b")).search(source, 0).is_some() {
                local.push('_');
            }
            names.push(local);
        }
        let indent = tx(grp(&clean, first, gi).unwrap());
        let mut lines = String::new();
        for (local, (a, b, _)) in names.iter().zip(&sites) {
            lines += &format!("{indent}{local} = {};\n", tx(&source[a + 1..b - 1]));
        }
        let mut decl = String::new();
        for (local, (_, _, kind)) in names.iter().zip(&sites) {
            decl += &format!("\n    {} {local};", tx(kind));
        }
        let mut edits: Vec<Edit> = vec![(opening + 1, opening + 1, cs(&decl)), (first[0].unwrap(), first[0].unwrap(), cs(&lines))];
        for (local, (a, b, _)) in names.iter().zip(&sites) {
            edits.push((*a, *b, cs(local)));
        }
        found.push(edit(source, &edits));
    }
    Ok(found)
}

/// `variants(source, name, asm='', words=None)`.
pub fn variants(source: &[char], name: &[char], asm: &[char], words: Option<&[(Text, i128)]>) -> R<Vec<(String, Text)>> {
    let mut out = vec![];
    if !asm.is_empty() {
        if let Some(m) = recover(source, name, asm, words)?.filter(|m| !m.is_empty()) {
            out.push((MATRIX_FAMILY.to_string(), m));
        }
    }
    for child in pairs(source, name)?.into_iter().take(4) {
        out.push((PAIR_FAMILY.to_string(), child));
    }
    Ok(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "packed_fixed_matrix_to_float.variants" => {
            let words: Option<Vec<(Text, i128)>> = if a[3] == "none" {
                None
            } else {
                Some(items(a[3]).iter().map(|p| { let it = items(p); (text(it[0]), it[1].parse().unwrap()) }).collect())
            };
            Some(match variants(&text(a[0]), &text(a[1]), &text(a[2]), words.as_deref()) {
                Err(()) => "ni".into(),
                Ok(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            })
        }
        _ => None,
    }
}
