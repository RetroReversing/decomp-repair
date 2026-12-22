//! A table of unknown type read by byte arithmetic (`*(u16 *)((i * 2) + (r * 0x8B4) + T)` over `extern char T[];`),
//! declared as the rows the reads say it has and subscripted: `extern struct { u16 a[0x45A]; } T[];` and `T[r].a[i]`.
//! GCC 2.7.2 keeps a symbol's `%lo` out of the load only for a declared array (ARRAY_REF/COMPONENT_REF), so no cast at
//! the use gives the code: 720, 455, 415, 210, 465 and 14 all went to 0 once the declaration changed.
//!
//! A rule cannot say it: the element type and stride are read from the body and written into the declaration, the sum's
//! terms come in any order and nesting, and every other use of the name needs its old type back as a cast.

use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, finditer, group, re, re_m, slice, Edit};
use super::{cs, escape, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "declared_stride_table",
    families: &["declared_stride_table"],
    needs: &["source", "name"],
    order: 2002,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "declared_stride_table";
const ELEMENTS: &str = r"(?:s8|u8|char|s16|u16|short|s32|u32|int|f32|float)";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn size(word: &str) -> usize {
    match word {
        "s8" | "u8" | "char" => 1,
        "s16" | "u16" | "short" => 2,
        _ => 4,
    }
}

fn number(t: &str) -> Option<usize> {
    let t = t.trim();
    match t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        Some(h) => usize::from_str_radix(h, 16).ok(),
        None => t.parse().ok(),
    }
}

fn hex(v: usize) -> String {
    if v > 9 { format!("0x{v:X}") } else { v.to_string() }
}

/// `text` without the parentheses that enclose all of it.
fn unwrap(mut text: &str) -> &str {
    loop {
        let t = text.trim();
        if !(t.starts_with('(') && t.ends_with(')')) {
            return t;
        }
        let mut depth = 0;
        for (i, c) in t.char_indices() {
            depth += (c == '(') as i32 - (c == ')') as i32;
            if depth == 0 && i + 1 < t.len() {
                return t;
            }
        }
        text = &t[1..t.len() - 1];
    }
}

/// Split at the top-level `+` (or `*`); `None` for a top-level operator that makes it no plain sum.
fn split(text: &str, by: char) -> Option<Vec<String>> {
    let (mut depth, mut from, mut out) = (0i32, 0, vec![]);
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    for (n, &(i, c)) in chars.iter().enumerate() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '<' | '&' | '|' | '^' | '?' | '/' | '%' if depth == 0 => {
                if !(c == '&' && text[..i].trim_end().is_empty()) {
                    return None;
                }
            }
            '-' if depth == 0 && by == '+' && chars.get(n + 1).map(|x| x.1) != Some('>') => return None,
            c if c == by && depth == 0 => {
                out.push(text[from..i].trim().to_string());
                from = i + 1;
            }
            _ => {}
        }
    }
    out.push(text[from..].trim().to_string());
    out.iter().all(|t| !t.is_empty()).then_some(out)
}

/// Every term of the sum, nested parenthesised sums opened.
fn terms(text: &str) -> Option<Vec<String>> {
    let mut out = vec![];
    for part in split(unwrap(text), '+')? {
        let inner = unwrap(&part);
        if inner != part && split(inner, '+').is_some_and(|s| s.len() > 1) {
            out.extend(terms(inner)?);
        } else {
            out.push(inner.to_string());
        }
    }
    Some(out)
}

/// `(x, k)` of `x * k` or `k * x`.
fn scaled(term: &str) -> Option<(String, usize)> {
    let parts = split(term, '*')?;
    let [a, b] = parts.as_slice() else { return None };
    if let Some(k) = number(b) {
        return Some((unwrap(a).to_string(), k));
    }
    number(a).map(|k| (unwrap(b).to_string(), k))
}

struct Read {
    span: (usize, usize),
    element: String,
    row: String,
    stride: usize,
    /// column in elements: the index expression and a constant part.
    column: Option<String>,
    offset: usize,
}

impl Read {
    fn index(&self) -> String {
        match (&self.column, self.offset) {
            (None, o) => hex(o),
            (Some(c), 0) => c.clone(),
            (Some(c), o) => format!("{c} + {}", hex(o)),
        }
    }
}

struct Table {
    name: String,
    original: String,
    declaration: (usize, usize),
    scalar: bool,
}

/// The read `*(E *)(sum)` whose sum names the table, from the term list.
fn classify(span: (usize, usize), element: &str, sum: &[String], table: &Table) -> Option<Read> {
    let named = |t: &str| {
        let t = t.trim();
        let mut t = t;
        while t.starts_with('(') {
            let Some(end) = t.find(')') else { break };
            let cast = &t[1..end];
            if !re(r"^\s*(?:unsigned\s+)?(?:u32|s32|int|char|u8|s8|void)\s*\*?\s*$").match_at(&cs(cast), 0).is_some() {
                break;
            }
            t = t[end + 1..].trim();
        }
        if table.scalar { t.strip_prefix('&').map(str::trim) == Some(table.name.as_str()) } else { t == table.name || t == format!("&{}[0]", table.name) }
    };
    let width = size(element);
    let mut rest: Vec<&String> = sum.iter().filter(|t| !named(t)).collect();
    if rest.len() + 1 != sum.len() {
        return None;
    }
    // A scalar `&D + n` moves 4 bytes a step, so its terms are in words.
    let unit = if table.scalar { 4 } else { 1 };
    let stride = rest.iter().filter_map(|t| scaled(t)).map(|(_, k)| k * unit).filter(|&k| k > width).max()?;
    let at = rest.iter().position(|t| scaled(t).is_some_and(|(_, k)| k * unit == stride))?;
    let row = scaled(rest.remove(at))?.0;
    if stride % width != 0 {
        return None;
    }
    let (mut column, mut offset) = (vec![], 0);
    for term in rest {
        if let Some(v) = number(term) {
            let v = v * unit;
            if v % width != 0 {
                return None;
            }
            offset += v / width;
        } else if let Some((x, k)) = scaled(term) {
            let k = k * unit;
            if k % width != 0 {
                return None;
            }
            column.push(if k == width { x } else { format!("({x}) * {}", hex(k / width)) });
        } else if width == unit {
            column.push(term.clone());
        } else {
            return None;
        }
    }
    let column = (!column.is_empty()).then(|| column.join(" + "));
    Some(Read { span, element: element.to_string(), row, stride, column, offset })
}

fn line_of(source: &[char], at: usize, end: usize) -> (usize, usize) {
    let start = source[..at].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
    let stop = source[end..].iter().position(|&c| c == '\n').map_or(source.len(), |i| end + i);
    if source[start..at].iter().all(|c| c.is_whitespace()) && source[end..stop].iter().all(|c| c.is_whitespace()) {
        return (start, (stop + 1).min(source.len()));
    }
    (at, end)
}

/// Locals assigned once with a sum that names the table and used only as `*(E *)(local + ..)`: their terms, and the
/// statements to drop.
fn base_locals(source: &[char], clean: &[char], body: (usize, usize), table: &Table) -> Vec<(String, Vec<String>, Vec<(usize, usize)>)> {
    let set = re(&format!(r"(?<![\w.>*])({IDENT})[ \t]*=(?!=)([^;{{}}]*(?<![\w.>]){}\b[^;{{}}]*);", st(&escape(&cs(&table.name)))));
    let region = slice(clean, body.0, body.1);
    let mut found = vec![];
    for m in finditer(&set, region, 0, region.len()) {
        let local = st(group(region, &m, 1));
        let (Some(from), Some(to)) = (m[0], m[1]) else { continue };
        let value = st(&source[body.0 + m[4].unwrap()..body.0 + m[5].unwrap()]);
        let Some(sum) = terms(&value) else { continue };
        if !sum.iter().any(|t| scaled(t).is_some()) {
            continue;
        }
        let word = re(&format!(r"(?<![\w.>]){local}\b"));
        let decl = re_m(&format!(r"^[ \t]*(?:unsigned\s+)?{IDENT}\b[ \t]*\*?[ \t]*{local}[ \t]*;[ \t]*\n"));
        let Some(d) = decl.search(region, 0) else { continue };
        let writes = re(&format!(r"(?<![\w.>*]){local}\s*(?:[-+*/|&^]?=(?!=)|\+\+|--)")).find_all(region).len();
        let uses = word.find_all(region).len();
        let reads = re(&format!(r"\*\s*\(\s*{ELEMENTS}\s*\*\s*\)\s*(?:\(\s*)?{local}\b")).find_all(region).len();
        if writes == 1 && uses == reads + 2 {
            found.push((local, sum, vec![(body.0 + d[0].unwrap(), body.0 + d[1].unwrap()), line_of(clean, body.0 + from, body.0 + to)]));
        }
    }
    found
}

fn reads(source: &[char], clean: &[char], body: (usize, usize), table: &Table, locals: &[(String, Vec<String>, Vec<(usize, usize)>)]) -> Option<Vec<Read>> {
    let deref = re(&format!(r"\*\s*(\(\s*)?\(\s*({ELEMENTS})\s*\*\s*\)\s*"));
    let region = slice(clean, body.0, body.1);
    let mut found = vec![];
    for m in finditer(&deref, region, 0, region.len()) {
        let element = st(group(region, &m, 2));
        let (start, mut at) = (body.0 + m[0].unwrap(), body.0 + m[1].unwrap());
        let wrapped = m[2].is_some();
        let (sum, mut stop) = if clean.get(at) == Some(&'(') {
            let end = close(clean, at, '(', ')')?;
            (st(&source[at + 1..end - 1]), end)
        } else if let Some(local) = locals.iter().find(|l| st(slice(clean, at, at + l.0.len())) == l.0) {
            (local.0.clone(), at + local.0.len())
        } else {
            continue;
        };
        if wrapped {
            while clean.get(stop).is_some_and(|c| c.is_whitespace()) {
                stop += 1;
            }
            if clean.get(stop) != Some(&')') {
                continue;
            }
            stop += 1;
        }
        at = start;
        let Some(mut sum) = terms(&sum) else { continue };
        if let Some(local) = locals.iter().find(|l| sum.iter().any(|t| *t == l.0)) {
            sum.retain(|t| *t != local.0);
            sum.extend(local.1.clone());
        }
        let mentions = re(&format!(r"(?<![\w.>]){}\b", st(&escape(&cs(&table.name)))));
        if !sum.iter().any(|t| mentions.search(&cs(t), 0).is_some()) {
            continue;
        }
        if let Some(read) = classify((at, stop), &element, &sum, table) {
            found.push(read);
        }
    }
    Some(found)
}

fn tables(clean: &[char]) -> Vec<Table> {
    let decl = re_m(&format!(r"^[ \t]*extern\s+(unsigned\s+char|signed\s+char|char|u8|s8|M2C_UNK8|M2C_UNK)\s+({IDENT})\s*(\[\s*\])?\s*;"));
    finditer(&decl, clean, 0, clean.len())
        .iter()
        .filter_map(|m| {
            let kind = st(group(clean, m, 1));
            let scalar = m[6].is_none();
            // A scalar byte extern is one byte: only m2c's word placeholder is indexed through `&`.
            if scalar && kind != "M2C_UNK" {
                return None;
            }
            if !scalar && kind == "M2C_UNK" {
                return None;
            }
            let (a, b) = (m[0]?, m[1]?);
            Some(Table { name: st(group(clean, m, 2)), original: kind, declaration: (a, b), scalar })
        })
        .collect()
}

/// The children for one table: a record of one array, a record with one member, a two-dimensional array.
fn rewrite(source: &[char], clean: &[char], body: (usize, usize), table: &Table) -> Vec<Text> {
    let locals = base_locals(source, clean, body, table);
    let Some(found) = reads(source, clean, body, table, &locals) else { return vec![] };
    let Some(first) = found.first() else { return vec![] };
    let (element, stride) = (first.element.clone(), first.stride);
    if found.iter().any(|r| r.element != element || r.stride != stride) {
        return vec![];
    }
    let width = size(&element);
    let count = stride / width;
    let flat = found.iter().all(|r| r.column.is_none() && r.offset == 0);
    let mut shapes: Vec<(String, Box<dyn Fn(&Read) -> String>)> = vec![];
    let name = table.name.clone();
    let record = {
        let n = name.clone();
        if flat {
            let pad = stride - width;
            (
                format!("extern struct {{ {element} v; char pad[{}]; }} {name}[];", hex(pad)),
                Box::new(move |r: &Read| format!("{n}[{}].v", r.row)) as Box<dyn Fn(&Read) -> String>,
            )
        } else {
            (
                format!("extern struct {{ {element} a[{}]; }} {name}[];", hex(count)),
                Box::new(move |r: &Read| format!("{n}[{}].a[{}]", r.row, r.index())) as Box<dyn Fn(&Read) -> String>,
            )
        }
    };
    shapes.push(record);
    let n = name.clone();
    shapes.push((
        format!("extern {element} {name}[][{}];", hex(count)),
        Box::new(move |r: &Read| format!("{n}[{}][{}]", r.row, r.index())),
    ));
    let mention = re(&format!(r"(&\s*)?(?<![\w.>]){}\b", st(&escape(&cs(&name)))));
    let region = slice(clean, body.0, body.1);
    let dropped: Vec<(usize, usize)> = locals.iter().flat_map(|l| l.2.clone()).collect();
    shapes
        .into_iter()
        .filter_map(|(declaration, spell)| {
            let mut edits: Vec<Edit> = vec![(table.declaration.0, table.declaration.1, cs(&declaration))];
            for r in &found {
                edits.push((r.span.0, r.span.1, cs(&spell(r))));
            }
            edits.extend(dropped.iter().map(|&(a, b)| (a, b, vec![])));
            // Every other use keeps the old type's arithmetic.
            for m in finditer(&mention, region, 0, region.len()) {
                let (a, b) = (body.0 + m[0].unwrap(), body.0 + m[1].unwrap());
                if edits.iter().any(|e| e.0 <= a && a < e.1) {
                    continue;
                }
                let ampersand = m[2].is_some();
                if table.scalar && !ampersand {
                    return None;
                }
                edits.push((a, b, cs(&format!("(({} *) {name})", table.original))));
            }
            Some(edit(source, &edits))
        })
        .collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let body = (part.opening + 1, part.end.saturating_sub(1));
    let mut result: Vec<(Text, Text)> = vec![];
    let mut together: Vec<Text> = vec![];
    let all = tables(&part.clean);
    for table in all.iter().take(8) {
        let made = rewrite(source, &part.clean, body, table);
        if let Some(first) = made.first() {
            together.push(first.clone());
        }
        result.extend(made.into_iter().map(|t| (cs(FAMILY), t)));
    }
    if together.len() > 1 {
        let mut text = source.to_vec();
        for _ in 0..together.len() {
            let Some(part) = view(&text, name) else { break };
            let body = (part.opening + 1, part.end.saturating_sub(1));
            let next = tables(&part.clean).iter().find_map(|t| rewrite(&text, &part.clean, body, t).into_iter().next());
            match next {
                Some(next) => text = next,
                None => break,
            }
        }
        result.insert(0, (cs(FAMILY), text));
    }
    // A byte offset stepped beside the counter reads the same table a second way, and the rows alone leave it: the
    // offset becomes `i * K` first (uphill alone, 781 -> 1076) and the declaration takes it from there (-> 14).
    for (_, companion) in super::counter_companion_repairs::variants(source, name).unwrap_or_default().into_iter().take(2) {
        let Some(part) = view(&companion, name) else { continue };
        let body = (part.opening + 1, part.end.saturating_sub(1));
        for table in tables(&part.clean).iter().take(4) {
            for child in rewrite(&companion, &part.clean, body, table).into_iter().take(1) {
                result.insert(0, (cs(FAMILY), child));
            }
        }
    }
    result.truncate(8);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "declared_stride_table.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn made(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f")).iter().map(|(_, t)| st(t)).collect()
    }

    #[test]
    fn a_row_and_column_sum_becomes_both_declared_shapes() {
        let out = made("extern char D[];\nint f(int idx, int r) {\n    return *(u16 *)(((idx * 2) + (r * 0x8B4)) + D);\n}\n");
        assert!(out[0].contains("extern struct { u16 a[0x45A]; } D[];") && out[0].contains("return D[r].a[idx];"), "{}", out[0]);
        assert!(out[1].contains("extern u16 D[][0x45A];") && out[1].contains("return D[r][idx];"), "{}", out[1]);
    }

    #[test]
    fn a_byte_column_read_and_another_use_of_the_name() {
        let out = made("extern char D[];\nint f(int row, u8 *st) {\n    use(D + row);\n    return *(s8 *)((row * 0x15) + D + M2C_FIELD(st, u8 *, 0x842));\n}\n");
        assert!(out[0].contains("D[row].a[M2C_FIELD(st, u8 *, 0x842)]") && out[0].contains("use(((char *) D) + row);"), "{}", out[0]);
    }

    #[test]
    fn a_stride_with_no_column_is_a_member_at_the_front() {
        let out = made("extern u8 D[];\nint f(int i) {\n    if (*((s32 *) (D + i * 0x330)) == 0) {\n        return 0;\n    }\n    return *(s32 *) (D + i * 0x330) + 0x24;\n}\n");
        assert!(out[0].contains("extern struct { s32 v; char pad[0x32C]; } D[];") && out[0].contains("return D[i].v + 0x24;"), "{}", out[0]);
    }

    #[test]
    fn a_base_local_is_read_through() {
        let out = made("extern char D[];\nf32 f(int a, int idx) {\n    u32 base;\n    base = a * 0x38 + (u32)D;\n    return *(f32 *)(base + idx * 4) + 4.0f;\n}\n");
        assert!(out[0].contains("return D[a].a[idx] + 4.0f;") && !out[0].contains("base"), "{}", out[0]);
    }

    #[test]
    fn mixed_strides_and_unscaled_sums_are_left_alone() {
        assert!(made("extern char D[];\nint f(int i) {\n    return *(s32 *)(D + i * 8) + *(s32 *)(D + i * 12);\n}\n").is_empty());
        assert!(made("extern char D[];\nint f(int i) {\n    return *(s32 *)(D + i);\n}\n").is_empty());
    }
}
