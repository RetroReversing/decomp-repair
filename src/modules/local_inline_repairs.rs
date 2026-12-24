//! local_inline_repairs.py: inline a once-assigned local at one of its uses, or all of them. `variants` and
//! `measured_record_copy_inline` are complete; the latter answers `None` (keep the Python) where Python's `int(x, 0)` raises
//! (a decimal offset with a leading zero in the rows). The native `_scan.enclosing_end` kernel answers what the pure-Python
//! `_python_block_end` does, so the latter is what is ported.
use super::csource::blank;
use super::frame_padding_repairs::declaration_ends;
use super::integer_repair_support::{edit, view, View};
use super::pattern_repairs::{finditer, re, re_m, Edit};
use super::wave3_m_util::{fullmatch, grp, int0, lstrip, rstrip, strip};
use super::cs;
use std::collections::BTreeSet;

type Text = Vec<char>;
type Row = (Text, Text, Text);

const FAMILY: &str = "single_use_inline";
const TYPE: &str = r"(?:register\s+)?(?:void(?=\s*\*)|unsigned\s+(?:char|short|int)|[su](?:8|16|32)|int|short|char|f32)\s*\**";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn has(pattern: &str, t: &[char]) -> bool {
    re(pattern).search(t, 0).is_some()
}

pub fn plain(expression: &[char]) -> bool {
    re(r"[\w\s()+\-*/%&|^~<>!.\[\]]+\Z").match_at(expression, 0).is_some()
        && !has(
            r"\w\s*\(|\+\+|--|(?:^|[(+\-*/%&|^~<>!\[])\s*&(?!\s*D_[0-9A-Fa-f]+\b)|&(?=[A-Za-z_(])(?!D_[0-9A-Fa-f]+\b)",
            expression,
        )
}

pub fn changed(name: &str, text: &[char]) -> bool {
    has(
        &format!(r"(?<![*\w]){name}\s*(?:[-+*/|&^]|<<|>>)?=(?!=)|\b{name}\s*(?:\+\+|--)|(?:\+\+|--)\s*{name}\b|(?&)\s*{name}\b"),
        text,
    )
}

/// Whether reading `expression` again is another access: it names something the file declares or defines as volatile, or a
/// hardware register.
pub fn volatile_read(clean: &[char], expression: &[char]) -> bool {
    const WORD: &str = r"\b(?:volatile|v[us](?:8|16|32|64))\b";
    has(WORD, expression)
        || re(r"(?<!\w)[A-Za-z_]\w*").find_all(expression).iter().any(|m| {
            let name = st(&expression[m[0].unwrap()..m[1].unwrap()]);
            name.starts_with("REG_")
                || re_m(&format!(r"{WORD}[^;(){{}}\n]*\b{name}\b|^[ \t]*#[ \t]*define[ \t]+{name}\b[^\n]*{WORD}")).search(clean, 0).is_some()
        })
}

/// `(start, stop, local, expression start, expression end)`.
type Assignment = (usize, usize, Text, usize, usize);

fn assignments(clean: &[char], base: usize, end: usize) -> Vec<Assignment> {
    let text = &clean[base..end.min(clean.len())];
    let mut out = vec![];
    for d in re_m(&format!(r"^[ \t]*{TYPE}\s*(\w+)\s*=\s*([^;{{}}]+);")).find_all(text) {
        out.push((base + d[0].unwrap(), base + d[1].unwrap(), text[d[2].unwrap()..d[3].unwrap()].to_vec(), base + d[4].unwrap(), base + d[5].unwrap()));
    }
    for d in re_m(&format!(r"^[ \t]*{TYPE}\s*(\w+)\s*;")).find_all(text) {
        let local = text[d[2].unwrap()..d[3].unwrap()].to_vec();
        let de = d[1].unwrap();
        let tail = &text[de..];
        let later = re_m(&format!(r"(?:^[ \t]*|(?<=;)[ \t]+){}\s*=\s*([^;{{}}=][^;{{}}]*);", st(&local))).search(tail, 0);
        if let Some(l) = later {
            out.push((base + de + l[0].unwrap(), base + de + l[1].unwrap(), local, base + de + l[2].unwrap(), base + de + l[3].unwrap()));
        }
    }
    out
}

fn index_from(t: &[char], needle: &[char], from: usize) -> Option<usize> {
    (from..t.len()).find(|&i| t[i..].starts_with(needle))
}

pub fn adjacent(source: &[char], part: &View) -> Vec<(Text, Text)> {
    let (clean, base) = (&part.clean, part.opening + 1);
    let region = &clean[base..part.end.min(clean.len())];
    let pat = re_m(r"((?:^[ \t]*|(?<=;)[ \t]+))(\w+)\s*=\s*([^;{}=][^;{}]*);[ \t]*\n([ \t]*[^;{}\n]+;)");
    let mut result = vec![];
    for decl in pat.find_all(region) {
        let local = region[decl[4].unwrap()..decl[5].unwrap()].to_vec();
        let nxt = region[decl[8].unwrap()..decl[9].unwrap()].to_vec();
        let l = st(&local);
        let eq_idx = nxt.iter().position(|&c| c == '=');
        let head: &[char] = match eq_idx {
            Some(i) => &nxt[..i],
            None => &nxt,
        };
        if !has(&format!(r"^\s*[*\w\[\]().+\- >]*=\s*(?:\([^()]*\)\s*)?{l}\s*;$"), &nxt)
            || has(&format!(r"\w\s*\(\s*[^)]*\)\s*[^;]*\b{l}"), head)
        {
            continue;
        }
        let rest = &clean[base + decl[1].unwrap()..part.end.min(clean.len())];
        if has(&format!(r"\b{l}\b"), rest) || re(&format!(r"\b{l}\b")).find_all(&nxt).len() != 1 {
            continue;
        }
        let mut stripped = st(&nxt);
        stripped = stripped.replace("(u8 *)", "").replace("(u32)", "");
        if has(r"\w\s*\(\s*[^)]*\)\s*\(|\+\+|--", &nxt) || has(r"\b\w+\s*\(", &cs(&stripped)) {
            continue;
        }
        let expression = strip(&source[base + decl[6].unwrap()..base + decl[7].unwrap()]).to_vec();
        let Some(eq) = eq_idx else { continue };
        let Some(off) = index_from(&nxt, &local, eq) else { continue };
        let use_at = base + decl[8].unwrap() + off;
        let (start, end) = (base + decl[0].unwrap(), base + decl[7].unwrap() + 1);
        let mid_line = start > 0 && source[start - 1] != '\n';
        let Some(nl) = (end..source.len()).find(|&i| source[i] == '\n') else { continue };
        let mut paren = cs("(");
        paren.extend_from_slice(&expression);
        paren.push(')');
        let e: Vec<Edit> = vec![(use_at, use_at + local.len(), paren), (start, nl + if mid_line { 0 } else { 1 }, vec![])];
        result.push((cs(FAMILY), edit(source, &e)));
    }
    result
}

pub fn block_end(clean: &[char], base: usize, start: usize, end: usize) -> Option<usize> {
    let seg = &clean[base..start];
    let depth = seg.iter().filter(|&&c| c == '{').count() as i64 - seg.iter().filter(|&&c| c == '}').count() as i64;
    if depth == 0 {
        return Some(end);
    }
    if depth < 0 {
        return None;
    }
    let mut level = 0i64;
    for index in start..end.min(clean.len()) {
        match clean[index] {
            '{' => level += 1,
            '}' => {
                level -= 1;
                if level < 0 {
                    return Some(index);
                }
            }
            _ => {}
        }
    }
    None
}

fn spelled(clean: &[char], position: usize, local_len: usize, expression: &[char]) -> Text {
    if re(r"\w+\Z").match_at(expression, 0).map_or(false, |m| m[1] == Some(expression.len())) {
        return expression.to_vec();
    }
    let before = rstrip(&clean[..position]).last().copied();
    let after = lstrip(&clean[(position + local_len).min(clean.len())..]).first().copied();
    if before == Some('[') && after == Some(']') {
        return expression.to_vec();
    }
    let mut t = cs("(");
    t.extend_from_slice(expression);
    t.push(')');
    t
}

/// `variants(source, name, limit=8)`.
pub fn variants(source: &[char], name: &[char], limit: usize) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let mut result = adjacent(source, &part);
    let literal = re(r"-?(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*\Z");
    for (start, end, local, first, last) in assignments(clean, part.opening + 1, part.end) {
        let expression = strip(&source[first..last]).to_vec();
        if !plain(&expression) {
            continue;
        }
        let Some(stop) = block_end(clean, part.opening + 1, start, part.end) else { continue };
        let body = &clean[end..stop];
        let l = st(&local);
        let operands: BTreeSet<String> =
            re(r"(?<![\w&])[A-Za-z_]\w*").find_all(&expression).iter().map(|m| st(&expression[m[0].unwrap()..m[1].unwrap()])).collect();
        if changed(&l, body) || operands.iter().any(|o| changed(o, body)) {
            continue;
        }
        let uses: Vec<usize> = re(&format!(r"\b{l}\b")).find_all(body).iter().map(|h| end + h[0].unwrap()).collect();
        let needed = if literal.match_at(&expression, 0).is_some() { 1 } else { 2 };
        if uses.len() < needed || volatile_read(clean, &expression) {
            continue;
        }
        let edits: Vec<Vec<Edit>> = uses.iter().map(|&u| vec![(u, u + local.len(), spelled(clean, u, local.len(), &expression))]).collect();
        let mut groups = edits.clone();
        if uses.len() > 1 {
            // with more uses than the limit has room for, the every-use child goes first or it is never made
            let at = if result.len() + uses.len() >= limit { 0 } else { groups.len() };
            groups.insert(at, edits.iter().flatten().cloned().collect());
        }
        for group in groups {
            result.push((cs(FAMILY), edit(source, &group)));
        }
        if result.len() >= limit {
            break;
        }
    }
    result.truncate(limit);
    result
}

fn int_or_zero(t: Option<&[char]>) -> Result<i128, ()> {
    match t {
        None => Ok(0),
        Some(t) => Ok(int0(t).map_err(|_| ())?.ok_or(())? as i128),
    }
}

fn indexed_copy_registers(rows: &[Row]) -> Result<bool, ()> {
    let read = cs(r"lw (\$\w+), (?:(0x[0-9a-f]+|[0-9]+))?\((\$\w+)\)");
    let n = rows.len();
    if n < 4 {
        return Ok(false);
    }
    for i in 0..n - 3 {
        let (target, current) = (&rows[i].1, &rows[i].2);
        let (Some(left), Some(right)) = (fullmatch(&[&read], 0, target), fullmatch(&[&read], 0, current)) else { continue };
        if int_or_zero(grp(target, &left, 2))? != 0 {
            continue;
        }
        if int_or_zero(grp(current, &right, 2))? != 0 {
            continue;
        }
        let (l1, l3) = (grp(target, &left, 1).unwrap(), grp(target, &left, 3).unwrap());
        let (r1, r3) = (grp(current, &right, 1).unwrap(), grp(current, &right, 3).unwrap());
        if l1 == l3 || (l1, l3) != (r3, r1) {
            continue;
        }
        let mut all = true;
        for (step, row) in [4i128, 8].iter().zip(&rows[i + 1..i + 3]) {
            let (a, b) = (fullmatch(&[&read], 0, &row.1), fullmatch(&[&read], 0, &row.2));
            let (Some(a), Some(b)) = (a, b) else {
                all = false;
                break;
            };
            let (a1, b1) = (grp(&row.1, &a, 1).unwrap(), grp(&row.2, &b, 1).unwrap());
            if a1 != b1 {
                all = false;
                break;
            }
            let (ao, bo) = (int_or_zero(grp(&row.1, &a, 2))?, int_or_zero(grp(&row.2, &b, 2))?);
            if !(ao == bo && bo == *step && grp(&row.1, &a, 3).unwrap() == l3 && grp(&row.2, &b, 3).unwrap() == r3) {
                all = false;
                break;
            }
        }
        if !all {
            continue;
        }
        let (store, old_store) = (&rows[i + 3].1, &rows[i + 3].2);
        let lead = cs(&format!("sw {}, ", st(l1)));
        if store.starts_with(&lead) && store.ends_with(&cs("($sp)")) {
            let mut expected = cs(&format!("sw {}, ", st(r1)));
            expected.extend_from_slice(&store[lead.len()..]);
            if *old_store == expected {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

/// `measured_record_copy_inline(source, name, rows, header='')`: `rows` are `(marker, target, candidate)`. `None`: Python raises.
pub fn measured_record_copy_inline(source: &[char], name: &[char], rows: &[Row], header: &[char]) -> Option<Vec<(Text, Text)>> {
    if !indexed_copy_registers(rows).ok()? {
        return Some(vec![]);
    }
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if has(r"\b(?:asm|__asm|__asm__)\b", part.body()) {
        return Some(vec![]);
    }
    let clean = &part.clean;
    let mut declarations: Vec<(Text, &str)> = vec![];
    let mut begin = part.opening + 1;
    let decl = cs(r"\s*(?:void\s*\*\s*([A-Za-z_]\w*)|f32\s+([A-Za-z_]\w*)\s*\[\s*3\s*\])\s*;");
    for end in declaration_ends(&part) {
        let seg: &[char] = if begin <= end { &clean[begin..end] } else { &[] };
        if let Some(m) = fullmatch(&[&decl], 0, seg) {
            let (n, kind) = match grp(seg, &m, 1) {
                Some(p) if !p.is_empty() => (p.to_vec(), "pointer"),
                _ => (grp(seg, &m, 2).unwrap().to_vec(), "array"),
            };
            declarations.retain(|d| d.0 != n);
            declarations.push((n, kind));
        }
        begin = end;
    }
    let kind_of = |n: &Text| declarations.iter().find(|d| &d.0 == n).map(|d| d.1);
    let mut macro_text = blank(header);
    macro_text.push('\n');
    macro_text.extend_from_slice(clean);
    let mut flat: Text = vec![];
    let mut i = 0;
    while i < macro_text.len() {
        if macro_text[i] == '\\' && macro_text.get(i + 1) == Some(&'\n') {
            flat.push(' ');
            i += 2;
        } else {
            flat.push(macro_text[i]);
            i += 1;
        }
    }
    let macros: Vec<Text> = re_m(r"^[ \t]*#\s*(?:define|undef)\s+([^\n]+)")
        .find_all(&flat)
        .iter()
        .map(|m| flat[m[2].unwrap()..m[3].unwrap()].to_vec())
        .collect();
    let copy = re_m(
        r"^([ \t]*)([A-Za-z_]\w*)\s*=\s*([^;{}\n]+);[ \t]*\n[ \t]*\*\s*\(\s*\(\s*([A-Za-z_]\w*)\s*\*\s*\)\s*([A-Za-z_]\w*)\s*\)\s*=\s*\*\s*\(\s*\(\s*\4\s*\*\s*\)\s*\2\s*\)\s*;",
    );
    let mut out = vec![];
    for hit in finditer(&copy, clean, part.opening + 1, part.end) {
        let (s, e) = (hit[0].unwrap(), hit[1].unwrap());
        let g = |n: usize| grp(clean, &hit, n).unwrap().to_vec();
        let (indent, local, address, record, array) = (g(1), g(2), g(3), g(4), g(5));
        if kind_of(&local) != Some("pointer") || kind_of(&array) != Some("array") {
            continue;
        }
        let prefix = rstrip(&clean[part.opening + 1..s]);
        if !matches!(prefix.last(), Some(';') | Some('{') | Some('}')) {
            continue;
        }
        if !has(r"\+.*\*|\*.*\+", &address) {
            continue;
        }
        let l = st(&local);
        let body = part.body();
        if re(&format!(r"\b{l}\b")).find_all(body).len() != 3 {
            continue;
        }
        let shadow = format!(r"\b[A-Za-z_]\w*(?:\s+\**\s*|\s*\*+\s*){}\s*(?=[;=,\[])", st(&array));
        if re(&shadow).find_all(body).len() != 1 {
            continue;
        }
        let wanted: BTreeSet<String> = [st(&local), st(&array), st(&record), "f32".to_string()].into_iter().collect();
        if macros.iter().any(|m| re(r"[A-Za-z_]\w*").find_all(m).iter().any(|x| wanted.contains(&st(&m[x[0].unwrap()..x[1].unwrap()])))) {
            continue;
        }
        if clean[s..e] != source[s..e] {
            continue;
        }
        let mut r = indent;
        r.extend(cs(&format!("*(({} *) {}) = *(({} *) (void *)(", st(&record), st(&array), st(&record))));
        r.extend_from_slice(&address);
        r.extend(cs("));"));
        out.push((cs(FAMILY), edit(source, &[(s, e, r)])));
    }
    out.truncate(3);
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "local_inline_repairs.variants" => {
            let limit = a.get(2).map_or(8, |l| int(l));
            if limit < 0 {
                return None;
            }
            Some(list(&variants(&text(a[0]), &text(a[1]), limit as usize), |(f, t)| tuple(&[s(f), s(t)])))
        }
        "local_inline_repairs.measured_record_copy_inline" => {
            let rows: Vec<Row> = items(a[2])
                .iter()
                .map(|r| {
                    let p = items(r);
                    (text(p[0]), text(p[1]), text(p[2]))
                })
                .collect();
            let header = a.get(3).map_or(vec![], |h| text(h));
            measured_record_copy_inline(&text(a[0]), &text(a[1]), &rows, &header).map(|v| list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_volatile_read_is_not_made_again() {
        let source = |ty: &str| cs(&format!("extern {ty} D_03000B38;\nvoid f(void) {{\n    u8 cur = D_03000B38;\n    if (cur == 0)\n        g(cur);\n}}\n"));
        assert_eq!(variants(&source("u8"), &cs("f"), 8).len(), 3);
        for ty in ["volatile u8", "vu8", "u8 volatile"] {
            assert!(variants(&source(ty), &cs("f"), 8).is_empty(), "{ty}");
        }
        let register = cs("#define KEYS (*(vu16 *)0x04000130)\nvoid f(void) {\n    u16 k = KEYS;\n    g(k);\n    h(k);\n}\n");
        assert!(variants(&register, &cs("f"), 8).is_empty());
    }

    #[test]
    fn every_use_is_offered_when_there_are_more_uses_than_the_limit() {
        let uses: String = (0..9).map(|n| format!("    g(p + {n});\n")).collect();
        let source = cs(&format!("void f(s32 *q) {{\n    s32 *p;\n    p = q + 4;\n{uses}}}\n"));
        let got = variants(&source, &cs("f"), 8);
        assert!(got.iter().any(|(_, t)| st(t).matches("(q + 4)").count() == 9));
    }
}
