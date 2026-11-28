//! arm_byte_copy_split.py: a byte held in a wide local and read in both arms of an `if`/`else`, the first arm reading a
//! narrow copy of it. Complete for every argument.
use super::csource::{blank, find, rfind_char};
use super::integer_repair_support::{address_taken, edit, IDENT};
use super::pattern_repairs::{close, close_paren, finditer, group, re, re_m, slice, Edit};
use super::{cs, escape};

type Text = Vec<char>;
const FAMILY: &str = "arm_byte_copy_split";
const WIDE: &str = r"(?:s32|u32|int|unsigned\s+int|signed\s+int|unsigned|long)";
const LIMIT: usize = 8;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn narrow_of(kind: &str) -> Option<&'static str> {
    Some(match kind {
        "u8" | "unsigned char" => "u8",
        "s8" | "signed char" => "s8",
        "u16" | "unsigned short" => "u16",
        "s16" | "signed short" => "s16",
        _ => return None,
    })
}

type Arm = (usize, usize);

/// `_arms`: `(if start, first arm span, second arm span)` of every `if (...) { ... } else { ... }`.
fn arms(clean: &[char], opening: usize, end: usize) -> Vec<(usize, Arm, Arm)> {
    let mut found = vec![];
    let region = slice(clean, opening, end);
    let (brace_re, other_re) = (re(r"\s*\{"), re(r"\s*else\s*\{"));
    for hit in re(r"(?<![\w.>])if\s*\(").find_all(region) {
        let start = opening + hit[0].unwrap();
        let Some(cond_end) = close_paren(clean, opening + hit[1].unwrap() - 1) else { continue };
        let Some(brace) = brace_re.match_at(slice(clean, cond_end, end), 0) else { continue };
        let first_open = cond_end + brace[1].unwrap() - 1;
        let Some(first_end) = close(clean, first_open, '{', '}') else { continue };
        let Some(other) = other_re.match_at(slice(clean, first_end, end), 0) else { continue };
        let second_open = first_end + other[1].unwrap() - 1;
        if let Some(second_end) = close(clean, second_open, '{', '}') {
            found.push((start, (first_open + 1, first_end - 1), (second_open + 1, second_end - 1)));
        }
    }
    found
}

/// `_assignments`: the right-hand sides of each plain `name = ...;` in `clean[lo:hi]` and whether anything else writes it.
fn assignments(clean: &[char], name: &[char], lo: usize, hi: usize) -> (Vec<Text>, bool) {
    let n = st(&escape(name));
    let plain = re(&format!(r"(?<![\w.>]){n}\s*=(?!=)\s*([^;{{}}]*);"));
    let other = re(&format!(r"(?<![\w.>]){n}\s*(?:\+\+|--|[-+*/%&|^]=|<<=|>>=)|(?:\+\+|--)\s*{n}\b"));
    let rhs = finditer(&plain, clean, lo, hi).iter().map(|m| group(clean, m, 1).to_vec()).collect();
    (rhs, other.search(&clean[..hi.min(clean.len())], lo).is_some())
}

fn balanced(t: &[char]) -> bool {
    let mut depth = 0i64;
    for &c in t {
        depth += (c == '{') as i64 - (c == '}') as i64;
        if depth < 0 {
            return false;
        }
    }
    depth == 0
}

fn strip(t: &[char]) -> &[char] {
    super::wave3_m_util::strip(t)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{') else { return vec![] };
    let end = close(&clean, opening, '{', '}').filter(|&e| e != 0).unwrap_or(span.1);
    let body = slice(&clean, opening, end);
    if re_m(r"\b(?:asm|__asm__)\b|^\s*#").search(body, 0).is_some() {
        return vec![];
    }
    let decl_re = re_m(&format!(
        r"^(?P<indent>[ \t]*)(?P<type>{WIDE}|u8|s8|u16|s16)[ \t]+(?P<name>{IDENT})[ \t]*;[ \t]*\n"
    ));
    let (g_indent, g_type, g_name) = (decl_re.names["indent"], decl_re.names["type"], decl_re.names["name"]);
    // (name, indent, type, type span, decl end)
    let mut decls: Vec<(Text, Text, Text, (usize, usize), usize)> = vec![];
    for d in finditer(&decl_re, &clean, opening, end) {
        let dname = group(&clean, &d, g_name).to_vec();
        if decls.iter().any(|x| x.0 == dname) {
            continue;
        }
        let count = re(&format!(r"\b(?:{WIDE}|u8|s8|u16|s16|void|float|double)\s*\**\s*{}\s*(?=[;=,\[])", st(&escape(&dname))));
        if count.find_all(body).len() == 1 {
            decls.push((
                dname,
                group(&clean, &d, g_indent).to_vec(),
                group(&clean, &d, g_type).to_vec(),
                (d[2 * g_type].unwrap(), d[2 * g_type + 1].unwrap()),
                d[1].unwrap(),
            ));
        }
    }
    let byte_read = re(r"\*\s*\(\s*\(?\s*(?P<type>u8|s8|u16|s16|unsigned char|signed char|unsigned short|signed short)\s*\*\s*\)");
    let g_btype = byte_read.names["type"];
    let mut result: Vec<(String, Text)> = vec![];
    for (if_start, first, second) in arms(&clean, opening, end) {
        for (wide, indent, dtype, type_span, decl_end) in &decls {
            if address_taken(body, wide) {
                continue;
            }
            let w = st(&escape(wide));
            let word = re(&format!(r"(?<![\w.>]){w}\b"));
            let reads: Vec<bool> = [first, second].iter().map(|&(a, b)| word.search(slice(&clean, a, b), 0).is_some()).collect();
            let writes: Vec<(Vec<Text>, bool)> = [first, second].iter().map(|&(a, b)| assignments(&clean, wide, a, b)).collect();
            if !reads.iter().all(|&r| r) || writes.iter().any(|w| !w.0.is_empty() || w.1) {
                continue;
            }
            let (values, other_writes) = assignments(&clean, wide, opening, end);
            let mut kinds: Vec<Option<&'static str>> = vec![];
            for v in &values {
                let v = strip(v);
                let k = byte_read.match_at(v, 0).and_then(|m| narrow_of(&st(group(v, &m, g_btype))));
                if !kinds.contains(&k) {
                    kinds.push(k);
                }
            }
            if other_writes || values.is_empty() || kinds.contains(&None) {
                continue;
            }
            let mut narrows: Vec<&str> = vec![];
            for k in &kinds {
                let n = k.unwrap();
                if !narrows.contains(&n) {
                    narrows.push(n);
                }
            }
            if narrows.len() != 1 {
                continue;
            }
            let narrow = narrows[0];
            let before = finditer(&re(&format!(r"(?<![\w.>]){w}\s*=(?!=)\s*[^;{{}}]*;")), &clean[..if_start], opening, if_start);
            let Some(last) = before.last() else { continue };
            let after_last = last[1].unwrap();
            let gap = slice(&clean, after_last, if_start);
            let region = slice(&clean, after_last, second.1);
            let jumps = re_m(r"\b(?:return|break|continue|switch|case|default|goto)\b|^[ \t]*[A-Za-z_]\w*[ \t]*:(?!:)");
            if word.search(gap, 0).is_some() || !balanced(gap) || jumps.search(region, 0).is_some() {
                continue;
            }
            let fresh = format!("{}_byte", st(wide));
            if re(&format!(r"\b{}\b", st(&escape(&cs(&fresh))))).search(source, 0).is_some() {
                continue;
            }
            let line = (rfind_char(source, '\n', if_start) + 1) as usize;
            let lead = &source[line..if_start];
            for arm in [first, second] {
                let mut edits: Vec<Edit> = if strip(lead).is_empty() {
                    vec![(line, line, cs(&format!("{}{fresh} = {};\n", st(lead), st(wide))))]
                } else {
                    vec![(if_start, if_start, cs(&format!("{fresh} = {}; ", st(wide))))]
                };
                for m in word.find_all(slice(&clean, arm.0, arm.1)) {
                    edits.push((arm.0 + m[0].unwrap(), arm.0 + m[1].unwrap(), cs(&fresh)));
                }
                edits.push((*decl_end, *decl_end, cs(&format!("{}{narrow} {fresh};\n", st(indent)))));
                if narrow_of(&st(strip(dtype))).is_some() {
                    edits.push((type_span.0, type_span.1, cs("s32")));
                }
                result.push((FAMILY.to_string(), edit(source, &edits)));
            }
        }
    }
    let mut unique: Vec<(String, Text)> = vec![];
    for item in result {
        if item.1.as_slice() != source && !unique.contains(&item) {
            unique.push(item);
        }
    }
    unique.truncate(LIMIT);
    unique
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "arm_byte_copy_split.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}
