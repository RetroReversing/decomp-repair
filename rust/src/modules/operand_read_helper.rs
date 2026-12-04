//! operand_read_helper.py: an operand read written as a private inline helper, with the join copy kept and the constant
//! before the dispatch. Public Python-named functions: `variants_helper`, `variants_early`, `variants_hoist`,
//! `variants_bundle` and `variants`. `Err(())` is where Python raises (`int(text, 0)` on a `case` constant with a suffix
//! or octal-looking digits, `str.index` of a statement that is not there, `rindex`); `dispatch` answers `ni`.
use super::csource::{find, strip};
use super::integer_repair_support::{edit, view, View, IDENT, NUMBER};
use super::pattern_repairs::{finditer, find_text, group, py_int, re, re_m, rstrip, slice, slice_from, span, Edit};
use super::escape;
use crate::pyre::Regex;

type Text = Vec<char>;
type R<T> = Result<T, ()>;
const FAMILY: &str = "operand_read_helper";
const EARLY: &str = "operand_read_helper_early";
const HOIST: &str = "dispatch_constant_hoist";
const BUNDLE: &str = "operand_read_dispatch_bundle";
const HELPER: &str = "read_operand";
const HOISTED: &str = "hoisted_const";
const MAX_BLOCKS: usize = 4;
const HEX_FF: &str = r"0[xX][fF][fF]";

fn chars(s: &str) -> Text {
    s.chars().collect()
}

fn string(t: &[char]) -> String {
    t.iter().collect()
}

fn full(pattern: &str, text: &[char]) -> Option<Vec<Option<usize>>> {
    re(&format!("(?:{pattern})\\Z")).match_at(text, 0)
}

fn ladder_pattern() -> String {
    format!(
        r"if\s*\((?P<cond>[^{{}}]+?)\)\s*\{{\s*(?P<x1>{IDENT})\s*=\s*(?P<callee>{IDENT})\s*\(\s*(?P<p>{IDENT})\s*,\s*(?P<ci>{IDENT})\s*&\s*{HEX_FF}\s*\)\s*;\s*\}}\s*else\s*\{{\s*(?P<i2>{IDENT})\s*&=\s*(?P<mask>{NUMBER})\s*;\s*if\s*\(\s*(?P<i3>{IDENT})\s*(?P<op><=|<)\s*(?P<n>[^(){{}};]+?|\([^(){{}};]*\))\s*\)\s*\{{\s*(?P<x2>{IDENT})\s*=\s*(?P<arr1>[^;{{}}\[\]]+?)\[\s*(?P<i4>{IDENT})\s*\]\s*;\s*\}}\s*else\s*\{{\s*(?P<x3>{IDENT})\s*=\s*(?P<arr2>[^;{{}}\[\]]+?)\[\s*(?P<i5>{IDENT})\s*\]\s*;\s*\}}\s*\}}"
    )
}

fn plain_regex() -> Regex {
    re(&format!(r"(?P<set>(?P<iv>{IDENT})\s*=\s*(?P<ie>[^;{{}}]+?)\s*;\s*){}", ladder_pattern()))
}

fn scaffold_regex() -> Regex {
    let ladder = ladder_pattern().replace("(?P<x1>", "(?P<v1>").replace("(?P<x2>", "(?P<v2>").replace("(?P<x3>", "(?P<v3>");
    re(&format!(
        r"\{{\s*(?P<vt>{IDENT})\s+(?P<val>{IDENT})\s*;\s*(?P<ct>{IDENT})\s+(?P<code>{IDENT})\s*=\s*(?P<ce>[^;{{}}]+?)\s*;\s*(?P<iv>{IDENT})\s*=\s*(?P<ie>[^;{{}}]+?)\s*;\s*do\s*\{{\s*{ladder}\s*(?P<x>{IDENT})\s*=\s*(?P<v4>{IDENT})\s*;\s*\}}\s*while\s*\(\s*0\s*\)\s*;\s*\}}"
    ))
}

fn named(regex: &Regex, text: &[char], m: &[Option<usize>], name: &str) -> Text {
    group(text, m, regex.names[name]).to_vec()
}

struct Fields {
    x: Text,
    callee: Text,
    p: Text,
    mask: Text,
    limit: i128,
    arr1: Text,
    arr2: Text,
    selector: Text,
    index: Text,
}

/// `_count(text)`: the integer of `16`, `(16)` or `(16 - 1)`.
fn count(text: &[char]) -> R<Option<i128>> {
    let t = strip(text);
    let Some(m) = full(r"\(?\s*(\d+)\s*(?:-\s*(\d+))?\s*\)?", t) else { return Ok(None) };
    let a = py_int(group(t, &m, 1), 10).ok_or(())?;
    let b = if m[4].is_some() { py_int(group(t, &m, 2), 10).ok_or(())? } else { 0 };
    Ok(Some(a - b))
}

/// `_selector(cond)`: the flag expression the helper's `u8 sel` is passed for the ladder's condition.
fn selector(cond: &[char]) -> Option<Text> {
    let cond = strip(cond);
    if let Some(m) = full(r"\(?\s*(.+?)\s*\)?\s*!=\s*0", cond) {
        return Some(group(cond, &m, 1).to_vec());
    }
    if let Some(m) = full(&format!(r"{HEX_FF}\s*&\s*\((.+)\)|\((.+)\)\s*&\s*{HEX_FF}"), cond) {
        let inner = if m[2].is_some() { group(cond, &m, 1) } else { group(cond, &m, 2) };
        return Some(chars(&format!("({}) & 0xFF", string(strip(inner)))));
    }
    if full(IDENT, cond).is_some() { Some(cond.to_vec()) } else { None }
}

fn ladder(regex: &Regex, text: &[char], hit: &[Option<usize>], scaffold: bool) -> R<Option<Fields>> {
    let g = |n: &str| named(regex, text, hit, n);
    let result;
    if scaffold {
        let val = g("val");
        let vs = [g("v1"), g("v2"), g("v3"), g("v4")];
        if vs.iter().any(|v| *v != val) {
            return Ok(None);
        }
        let ci = g("ci");
        if ci != g("iv") && ci != g("code") {
            return Ok(None);
        }
        if ci == g("code") && strip(&g("ce")) != strip(&g("ie")) {
            return Ok(None);
        }
        result = g("x");
    } else {
        if g("x1") != g("x2") || g("x1") != g("x3") || g("ci") != g("iv") {
            return Ok(None);
        }
        result = g("x1");
    }
    let iv = g("iv");
    if [g("i2"), g("i3"), g("i4"), g("i5")].iter().any(|v| *v != iv) {
        return Ok(None);
    }
    let Some(limit) = count(&g("n"))? else { return Ok(None) };
    let Some(selector) = selector(&g("cond")) else { return Ok(None) };
    Ok(Some(Fields {
        x: result,
        callee: g("callee"),
        p: g("p"),
        mask: g("mask"),
        limit: limit + if g("op") == ['<', '='] { 1 } else { 0 },
        arr1: strip(&g("arr1")).to_vec(),
        arr2: strip(&g("arr2")).to_vec(),
        selector,
        index: strip(&g("ie")).to_vec(),
    }))
}

/// `_blocks(source, name)`: (part, [(start, end, fields)]) of the reads in the function, in order.
fn blocks(source: &[char], name: &[char]) -> R<Option<(View, Vec<(usize, usize, Fields)>)>> {
    let Some(part) = view(source, name) else { return Ok(None) };
    let clean = &part.clean;
    if re_m(r"\b(?:goto|asm|__asm__|setjmp)\b|^\s*#").search(slice(clean, part.opening, part.end), 0).is_some() {
        return Ok(None);
    }
    let mut found: Vec<(usize, usize, Fields)> = vec![];
    for (scaffold, regex) in [(true, scaffold_regex()), (false, plain_regex())] {
        let region = slice(clean, 0, part.end);
        for hit in finditer(&regex, region, part.opening + 1, part.end) {
            let (hs, he) = span(&hit, 0);
            if let Some(fields) = ladder(&regex, region, &hit, scaffold)? {
                if !found.iter().any(|(start, end, _)| hs < *end && *start < he) {
                    found.push((hs, he, fields));
                }
            }
        }
    }
    found.sort_by_key(|f| f.0);
    Ok(if (1..=MAX_BLOCKS).contains(&found.len()) { Some((part, found)) } else { None })
}

/// `_declared_type(part, name)`: the type `name` is declared with in the function, as written.
fn declared_type(part: &View, name: &[char]) -> R<Option<Text>> {
    let head = slice(&part.clean, 0, part.opening);
    let signature: Text = if head.contains(&'(') {
        let open = head.iter().rposition(|&c| c == '(').unwrap();
        let close = head.iter().rposition(|&c| c == ')').ok_or(())?;
        slice(head, open + 1, close).to_vec()
    } else {
        vec![]
    };
    let mut pieces: Vec<Text> = signature.split(|&c| c == ',').map(|p| p.to_vec()).collect();
    pieces.extend(slice(&part.clean, part.opening + 1, part.end).split(|&c| c == ';').map(|p| p.to_vec()));
    let shape = re(&format!(
        r"\s*(?:register\s+)?(?P<type>(?:{IDENT}\s+)*{IDENT}(?:\s*\*+)?)\s*(?:\*\s*)*(?P<name>{IDENT})\s*"
    ));
    let full_shape = re(&format!(
        r"(?:\s*(?:register\s+)?(?P<type>(?:{IDENT}\s+)*{IDENT}(?:\s*\*+)?)\s*(?:\*\s*)*(?P<name>{IDENT})\s*)\Z"
    ));
    let _ = shape;
    for piece in &pieces {
        if let Some(m) = full_shape.match_at(piece, 0) {
            if named(&full_shape, piece, &m, "name") == name {
                let text = strip(piece);
                let at = (0..=text.len().saturating_sub(name.len())).rev().find(|&i| text[i..].starts_with(name)).ok_or(())?;
                let before = &text[..at];
                let mut t = before.to_vec();
                if let Some(r) = re(r"^register\s+").match_at(before, 0) {
                    t = before[r[1].unwrap()..].to_vec();
                }
                return Ok(Some(strip(&t).to_vec()));
            }
        }
    }
    Ok(None)
}

fn helper_text(name: &str, fields: &Fields, pointer_type: &str, result_type: &str) -> String {
    let star = if pointer_type.ends_with('*') { "" } else { " " };
    format!(
        "static __inline__ {result_type} {name}({pointer_type}{star}{p}, u8 sel, u8 idx)\n{{\n  {result_type} value;\n  if (sel)\n  {{\n    value = {callee}({p}, idx & 0xFF);\n  }}\n  else\n  {{\n    idx &= {mask};\n    if (idx < {limit})\n    {{\n      value = {arr1}[idx];\n    }}\n    else\n    {{\n      value = {arr2}[idx];\n    }}\n  }}\n  return value;\n}}\n",
        p = string(&fields.p),
        callee = string(&fields.callee),
        mask = string(&fields.mask),
        limit = fields.limit,
        arr1 = string(&fields.arr1),
        arr2 = string(&fields.arr2),
    )
}

type Outline = (Text, Vec<Text>);

/// `_outline(source, name)`: (source with every read a helper call, [result names]).
fn outline(source: &[char], name: &[char]) -> R<Option<Outline>> {
    let Some((part, found)) = blocks(source, name)? else { return Ok(None) };
    if find_text(source, &chars(HELPER), 0).is_some() {
        return Ok(None);
    }
    let mut helpers: Vec<(Vec<Text>, String)> = vec![];
    let (mut texts, mut edits, mut results): (Vec<String>, Vec<Edit>, Vec<Text>) = (vec![], vec![], vec![]);
    for (start, end, fields) in &found {
        let Some(pointer_type) = declared_type(&part, &fields.p)?.filter(|t| !t.is_empty()) else { return Ok(None) };
        let Some(result_type) = declared_type(&part, &fields.x)?.filter(|t| !t.is_empty()) else { return Ok(None) };
        let key: Vec<Text> = vec![
            fields.callee.clone(),
            fields.p.clone(),
            fields.mask.clone(),
            chars(&fields.limit.to_string()),
            fields.arr1.clone(),
            fields.arr2.clone(),
            pointer_type.clone(),
            result_type.clone(),
        ];
        let helper = match helpers.iter().find(|(k, _)| *k == key) {
            Some((_, n)) => n.clone(),
            None => {
                let n = if helpers.is_empty() { HELPER.to_string() } else { format!("{HELPER}_{}", helpers.len() + 1) };
                texts.push(helper_text(&n, fields, &string(&pointer_type), &string(&result_type)));
                helpers.push((key, n.clone()));
                n
            }
        };
        let call = format!("{} = {helper}({}, {}, {});", string(&fields.x), string(&fields.p), string(&fields.selector), string(&fields.index));
        edits.push((*start, *end, chars(&call)));
        results.push(fields.x.clone());
    }
    let Some(sp) = find(source, name) else { return Ok(None) };
    edits.push((sp.0, sp.0, chars(&format!("{}\n", texts.join("\n")))));
    Ok(Some((edit(source, &edits), results)))
}

pub fn variants_helper(source: &[char], name: &[char]) -> R<Vec<(String, Text)>> {
    Ok(match outline(source, name)? {
        Some(o) => vec![(FAMILY.to_string(), o.0)],
        None => vec![],
    })
}

/// `_early(revised, first_call, result)`: `result = 0;` immediately before the first read's call statement.
fn early(revised: &[char], first_call: &[char], result: &[char]) -> R<Text> {
    let at = find_text(revised, first_call, 0).ok_or(())?;
    let line = revised[..at].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    let indent: Text = revised[line..].iter().take_while(|&&c| c == ' ' || c == '\t').cloned().collect();
    let mut out = revised[..line].to_vec();
    out.extend_from_slice(&indent);
    out.extend_from_slice(result);
    out.extend(chars(" = 0;\n"));
    out.extend_from_slice(&revised[line..]);
    Ok(out)
}

fn helper_children(source: &[char], name: &[char]) -> R<Option<(Text, Vec<Text>, Option<Text>)>> {
    let Some((revised, results)) = outline(source, name)? else { return Ok(None) };
    let first = re_m(&format!(r"^[ \t]*{} = {HELPER}(?:_\d+)?\(.*;$", string(&escape(&results[0])))).search(&revised, 0);
    let first = first.map(|m| strip(slice(&revised, m[0].unwrap(), m[1].unwrap())).to_vec());
    Ok(Some((revised, results, first)))
}

pub fn variants_early(source: &[char], name: &[char]) -> R<Vec<(String, Text)>> {
    let Some((revised, results, Some(first))) = helper_children(source, name)? else { return Ok(vec![]) };
    let mut children = vec![];
    let mut seen: Vec<Vec<Text>> = vec![];
    let last = results.len() - 1;
    for chosen in [&results[last..], &results[..1], &results[..]] {
        let mut key: Vec<Text> = vec![];
        for c in chosen {
            if !key.contains(c) {
                key.push(c.clone());
            }
        }
        if seen.contains(&key) {
            continue;
        }
        seen.push(key.clone());
        let mut text = revised.clone();
        for variable in key.iter().rev() {
            text = early(&text, &first, variable)?;
        }
        children.push((EARLY.to_string(), text));
    }
    Ok(children)
}

/// `int(text, 0)` for a literal that matched `NUMBER` (a suffix or `010` raises in Python).
fn int0(text: &[char]) -> R<i128> {
    if text.len() > 1 && (text[1] == 'x' || text[1] == 'X') {
        return py_int(&text[2..], 16).ok_or(());
    }
    if text.len() > 1 && text[0] == '0' && text.iter().any(|&d| d != '0') {
        return Err(());
    }
    py_int(text, 10).ok_or(())
}

type Labels = Vec<(i128, usize, usize)>;

/// `_switch(part)`: (switch start, end, the case constants and their label spans) of the first `switch` with two or more cases.
fn switch(part: &View) -> R<Option<(usize, usize, Labels)>> {
    let clean = &part.clean;
    let region = slice(clean, part.opening, part.end);
    for hit in finditer(&re(r"\bswitch\s*\([^;{}]*\)\s*\{"), region, 0, region.len()) {
        let start = part.opening + hit[0].unwrap();
        let at = part.opening + hit[1].unwrap() - 1;
        let (mut depth, mut end) = (0i64, None);
        for index in at..part.end.min(clean.len()) {
            depth += (clean[index] == '{') as i64 - (clean[index] == '}') as i64;
            if depth == 0 {
                end = Some(index);
                break;
            }
        }
        let Some(end) = end else { continue };
        let inside = slice(clean, at, end);
        let mut labels: Labels = vec![];
        for found in finditer(&re(&format!(r"\bcase\s+({NUMBER})\s*:")), inside, 0, inside.len()) {
            labels.push((int0(group(inside, &found, 1))?, at + found[0].unwrap(), at + found[1].unwrap()));
        }
        if labels.len() >= 2 {
            return Ok(Some((start, end, labels)));
        }
    }
    Ok(None)
}

/// Python `str.splitlines(keepends=True)`.
fn split_lines(t: &[char]) -> Vec<Text> {
    let mut out = vec![];
    let mut line: Text = vec![];
    let mut i = 0;
    while i < t.len() {
        let c = t[i];
        line.push(c);
        let breaks = matches!(c, '\n' | '\r' | '\u{b}' | '\u{c}' | '\u{1c}' | '\u{1d}' | '\u{1e}' | '\u{85}' | '\u{2028}' | '\u{2029}');
        if breaks {
            if c == '\r' && t.get(i + 1) == Some(&'\n') {
                line.push('\n');
                i += 1;
            }
            out.push(std::mem::take(&mut line));
        }
        i += 1;
    }
    if !line.is_empty() {
        out.push(line);
    }
    out
}

/// `_after_declarations(clean, part)`: the offset just after the last line of the function's leading run of plain declarations.
fn after_declarations(clean: &[char], part: &View) -> usize {
    let (mut position, mut last) = (part.opening + 1, part.opening + 1);
    let declaration = re(&format!(
        r"^[ \t]*(?:(?:register|volatile)\s+)*(?:{IDENT}\s+)+\**\s*{IDENT}(?:\[\d+\])?\s*(?:=[^;]*)?;[ \t]*$"
    ));
    for line in split_lines(slice(clean, part.opening + 1, part.end)) {
        let text = strip(&line);
        let trimmed: Text = {
            let mut l = line.clone();
            while l.last() == Some(&'\n') {
                l.pop();
            }
            l
        };
        if !text.is_empty() && declaration.match_at(&trimmed, 0).is_none() {
            break;
        }
        position += line.len();
        if !text.is_empty() {
            last = position;
        }
    }
    last
}

fn hoist(source: &[char], name: &[char]) -> R<Option<Text>> {
    let Some(part) = view(source, name) else { return Ok(None) };
    if find_text(source, &chars(HOISTED), 0).is_some() || re(r"\b(?:goto|asm|__asm__)\b").search(slice(&part.clean, part.opening, part.end), 0).is_some() {
        return Ok(None);
    }
    let Some((start, end, labels)) = switch(&part)? else { return Ok(None) };
    let clean = &part.clean;
    let mut best: Option<(i128, usize, usize)> = None;
    for l in labels.iter().filter(|l| l.0 > 0) {
        if best.map_or(true, |b| l.0 > b.0) {
            best = Some(*l);
        }
    }
    let Some((value, _, body)) = best else { return Ok(None) };
    let stop = labels.iter().filter(|l| l.1 > body).map(|l| l.1).min().unwrap_or(end);
    let assignment_re = re_m(r"^(?P<indent>[ \t]*)(?P<lhs>[^;{}=\n]+?)\s*=\s*(?P<rhs>[^;{}=][^;{}]*?)\s*;");
    let limited = slice(clean, 0, stop);
    let Some(a) = assignment_re.search(limited, body) else { return Ok(None) };
    let line = clean[..start].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    let indent: Text = clean[line..].iter().take_while(|&&c| c == ' ' || c == '\t').cloned().collect();
    let (a_indent, lhs, rhs) = (named(&assignment_re, limited, &a, "indent"), named(&assignment_re, limited, &a, "lhs"), named(&assignment_re, limited, &a, "rhs"));
    let rewrite = format!("{}{} = ({}) + ({HOISTED} - {value});", string(&a_indent), string(strip(&lhs)), string(&rhs));
    let anchor = after_declarations(clean, &part);
    Ok(Some(edit(
        source,
        &[
            (a[0].unwrap(), a[1].unwrap(), chars(&rewrite)),
            (line, line, chars(&format!("{}{HOISTED} = {value};\n", string(&indent)))),
            (anchor, anchor, chars(&format!("  s32 {HOISTED};\n"))),
        ],
    )))
}

pub fn variants_hoist(source: &[char], name: &[char]) -> R<Vec<(String, Text)>> {
    Ok(match hoist(source, name)? {
        Some(o) => vec![(HOIST.to_string(), o)],
        None => vec![],
    })
}

fn wrap(text: &[char], depth: usize) -> Text {
    let mut t = text.to_vec();
    for _ in 0..depth {
        t = chars(&format!("do {{ {} }} while (0);", string(&t)));
    }
    t
}

fn wrap_statements(revised: &[char], name: &[char], last_call: &[char], depths: (usize, usize, usize)) -> R<Option<Text>> {
    let Some(part) = view(revised, name) else { return Ok(None) };
    let clean = &part.clean;
    let mut changes: Vec<Edit> = vec![];
    let (one, two, three) = depths;
    if one > 0 {
        let at = find_text(revised, last_call, 0).ok_or(())?;
        changes.push((at, at + last_call.len(), wrap(last_call, one)));
    }
    let shape = switch(&part)?;
    if two > 0 {
        let Some((_, end, labels)) = shape else { return Ok(None) };
        let first = *labels.iter().min_by_key(|l| l.1).unwrap();
        let stop = labels.iter().filter(|l| l.1 > first.1).map(|l| l.1).min().unwrap_or(end);
        let region = slice(clean, first.2, stop);
        let statements = finditer(&re(r"(?<![=!<>])\b[A-Za-z_]\w*\s*=\s*[^;{}=][^;{}]*;"), region, 0, region.len());
        if statements.is_empty() {
            return Ok(None);
        }
        for hit in statements {
            changes.push((first.2 + hit[0].unwrap(), first.2 + hit[1].unwrap(), wrap(slice(region, hit[0].unwrap(), hit[1].unwrap()), two)));
        }
    }
    if three > 0 {
        let region = slice(clean, part.opening, part.end);
        let guarded_re = re(r"if\s*\([^{}]*\)\s*\{\s*(?P<s>[^;{}]+=[^;{}]+;)\s*\}");
        let guarded = finditer(&guarded_re, region, 0, region.len());
        let Some(hit) = guarded.last() else { return Ok(None) };
        let s = guarded_re.names["s"];
        let (ss, se) = span(hit, s);
        changes.push((part.opening + ss, part.opening + se, wrap(slice(region, ss, se), three)));
    }
    Ok(Some(edit(revised, &changes)))
}

pub fn variants_bundle(source: &[char], name: &[char]) -> R<Vec<(String, Text)>> {
    let Some((revised, results, Some(first))) = helper_children(source, name)? else { return Ok(vec![]) };
    let revised = early(&revised, &first, results.last().unwrap())?;
    let Some(hoisted) = hoist(&revised, name)? else { return Ok(vec![]) };
    let last_re = re_m(&format!(r"^[ \t]*({} = {HELPER}(?:_\d+)?\(.*;)$", string(&escape(results.last().unwrap()))));
    let last: Vec<Text> = finditer(&last_re, &hoisted, 0, hoisted.len()).iter().map(|m| group(&hoisted, m, 1).to_vec()).collect();
    let Some(last) = last.last() else { return Ok(vec![]) };
    let mut children = vec![];
    for a in 0..2 {
        for b in 0..3 {
            for c in 0..4 {
                if a == 0 && b == 0 && c == 0 {
                    continue;
                }
                if let Some(text) = wrap_statements(&hoisted, name, last, (a, b, c))? {
                    if !text.is_empty() {
                        children.push((BUNDLE.to_string(), text));
                    }
                }
            }
        }
    }
    let mut out = vec![(BUNDLE.to_string(), hoisted)];
    out.extend(children);
    Ok(out)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> R<Vec<(String, Text)>> {
    let mut found = variants_helper(source, name)?;
    found.extend(variants_early(source, name)?);
    found.extend(variants_hoist(source, name)?);
    found.extend(variants_bundle(source, name)?);
    let _ = (rstrip, slice_from);
    Ok(found)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let run: fn(&[char], &[char]) -> R<Vec<(String, Text)>> = match name {
        "operand_read_helper.variants" => variants,
        "operand_read_helper.variants_helper" => variants_helper,
        "operand_read_helper.variants_early" => variants_early,
        "operand_read_helper.variants_hoist" => variants_hoist,
        "operand_read_helper.variants_bundle" => variants_bundle,
        _ => return None,
    };
    Some(match run(&text(a[0]), &text(a[1])) {
        Ok(v) => list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])),
        Err(()) => "ni".to_string(),
    })
}
