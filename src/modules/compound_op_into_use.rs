//! Rust-only repair: a word local finished by a compound step right after it is set, `x = E; x <<= K;`, whose one
//! later read takes the step instead: `x = E;` and `... (x << K) ...`.
//!
//! KMC GCC 2.7.2 (`-O2 -g`) keeps a compound assignment as its own insn on the variable, so `su = (s32)u; su <<= 16;
//! sv = (s32)v; w1 = su | (sv & 0xFFFF);` schedules the shift before `sv`'s conversion and changes which registers
//! the texture-coordinate packing gets; the same packing written `su = (s32)u; sv = (s32)v; w1 = (su << 16) | (sv &
//! 0xFFFF);` (m2c folds the compound form apart, the game's source had the shift in the expression) took a
//! 303-instruction N64 display-list builder from 810 to 90, both of its loops at once. Families:
//! * `compound_op_into_use`: the compound statement removed and its one later read written `(x OP K)`.
//!
//! The rewrite is the same program only when nothing else reads the stepped value: `x` is declared in the block that
//! holds the compound statement, is a word-sized integer (a narrower type would truncate on the store), the step is a
//! shift or bit operation by an integer literal, and the rest of that block mentions `x` exactly once, as a plain
//! read (not written, incremented or address-taken).
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, Edit};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "compound_op_into_use",
    families: &["compound_op_into_use"],
    needs: &["source", "name"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const LIMIT: usize = 8;

/// Word-sized integer types: `x OP= K` stores exactly what `(x OP K)` computes in `int` arithmetic.
const WORD_TYPES: &[&str] = &["s32", "u32", "int", "unsigned", "unsigned int", "signed int", "long", "unsigned long", "signed", "uint", "size_t"];

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// The offsets in `t[lo..hi]` where the whole word `w` occurs.
fn words(t: &[char], lo: usize, hi: usize, w: &[char]) -> Vec<usize> {
    let mut out = vec![];
    let mut i = lo;
    while i + w.len() <= hi {
        if t[i..i + w.len()] == w[..] && (i == 0 || !is_word(t[i - 1])) && t.get(i + w.len()).is_none_or(|c| !is_word(*c)) {
            // `a.x` and `a->x` are members, not the local
            let mut b = i;
            while b > 0 && t[b - 1] == ' ' {
                b -= 1;
            }
            let member = b > 0 && (t[b - 1] == '.' || (b > 1 && t[b - 1] == '>' && t[b - 2] == '-'));
            if !member {
                out.push(i);
            }
            i += w.len();
        } else {
            i += 1;
        }
    }
    out
}

/// The innermost `{ ... }` around `at` in `t[lo..hi]`: the offsets of its `{` and its `}`.
fn enclosing_block(t: &[char], lo: usize, hi: usize, at: usize) -> Option<(usize, usize)> {
    let mut depth = 0i64;
    let mut open = None;
    let mut i = at;
    while i > lo {
        i -= 1;
        match t[i] {
            '}' => depth += 1,
            '{' if depth == 0 => {
                open = Some(i);
                break;
            }
            '{' => depth -= 1,
            _ => {}
        }
    }
    let open = open?;
    let mut depth = 0i64;
    for (k, &c) in t.iter().enumerate().take(hi).skip(at) {
        match c {
            '{' => depth += 1,
            '}' if depth == 0 => return Some((open, k)),
            '}' => depth -= 1,
            _ => {}
        }
    }
    None
}

/// Whether the use at `at` (the word `w` at `t[at..]`) only reads the value.
fn plain_read(t: &[char], at: usize, w: usize) -> bool {
    let mut e = at + w;
    while e < t.len() && t[e].is_whitespace() {
        e += 1;
    }
    let next: String = t[e..(e + 3).min(t.len())].iter().collect();
    if next.starts_with("++") || next.starts_with("--") || next.starts_with('[') || next.starts_with('(') {
        return false;
    }
    if next.starts_with('=') && !next.starts_with("==") {
        return false;
    }
    for op in ["+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", "<<=", ">>="] {
        if next.starts_with(op) {
            return false;
        }
    }
    let mut b = at;
    while b > 0 && t[b - 1].is_whitespace() {
        b -= 1;
    }
    let before: String = t[b.saturating_sub(2)..b].iter().collect();
    !(before.ends_with("++") || before.ends_with("--") || (before.ends_with('&') && !before.ends_with("&&")))
}

/// `x`'s declared type in `t[lo..hi]` (a `T x;`, `T a, x;` or `T x = ...;` with no pointer star), normalised.
fn declared_type(t: &[char], lo: usize, hi: usize, x: &[char]) -> Option<String> {
    let decl = re(r"(?:^|(?<=[;{}]))\s*((?:(?:unsigned|signed|register)\s+)*[A-Za-z_]\w*)\s+([^;{}()]*);");
    for m in finditer(&decl, t, lo, hi) {
        let ty: String = group(t, &m, 1).iter().collect();
        let ty = ty.split_whitespace().filter(|w| *w != "register").collect::<Vec<_>>().join(" ");
        if matches!(ty.as_str(), "return" | "goto" | "case" | "else" | "do") {
            continue;
        }
        let names = group(t, &m, 2);
        for piece in names.split(|&c| c == ',') {
            let p: String = piece.iter().collect();
            let p = p.split('=').next().unwrap_or("").trim().to_string();
            if p.chars().collect::<Vec<_>>() == x {
                return Some(ty);
            }
        }
    }
    None
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end.saturating_sub(1));
    let step = re_m(&format!(
        r"(?:(?<=[;{{}}])|^)[ \t]*({IDENT})[ \t]*(<<|>>|&|\||\^)=[ \t]*(0[xX][0-9A-Fa-f]+|\d+)[uU]?[ \t]*;"
    ));
    let mut out: Vec<(Text, Text)> = vec![];
    let mut all: Vec<Edit> = vec![];
    for m in finditer(&step, clean, lo, hi) {
        if out.len() >= LIMIT {
            break;
        }
        let x = group(clean, &m, 1).to_vec();
        let op: String = group(clean, &m, 2).iter().collect();
        let k: String = group(clean, &m, 3).iter().collect();
        let (st, en) = (m[2].unwrap(), m[1].unwrap());
        let Some((open, close)) = enclosing_block(clean, part.opening, part.end, st) else { continue };
        // declared in this block, before the step, as a word integer
        let Some(ty) = declared_type(clean, open + 1, st, &x) else { continue };
        if !WORD_TYPES.contains(&ty.as_str()) {
            continue;
        }
        let rest = words(clean, en, close, &x);
        if rest.len() != 1 || !plain_read(clean, rest[0], x.len()) {
            continue;
        }
        let at = rest[0];
        // the line of the step goes when the step is all it holds
        let line_start = clean[..st].iter().rposition(|&c| c == '\n').map_or(st, |p| p + 1);
        let line_end = (en..clean.len()).find(|&i| clean[i] == '\n').map_or(en, |p| p + 1);
        let alone = clean[line_start..st].iter().all(|c| c.is_whitespace()) && clean[en..line_end].iter().all(|c| c.is_whitespace());
        let (ds, de) = if alone { (line_start, line_end) } else { (st, en) };
        let mut cut = (ds, de);
        if !alone {
            // `a = E; x <<= K; b = F;` on one line: take the space before the step too
            while cut.0 > 0 && clean[cut.0 - 1] == ' ' {
                cut.0 -= 1;
            }
        }
        let xs: String = x.iter().collect();
        let edits: Vec<Edit> = vec![(cut.0, cut.1, vec![]), (at, at + x.len(), cs(&format!("({xs} {op} {k})")))];
        let child = edit(source, &edits);
        if child != source {
            out.push((cs("compound_op_into_use"), child));
            all.extend(edits);
        }
    }
    // the same packing in several loops moved one step at a time each; offer them together as well
    if out.len() > 1 {
        out.insert(0, (cs("compound_op_into_use"), edit(source, &all)));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "compound_op_into_use.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    // the shape of the display-list builder's texture-coordinate packing (810 -> 90 in both of its loops)
    const PACK: &str = "void f(Pkt *p, f32 *uv, s32 n) {\n    s32 i;\n    for (i = 0; i < n; i++) {\n        f32 u, v; s32 su, sv;\n        u = uv[i * 2] * 32.0f;\n        v = uv[i * 2 + 1] * 32.0f;\n        su = (s32)u; su <<= 16; sv = (s32)v;\n        p[i].w1 = su | (sv & 0xFFFF);\n    }\n}\n";

    #[test]
    fn the_shift_moves_into_the_read() {
        let out = run(PACK);
        assert_eq!(out.len(), 1, "{out:?}");
        assert!(out[0].contains("su = (s32)u; sv = (s32)v;\n"), "{}", out[0]);
        assert!(out[0].contains("p[i].w1 = (su << 16) | (sv & 0xFFFF);"), "{}", out[0]);
        assert!(!out[0].contains("<<="), "{}", out[0]);
    }

    #[test]
    fn a_step_on_its_own_line_takes_the_line() {
        let src = "s32 f(s32 a) {\n    s32 x;\n    x = a + 1;\n    x &= 0xFF;\n    return g(x);\n}\n";
        let out = run(src);
        assert_eq!(out, vec!["s32 f(s32 a) {\n    s32 x;\n    x = a + 1;\n    return g((x & 0xFF));\n}\n".to_string()]);
    }

    #[test]
    fn two_loops_are_also_folded_together() {
        let body = "    for (i = 0; i < n; i++) {\n        f32 u, v; s32 su, sv;\n        u = uv[i * 2] * 32.0f;\n        v = uv[i * 2 + 1] * 32.0f;\n        su = (s32)u; su <<= 16; sv = (s32)v;\n        p[i].w1 = su | (sv & 0xFFFF);\n    }\n";
        let src = format!("void f(Pkt *p, f32 *uv, s32 n) {{\n    s32 i;\n{body}{body}}}\n");
        let out = run(&src);
        assert_eq!(out.len(), 3, "{out:?}");
        assert_eq!(out[0].matches("(su << 16) | (sv & 0xFFFF)").count(), 2, "{}", out[0]);
        assert!(!out[0].contains("<<="), "{}", out[0]);
    }

    #[test]
    fn a_value_read_twice_is_left() {
        let src = PACK.replace("(sv & 0xFFFF);", "(sv & 0xFFFF);\n        g(su);");
        assert!(run(&src).is_empty());
    }

    #[test]
    fn a_narrow_local_is_left() {
        // `u16 x; x <<= 4;` truncates on the store; `(x << 4)` does not
        let src = "s32 f(s32 a) {\n    u16 x;\n    x = a;\n    x <<= 4;\n    return x;\n}\n";
        assert!(run(src).is_empty());
    }

    #[test]
    fn a_local_from_an_outer_block_is_left() {
        // the loop's next pass could read the stepped value
        let src = "void f(s32 *p, s32 n) {\n    s32 x = 1;\n    while (n--) {\n        g(x);\n        x <<= 1;\n        h(x);\n    }\n}\n";
        assert!(run(src).is_empty());
    }

    #[test]
    fn a_later_write_is_left() {
        let src = "s32 f(s32 a) {\n    s32 x;\n    x = a;\n    x <<= 2;\n    x = 3;\n    return a;\n}\n";
        assert!(run(src).is_empty());
    }
}
