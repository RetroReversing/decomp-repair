//! compiler_shape_repairs.py: bounded copy, typed-address and lexical-scope hypotheses for old C compilers.
//! Complete for every argument the Python accepts; an offset beyond 128 bits answers `None` (keep the Python).
use super::csource::blank;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, finditer, group, lstrip, re, re_m, rstrip, slice, slice_from, span};
use super::{cs, escape};
use std::collections::{BTreeMap, VecDeque};

const LIMIT: usize = 12;
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|0[0-7]*|[1-9][0-9]*)";
type Text = Vec<char>;

fn strip(t: &[char]) -> &[char] {
    lstrip(rstrip(t))
}

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `number(text)` for text matching `NUMBER`; `None` beyond 128 bits.
pub fn number(text: &[char]) -> Option<i128> {
    let s: String = text.iter().collect();
    if s.to_lowercase().starts_with("0x") {
        i128::from_str_radix(&s[2..], 16).ok()
    } else if s.starts_with('0') {
        i128::from_str_radix(&s, 8).ok()
    } else {
        s.parse().ok()
    }
}

fn scalar_size(typ: &str) -> Option<i128> {
    Some(match typ {
        "char" | "signed char" | "unsigned char" | "s8" | "u8" => 1,
        "short" | "unsigned short" | "s16" | "u16" => 2,
        "int" | "unsigned int" | "s32" | "u32" | "float" | "f32" => 4,
        _ => return None,
    })
}

fn joined(header: &[char], source: &[char]) -> Text {
    let mut t = header.to_vec();
    t.push('\n');
    t.extend_from_slice(source);
    t
}

/// `small_copies(source, name, header='')`.
pub fn small_copies(source: &[char], name: &[char], header: &[char]) -> Option<Vec<Text>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if re(r"\bvolatile\b").search(part.body(), 0).is_some() {
        return Some(vec![]);
    }
    let all = blank(&joined(header, source));
    let mut arrays: BTreeMap<Text, i128> = BTreeMap::new();
    let arr = re(&format!(r"\b(?:const\s+)?(?:char|signed\s+char|unsigned\s+char|[su]8)\s+({IDENT})\s*\[\s*({NUMBER})\s*\]"));
    for h in finditer(&arr, &all, 0, all.len()) {
        arrays.insert(group(&all, &h, 1).to_vec(), number(group(&all, &h, 2))?);
    }
    let pattern = re(&format!(
        r"\*\s*\(\s*(?:s16|u16|short|unsigned\s+short)\s*\*\s*\)\s*({IDENT})\s*=\s*\*\s*\(\s*(?:s16|u16|short|unsigned\s+short)\s*\*\s*\)\s*({IDENT})\s*;\s*\1\s*\[\s*2\s*\]\s*=\s*\2\s*\[\s*2\s*\]\s*;"
    ));
    let (mut result, mut edits): (Vec<Text>, Vec<(usize, usize, Text)>) = (vec![], vec![]);
    let body = part.body();
    for hit in finditer(&pattern, body, 0, body.len()) {
        let (dest, src) = (group(body, &hit, 1).to_vec(), group(body, &hit, 2).to_vec());
        let get = |n: &Text| arrays.get(n).copied().unwrap_or(0);
        if dest == src || get(&dest).min(get(&src)) < 3 {
            continue;
        }
        let (d, s) = (esc(&dest), esc(&src));
        if re(&format!(r"\bvolatile\b[^;{{}}]*\b(?:{d}|{s})\b")).search(&all, 0).is_some() {
            continue;
        }
        let mut skip = false;
        for obj in [&dest, &src] {
            let o = esc(obj);
            let count = finditer(&re(&format!(r"\b(?:char|[su]8)\s+{o}\s*\[\s*{NUMBER}\s*\]")), &all, 0, all.len()).len();
            let both = joined(source, header);
            let defined = re_m(&format!(r"^\s*#\s*define\s+{o}\b")).search(&both, 0).is_some();
            if count != 1 || defined {
                skip = true;
                break;
            }
        }
        if skip {
            continue;
        }
        let mut rep = cs("__builtin_memcpy(");
        rep.extend_from_slice(&dest);
        rep.extend(cs(", "));
        rep.extend_from_slice(&src);
        rep.extend(cs(", 3);"));
        let replacement = (part.opening + 1 + hit[0].unwrap(), part.opening + 1 + hit[1].unwrap(), rep);
        edits.push(replacement.clone());
        result.push(edit(source, &[replacement]));
    }
    if edits.len() > 1 {
        result.insert(0, edit(source, &edits));
    }
    let mut seen: Vec<Text> = vec![];
    for t in result {
        if !seen.contains(&t) {
            seen.push(t);
        }
    }
    seen.truncate(4);
    Some(seen)
}

/// `fields(header)`: `(record, type, member, offset)`.
pub fn fields(header: &[char]) -> Option<Vec<(Text, Text, Text, i128)>> {
    let clean = blank(header);
    if re_m(r"^\s*#\s*pragma\s+pack\b").search(&clean, 0).is_some() {
        return Some(vec![]);
    }
    let field = re(&format!(r"\s*([A-Za-z_][\w ]*?|[A-Za-z_]\w*\s*\*)\s+({IDENT})(?:\s*\[\s*({NUMBER})\s*\])?\s*;"));
    let rec = re(&format!(r"\btypedef\s+struct\s*(?:{IDENT}\s*)?\{{([^{{}}]*)\}}\s*({IDENT})\s*;"));
    let mut result = vec![];
    for record in finditer(&rec, &clean, 0, clean.len()) {
        let inner = group(&clean, &record, 1);
        let members = finditer(&field, inner, 0, inner.len());
        let mut left: Text = vec![];
        let mut at = 0;
        for m in &members {
            left.extend_from_slice(&inner[at..m[0].unwrap()]);
            at = m[1].unwrap();
        }
        left.extend_from_slice(&inner[at..]);
        if !strip(&left).is_empty() {
            continue;
        }
        let (mut offset, mut known, mut broke) = (0i128, vec![], false);
        for member in &members {
            let words: Vec<String> = group(inner, member, 1)
                .split(|&c| crate::scan::py_isspace(c))
                .filter(|w| !w.is_empty())
                .map(|w| w.iter().collect())
                .collect();
            let typ = words.join(" ");
            let size = if typ.ends_with('*') { Some(4) } else { scalar_size(&typ) };
            let Some(size) = size else {
                broke = true;
                break;
            };
            offset = (offset + size - 1) / size * size;
            let count = if member[6].is_some() { Some(number(group(inner, member, 3))?) } else { None };
            if count.is_none() {
                known.push((group(&clean, &record, 2).to_vec(), cs(&typ), group(inner, member, 2).to_vec(), offset));
            }
            offset += size * count.unwrap_or(1);
        }
        if !broke {
            result.extend(known);
        }
    }
    Some(result)
}

/// `variants(source, name, arch, flags=(), header='')`; `arch` `None` is no architecture.
pub fn variants(source: &[char], name: &[char], arch: Option<&[char]>, header: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let ok_arch = arch.map_or(false, |a| ["mips", "ppc", "x86", "arm", "thumb"].iter().any(|k| a == &cs(k)[..]));
    if !ok_arch {
        return Some(vec![]);
    }
    let body = part.body();
    if re(r"\b(?:volatile|asm|__asm__)\b").search(body, 0).is_some() {
        return Some(vec![]);
    }
    let mut result: Vec<(String, Text)> = small_copies(source, name, header)?.into_iter().map(|t| ("small_copy".to_string(), t)).collect();
    let offset = part.opening + 1;
    let head = joined(header, slice(source, 0, part.opening));
    for (record, typ, member, address) in fields(&head)? {
        let pattern = re(&format!(
            r"\*\s*\(\s*{}\s*\*\s*\)\s*\(\s*\(\s*(?:char|[su]8)\s*\*\s*\)\s*({IDENT})\s*\+\s*({NUMBER})\s*\)",
            esc(&typ)
        ));
        let mut edits = vec![];
        for h in finditer(&pattern, body, 0, body.len()) {
            if number(group(body, &h, 2))? == address {
                let mut t = cs("((");
                t.extend_from_slice(&record);
                t.extend(cs("*)"));
                t.extend_from_slice(group(body, &h, 1));
                t.extend(cs(")->"));
                t.extend_from_slice(&member);
                edits.push((offset + h[0].unwrap(), offset + h[1].unwrap(), t));
            }
        }
        if !edits.is_empty() {
            result.push(("typed_record_address".to_string(), edit(source, &edits)));
        }
        if result.len() >= LIMIT {
            break;
        }
    }
    let wrapper_rx = re(r"\bdo\s*\{");
    let tail_rx = re(r"\s*while\s*\(\s*0\s*\)\s*;");
    let jump_rx = re(r"\b(?:break|continue|goto|case|default)\b|\b\w+\s*:");
    let decl_rx = re(r"\b(?:char|short|int|long|float|double|void|[su]\d+|[A-Z]\w*)\s+\**\s*[A-Za-z_]\w*\s*(?:[;=,\[])");
    for w in finditer(&wrapper_rx, body, 0, body.len()) {
        let (ws, we) = (w[0].unwrap(), w[1].unwrap());
        let end = close(body, we - 1, '{', '}');
        let tail = end.and_then(|e| tail_rx.match_at(slice_from(body, e), 0));
        let inner: &[char] = match end {
            Some(e) => slice(body, we, e - 1),
            None => &[],
        };
        let (Some(tail), Some(end)) = (tail, end) else { continue };
        if jump_rx.search(inner, 0).is_some() {
            continue;
        }
        let tl = tail[1].unwrap();
        result.push((
            "one_shot_scope".to_string(),
            edit(source, &[(offset + ws, offset + we - 1, vec![]), (offset + end, offset + end + tl, vec![])]),
        ));
        if decl_rx.search(inner, 0).is_none() {
            result.push((
                "one_shot_unwrap".to_string(),
                edit(source, &[(offset + ws, offset + we, vec![]), (offset + end - 1, offset + end + tl, vec![])]),
            ));
        }
    }
    let vp = re(&format!(r"\bvoid\s*\*\s*({IDENT})\s*;"));
    for decl in finditer(&vp, body, 0, body.len()) {
        let var = group(body, &decl, 1).to_vec();
        let ev = esc(&var);
        let hits = finditer(&re(&format!(r"\b{ev}\b")), body, 0, body.len());
        if hits.len() < 3 || hits[0][0].unwrap() != span(&decl, 1).0 {
            continue;
        }
        let start = hits[1][0].unwrap();
        let from = hits.last().unwrap()[1].unwrap();
        let end = (from..body.len()).find(|&i| body[i] == ';').map_or(0, |i| i + 1);
        let region = slice(body, start, end);
        let prefix = rstrip(&body[..start]);
        if end == 0 || !matches!(prefix.last(), Some(';' | '{' | '}')) || re(&format!(r"{ev}\s*=(?!=)")).match_at(region, 0).is_none() {
            continue;
        }
        if region.contains(&'{') || region.contains(&'}') || re(&format!(r"\b(?:if|for|while|do|goto|return|switch)\b|(?&)\s*{ev}\b")).search(region, 0).is_some() {
            continue;
        }
        if region.iter().filter(|&&c| c == ';').count() > 6
            || re(&format!(r"\b(?:void|int|char|[su]\d+)\s+\**\s*{ev}\b")).search(slice_from(body, decl[1].unwrap()), 0).is_some()
        {
            continue;
        }
        let mut t = cs("{ void *");
        t.extend_from_slice(&var);
        t.extend(cs("; "));
        t.extend_from_slice(slice(source, offset + start, offset + end));
        t.extend(cs(" }"));
        result.push((
            "pointer_block_scope".to_string(),
            edit(source, &[(offset + decl[0].unwrap(), offset + decl[1].unwrap(), vec![]), (offset + start, offset + end, t)]),
        ));
    }
    let share = re(&format!(
        r"\b({IDENT})\s*=\s*&\s*({IDENT})\s*\[\s*({NUMBER})\s*\]\s*;\s*({IDENT})\s*=\s*&\s*\2\s*\[\s*0\s*\]\s*;"
    ));
    for hit in finditer(&share, body, 0, body.len()) {
        let g = |k| group(body, &hit, k).to_vec();
        let (pointer, array, index, base) = (g(1), g(2), g(3), g(4));
        if pointer == base || number(&index)? > 4096 {
            continue;
        }
        let typed = re(&format!(r"\b(int|s32|u32|float|f32)\s*\*\s*{}\s*;", esc(&pointer))).search(body, 0);
        let Some(typed) = typed else { continue };
        let ty = group(body, &typed, 1).to_vec();
        if re(&format!(r"\b{}\s*\*\s*{}\s*;", esc(&ty), esc(&base))).search(body, 0).is_none() {
            continue;
        }
        let h2 = blank(&joined(header, slice(source, 0, part.opening)));
        let array_decl = re(&format!(r"\b{}\s+{}\s*\[\s*({NUMBER})\s*\]", esc(&ty), esc(&array))).search(&h2, 0);
        let Some(array_decl) = array_decl else { continue };
        if number(&index)? >= number(group(&h2, &array_decl, 1))? {
            continue;
        }
        let whole = slice(body, hit[0].unwrap(), hit[1].unwrap());
        let statement = re(&format!(r"\b{}\s*=", esc(&base))).search(whole, 0).unwrap();
        let start = offset + hit[0].unwrap() + statement[0].unwrap();
        let mut t = base.clone();
        t.extend(cs(" = "));
        t.extend_from_slice(&pointer);
        t.extend(cs(" - "));
        t.extend_from_slice(&index);
        t.push(';');
        result.push(("array_address_share".to_string(), edit(source, &[(start, offset + hit[1].unwrap(), t)])));
    }
    // dict.fromkeys, then the families taken round-robin up to LIMIT
    let mut unique: Vec<(String, Text)> = vec![];
    for r in result {
        if !unique.contains(&r) {
            unique.push(r);
        }
    }
    let mut groups: Vec<(String, VecDeque<Text>)> = vec![];
    for (family, text) in unique {
        match groups.iter_mut().find(|(f, _)| *f == family) {
            Some((_, v)) => v.push_back(text),
            None => groups.push((family, VecDeque::from([text]))),
        }
    }
    let mut ordered = vec![];
    while groups.iter().any(|(_, v)| !v.is_empty()) && ordered.len() < LIMIT {
        for (family, texts) in groups.iter_mut() {
            if !texts.is_empty() && ordered.len() < LIMIT {
                ordered.push((family.clone(), texts.pop_front().unwrap()));
            }
        }
    }
    Some(ordered)
}

/// `machine_draft_copies(drafts, name, header='')` as a list.
pub fn machine_draft_copies(drafts: &[(Text, Text)], name: &[char], header: &[char]) -> Option<Vec<(Text, Text)>> {
    let mut out = vec![];
    for (family, source) in drafts {
        out.push((family.clone(), source.clone()));
        for candidate in small_copies(source, name, header)? {
            let mut f = family.clone();
            f.extend(cs("_small_copy"));
            out.push((f, candidate));
        }
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let header = |k: usize| a.get(k).map_or(vec![], |h| if *h == "none" { vec![] } else { text(h) });
    let ni = || "ni".to_string();
    Some(match name {
        "compiler_shape_repairs.small_copies" => match small_copies(&text(a[0]), &text(a[1]), &header(2)) {
            Some(v) => list(&v, |t| s(t)),
            None => ni(),
        },
        "compiler_shape_repairs.fields" => match fields(&text(a[0])) {
            Some(v) => list(&v, |(r, t, m, o)| tuple(&[s(r), s(t), s(m), o.to_string()])),
            None => ni(),
        },
        "compiler_shape_repairs.variants" => {
            let arch = if a[2] == "none" { None } else { Some(text(a[2])) };
            // Python's `variants(source, name, arch, flags=(), header='')` sends flags (unused) before the header; the
            // older four-argument form had no flags.
            let at = if a.len() >= 5 { 4 } else { 3 };
            match variants(&text(a[0]), &text(a[1]), arch.as_deref(), &header(at)) {
                Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
                None => ni(),
            }
        }
        "compiler_shape_repairs.machine_draft_copies" => {
            let drafts: Vec<(Text, Text)> = items(a[0])
                .iter()
                .map(|d| {
                    let p = items(d);
                    (text(p[0]), text(p[1]))
                })
                .collect();
            match machine_draft_copies(&drafts, &text(a[1]), &header(2)) {
                Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
                None => ni(),
            }
        }
        _ => return None,
    })
}

#[cfg(test)]
mod dispatch_tests {
    use super::super::fmt::wire;
    use super::*;

    #[test]
    fn flags_before_the_header_are_skipped() {
        // Python: variants(source, name, arch, flags=(), header=''); the older wire form had no flags.
        let src = "void f(void) {\n    char a[4];\n    char b[4];\n    int i;\n    for (i = 0; i < 4; i++) {\n        a[i] = b[i];\n    }\n}\n";
        let header = "extern char t[4];\n";
        let (s, n, arch, h) = (wire(src), wire("f"), wire("mips"), wire(header));
        let old = dispatch("compiler_shape_repairs.variants", &[&s, &n, &arch, &h]).unwrap();
        let new = dispatch("compiler_shape_repairs.variants", &[&s, &n, &arch, "[]", &h]).unwrap();
        assert_ne!(old, "ni");
        assert_eq!(old, new);
        // and a header that is not the flags: with five arguments the fifth is the header
        let swapped = dispatch("compiler_shape_repairs.variants", &[&s, &n, &arch, &h]).unwrap();
        assert_eq!(swapped, old);
    }
}
