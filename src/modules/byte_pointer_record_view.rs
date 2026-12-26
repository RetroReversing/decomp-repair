//! byte_pointer_record_view.py: byte pointers read through `*(T *) (p + K)` casts, written as the records the game
//! declared, with their literal locals. Public: [`variants`] (`callees` defaults to empty). `None` (answered `ni`):
//! the Python raises (an offset `int(text, 0)` rejects, such as `010`) or a literal does not fit 128 bits.
use super::callee_arity_trim;
use super::csource::sub;
use super::integer_repair_support::{edit, view, View};
use super::pattern_repairs::{digit_value, finditer, group, re, re_m, rstrip, slice, span, Edit};
use super::wave3_m_util::{fullmatch, rfind_ch, strip};
use super::{cs, escape};
use std::collections::BTreeMap;

type Text = Vec<char>;
type R<T> = Result<T, ()>;

const FAMILY: &str = "byte_pointer_record_view";
const IDENT: &str = r"[A-Za-z_]\w*";
const BYTE_POINTER: &str = r"(?:unsigned\s+char|signed\s+char|char|u8|s8|void)\s*\*\s*";
const ACCESS: &str = r"\*\s*\(\s*([A-Za-z_][\w\s*]*?\*)\s*\)\s*\(\s*([A-Za-z_]\w*)\s*\+\s*(0[xX][0-9a-fA-F]+|\d+)\s*\)";
const LITERAL: &str = r"-?(?:0[xX][0-9a-fA-F]+|\d+)[uU]?";
const LIMIT: usize = 64;
const ALONE: usize = 8;

/// A site: `(start, end, offset, member type, volatile)`.
type Site = (usize, usize, i128, Text, bool);

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn e(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn size_of(kind: &[char]) -> Option<i128> {
    Some(match st(kind).as_str() {
        "u8" | "s8" | "char" => 1,
        "u16" | "s16" | "short" => 2,
        "u32" | "s32" | "int" | "f32" | "void *" => 4,
        "f64" | "u64" | "s64" => 8,
        _ => return None,
    })
}

/// `int(text, 0)` for the offsets `ACCESS` admits (`0x...` or decimal digits; Python rejects a decimal with a leading
/// zero and a nonzero value). `Err(())`: Python raises, or the value does not fit 128 bits.
fn offset_of(text: &[char]) -> R<i128> {
    let hex = text.len() >= 2 && text[0] == '0' && (text[1] == 'x' || text[1] == 'X');
    let (base, digits) = if hex { (16u32, &text[2..]) } else { (10u32, text) };
    let mut value: i128 = 0;
    let mut nonzero = false;
    for &c in digits {
        let d = match c {
            'a'..='f' | 'A'..='F' if base == 16 => c.to_digit(16).unwrap(),
            _ => digit_value(c).ok_or(())?,
        };
        nonzero |= d != 0;
        value = value.checked_mul(base as i128).and_then(|v| v.checked_add(d as i128)).ok_or(())?;
    }
    if base == 10 && digits.first() == Some(&'0') && nonzero {
        return Err(());
    }
    Ok(value)
}

fn collapse(t: &[char]) -> Text {
    let mut out: Text = vec![];
    let mut pending = false;
    for &c in t {
        if crate::scan::py_isspace(c) {
            pending = true;
        } else {
            if pending {
                out.push(' ');
            }
            pending = false;
            out.push(c);
        }
    }
    if pending {
        out.push(' ');
    }
    out
}

/// `_member_type(cast)`: `(member type, volatile)` or `None`.
fn member_type(cast: &[char]) -> Option<(Text, bool)> {
    let stripped = strip(cast);
    let pointee = strip(&stripped[..stripped.len().saturating_sub(1)]);
    let word = |w: &str| re(&format!(r"\b{w}\b"));
    let volatile = word("volatile").search(pointee, 0).is_some();
    let no_vol = sub(&word("volatile"), pointee, &cs(" "));
    let pointee = strip(&collapse(&no_vol)).to_vec();
    if pointee.last() == Some(&'*') {
        return Some((cs("void *"), volatile));
    }
    let pointee = strip(&sub(&word("const"), &pointee, &[])).to_vec();
    size_of(&pointee).map(|_| (pointee, volatile))
}

type Declared = Vec<(Text, (usize, usize))>;

fn put(found: &mut Declared, name: Text, value: (usize, usize), overwrite: bool) {
    match found.iter_mut().find(|(k, _)| *k == name) {
        Some(entry) => {
            if overwrite {
                entry.1 = value;
            }
        }
        None => found.push((name, value)),
    }
}

/// `_declarations(source, clean, part, name)`.
fn declarations(part: &View, name: &[char]) -> Declared {
    let clean = &part.clean;
    let mut found: Declared = vec![];
    let head = &clean[..part.opening];
    let def_re = re(&format!(r"\b{}\s*\(([^{{}};]*)\)\s*$", e(name)));
    if let Some(def) = finditer(&def_re, head, 0, head.len()).last() {
        let mut offset = def[2].unwrap();
        let piece_re = format!(r"(\s*)({BYTE_POINTER})({IDENT})\s*");
        for piece in group(head, def, 1).split(|&c| c == ',') {
            if let Some(hit) = fullmatch(&[&cs(&piece_re)], 0, piece) {
                let lead = hit[3].unwrap() - hit[2].unwrap();
                let tyl = hit[5].unwrap() - hit[4].unwrap();
                put(&mut found, group(piece, &hit, 3).to_vec(), (offset + lead, offset + lead + tyl), true);
            }
            offset += piece.len() + 1;
        }
    }
    let body = slice(clean, part.opening + 1, part.end - 1);
    for hit in finditer(&re_m(&format!(r"^[ \t]*({BYTE_POINTER})({IDENT})\s*;")), body, 0, body.len()) {
        let start = part.opening + 1 + hit[2].unwrap();
        let len = hit[3].unwrap() - hit[2].unwrap();
        put(&mut found, group(body, &hit, 2).to_vec(), (start, start + len), false);
    }
    for hit in finditer(&re_m(&format!(r"^[ \t]*extern\s+({BYTE_POINTER})({IDENT})\s*;")), head, 0, head.len()) {
        put(&mut found, group(head, &hit, 2).to_vec(), (hit[2].unwrap(), hit[3].unwrap()), false);
    }
    found
}

fn lookup<'a, T>(v: &'a [(Text, T)], k: &[char]) -> Option<&'a T> {
    v.iter().find(|(n, _)| n == k).map(|(_, x)| x)
}

/// `_groups(body, pointers)`: `{pointer: root}`.
fn groups(body: &[char], pointers: &[Text]) -> Vec<(Text, Text)> {
    let mut root: Vec<(Text, Text)> = pointers.iter().map(|p| (p.clone(), p.clone())).collect();
    fn find(root: &[(Text, Text)], p: &Text) -> Text {
        let mut p = p.clone();
        loop {
            let next = lookup(root, &p).unwrap().clone();
            if next == p {
                return p;
            }
            p = next;
        }
    }
    let r = re(&format!(r"(?<![\w.>])({IDENT})\s*=\s*({IDENT})\s*;"));
    for hit in finditer(&r, body, 0, body.len()) {
        let (a, b) = (group(body, &hit, 1).to_vec(), group(body, &hit, 2).to_vec());
        if lookup(&root, &a).is_some() && lookup(&root, &b).is_some() {
            let target = find(&root, &b);
            let at = find(&root, &a);
            root.iter_mut().find(|(k, _)| *k == at).unwrap().1 = target;
        }
    }
    pointers.iter().map(|p| (p.clone(), find(&root, p))).collect()
}

type Members = Vec<(Text, BTreeMap<i128, Text>)>;
type Sites = Vec<(Text, Vec<Site>)>;

/// `_refused(...)`.
fn refused(clean: &[char], base: usize, body: &[char], declared: &Declared, group_of: &[(Text, Text)], sites: &Sites, members: &Members) -> Vec<Text> {
    let mut out: Vec<Text> = vec![];
    let acc = re(ACCESS);
    for hit in finditer(&acc, body, 0, body.len()) {
        let ptr = group(body, &hit, 2);
        if lookup(declared, ptr).is_some() && member_type(group(body, &hit, 1)).is_none() {
            out.push(lookup(group_of, ptr).unwrap().clone());
        }
    }
    for (pointer, hits) in sites {
        for (_, _, offset, kind, _) in hits {
            let g = lookup(group_of, pointer).unwrap();
            // one halfword read signed here and unsigned there keeps its cast, on the member
            let known = lookup(members, g).unwrap().get(offset);
            if known.map_or(true, |k| size_of(k) != size_of(kind)) {
                out.push(g.clone());
            }
        }
    }
    let mut covered: Vec<(usize, usize)> = sites.iter().flat_map(|(_, h)| h.iter().map(|s| (s.0, s.1))).collect();
    covered.sort();
    let after_re = re(r"\s*(?:\[|\+|-(?!>)|\.)");
    let before_re = re(r"(?:\*|\+\+|--|(?&))\s*$");
    for (pointer, _) in declared.iter().filter(|(p, _)| lookup(members, lookup(group_of, p).unwrap()).is_some()) {
        let word = re(&format!(r"(?<![\w.>]){}\b", e(pointer)));
        for mention in finditer(&word, body, 0, body.len()) {
            let at = base + mention[0].unwrap();
            if covered.iter().any(|&(a, b)| a <= at && at < b) || at == lookup(declared, pointer).unwrap().1 {
                continue;
            }
            let from = base + mention[1].unwrap();
            let after = slice(clean, from, from + 3);
            let before = slice(clean, at.saturating_sub(3), at);
            if after_re.match_at(after, 0).is_some() || before_re.search(before, 0).is_some() {
                out.push(lookup(group_of, pointer).unwrap().clone());
            }
        }
    }
    for (key, table) in members {
        let mut position: i128 = 0;
        for (&offset, kind) in table {
            let size = size_of(kind).unwrap();
            if offset < position || offset % size != 0 {
                out.push(key.clone());
            }
            position = offset + size;
        }
        if table.len() > LIMIT {
            out.push(key.clone());
        }
    }
    out
}

/// `_records(source, name, only=None)`: `Ok(None)` is Python's `None`.
fn records(source: &[char], name: &[char], only: Option<&Text>) -> R<Option<Vec<Text>>> {
    let Some(part) = view(source, name) else { return Ok(None) };
    if re(r"\b(?:asm|__asm__|sizeof|typeof|__typeof__)\b").search(part.body(), 0).is_some() {
        return Ok(None);
    }
    let clean = &part.clean;
    let declared = declarations(&part, name);
    if declared.is_empty() {
        return Ok(None);
    }
    let base = part.opening + 1;
    let body = slice(clean, base, part.end - 1).to_vec();
    let names: Vec<Text> = declared.iter().map(|(p, _)| p.clone()).collect();
    let group_of = groups(&body, &names);
    let mut sites: Sites = vec![];
    let mut members: Members = vec![];
    let acc = re(ACCESS);
    for hit in finditer(&acc, &body, 0, body.len()) {
        let typed = member_type(group(&body, &hit, 1));
        let ptr = group(&body, &hit, 2).to_vec();
        let Some(typed) = typed.filter(|_| lookup(&declared, &ptr).is_some()) else { continue };
        let offset = offset_of(group(&body, &hit, 3))?;
        let site: Site = (base + hit[0].unwrap(), base + hit[1].unwrap(), offset, typed.0.clone(), typed.1);
        match sites.iter_mut().find(|(k, _)| *k == ptr) {
            Some(s) => s.1.push(site),
            None => sites.push((ptr.clone(), vec![site])),
        }
        let g = lookup(&group_of, &ptr).unwrap().clone();
        match members.iter_mut().find(|(k, _)| *k == g) {
            Some(m) => {
                m.1.entry(offset).or_insert(typed.0);
            }
            None => members.push((g, BTreeMap::from([(offset, typed.0)]))),
        }
    }
    let bad = refused(clean, base, &body, &declared, &group_of, &sites, &members);
    members.retain(|(key, _)| !bad.contains(key) && only.map_or(true, |o| o == key));
    if members.is_empty() {
        return Ok(None);
    }
    sites.retain(|(p, _)| lookup(&members, lookup(&group_of, p).unwrap()).is_some());
    let retyped: Vec<&Text> = declared.iter().map(|(p, _)| p).filter(|p| lookup(&members, lookup(&group_of, p).unwrap()).is_some()).collect();
    let mut typedefs = String::new();
    let mut record_names: Vec<(Text, String)> = vec![];
    for (key, table) in &members {
        let mut lines: Vec<String> = vec![];
        let mut position: i128 = 0;
        for (&offset, kind) in table {
            let size = size_of(kind).unwrap();
            if offset > position {
                lines.push(format!("    u8 pad{:X}[0x{:X}];", position, offset - position));
            }
            lines.push(format!("    {} m{:X};", st(kind), offset));
            position = offset + size;
        }
        let record = format!("Rec_{}_{}", st(name), st(key));
        if re(&format!(r"\b{}\b", escape(&cs(&record)).iter().collect::<String>())).search(clean, 0).is_some() {
            return Ok(None);
        }
        typedefs.push_str(&format!("typedef struct {record} {{\n{}\n}} {record};\n", lines.join("\n")));
        record_names.push((key.clone(), record));
    }
    let head = slice(clean, 0, part.opening);
    let def = finditer(&re_m(&format!(r"^[^\n;{{}}]*\b{}\s*\(", e(name))), head, 0, head.len()).last().map(|m| m[0].unwrap());
    let mut places: Vec<usize> = retyped.iter().map(|p| lookup(&declared, p).unwrap().0).filter(|&s| s < part.opening).collect();
    places.push(def.unwrap_or(part.opening));
    let least = *places.iter().min().unwrap();
    let insert_at = rfind_ch(clean, '\n', 0, least).map_or(0, |p| p + 1);
    let mut out: Vec<Text> = vec![];
    for keep in [true, false] {
        let mut edits: Vec<Edit> = vec![(insert_at, insert_at, cs(&typedefs))];
        for pointer in &retyped {
            let (start, end) = *lookup(&declared, pointer).unwrap();
            let record = &lookup(&record_names, lookup(&group_of, pointer).unwrap()).unwrap();
            edits.push((start, end, cs(&format!("{record} *"))));
        }
        for (pointer, hits) in &sites {
            for (start, end, offset, kind, volatile) in hits {
                let mut member = format!("{}->m{:X}", st(pointer), offset);
                let known = lookup(&members, lookup(&group_of, pointer).unwrap()).unwrap().get(offset);
                let same = known == Some(kind);
                if !same && !(*volatile && keep) {
                    member = format!("(*({} *) &{member})", st(kind));
                }
                if *volatile && keep {
                    let qualified = if st(kind) == "void *" { "void * volatile".to_string() } else { format!("volatile {}", st(kind)) };
                    member = format!("(*({qualified} *) &{member})");
                }
                edits.push((*start, *end, cs(&member)));
            }
        }
        out.push(edit(source, &edits));
    }
    if out[0] == out[1] {
        out.pop();
    }
    Ok(Some(out))
}

/// `_literal_inline(source, name)`.
fn literal_inline(source: &[char], name: &[char]) -> Text {
    let Some(part) = view(source, name) else { return source.to_vec() };
    let clean = &part.clean;
    let base = part.opening + 1;
    let body = slice(clean, base, part.end - 1).to_vec();
    let locals_re = re_m(&format!(
        r"^[ \t]*(?:register\s+)?(?:[su](?:8|16|32)|int|short|char|unsigned(?:\s+int)?)\s+({IDENT})\s*;"
    ));
    let locals: Vec<Text> = locals_re.find_all(&body).iter().map(|m| group(&body, m, 1).to_vec()).collect();
    let mut edits: Vec<Edit> = vec![];
    let assign = re_m(&format!(r"^[ \t]*({IDENT})\s*=\s*({LITERAL})\s*;[ \t]*\n"));
    let tail_re = re(r"\s*(?:[-+*/|&^]|<<|>>)?=(?!=)|\s*(?:\+\+|--)");
    let before_re = re(r"(?:\+\+|--|(?&))\s*$");
    let between_re = re_m(r"[{}]|\b(?:goto|while|for|do|case|default|return|switch)\b|^\s*\w+\s*:");
    for hit in finditer(&assign, &body, 0, body.len()) {
        let (local, literal) = (group(&body, &hit, 1).to_vec(), group(&body, &hit, 2).to_vec());
        if !locals.contains(&local) {
            continue;
        }
        let hend = hit[1].unwrap();
        let rest = &body[hend..];
        let mentions = re(&format!(r"(?<![\w.>]){}\b", e(&local))).find_all(rest);
        if mentions.is_empty() {
            continue;
        }
        let read = &mentions[0];
        let (rs, re_) = span(read, 0);
        let tail = &body[hend + re_..];
        if tail_re.match_at(tail, 0).is_some() || before_re.search(&body[..hend + rs], 0).is_some() {
            continue;
        }
        let between = &body[hend..hend + rs];
        if between_re.search(between, 0).is_some() {
            continue;
        }
        if mentions.len() > 1 && re(r"\s*=(?!=)").match_at(&body[hend + mentions[1][1].unwrap()..], 0).is_none() {
            continue;
        }
        let value = if literal.first() == Some(&'-') {
            let mut v = cs("(");
            v.extend_from_slice(&literal);
            v.push(')');
            v
        } else {
            literal.clone()
        };
        edits.push((base + hit[0].unwrap(), base + hend, vec![]));
        edits.push((base + hend + rs, base + hend + re_, value));
    }
    if edits.is_empty() {
        source.to_vec()
    } else {
        edit(source, &edits)
    }
}

/// `_roots(source, name)`.
fn roots(source: &[char], name: &[char]) -> Vec<Text> {
    let Some(part) = view(source, name) else { return vec![] };
    let declared = declarations(&part, name);
    let body = slice(&part.clean, part.opening + 1, part.end - 1).to_vec();
    let names: Vec<Text> = declared.iter().map(|(p, _)| p.clone()).collect();
    let group_of = groups(&body, &names);
    let mut out: Vec<Text> = vec![];
    for hit in finditer(&re(ACCESS), &body, 0, body.len()) {
        let ptr = group(&body, &hit, 2);
        if lookup(&declared, ptr).is_some() {
            out.push(lookup(&group_of, ptr).unwrap().clone());
        }
    }
    out.sort();
    out.dedup();
    out.truncate(ALONE);
    out
}

fn with_literals(name: &[char], texts: Vec<Text>) -> Vec<Text> {
    let mut found = vec![];
    for text in texts {
        let inlined = literal_inline(&text, name);
        let differs = inlined != text;
        found.push(text);
        if differs {
            found.push(inlined);
        }
    }
    found
}

fn children(source: &[char], name: &[char]) -> R<Vec<Text>> {
    Ok(with_literals(name, records(source, name, None)?.unwrap_or_default()))
}

fn alone(source: &[char], name: &[char]) -> R<Vec<Text>> {
    let r = roots(source, name);
    if r.len() < 2 {
        return Ok(vec![]);
    }
    let mut texts = vec![];
    for root in &r {
        texts.extend(records(source, name, Some(root))?.unwrap_or_default());
    }
    Ok(with_literals(name, texts))
}

/// `variants(source, name, callees='')`.
pub fn variants(source: &[char], name: &[char], callees: &[char]) -> Option<Vec<(String, Text)>> {
    let mut found: Vec<Text> = children(source, name).ok()?;
    if !found.is_empty() && !callees.is_empty() {
        let trimmed = callee_arity_trim::variants(source, name, callees);
        if let Some(first) = trimmed.first() {
            found.extend(children(&first.1, name).ok()?);
        }
    }
    let mut seen: Vec<Text> = found.clone();
    for text in alone(source, name).ok()? {
        if !seen.contains(&text) {
            seen.push(text.clone());
            found.push(text);
        }
    }
    let _ = rstrip;
    Some(found.into_iter().map(|t| (FAMILY.to_string(), t)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "byte_pointer_record_view.variants" => {
            let callees = a.get(2).map_or(vec![], |c| text(c));
            match variants(&text(a[0]), &text(a[1]), &callees) {
                Some(r) => Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
                None => Some("ni".to_string()),
            }
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_offset_read_signed_and_unsigned() {
        let source = "void f(void) {\n    u8 *p;\n\n    p = g();\n    h(*(s16 *) (p + 4), *(u16 *) (p + 6));\n    if (*(u16 *) (p + 4) & 8) {\n        k(p);\n    }\n}\n";
        let out: Vec<String> = variants(&cs(source), &cs("f"), &[]).unwrap().into_iter().map(|v| v.1.iter().collect()).collect();
        assert!(out[0].contains("h(p->m4, p->m6);\n    if ((*(u16 *) &p->m4) & 8) {"), "{out:#?}");
        // a word there is another member
        assert!(variants(&cs(&source.replace("*(u16 *) (p + 4)", "*(s32 *) (p + 4)")), &cs("f"), &[]).unwrap().is_empty());
    }
}
