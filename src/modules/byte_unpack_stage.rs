//! Rust-only repair: bytes unpacked from halfwords and scaled in one expression, written in two statements through the
//! local itself, every site of the function at once:
//!
//! ```text
//! s0 = (face[4] >> 8) << 4;               s0 = (u8)(face[4] >> 8); s0 *= 16;
//! t0 = (face[4] & 0xFF) << 4;      ->     t0 = (u8)face[4]; t0 *= 16;
//! s1 = bytes[2] << 4;                     s1 = bytes[2]; s1 *= 16;
//! ```
//!
//! The instructions are the same (`srl; sll`, `andi; sll`, `lbu; sll`): `combine.c` folds the two statements back into
//! one. It does not take back the references `flow.c` counted before it, though, so in GCC 2.x each staged site leaves
//! the local with two more, and `global.c` allocates by `floor_log2(refs) * refs / live`. The cast matters: without it
//! (`s0 = face[4] >> 8; s0 <<= 4;`) cse reads the shifted word instead of the local and the first set is deleted before
//! flow counts it.
//!
//! Case: an N64 mesh renderer of 11,875 instructions (SN GCC 2.7.2 build 0001, `-G0 -mips3 -O2`) that unpacks eight
//! texture coordinates in fifteen places. With the staged form the coordinates rank above the loops' own pointers and
//! take `$t3`-`$t8`. The exact source with every site in one expression scores 210,193, and the first child of it is 0;
//! only the halfword sites staged is 107,171, only the byte sites 173,366, and `<<=` for `*=` 131,816. One site alone
//! moves nothing, so a child does all of them.
//!
//! `(u8)` replaces a shift by 8 only for a value known to be an unsigned halfword, or already masked to its byte.
//! Children: every site with `*=`, every site with `<<=`, then the halfword sites and the byte sites on their own.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, finditer, group, re, span, Edit};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "byte_unpack_stage",
    families: &["byte_unpack_stage"],
    needs: &["source", "name", "header"],
    order: 62,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "byte_unpack_stage";
/// The integer types a staged local may have: a byte local would lose the scaled value's high bits.
const WIDE: &str = "s16|u16|s32|u32|int|short|unsigned short|unsigned int";

struct Site {
    start: usize,
    end: usize,
    local: String,
    /// The value of the first statement.
    first: String,
    shift: u32,
    /// Unpacked from a halfword, rather than loaded as it is.
    unpacked: bool,
}

fn text(chars: &[char]) -> String {
    chars.iter().collect()
}

/// `value` without the parentheses around all of it.
fn bare(value: &str) -> &str {
    let mut value = value.trim();
    loop {
        let chars = cs(value);
        if chars.first() != Some(&'(') || close(&chars, 0, '(', ')') != Some(chars.len()) {
            return value;
        }
        value = value[1..value.len() - 1].trim();
    }
}

/// Whether `value` is one operand: a parenthesised group, a name, or a member, element, cast or dereference of one.
fn operand(value: &str) -> bool {
    // `*(u16 *)&bytes[2]`: the one place a `&` is not an operator of its own.
    let address = re(r"^\s*\*\s*\(\s*\w+(?:\s+\w+)*\s*\*\s*\)\s*&(?!&)").search(&cs(value), 0);
    let value: String = value.chars().skip(address.map_or(0, |hit| span(&hit, 0).1)).collect();
    let value = value.trim().trim_start_matches('*').trim_start();
    let mut depth = 0i32;
    let mut last = ' ';
    let mut spaced = false;
    for c in value.chars() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            _ if depth > 0 => {}
            c if c.is_whitespace() => {
                spaced = true;
                continue;
            }
            c if c.is_ascii_alphanumeric() || c == '_' => {
                if spaced && (last.is_ascii_alphanumeric() || last == '_') {
                    return false;
                }
            }
            '.' | '-' => {}
            '>' if last == '-' => {}
            _ => return false,
        }
        if last == '-' && c != '>' {
            return false;
        }
        last = c;
        spaced = false;
    }
    !value.is_empty() && depth == 0 && last != '-'
}

/// `value` split at its last top-level `op`: the left side and the constant on the right.
fn split(value: &str, op: &str) -> Option<(String, u64)> {
    let mut depth = 0i32;
    let bytes = value.as_bytes();
    let mut at = None;
    for i in 0..bytes.len() {
        match bytes[i] {
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth -= 1,
            _ if depth == 0 && i > 0 && value.is_char_boundary(i) && value[i..].starts_with(op) => at = Some(i),
            _ => {}
        }
    }
    let at = at?;
    let right = bare(&value[at + op.len()..]).trim_end_matches(['u', 'U', 'l', 'L']);
    let number = match right.strip_prefix("0x").or_else(|| right.strip_prefix("0X")) {
        Some(hex) => u64::from_str_radix(hex, 16).ok()?,
        None => right.parse().ok()?,
    };
    Some((value[..at].trim().to_string(), number))
}

/// The base types `name` is declared with in `texts`.
fn declared(texts: &[&[char]], name: &str) -> Vec<String> {
    let first = re(&format!(r"\b({IDENT})[\s*]+{name}\s*[\[;,=)]"));
    let later = re(&format!(r"\b({IDENT})\s+[^;{{}}()=]*,\s*\**\s*{name}\s*[\[;,=]"));
    let mut out = vec![];
    for one in texts {
        for shape in [&first, &later] {
            for hit in finditer(shape, one, 0, one.len()) {
                let kind = text(group(one, &hit, 1));
                if !matches!(kind.as_str(), "return" | "else" | "goto" | "case" | "do" | "sizeof") {
                    out.push(kind);
                }
            }
        }
    }
    out
}

/// Whether `value` is known to be an unsigned halfword.
fn halfword(texts: &[&[char]], value: &str) -> bool {
    let value = bare(value);
    let packed: String = value.chars().filter(|c| !c.is_whitespace()).collect();
    if packed.starts_with("(u16)") || packed.starts_with("*(u16*)") {
        return operand(value);
    }
    if packed.starts_with("M2C_FIELD(") && packed.ends_with(')') && packed.contains(",u16*,") {
        return close(&cs(&packed), 9, '(', ')') == Some(packed.chars().count());
    }
    if value.starts_with('*') || !operand(value) {
        return false;
    }
    let mut name = value;
    if name.ends_with(']') {
        let mut depth = 0i32;
        let opening = name.char_indices().rev().find(|&(_, c)| {
            depth += i32::from(c == ']') - i32::from(c == '[');
            depth == 0
        });
        name = name[..opening.map_or(0, |(i, _)| i)].trim_end();
    }
    let whole = name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    let last = name.rsplit(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).next().unwrap_or("");
    if last.is_empty() || last.starts_with(|c: char| c.is_ascii_digit()) {
        return false;
    }
    if !whole && !name[..name.len() - last.len()].trim_end().ends_with(['.', '>']) {
        return false;
    }
    let kinds = declared(texts, last);
    !kinds.is_empty() && kinds.iter().all(|kind| kind == "u16")
}

/// The first statement's value for `value`, and whether it is unpacked from a wider one.
fn stage(texts: &[&[char]], value: &str) -> Option<(String, bool)> {
    let inner = bare(value);
    let cast = |of: &str, high: bool| match (high, operand(of)) {
        (true, _) => format!("(u8)({of} >> 8)"),
        (false, true) => format!("(u8){of}"),
        (false, false) => format!("(u8)({of})"),
    };
    // `(w >> 8) & 0xFF`, `w & 0xFF`
    if let Some((left, 0xFF)) = split(inner, "&") {
        if left.ends_with('&') {
            return None;
        }
        if let Some((word, 8)) = split(bare(&left), ">>") {
            return operand(&word).then(|| (cast(&word, true), true));
        }
        return operand(&left).then(|| (cast(&left, false), true));
    }
    if let Some((left, 8)) = split(inner, ">>") {
        // `(w & 0xFF00) >> 8`
        if let Some((word, 0xFF00)) = split(bare(&left), "&") {
            return operand(&word).then(|| (cast(&word, true), true));
        }
        return (operand(&left) && halfword(texts, &left)).then(|| (cast(&left, true), true));
    }
    let packed: String = inner.chars().filter(|c| !c.is_whitespace()).collect();
    if packed.starts_with("(u8)") {
        return operand(inner).then(|| (inner.to_string(), true));
    }
    // A load: only those are folded into the shift by combine after flow counted them.
    let load = packed.starts_with('*') || packed.starts_with("M2C_FIELD(") || packed.ends_with(']') || packed.contains("->");
    (load && operand(inner)).then(|| (inner.to_string(), false))
}

/// Every local of a type wide enough, declared without an initializer in the function.
fn locals(clean: &[char], lo: usize, hi: usize) -> Vec<String> {
    let line = re(&format!(r"[;{{}}]\s*(?:register\s+)?(?:{WIDE})\s+([^;{{}}()=*\[]*)(?=;)"));
    finditer(&line, clean, lo, hi)
        .iter()
        .flat_map(|hit| text(group(clean, hit, 1)).split(',').map(|name| name.trim().to_string()).collect::<Vec<_>>())
        .filter(|name| !name.is_empty() && !name.contains(char::is_whitespace))
        .collect()
}

fn sites(clean: &[char], source: &[char], lo: usize, hi: usize, texts: &[&[char]]) -> Vec<Site> {
    let names = locals(clean, lo, hi);
    let mut depth = 0i32;
    // A `for (;;)` clause is not a statement.
    let nested: Vec<bool> = clean[lo..hi]
        .iter()
        .map(|c| {
            depth += i32::from(*c == '(') - i32::from(*c == ')');
            depth > 0
        })
        .collect();
    let set = re(&format!(r"(?<=[;{{}}])\s*({IDENT})\s*=(?!=)\s*([^;{{}}=]*);"));
    let scale = re(&format!(r"^\s*({IDENT})\s*(<<|\*)=\s*(\w+)\s*;"));
    let power = |number: u64, op: &str| match op {
        "<<" => (1..=8).contains(&number).then_some(number as u32),
        _ => (number.is_power_of_two() && (2..=256).contains(&number)).then(|| number.trailing_zeros()),
    };
    let mut out: Vec<Site> = vec![];
    for hit in finditer(&set, clean, lo, hi) {
        let (start, _) = span(&hit, 1);
        let (_, mut end) = span(&hit, 0);
        let local = text(group(clean, &hit, 1));
        if nested[start - lo] || !names.contains(&local) || out.last().is_some_and(|site| site.end > start) {
            continue;
        }
        let (a, b) = span(&hit, 2);
        let value = text(&source[a..b]);
        let value = bare(&value);
        let mut found = None;
        // Already two statements.
        if let Some(next) = scale.search(&clean[end..hi], 0) {
            let rest = &clean[end..hi];
            if text(group(rest, &next, 1)) == local {
                let number = split(&format!("x + {}", text(group(rest, &next, 3))), "+").map(|(_, number)| number);
                let shift = number.and_then(|number| power(number, &text(group(rest, &next, 2))));
                if let (Some(shift), Some((first, unpacked))) = (shift, stage(texts, value)) {
                    found = Some((first, unpacked, shift));
                    end += span(&next, 0).1;
                }
            }
        }
        if found.is_none() {
            for op in ["<<", "*"] {
                let Some((left, number)) = split(value, op) else {
                    continue;
                };
                if !operand(&left) {
                    continue;
                }
                if let (Some(shift), Some((first, unpacked))) = (power(number, op), stage(texts, &left)) {
                    found = Some((first, unpacked, shift));
                    break;
                }
            }
        }
        if let Some((first, unpacked, shift)) = found {
            out.push(Site { start, end, local, first, shift, unpacked });
        }
    }
    out
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let Some(end) = close(clean, part.opening, '{', '}').map(|past| past - 1) else {
        return vec![];
    };
    let texts = [&clean[..], header];
    let all = sites(clean, source, part.opening, end, &texts);
    let mixed = all.iter().any(|site| site.unpacked) && all.iter().any(|site| !site.unpacked);
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    let choices: [(bool, fn(&Site) -> bool); 4] =
        [(true, |_| true), (false, |_| true), (true, |site| site.unpacked), (true, |site| !site.unpacked)];
    for (at, (product, chosen)) in choices.into_iter().enumerate() {
        let picked: Vec<&Site> = all.iter().filter(|site| chosen(site)).collect();
        // One local's count alone rarely crosses another's, and a lone site is not an unpacking run.
        if picked.len() < 2 || (at > 1 && !mixed) {
            continue;
        }
        let edits: Vec<Edit> = picked
            .iter()
            .map(|site| {
                let Site { local, first, shift, .. } = site;
                let scale = if product { format!("*= {}", 1u32 << shift) } else { format!("<<= {shift}") };
                (site.start, site.end, cs(&format!("{local} = {first}; {local} {scale};")))
            })
            .collect();
        let child = edit(source, &edits);
        if child != source && out.iter().all(|(_, before)| *before != child) {
            out.push((cs(FAMILY), child));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "byte_unpack_stage.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(source: &str, header: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"), &cs(header)).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    /// The first child's body for a function with these locals.
    fn body(statements: &str) -> Option<String> {
        let head = "void f(u16 *w, s32 *v, u8 *b) { s16 s, t; ";
        let out = run(&format!("{head}{statements} }}\n"), "").into_iter().next()?;
        Some(out.strip_prefix(head).unwrap().strip_suffix(" }\n").unwrap().to_string())
    }

    #[test]
    fn a_vertex_run_is_staged_together() {
        let source = "typedef struct { u16 index[4], uv[4]; } Quad;
extern u8 *env;
void f(Quad *q, u16 *w) {
    s16 s0, t0;
    s16 s1, t1;
    if (w[0]) {
        s0 = (q->uv[3] >> 8) << 4;
        t0 = (q->uv[3] & 0xFF) << 4;
        s1 = w[2] >> 8; s1 <<= 4;
        t1 = w[2] & 0xFF; t1 <<= 4;
    } else {
        s0 = env[0] << 4;
        t0 = env[1] * 0x10;
    }
    g(s0, t0, s1, t1);
}
";
        let out = run(source, "");
        assert_eq!(out.len(), 4);
        let unpack = "        s0 = (u8)(q->uv[3] >> 8); s0 *= 16;
        t0 = (u8)q->uv[3]; t0 *= 16;
        s1 = (u8)(w[2] >> 8); s1 *= 16;
        t1 = (u8)w[2]; t1 *= 16;
";
        let bytes = "        s0 = env[0]; s0 *= 16;\n        t0 = env[1]; t0 *= 16;\n";
        assert!(out[0].contains(unpack) && out[0].contains(bytes), "{}", out[0]);
        assert_eq!(out[1], out[0].replace("*= 16", "<<= 4"));
        assert!(out[2].contains(unpack) && out[2].contains("s0 = env[0] << 4;"), "{}", out[2]);
        assert!(out[3].contains(bytes) && out[3].contains("s0 = (q->uv[3] >> 8) << 4;"), "{}", out[3]);
        // The staged source has only its other spelling left.
        assert_eq!(run(&out[0], ""), vec![out[1].clone(), out[2].replace("env[0] << 4", "env[0]; s0 *= 16").replace("env[1] * 0x10", "env[1]; t0 *= 16")]
            .into_iter().filter(|child| *child != out[0]).collect::<Vec<_>>());
    }

    #[test]
    fn the_shifted_word_must_be_an_unsigned_halfword() {
        // `v` is a word array: its second byte is not all `>> 8` leaves.
        assert_eq!(body("s = (v[0] >> 8) << 4; t = (v[1] >> 8) << 4;"), None);
        // Masked, it is the byte whatever its type.
        assert_eq!(
            body("s = ((v[0] >> 8) & 0xFF) << 4; t = ((v[0] & 0xFF00) >> 8) << 4;").as_deref(),
            Some("s = (u8)(v[0] >> 8); s *= 16; t = (u8)(v[0] >> 8); t *= 16;")
        );
        assert_eq!(
            body("s = (*(u16 *)&v[1] >> 8) * 8; t = (M2C_FIELD(v, u16 *, 4) >> 8) * 8;").as_deref(),
            Some("s = (u8)(*(u16 *)&v[1] >> 8); s *= 8; t = (u8)(M2C_FIELD(v, u16 *, 4) >> 8); t *= 8;")
        );
        // The header says what a member is, and two declarations that disagree say nothing.
        let source = "void f(Quad *q) { s16 s, t; s = (q->uv[0] >> 8) << 4; t = (q->uv[1] >> 8) << 4; }\n";
        assert_eq!(run(source, "typedef struct { u16 uv[4]; } Quad;").len(), 2);
        assert!(run(source, "typedef struct { u16 uv[4]; } Quad; typedef struct { s32 uv[4]; } Other;").is_empty());
        assert!(run(source, "").is_empty());
    }

    #[test]
    fn leaves_other_statements() {
        // One site.
        assert_eq!(body("s = b[0] << 4;"), None);
        // Unbraced bodies and loop clauses have no room for a second statement.
        assert_eq!(body("if (v) s = b[0] << 4; if (v) t = b[1] << 4;"), None);
        assert_eq!(body("for (; s = b[0] << 4; ) g(); for (; t = b[0] << 4; ) g();"), None);
        // Not one operand scaled, and not a power of two.
        assert_eq!(body("s = b[0] | b[1] << 4; t = b[0] + b[1] * 16;"), None);
        assert_eq!(body("s = b[0] * 12; t = b[1] * 12;"), None);
        // Neither a global nor a byte local.
        assert!(run("extern s16 g0; void f(u8 *b) { u8 s; s = b[0] << 4; g0 = b[1] << 4; }\n", "").is_empty());
        // A plain local is no load.
        assert_eq!(body("s = t << 4; t = s << 4;"), None);
    }
}
