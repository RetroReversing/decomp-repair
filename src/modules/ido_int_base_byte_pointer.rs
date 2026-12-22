//! Rust-only repair: an element address m2c wrote as integer arithmetic on an integer-typed base,
//! `x = base + (i * 0x18);` (`base` and `x` declared `s32`), written as byte-pointer arithmetic with the base first,
//! `x = (s32) ((u8 *) base + (i * 0x18));`.
//!
//! IDO 5.3 `-O1` (one function, a hypothesis read from the output; IDO's source is not public): an `int + int` sum puts
//! the scaled index first in its `addu` (`addu $s0,$t6,$s2`) where the target has the base first (`addu $s0,$s2,$t6`),
//! and writing the operands the other way round (`(i * 0x18) + base`) compiles to the same instruction. A pointer
//! operand is what moves it: `(u8 *) base + index` adds the base first. On a 230-instruction N64 menu-text function
//! whose only remaining row was that `addu` (score 5), the cast, and a record subscript `&((R *) base)[i]` of the same
//! stride, were exact; every integer spelling stayed at 5. `ido_record_element_index` does the same for a global byte
//! pointer; this is the integer local (m2c types a call's returned table as `s32`).
//!
//! The same goes for a sum cast to a pointer, `(u8 *) (D + i)`, `(u8 *) ((D + a) + b)` or
//! `(u8 *) (((s32) (*G)) + i)`: the leftmost term, an integer global (`extern s32 D;`) or a value cast to an integer,
//! becomes a `u8 *` (a 365-instruction N64 function, IDO 5.3 `-O1`, 54 register rows from the operand order; declaring the
//! globals `u8 *` instead did not help). One child casts every such sum, then one per name and one per site.
//!
//! The child computes the same value: `(u8 *) base + k` is `base + k` bytes, and the result is cast back to the
//! destination's own integer type. One child casts every such sum in the function, and with several sums one child
//! per sum follows.
use super::csource::{blank, find};
use super::label_if_goto_copy::close_of;
use super::pattern_repairs::re;
use super::{cs, RustRepairMeta};

const FAMILY: &str = "ido_int_base_byte_pointer";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 432,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Edit = (usize, usize, String);

const INT_TYPES: &[&str] = &["s32", "u32", "int", "unsigned int", "signed int", "long", "unsigned long"];

fn is_word_char(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

fn ident(t: &str) -> bool {
    !t.is_empty() && !t.as_bytes()[0].is_ascii_digit() && t.bytes().all(is_word_char)
}

fn balanced(t: &str) -> bool {
    let mut depth = 0i32;
    for c in t.chars() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => {
                depth -= 1;
                if depth < 0 {
                    return false;
                }
            }
            _ => {}
        }
    }
    depth == 0
}

fn unwrap(t: &str) -> &str {
    let mut t = t.trim();
    while t.starts_with('(') && t.ends_with(')') && balanced(&t[1..t.len() - 1]) {
        t = t[1..t.len() - 1].trim();
    }
    t
}

/// Split `t` at every top-level occurrence of the one-byte operator `sep` (not doubled: `+` but not `++`).
fn split_top(t: &str, sep: u8) -> Vec<&str> {
    let b = t.as_bytes();
    let mut parts = vec![];
    let (mut depth, mut last) = (0i32, 0usize);
    for i in 0..b.len() {
        match b[i] {
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth -= 1,
            c if c == sep && depth == 0 => {
                let doubled = (i + 1 < b.len() && b[i + 1] == sep) || (i > 0 && b[i - 1] == sep);
                // a unary operator (`a * -b`, `x = +y`) is not a split point
                let unary = t[..i].trim_end().is_empty() || t[..i].trim_end().ends_with(['*', '/', '%', '(', '+', '-', '=']);
                if !doubled && !unary {
                    parts.push(&t[last..i]);
                    last = i + 1;
                }
            }
            _ => {}
        }
    }
    parts.push(&t[last..]);
    parts
}

fn literal(t: &str) -> Option<u64> {
    let t = unwrap(t).trim_end_matches(['u', 'U']);
    if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        u64::from_str_radix(h, 16).ok()
    } else if !t.is_empty() && t.bytes().all(|c| c.is_ascii_digit()) {
        t.parse().ok()
    } else {
        None
    }
}

/// `index * stride` (either order, stride a literal of at least 2), or `index << k`.
fn scaled(t: &str) -> bool {
    let t = unwrap(t);
    if t.contains(['=', ',', '?']) || !balanced(t) {
        return false;
    }
    let parts = split_top(t, b'*');
    if parts.len() == 2 {
        return match (literal(parts[0]), literal(parts[1])) {
            (None, Some(k)) | (Some(k), None) => k >= 2,
            _ => false,
        };
    }
    if let Some(p) = t.find("<<") {
        return literal(&t[p + 2..]).is_some_and(|k| k >= 1) && !t[..p].trim().is_empty();
    }
    false
}

/// Integer-typed names declared in the function: its parameters and its body's plain declarations, name -> type.
fn int_names(clean: &str, start: usize, opening: usize, end: usize) -> Vec<(String, String)> {
    let mut out = vec![];
    let mut add = |decl: &str| {
        let decl = decl.trim();
        let decl = decl.strip_prefix("register").map(str::trim).unwrap_or(decl);
        if decl.contains(['*', '[', '(', '=']) {
            return;
        }
        let Some(sp) = decl.rfind(|c: char| c.is_whitespace()) else { return };
        let (kind, name) = (decl[..sp].trim(), decl[sp..].trim());
        let kind = kind.split_whitespace().collect::<Vec<_>>().join(" ");
        if ident(name) && INT_TYPES.contains(&kind.as_str()) {
            out.push((name.to_string(), kind));
        }
    };
    // parameters
    if let Some(open) = clean[start..opening].find('(').map(|p| start + p) {
        if let Some(close) = clean[open..opening].rfind(')').map(|p| open + p) {
            for p in clean[open + 1..close].split(',') {
                add(p);
            }
        }
    }
    // declarations at any depth of the body: `T name;` statements
    for stmt in clean[opening + 1..end].split([';', '{', '}']) {
        let s = stmt.trim();
        if !s.is_empty() && !s.contains(['=', '(']) {
            for name in s.split(',').skip(1) {
                // `s32 a, b;`: the later names share the first's type
                let first = s.split(',').next().unwrap_or("");
                if let Some(sp) = first.trim().rfind(|c: char| c.is_whitespace()) {
                    add(&format!("{} {}", &first.trim()[..sp], name.trim()));
                }
            }
            add(s.split(',').next().unwrap_or(""));
        }
    }
    out
}

/// The file's plain integer globals, `extern s32 D;`.
fn int_globals(clean: &str) -> Vec<String> {
    clean
        .lines()
        .filter_map(|line| {
            let decl = line.trim().strip_prefix("extern ")?.strip_suffix(';')?.trim();
            if decl.contains(['*', '[', '(', '=', ',']) {
                return None;
            }
            let (kind, name) = decl.rsplit_once(char::is_whitespace)?;
            let kind = kind.split_whitespace().collect::<Vec<_>>().join(" ");
            (ident(name) && INT_TYPES.contains(&kind.as_str())).then(|| name.to_string())
        })
        .collect()
}

/// The offset of `part`, a slice of `whole`.
fn offset(whole: &str, part: &str) -> usize {
    part.as_ptr() as usize - whole.as_ptr() as usize
}

/// Casts `(T *) (a + b ...)` whose leftmost term is an integer global or an integer cast: (name, edit of that term to a `u8 *`).
fn cast_sites(clean: &str, opening: usize, end: usize, names: &[String]) -> Vec<(String, Edit)> {
    let text = cs(clean);
    let cast = re(r"\(\s*(?:struct\s+|unsigned\s+|signed\s+)?[A-Za-z_]\w*\s*\*+\s*\)\s*\(");
    let mut out = vec![];
    let mut at = opening;
    while let Some(m) = cast.search(&text[..end], at) {
        let open = m[1].unwrap() - 1;
        at = m[1].unwrap();
        let Some(close) = close_of(&text, open) else { continue };
        let mut term = &clean[open + 1..close];
        let mut sum = false;
        loop {
            let parts = split_top(term, b'+');
            if parts.len() < 2 {
                break;
            }
            sum = true;
            term = unwrap(parts[0]);
        }
        if !sum {
            continue;
        }
        let from = offset(clean, term);
        if ident(term) && names.iter().any(|n| n == term) {
            out.push((term.to_string(), (from, from + term.len(), format!("(u8 *) {term}"))));
            continue;
        }
        // `(s32) (*G)`: the integer cast becomes the pointer cast.
        for kind in INT_TYPES {
            let lead = format!("({kind})");
            let Some(value) = term.strip_prefix(lead.as_str()).map(str::trim) else { continue };
            if value.starts_with('(') && value.ends_with(')') || ident(value) {
                out.push((unwrap(value).to_string(), (from, from + lead.len(), "(u8 *)".to_string())));
            }
        }
    }
    out
}

/// Assignments `x = base + scaled;` (either order) whose destination and base are integer-typed names.
fn sites(clean: &str, opening: usize, end: usize, ints: &[(String, String)]) -> Vec<Edit> {
    let b = clean.as_bytes();
    let kind_of = |n: &str| ints.iter().find(|(m, _)| m == n).map(|(_, k)| k.clone());
    let mut out = vec![];
    for i in opening + 1..end {
        if b[i] != b'='
            || matches!(b[i - 1], b'=' | b'!' | b'<' | b'>' | b'+' | b'-' | b'*' | b'/' | b'&' | b'|' | b'^' | b'%')
            || b.get(i + 1) == Some(&b'=')
        {
            continue;
        }
        // the destination: the identifier just before `=`, at the start of a statement
        let lhs_end = clean[..i].trim_end().len();
        let lhs_start = clean[..lhs_end].rfind(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).map_or(0, |p| p + 1);
        let dest = &clean[lhs_start..lhs_end];
        if !ident(dest) || !clean[..lhs_start].trim_end().ends_with([';', '{', '}']) {
            continue;
        }
        let Some(kind) = kind_of(dest) else { continue };
        let Some(semi) = clean[i..end].find(';').map(|p| i + p) else { continue };
        let rhs = &clean[i + 1..semi];
        if rhs.contains(['{', '}']) || !balanced(rhs) {
            continue;
        }
        let parts = split_top(unwrap(rhs), b'+');
        if parts.len() != 2 {
            continue;
        }
        let (base, index) = match (unwrap(parts[0]), unwrap(parts[1])) {
            (a, x) if ident(a) && kind_of(a).is_some() && scaled(x) => (a, parts[1].trim()),
            (x, a) if ident(a) && kind_of(a).is_some() && scaled(x) => (a, parts[0].trim()),
            _ => continue,
        };
        out.push((i + 1, semi, format!(" ({kind}) ((u8 *) {base} + {index})")));
    }
    out
}

fn apply(source: &str, edits: &[Edit]) -> Option<String> {
    let mut ordered = edits.to_vec();
    ordered.sort();
    let mut out = String::new();
    let mut at = 0;
    for (s, e, r) in ordered {
        if s < at {
            return None;
        }
        out.push_str(&source[at..s]);
        out.push_str(&r);
        at = e;
    }
    out.push_str(&source[at..]);
    Some(out)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(span) = find(source, name) else { return vec![] };
    let text: String = source.iter().collect();
    let clean: String = blank(source).iter().collect();
    if !text.is_ascii() || clean.len() != text.len() {
        return vec![];
    }
    let end = span.1.min(clean.len());
    let Some(opening) = clean[span.0..end].find('{').map(|p| span.0 + p) else { return vec![] };
    let ints = int_names(&clean, span.0, opening, end);
    let edits = sites(&clean, opening, end, &ints);
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    let mut push = |child: Option<String>| {
        if let Some(child) = child {
            let child = cs(&child);
            if child != source && !out.iter().any(|(_, c)| *c == child) {
                out.push((cs(FAMILY), child));
            }
        }
    };
    if !edits.is_empty() {
        push(apply(&text, &edits));
    }
    if edits.len() > 1 {
        for e in &edits {
            push(apply(&text, std::slice::from_ref(e)));
        }
    }
    let casts = cast_sites(&clean, opening, end, &int_globals(&clean));
    let all: Vec<Edit> = casts.iter().map(|(_, e)| e.clone()).collect();
    if !all.is_empty() {
        push(apply(&text, &all));
    }
    let mut seen: Vec<&str> = vec![];
    for (name, _) in &casts {
        if !seen.contains(&name.as_str()) {
            seen.push(name);
            let of_name: Vec<Edit> = casts.iter().filter(|(n, _)| n == name).map(|(_, e)| e.clone()).collect();
            push(apply(&text, &of_name));
        }
    }
    for e in &all {
        push(apply(&text, std::slice::from_ref(e)));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ido_int_base_byte_pointer.variants" => {
            Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BEST: &str = "s32 g(s32, u8);\nvoid f(s32 *arg0, u8 arg1) {\n    register s32 temp_s0;\n    register s32 temp_s2;\n\n    temp_s2 = g(1, 2);\n    if (arg1 / 2 < 0xA) {\n        temp_s0 = temp_s2 + ((arg1 / 2) * 0x18);\n        *arg0 = *(s32 *)(temp_s0 + 0xC);\n    }\n}\n";

    fn kids(src: &str) -> Vec<(String, String)> {
        variants(&cs(src), &cs("f")).into_iter().map(|(f, c)| (f.iter().collect(), c.iter().collect())).collect()
    }

    #[test]
    fn casts_the_integer_base_to_a_byte_pointer_first() {
        let out = kids(BEST);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].0, FAMILY);
        assert!(out[0].1.contains("temp_s0 = (s32) ((u8 *) temp_s2 + ((arg1 / 2) * 0x18));"), "{}", out[0].1);
    }

    #[test]
    fn puts_the_base_first_when_written_second() {
        let src = BEST.replace("temp_s2 + ((arg1 / 2) * 0x18)", "((arg1 / 2) * 0x18) + temp_s2");
        let out = kids(&src);
        assert!(out[0].1.contains("temp_s0 = (s32) ((u8 *) temp_s2 + ((arg1 / 2) * 0x18));"), "{}", out[0].1);
    }

    #[test]
    fn declines_pointer_bases_unscaled_sums_and_other_functions() {
        assert!(kids(&BEST.replace("register s32 temp_s2;", "register u8 *temp_s2;")).is_empty());
        assert!(kids(&BEST.replace("((arg1 / 2) * 0x18)", "arg1")).is_empty());
        assert!(variants(&cs(BEST), &cs("h")).is_empty());
    }

    #[test]
    fn casts_the_base_of_a_sum_cast_to_a_pointer() {
        let src = "extern s32 D_A;\nextern s32 *D_G;\nvoid f(s32 i) {\n    u8 *p;\n    p = (u8 *) ((D_A + (i * 0x4B0)) + 3);\n    p = (u8 *) (((s32) (*D_G)) + (i * 8));\n    p = (u8 *) (D_A + i);\n}\n";
        let out = kids(src);
        let all = &out[0].1;
        assert!(all.contains("p = (u8 *) (((u8 *) D_A + (i * 0x4B0)) + 3);"), "{all}");
        assert!(all.contains("p = (u8 *) (((u8 *) (*D_G)) + (i * 8));"), "{all}");
        assert!(all.contains("p = (u8 *) ((u8 *) D_A + i);"), "{all}");
        // every site, one per name (D_A, *D_G), one per site (the `*D_G` one repeats its name's child)
        assert_eq!(out.len(), 5);
        assert!(kids(&src.replace("extern s32 D_A;", "extern s32 *D_A;")).iter().all(|(_, c)| !c.contains("(u8 *) D_A")));
    }

    #[test]
    fn offers_each_sum_alone_when_there_are_several() {
        let src = BEST.replace(
            "        *arg0 = *(s32 *)(temp_s0 + 0xC);\n",
            "        *arg0 = *(s32 *)(temp_s0 + 0xC);\n        temp_s0 = temp_s2 + (arg1 << 3);\n",
        );
        let out = kids(&src);
        assert_eq!(out.len(), 3);
        assert!(out[0].1.contains("temp_s0 = (s32) ((u8 *) temp_s2 + (arg1 << 3));"));
    }
}
