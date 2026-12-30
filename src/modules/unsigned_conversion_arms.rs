//! unsigned_conversion_arms: the if/else a float-to-unsigned conversion expands to, written by hand with any spelling
//! of its 2^31 limit, written back as the conversion:
//! `if (!(K <= v)) x = (s32) v; else x = (s32) (v - K) | 0x80000000;` becomes `x = (u32) v;`.
//!
//! GCC expands `(u32) v` for a float `v` into exactly that test (fixuns_truncsfsi: compare with 2^31, subtract it and
//! set the top bit, or truncate as signed), so a decompiler or an agent writes the arms out. `float_unsigned_conversion`
//! reads m2c's spelling, whose limit is the literal `2.1474836e9f`. When the app could not link the compiler's own
//! literal for an N64 overlay linked without its KSEG0 bit, agents spelled the limit as a read of the ROM word that
//! holds it (`*(const f32 *) 0x203744`, through a macro), and that family no longer saw the conversion. Written by
//! hand, the value is one user expression read in both arms; the conversion's own expansion loads it before the
//! limit and the block's local allocation follows (hypothesis, from the dumps). An SN64 GCC 2.8.1 actor update
//! (575 instructions, `-O2 -mfp64`) converted one brightness three times into three colour bytes: 485 with the
//! arms (three load-order rows and a register round in the next block), 0 with all three written as `(u32)`
//! together; one site alone scored 785, so the combined child is the one that counts. Observed on one function.
//!
//! The arms must assign the same place, the low arm `(s32) v` and the high arm `(s32) (v - K) | 0x80000000` with the
//! same `v` and `K` the test compares; the test may be written `!(K <= v)`, `K <= v`, `v >= K`, `v < K`, `K > v` or
//! `!(v >= K)`. Each site alone, then all of them together.
//!
//! A conversion less a constant, `(u32) v - 8`, comes back from m2c as `(s32) v - 8` in one arm and
//! `(s32) (v - K) | (s32) &D_7FFFFFF8` in the other: the `addiu` after the `or` read into the top bit. That C is
//! another program, so the arms are read as `(u32) v - N` only where the target has `or d, ..` followed by
//! `addiu d, d, -N`, and the constant is 0x80000000 - N.
//!
//! One more child narrows a converted local whose one use is `(s16) (x - M)`: `s16 x = (u32) v - M;` (a KMC 2.7.2
//! map-marker call: 655 with the arms, 935 with the two conversions alone, 0 with this).
use super::csource::find;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "unsigned_conversion_arms",
    families: &["unsigned_conversion_arms"],
    needs: &["source", "name", "asm"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "unsigned_conversion_arms";
/// The most sites offered alone or together; each child is a compile.
const LIMIT: usize = 6;

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// The text with every space removed, for comparing two spellings of one expression.
fn squash(t: &str) -> String {
    t.chars().filter(|c| !c.is_whitespace()).collect()
}

/// The index just past the bracket that closes the one at `open` (`(`, `{` or `[`), skipping strings and characters.
fn close(t: &[char], open: usize) -> Option<usize> {
    let mut depth = 0i64;
    let mut i = open;
    while i < t.len() {
        match t[i] {
            '"' | '\'' => {
                let q = t[i];
                i += 1;
                while i < t.len() && t[i] != q {
                    if t[i] == '\\' {
                        i += 1;
                    }
                    i += 1;
                }
            }
            '(' | '{' | '[' => depth += 1,
            ')' | '}' | ']' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i + 1);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

fn skip_ws(t: &[char], mut i: usize) -> usize {
    while i < t.len() && t[i].is_whitespace() {
        i += 1;
    }
    i
}

/// The end of the statement starting at `i` (just past its `;` at bracket depth 0), refusing blocks and keywords
/// that open other statements.
fn simple_statement(t: &[char], i: usize) -> Option<usize> {
    let mut j = i;
    while j < t.len() {
        match t[j] {
            ';' => return Some(j + 1),
            '(' | '[' => j = close(t, j)?,
            '{' | '}' => return None,
            _ => j += 1,
        }
    }
    None
}

/// One arm (`x = e;` or `{ x = e; }`): its span and the assignment's text without the `;`.
fn arm(t: &[char], i: usize) -> Option<(usize, String)> {
    let i = skip_ws(t, i);
    if t.get(i) == Some(&'{') {
        let end = close(t, i)?;
        let inner = skip_ws(t, i + 1);
        let stmt = simple_statement(t, inner)?;
        (skip_ws(t, stmt) == end - 1).then_some(())?;
        Some((end, t[inner..stmt - 1].iter().collect()))
    } else {
        let stmt = simple_statement(t, i)?;
        Some((stmt, t[i..stmt - 1].iter().collect()))
    }
}

/// `x = e` split at its one assignment (not `==`, `<=`, `>=`, `!=`, nor a compound assignment).
fn assignment(s: &str) -> Option<(String, String)> {
    let c: Vec<char> = s.chars().collect();
    let mut depth = 0i64;
    for k in 0..c.len() {
        match c[k] {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '=' if depth == 0 => {
                let prev = if k > 0 { c[k - 1] } else { ' ' };
                let next = c.get(k + 1).copied().unwrap_or(' ');
                if next == '=' || "=<>!+-*/%&|^".contains(prev) {
                    return None;
                }
                let lhs: String = c[..k].iter().collect();
                let rhs: String = c[k + 1..].iter().collect();
                return (!lhs.trim().is_empty() && !rhs.trim().is_empty()).then(|| (lhs.trim().to_string(), rhs.trim().to_string()));
            }
            _ => {}
        }
    }
    None
}

/// Strip one pair of parentheses around the whole text.
fn unwrap(s: &str) -> &str {
    let t = s.trim();
    if t.starts_with('(') && t.ends_with(')') {
        let c: Vec<char> = t.chars().collect();
        if close(&c, 0) == Some(c.len()) {
            return t[1..t.len() - 1].trim();
        }
    }
    t
}

/// A comparison `a OP b` at the top level of `s`: (a, op, b).
fn comparison(s: &str) -> Option<(String, String, String)> {
    let c: Vec<char> = s.chars().collect();
    let mut depth = 0i64;
    let mut found = None;
    for k in 0..c.len() {
        match c[k] {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '<' | '>' if depth == 0 => {
                let next = c.get(k + 1).copied().unwrap_or(' ');
                let prev = if k > 0 { c[k - 1] } else { ' ' };
                if next == c[k] || prev == c[k] || (c[k] == '>' && prev == '-') {
                    continue; // a shift or `->`
                }
                if found.is_some() {
                    return None;
                }
                let op = if next == '=' { format!("{}=", c[k]) } else { c[k].to_string() };
                found = Some((k, op));
            }
            '&' | '|' | '?' if depth == 0 => return None,
            _ => {}
        }
    }
    let (k, op) = found?;
    let a: String = c[..k].iter().collect();
    let b: String = c[k + op.len()..].iter().collect();
    (!a.trim().is_empty() && !b.trim().is_empty()).then(|| (a.trim().to_string(), op, b.trim().to_string()))
}

/// The test's value, limit and whether its true arm is the low one (`v < K`).
fn test(cond: &str) -> Option<(String, String, bool)> {
    let cond = unwrap(cond);
    let (negated, body) = match cond.strip_prefix('!') {
        Some(rest) => {
            let rest = rest.trim();
            let c: Vec<char> = rest.chars().collect();
            (c.first() == Some(&'(') && close(&c, 0) == Some(c.len())).then_some(())?;
            (true, unwrap(rest))
        }
        None => (false, cond),
    };
    let (a, op, b) = comparison(body)?;
    // (value, limit, true arm is the low one) before the negation
    let (v, k, low) = match op.as_str() {
        "<=" => (b, a, false), // K <= v
        ">=" => (a, b, false), // v >= K
        "<" => (a, b, true),   // v < K
        ">" => (b, a, true),   // K > v
        _ => return None,
    };
    // a written-out limit is 2^31 or this is not the conversion
    let number = k.trim().trim_end_matches(['f', 'F']).parse::<f64>();
    if number.is_ok_and(|n| !(2147483520.0..=2147483648.0).contains(&n)) {
        return None;
    }
    Some((v, k, low != negated))
}

fn low_rhs(rhs: &str, v: &str) -> bool {
    let r = squash(unwrap(rhs));
    let v = squash(v);
    r == format!("(s32){v}") || r == format!("(s32)({v})")
}

/// A whole number as C or the assembler writes it.
fn number(text: &str) -> Option<u64> {
    let text = text.trim_end_matches(['u', 'U']);
    match text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        Some(hex) => u64::from_str_radix(hex, 16).ok(),
        None => text.parse().ok(),
    }
}

/// The `N` of a low arm `(s32) v - N`, as written.
fn low_offset(rhs: &str, v: &str) -> Option<String> {
    let r = squash(unwrap(rhs));
    let v = squash(v);
    let tail = r.strip_prefix(&format!("(s32){v}-")).or_else(|| r.strip_prefix(&format!("(s32)({v})-")))?;
    matches!(number(tail), Some(1..=0x7FFF)).then(|| tail.to_string())
}

/// Whether the high arm is `(s32) (v - K) | (0x80000000 - n)`, the constant written as a number or as the symbol a
/// disassembler makes of its address.
fn high_offset(rhs: &str, v: &str, k: &str, n: u64) -> bool {
    let r = squash(unwrap(rhs));
    let (v, k) = (squash(v), squash(k));
    let cast = format!("(s32)({v}-{k})");
    let Some(bits) = r.strip_prefix(&format!("{cast}|")) else { return false };
    let value = match bits.strip_prefix("(s32)&D_") {
        Some(hex) => u64::from_str_radix(hex, 16).ok(),
        None => number(bits),
    };
    value == Some(0x8000_0000 - n)
}

/// Whether the target takes `n` from a register right after an `or` wrote it.
fn taken_after_or(asm: &str, n: u64) -> bool {
    let mut ored: Option<String> = None;
    for line in asm.lines() {
        let line = match line.rfind("*/") {
            Some(at) => &line[at + 2..],
            None => line,
        };
        let mut words = line.split([' ', '\t', ',']).filter(|w| !w.is_empty());
        let Some(op) = words.next() else { continue };
        let args: Vec<&str> = words.collect();
        if let Some(d) = ored.take() {
            if op == "addiu" && args.len() == 3 && args[0] == d && args[1] == d && args[2].strip_prefix('-').and_then(number) == Some(n) {
                return true;
            }
        }
        if op == "or" {
            ored = args.first().map(|d| d.to_string());
        }
    }
    false
}

/// Where `name` stands as a whole word of `text`.
fn words(text: &str, name: &str) -> Vec<usize> {
    let bytes = text.as_bytes();
    let part = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    text.match_indices(name)
        .map(|(at, _)| at)
        .filter(|&at| (at == 0 || !part(bytes[at - 1])) && !bytes.get(at + name.len()).copied().is_some_and(part))
        .collect()
}

/// A local set once by a conversion and read once as `(s16) (x - M)`, declared that narrow and holding the difference.
fn narrowed(body: &str) -> Option<String> {
    for line in body.lines() {
        let line = line.trim();
        let Some((name, rest)) = line.split_once(" = (u32) ") else { continue };
        let Some(value) = rest.strip_suffix(';') else { continue };
        if name.is_empty() || !name.chars().all(is_word) || words(body, name).len() != 3 {
            continue;
        }
        let Some(declared) = ["s32", "u32"].iter().map(|t| format!(" {t} {name};\n")).find(|d| body.matches(d.as_str()).count() == 1) else {
            continue;
        };
        for narrow in ["s16", "u16", "s8", "u8"] {
            let open = format!("({narrow}) ({name} - ");
            let Some(at) = body.find(&open) else { continue };
            let after = &body[at + open.len()..];
            let Some(end) = after.find(')') else { continue };
            let less = &after[..end];
            if number(less).is_none() {
                continue;
            }
            let mut out = body.to_string();
            out.replace_range(at..at + open.len() + end + 1, name);
            out = out.replace(&declared, &format!(" {narrow} {name};\n"));
            return Some(out.replace(&format!("{name} = (u32) {value};"), &format!("{name} = (u32) {value} - {less};")));
        }
    }
    None
}

fn high_rhs(rhs: &str, v: &str, k: &str) -> bool {
    let r = squash(unwrap(rhs));
    let (v, k) = (squash(v), squash(k));
    let cast = format!("(s32)({v}-{k})");
    ["0x80000000", "0x80000000U", "0x80000000u"].iter().any(|bit| r == format!("{cast}|{bit}") || r == format!("{bit}|{cast}"))
}

/// The value as the operand of a cast: bare when it is a name, member or element chain.
fn operand(v: &str) -> String {
    let simple = v.chars().all(|c| is_word(c) || ".[]>-".contains(c))
        && !v.contains("--")
        && v.chars().filter(|&c| c == '-').count() == v.matches("->").count();
    if simple {
        v.to_string()
    } else {
        format!("({v})")
    }
}

pub fn variants(source: &[char], name: &[char], asm: &str) -> Vec<(String, Vec<char>)> {
    let Some((s, e)) = find(source, name) else { return vec![] };
    let e = e.min(source.len());
    let body = &source[s..e];
    // (start, end, replacement) of each conversion's if/else
    let mut sites: Vec<(usize, usize, String)> = vec![];
    let mut i = 0;
    while i + 2 <= body.len() {
        let at_if = body[i] == 'i'
            && body.get(i + 1) == Some(&'f')
            && (i == 0 || !is_word(body[i - 1]))
            && !body.get(i + 2).copied().is_some_and(is_word);
        if !at_if {
            i += 1;
            continue;
        }
        let start = i;
        i += 2;
        let site = (|| {
            let open = skip_ws(body, start + 2);
            (body.get(open) == Some(&'(')).then_some(())?;
            let shut = close(body, open)?;
            let cond: String = body[open + 1..shut - 1].iter().collect();
            let (first_end, first) = arm(body, shut)?;
            let el = skip_ws(body, first_end);
            let word: String = body[el..(el + 4).min(body.len())].iter().collect();
            (word == "else" && !body.get(el + 4).copied().is_some_and(is_word)).then_some(())?;
            let (second_end, second) = arm(body, el + 4)?;
            let (v, k, low_first) = test(&cond)?;
            let (low, high) = if low_first { (&first, &second) } else { (&second, &first) };
            let (low_lhs, low_r) = assignment(low)?;
            let (high_lhs, high_r) = assignment(high)?;
            (squash(&low_lhs) == squash(&high_lhs)).then_some(())?;
            let less = if low_rhs(&low_r, &v) && high_rhs(&high_r, &v, &k) {
                String::new()
            } else {
                let n = low_offset(&low_r, &v)?;
                let value = number(&n)?;
                (high_offset(&high_r, &v, &k, value) && taken_after_or(asm, value)).then_some(())?;
                format!(" - {n}")
            };
            Some((start, second_end, format!("{low_lhs} = (u32) {}{less};", operand(&v))))
        })();
        if let Some(found) = site {
            i = found.1;
            sites.push(found);
        }
    }
    let build = |picked: &[usize]| -> Vec<char> {
        let mut child: Vec<char> = body.to_vec();
        for &k in picked.iter().rev() {
            let (a, b, ref new) = sites[k];
            child.splice(a..b, new.chars());
        }
        let mut out = source[..s].to_vec();
        out.extend(child);
        out.extend_from_slice(&source[e..]);
        out
    };
    let mut picks: Vec<Vec<usize>> = vec![];
    if sites.len() > 1 {
        picks.push((0..sites.len()).collect());
    }
    picks.extend((0..sites.len()).map(|k| vec![k]));
    let mut out: Vec<(String, Vec<char>)> = vec![];
    for pick in picks.into_iter().take(LIMIT) {
        out.push((FAMILY.to_string(), build(&pick)));
    }
    // every conversion written back and one local narrowed to what its use keeps
    if !sites.is_empty() {
        let child: String = build(&(0..sites.len()).collect::<Vec<_>>()).iter().collect();
        let head: usize = source[..s].iter().map(|c| c.len_utf8()).sum();
        if let Some(body) = child.get(head..).and_then(narrowed) {
            out.push((FAMILY.to_string(), child[..head].chars().chain(body.chars()).collect()));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "unsigned_conversion_arms.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2]).iter().collect::<String>()), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f"), "").into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    const ONE: &str = "void f(S *s, E *e) {\n    {\n        u32 t;\n        if (!(LIMIT(0x203744) <= s->b)) t = (s32)s->b;\n        else t = (s32)(s->b - LIMIT(0x203744)) | 0x80000000;\n        e->r = t;\n    }\n}\n";

    #[test]
    fn the_arms_become_the_conversion() {
        let k = kids(ONE);
        assert_eq!(k, vec!["void f(S *s, E *e) {\n    {\n        u32 t;\n        t = (u32) s->b;\n        e->r = t;\n    }\n}\n"]);
    }

    #[test]
    fn every_spelling_of_the_test() {
        let high = "x = (s32) (v - *(const f32 *) 0x203744) | 0x80000000U;";
        let low = "x = (s32) v;";
        for (cond, first, second) in [
            ("!(*(const f32 *) 0x203744 <= v)", low, high),
            ("*(const f32 *) 0x203744 <= v", high, low),
            ("v >= *(const f32 *) 0x203744", high, low),
            ("v < *(const f32 *) 0x203744", low, high),
            ("*(const f32 *) 0x203744 > v", low, high),
            ("!(v >= *(const f32 *) 0x203744)", low, high),
        ] {
            let src = format!("void f(f32 v) {{\n    u8 x;\n    if ({cond}) {{\n        {first}\n    }} else {{\n        {second}\n    }}\n    g(x);\n}}\n");
            let k = kids(&src);
            assert_eq!(k.len(), 1, "{cond}: {k:?}");
            assert!(k[0].contains("    x = (u32) v;\n    g(x);"), "{}", k[0]);
        }
    }

    #[test]
    fn several_sites_together_first_then_alone() {
        let src = "void f(S *s, E *e) {\n    if (!(K <= s->b)) e->r = (s32)s->b;\n    else e->r = (s32)(s->b - K) | 0x80000000;\n    if (!(K2 <= s->b)) e->g = (s32)s->b;\n    else e->g = (s32)(s->b - K2) | 0x80000000;\n}\n";
        let k = kids(src);
        assert_eq!(k.len(), 3, "{k:?}");
        assert_eq!(k[0], "void f(S *s, E *e) {\n    e->r = (u32) s->b;\n    e->g = (u32) s->b;\n}\n");
        assert!(k[1].contains("e->r = (u32) s->b;") && k[1].contains("else e->g ="), "{}", k[1]);
        assert!(k[2].contains("e->g = (u32) s->b;") && k[2].contains("else e->r ="), "{}", k[2]);
    }

    #[test]
    fn a_compound_value_is_parenthesised() {
        let src = "void f(f32 a, f32 b) {\n    u32 x;\n    if (a * b >= K) x = (s32)(a * b - K) | 0x80000000;\n    else x = (s32)(a * b);\n    g(x);\n}\n";
        assert!(kids(src)[0].contains("x = (u32) (a * b);"), "{:?}", kids(src));
    }

    #[test]
    fn left_alone() {
        // another value in an arm, another place assigned, another limit, no top bit, the arms swapped, an else if
        assert!(kids(&ONE.replace("t = (s32)s->b;", "t = (s32)s->c;")).is_empty());
        assert!(kids(&ONE.replace("else t =", "else u =")).is_empty());
        assert!(kids(&ONE.replace("(s->b - LIMIT(0x203744))", "(s->b - LIMIT(0x203748))")).is_empty());
        assert!(kids(&ONE.replace(" | 0x80000000", "")).is_empty());
        assert!(kids(&ONE.replace("LIMIT(0x203744)", "1.0f")).is_empty());
        assert_eq!(kids(&ONE.replace("LIMIT(0x203744)", "2.1474836e9f")).len(), 1);
        assert!(kids(&ONE.replace("if (!(LIMIT(0x203744) <= s->b))", "if (LIMIT(0x203744) <= s->b)")).is_empty());
        assert!(kids("void f(f32 v) {\n    u32 x;\n    if (v < K) x = (s32)v;\n    else if (v >= K) x = (s32)(v - K) | 0x80000000;\n    g(x);\n}\n").is_empty());
    }

    const LESS: &str = "void f(f64 a) {\n    s32 x;\n    s16 y;\n    if (!(K <= a)) {\n        x = (s32) a;\n    } else {\n        x = (s32) (a - K) | 0x80000000;\n    }\n    if (!(K <= a)) {\n        y = (s32) a - 8;\n    } else {\n        y = (s32) (a - K) | (s32) &D_7FFFFFF8;\n    }\n    g((s16) (x - 0x10), y);\n}\n";
    const TARGET: &str = "/* 1 */  or         $a2, $a2, $v0\n/* 2 */  addiu      $a2, $a2, -0x8\n";

    fn with(src: &str, asm: &str) -> Vec<String> {
        variants(&cs(src), &cs("f"), asm).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn a_constant_taken_after_the_top_bit() {
        let k = with(LESS, TARGET);
        assert_eq!(k.len(), 4, "{k:?}");
        assert!(k[0].contains("x = (u32) a;") && k[0].contains("y = (u32) a - 8;"), "{}", k[0]);
        assert_eq!(k[3], "void f(f64 a) {\n    s16 x;\n    s16 y;\n    x = (u32) a - 0x10;\n    y = (u32) a - 8;\n    g(x, y);\n}\n");
    }

    #[test]
    fn a_constant_the_target_does_not_take_stays() {
        for asm in ["", &TARGET.replace("-0x8", "-0x10"), &TARGET.replace("or  ", "addu")] {
            assert!(with(LESS, asm).iter().all(|c| c.contains("&D_7FFFFFF8")), "{asm}");
        }
        assert!(with(&LESS.replace("D_7FFFFFF8", "D_7FFFFFF0"), TARGET).iter().all(|c| c.contains("D_7FFFFFF0")));
    }

    #[test]
    fn a_local_read_twice_is_not_narrowed() {
        assert_eq!(with(&LESS.replace("g((s16) (x - 0x10), y);", "g((s16) (x - 0x10), y, x);"), TARGET).len(), 3);
    }
}
