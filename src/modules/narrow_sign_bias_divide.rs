//! Rust-only repair: m2c's sign-bias block for a signed division by `2^k` whose result is then narrowed to 16 bits
//! (`t = v; if (t >= 0) { t = v; } else { t = v + (2^k - 1); } t = t * 2^(16-k); t >>= 0x10;`) written back as one
//! division of the dividend's own expression.
//!
//! Why: GCC writes `(s16) (x / 4096)` passed to a `short` formal as `bgez; move; addiu 0xFFF; sll 4; sra 16`, and the
//! division's sign-bias temporary is a compiler pseudo: it never shares a quantity with the dividend, so cse cannot
//! swap the product into the copy's register. Every spelling of m2c's block keeps a user copy that cse makes canonical
//! (the product lands in the copy's register, or the copy is coalesced away), so registers stay one round off
//! (a KMC/SN 2.7.2 N64 object updater, 15 -> 0). The dividend has to be the expression itself (a single-use local
//! chain such as `a = v * 5; b = a * 15;` folded into `v * 5 * 15`), and the callee's formal has to be 16-bit for
//! the truncation to come from the call; neither edit alone moves the score.
//!
//! Children:
//! - `narrow_sign_bias_divide`: the block (and the single-use dividend chain) becomes `t = (s16) (EXPR / 2^k);`.
//! - `narrow_sign_bias_divide_call`: when `t` is only passed to one callee declared in the file, the block becomes
//!   `t = EXPR / 2^k;`, that callee's formals at those positions become `s16` (the `<< 16 >> 16` is the evidence the
//!   callee reads 16 bits), and its other calls' `x >> 0x10` arguments whose `x = E * C;` sits just before are respelled
//!   `x = E * (C >> s); ... x >> (16 - s)` (equal once truncated to 16 bits). Together they are one child: each alone
//!   was 10-30 points worse on the motivating function.
use super::integer_repair_support::{calls, edit, split_args, view, IDENT};
use super::pattern_repairs::{finditer, group, re, span};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "narrow_sign_bias_divide",
    families: &["narrow_sign_bias_divide", "narrow_sign_bias_divide_call"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn parse_int(s: &str) -> Option<u64> {
    let t = s.trim().trim_end_matches(['u', 'U', 'l', 'L']);
    if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        u64::from_str_radix(h, 16).ok()
    } else {
        t.parse::<u64>().ok()
    }
}

/// Occurrences of the word `w` in `t[a..b]`.
fn word_count(t: &[char], a: usize, b: usize, w: &str) -> usize {
    let all = finditer(&re(&format!(r"\b{w}\b")), t, a, b).len();
    // A declaration (`s32 w;`) is not a read or a set.
    let decl = re(&format!(r"(?:^|[;{{\n])[ \t]*(?:[A-Za-z_]\w*[ \t]+)+\**[ \t]*{w}[ \t]*;"));
    all - finditer(&decl, t, a, b).len()
}

/// The single-use local chain that defines `var` just before `at`: `(start of the first definition, expression)`.
fn dividend(clean: &[char], open: usize, end: usize, at: usize, var: &str) -> Option<(usize, String)> {
    let before = &clean[..at];
    let def = re(&format!(r"(?:^|\n)([ \t]*{var}\s*=\s*([^;=]+);[ \t]*\n)$"));
    let hits = finditer(&def, before, open, at);
    let m = hits.last()?;
    let (s, _) = span(m, 1);
    let mut expr = st(group(before, m, 2)).trim().to_string();
    // The local is read only by the block (three times) and set once.
    if word_count(clean, open, end, var) != 4 {
        return None;
    }
    let mut start = s;
    // `a = E; b = a * K;` with `a` read nowhere else folds to `E * K`.
    loop {
        let lead = re(&format!(r"^({IDENT})(\s*[*+\-<>&|^].*)$"));
        let chars = cs(&expr);
        let Some(h) = lead.search(&chars, 0) else { break };
        let inner = st(group(&chars, &h, 1));
        let rest = st(group(&chars, &h, 2));
        let Some((s2, e2)) = dividend_def(clean, open, start, &inner) else { break };
        if word_count(clean, open, end, &inner) != 2 {
            break;
        }
        expr = format!("{e2}{rest}");
        start = s2;
    }
    Some((start, expr))
}

fn dividend_def(clean: &[char], open: usize, at: usize, var: &str) -> Option<(usize, String)> {
    let before = &clean[..at];
    let def = re(&format!(r"(?:^|\n)([ \t]*{var}\s*=\s*([^;=]+);[ \t]*\n)$"));
    let hits = finditer(&def, before, open, at);
    let m = hits.last()?;
    Some((span(m, 1).0, st(group(before, m, 2)).trim().to_string()))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (open, end) = (part.opening, part.end);
    let block = re(&format!(
        r"[ \t]*({IDENT})\s*=\s*({IDENT})\s*;\s*if\s*\(\s*\1\s*>=\s*0\s*\)\s*\{{?\s*\1\s*=\s*\2\s*;\s*\}}?\s*else\s*\{{?\s*\1\s*=\s*\2\s*\+\s*(0x[0-9A-Fa-f]+|[0-9]+)\s*;\s*\}}?\s*\1\s*=\s*\1\s*\*\s*(0x[0-9A-Fa-f]+|[0-9]+)\s*;\s*\1\s*>>=\s*(0x10|16)\s*;[ \t]*\n"
    ));
    let mut out: Vec<(Text, Text)> = vec![];
    for m in finditer(&block, clean, open, end) {
        let t = st(group(clean, &m, 1));
        let v = st(group(clean, &m, 2));
        let (Some(mask), Some(scale)) = (parse_int(&st(group(clean, &m, 3))), parse_int(&st(group(clean, &m, 4)))) else {
            continue;
        };
        let pow = mask + 1;
        if pow < 2 || pow & mask != 0 {
            continue;
        }
        let k = pow.trailing_zeros();
        if k >= 16 || scale != 1u64 << (16 - k) {
            continue;
        }
        let (bs, be) = span(&m, 0);
        let indent: String = clean[bs..].iter().take_while(|c| **c == ' ' || **c == '\t').collect();
        let Some((ds, expr)) = dividend(clean, open, end, bs, &v) else { continue };
        let divisor = format!("0x{pow:X}");
        let cast = edit(source, &[(ds, be, cs(&format!("{indent}{t} = (s16) ({expr} / {divisor});\n")))]);
        out.push((cs("narrow_sign_bias_divide"), cast));
        if let Some(child) = call_child(source, &part, ds, be, &indent, &t, &expr, &divisor) {
            out.push((cs("narrow_sign_bias_divide_call"), child));
        }
    }
    out
}

/// The combined child: the plain division, the callee's formals narrowed, its other `x >> 0x10` arguments respelled.
#[allow(clippy::too_many_arguments)]
fn call_child(
    source: &[char], part: &super::integer_repair_support::View, ds: usize, be: usize, indent: &str, t: &str, expr: &str,
    divisor: &str,
) -> Option<Text> {
    let clean = &part.clean;
    // Every later read of `t` is a whole argument of one callee.
    let uses = finditer(&re(&format!(r"\b{t}\b")), clean, be, part.end);
    let after = re(&format!(r"\b{t}\s*="));
    if uses.is_empty() || after.search(clean, be).map(|h| h[0].unwrap() < part.end).unwrap_or(false) {
        return None;
    }
    // Any return type, m2c's `M2C_UNK` included (the shared prototype pattern only knows the C keywords).
    let proto = re(&format!(r"(?:^|\n)[ \t]*(?:extern[ \t]+)?(?:[A-Za-z_]\w*[ \t*]+)+({IDENT})\s*\(([^(){{}};]*)\)\s*;"));
    let prototypes = finditer(&proto, clean, 0, part.opening);
    for proto in &prototypes {
        let callee = st(group(clean, proto, 1));
        let sites = calls(part, &cs(&callee));
        let mut positions: Vec<usize> = vec![];
        let mut covered = 0;
        for &(a, b) in &sites {
            if a < be {
                continue;
            }
            for (i, (x, y)) in split_args(&clean[a..b]).into_iter().enumerate() {
                if st(&clean[a + x..a + y]).trim() == t {
                    covered += 1;
                    if !positions.contains(&i) {
                        positions.push(i);
                    }
                }
            }
        }
        if covered == 0 || covered != uses.len() {
            continue;
        }
        let (pa, pb) = span(proto, 2);
        let formals = split_args(&clean[pa..pb]);
        let mut edits = vec![(ds, be, cs(&format!("{indent}{t} = {expr} / {divisor};\n")))];
        for &i in &positions {
            let (x, y) = *formals.get(i)?;
            let text = st(&clean[pa + x..pa + y]);
            let named = re(&format!(r"^\s*(?:(?:signed|unsigned)\s+)?(?:s32|u32|int|long|M2C_UNK)\s*({IDENT})?\s*$"));
            let h = named.search(&cs(&text), 0)?;
            let pname = h.get(2).copied().flatten().map(|_| st(group(&cs(&text), &h, 1)));
            let lead: String = text.chars().take_while(|c| c.is_whitespace()).collect();
            let repl = match pname { Some(n) => format!("{lead}s16 {n}"), None => format!("{lead}s16") };
            edits.push((pa + x, pa + y, cs(&repl)));
        }
        // Other calls: `x >> 0x10` with `x = E * C;` as the statement before the call.
        for &(a, b) in &sites {
            if a >= ds {
                continue;
            }
            for (i, (x, y)) in split_args(&clean[a..b]).into_iter().enumerate() {
                if !positions.contains(&i) {
                    continue;
                }
                let arg = cs(st(&clean[a + x..a + y]).trim());
                let shr = re(&format!(r"^({IDENT})\s*>>\s*(0x10|16)$"));
                let Some(h) = shr.search(&arg, 0) else { continue };
                let local = st(group(&arg, &h, 1));
                let stmt = re(&format!(r"\b{local}\s*=\s*([^;]*?)\s*\*\s*(0x[0-9A-Fa-f]+|[0-9]+)\s*;"));
                let head = &clean[..a];
                let hits = finditer(&stmt, head, part.opening, head.len());
                let Some(sm) = hits.iter().rev().find(|sm| {
                    // Only whitespace and the call's own name between the definition and the call.
                    let gap = st(&clean[sm[1].unwrap()..a]);
                    !gap.contains(';')
                }) else { continue };
                let Some(c) = parse_int(&st(group(clean, sm, 2))) else { continue };
                let s = c.trailing_zeros().min(15);
                if s == 0 {
                    continue;
                }
                let (cs_, ce) = span(sm, 2);
                edits.push((cs_, ce, cs(&format!("{}", c >> s))));
                let ax = a + x + clean[a + x..a + y].iter().take_while(|ch| ch.is_whitespace()).count();
                let ay = a + y - clean[a + x..a + y].iter().rev().take_while(|ch| ch.is_whitespace()).count();
                edits.push((ax, ay, cs(&format!("{local} >> {}", 16 - s))));
            }
        }
        let child = edit(source, &edits);
        if child != source {
            return Some(child);
        }
    }
    None
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "narrow_sign_bias_divide.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "void g(void *, s32, s32);\ns32 h(s32);\n\
void f(s32 *o, s32 n) {\n    s32 a;\n    s32 b;\n    s32 c;\n    s32 t;\n\
    if (n == 6) {\n        t = h(n) * 0x4B0;\n        g(o, 0x4B, t >> 0x10);\n    }\n\
    a = o[1] * 5;\n    b = a * 15;\n    t = b;\n    if (t >= 0) {\n        t = b;\n    } else {\n        t = b + 0xFFF;\n    }\n\
    t = t * 0x10;\n    t >>= 0x10;\n    g(o, t, t);\n}\n";

    fn kids() -> Vec<(String, String)> {
        variants(&cs(SRC), &cs("f")).into_iter().map(|(f, t)| (st(&f), st(&t))).collect()
    }

    #[test]
    fn folds_block_and_chain_with_cast() {
        let k = kids();
        let c = k.iter().find(|(f, _)| f == "narrow_sign_bias_divide").expect("cast child");
        assert!(c.1.contains("    t = (s16) (o[1] * 5 * 15 / 0x1000);\n    g(o, t, t);"), "{}", c.1);
        assert!(!c.1.contains("b = a * 15;"));
    }

    #[test]
    fn combined_child_narrows_callee_and_respells_other_call() {
        let k = kids();
        let c = k.iter().find(|(f, _)| f == "narrow_sign_bias_divide_call").expect("call child");
        assert!(c.1.contains("void g(void *, s16, s16);"), "{}", c.1);
        assert!(c.1.contains("t = h(n) * 75;"), "{}", c.1);
        assert!(c.1.contains("g(o, 0x4B, t >> 12);"), "{}", c.1);
        assert!(c.1.contains("    t = o[1] * 5 * 15 / 0x1000;\n    g(o, t, t);"), "{}", c.1);
    }

    #[test]
    fn leaves_a_plain_division_alone() {
        let src = cs("void f(s32 *o) {\n    s32 t;\n    t = o[1];\n    if (t >= 0) {\n        t = o[1];\n    } else {\n        t = o[1] + 0xFFE;\n    }\n    o[0] = t;\n}\n");
        assert!(variants(&src, &cs("f")).is_empty());
    }
}
