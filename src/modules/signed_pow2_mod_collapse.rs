//! Rust-only repair: collapse m2c's expanded signed power-of-2 modulo back to `% (1 << k)`.
//!
//! Matches:
//!   var = expr;
//!   if (expr < 0) { var = expr + ((1 << k) - 1); }
//!   ... expr - ((var >> k) << k) ...
//! and rewrites the modulo expression to `expr % (1 << k)`.
//!
//! It also reads m2c's masked form, where the compiler knew the dividend's range and kept only the quotient bits:
//!   t = base + c;            (or `t = base; t += c;`)
//!   v = t;
//!   if (t < 0) { v = base + c + (n - 1); }   (or `if (!(t >= 0))`, `v = base; v += ...;`, `v = t + (n - 1);`)
//!   ... *((t - (v & M)) + table) ...         (M clears the low k bits)
//! and writes `table[(base + c) % n]` (and `((base + c) % n)` without the table), dropping `t`, the copy and the
//! guard. A signed remainder written that way (a `bgez` choosing `x` or `x + n - 1`, then `andi` and `subu`) is what
//! gcc emits for `x % n`; spelled out with locals it keeps the `+=` steps and its own registers (a bowling game's
//! two-player rotation: `(t + 1) % 4` and `(t + 3) % 4`, 515 -> 5 with this alone).
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "signed_pow2_mod_collapse",
    families: &["signed_pow2_mod_collapse"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "signed_pow2_mod_collapse";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

fn parse_int(s: &str) -> Option<u32> {
    let t = s.trim();
    if let Some(hex) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        u32::from_str_radix(hex, 16).ok()
    } else {
        t.parse::<u32>().ok()
    }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;

    let pat = re(&format!(
        r"({IDENT})\s*=\s*({IDENT})\s*;\s*if\s*\(\s*\2\s*<\s*0\s*\)\s*\{{\s*\1\s*=\s*\2\s*\+\s*(0x[0-9a-fA-F]+|[0-9]+)\s*;\s*\}}"
    ));
    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    let mut push = |cand: Vec<char>| {
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    };

    for m in finditer(&pat, clean, part.opening, part.end) {
        let var = to_string(group(clean, &m, 1));
        let expr = to_string(group(clean, &m, 2));
        let Some(mask) = parse_int(&to_string(group(clean, &m, 3))) else {
            continue;
        };
        let pow2 = mask.wrapping_add(1);
        if pow2 == 0 || (pow2 & mask) != 0 {
            continue;
        }
        let k = pow2.trailing_zeros();

        let mod_re = re(&format!(
            r"\b{expr}\s*-\s*\(\s*\(\s*{var}\s*>>\s*(0x[0-9a-fA-F]+|[0-9]+)\s*\)\s*<<\s*(0x[0-9a-fA-F]+|[0-9]+)\s*\)"
        ));
        let mut edits = vec![(m[0].unwrap(), m[1].unwrap(), cs(""))];
        let mut found = false;
        for mm in finditer(&mod_re, clean, m[1].unwrap(), part.end) {
            let k1 = parse_int(&to_string(group(clean, &mm, 1)));
            let k2 = parse_int(&to_string(group(clean, &mm, 2)));
            if k1 == Some(k) && k2 == Some(k) {
                edits.push((
                    mm[0].unwrap(),
                    mm[1].unwrap(),
                    cs(&format!("({expr} % 0x{pow2:X})")),
                ));
                found = true;
            }
        }
        if found {
            push(edit(source, &edits));
        }
    }

    for cand in mask_variants(source, name) {
        push(cand);
    }
    // Every masked remainder at once (a function with several, which only pay off together).
    let mut current = source.to_vec();
    for _ in 0..8 {
        let Some(next) = mask_variants(&current, name).into_iter().next() else { break };
        current = next;
    }
    push(current);
    out
}

fn opt_group(clean: &[char], m: &[Option<usize>], k: usize) -> Option<String> {
    match (m.get(2 * k).copied().flatten(), m.get(2 * k + 1).copied().flatten()) {
        (Some(a), Some(b)) => Some(clean[a..b].iter().collect()),
        _ => None,
    }
}

/// Occurrences of `word` in declarations (`T word;`, `T *word;`), which a rewrite leaves behind unused.
pub fn declared(clean: &[char], word: &str, from: usize, to: usize) -> usize {
    let decl = re(&format!(r"\b{IDENT}\s+\**\s*{word}\s*;"));
    finditer(&decl, clean, from, to).len()
}

fn int_text(t: &str) -> Option<i64> {
    parse_int(t).map(|v| v as i64)
}

/// The masked form (see the module comment): each child replaces one remainder.
pub fn mask_variants(source: &[char], name: &[char]) -> Vec<Vec<char>> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let num = r"(0x[0-9a-fA-F]+|[0-9]+)";
    let use_re = re(&format!(r"\(\s*({IDENT})\s*-\s*\(\s*({IDENT})\s*&\s*{num}\s*\)\s*\)"));
    let mut out = vec![];
    for m in finditer(&use_re, clean, part.opening, part.end) {
        let t = to_string(group(clean, &m, 1));
        let v = to_string(group(clean, &m, 2));
        let Some(mask_hi) = int_text(&to_string(group(clean, &m, 3))) else { continue };
        if t == v || mask_hi == 0 {
            continue;
        }
        let (us, ue) = (m[0].unwrap(), m[1].unwrap());
        // t's definition: `t = base + c;` or `t = base; t += c;`, before the use.
        let def_a = re(&format!(r"\b{t}\s*=\s*({IDENT})\s*\+\s*{num}\s*;"));
        let def_b = re(&format!(r"\b{t}\s*=\s*({IDENT})\s*;\s*{t}\s*\+=\s*{num}\s*;"));
        let mut def: Option<(usize, usize, String, i64)> = None;
        for d in finditer(&def_b, clean, part.opening, us).into_iter().chain(finditer(&def_a, clean, part.opening, us)) {
            let Some(c) = int_text(&to_string(group(clean, &d, 2))) else { continue };
            let cand = (d[0].unwrap(), d[1].unwrap(), to_string(group(clean, &d, 1)), c);
            if def.as_ref().map_or(true, |o| cand.0 > o.0) {
                def = Some(cand);
            }
        }
        let Some((ds, de, base, c1)) = def else { continue };
        if base == t || base == v {
            continue;
        }
        let copy_re = re(&format!(r"\b{v}\s*=\s*{t}\s*;"));
        let Some(copy) = copy_re.search(clean, de).filter(|c| c[1].unwrap() <= us) else { continue };
        let guard_re = re(&format!(
            r"\bif\s*\(\s*(?:{t}\s*<\s*0|!\s*\(\s*{t}\s*>=\s*0\s*\))\s*\)\s*\{{\s*{v}\s*=\s*({IDENT})\s*(?:\+\s*{num}\s*;|;\s*{v}\s*\+=\s*{num}\s*;)\s*\}}"
        ));
        let Some(g) = guard_re.search(clean, copy[1].unwrap()).filter(|g| g[1].unwrap() <= us) else { continue };
        let gbase = to_string(group(clean, &g, 1));
        let c2 = opt_group(clean, &g, 2).or_else(|| opt_group(clean, &g, 3));
        let Some(c2) = c2.and_then(|c| int_text(&c)) else { continue };
        let bias = if gbase == base { c2 - c1 } else if gbase == t { c2 } else { continue };
        let n = bias + 1;
        if n < 2 || n & bias != 0 || mask_hi & bias != 0 {
            continue;
        }
        // t is read nowhere else: its definition, the copy, the guard and the use are all of it.
        let word = re(&format!(r"\b{t}\b"));
        let total = finditer(&word, clean, part.opening, part.end).len();
        let counted = [(ds, de), (copy[0].unwrap(), copy[1].unwrap()), (g[0].unwrap(), g[1].unwrap()), (us, ue)]
            .iter()
            .map(|&(a, b)| finditer(&word, clean, a, b).len())
            .sum::<usize>();
        if total != counted + declared(clean, &t, part.opening, part.end) {
            continue;
        }
        let value = if c1 < 0 { format!("{base} - {}", -c1) } else { format!("{base} + {c1}") };
        let remainder = format!("({value}) % {n}");
        let drops = vec![
            (ds, de, cs("")),
            (copy[0].unwrap(), copy[1].unwrap(), cs("")),
            (g[0].unwrap(), g[1].unwrap(), cs("")),
        ];
        let table_re = re(&format!(r"\*\s*\(\s*$"));
        let after_re = re(&format!(r"\s*\+\s*({IDENT})\s*\)"));
        let before = &clean[part.opening..us];
        if let (Some(open), Some(after)) = (table_re.search(before, 0), after_re.match_at(clean, ue)) {
            let table = to_string(group(clean, &after, 1));
            let mut edits = drops.clone();
            edits.push((part.opening + open[0].unwrap(), after[1].unwrap(), cs(&format!("{table}[{remainder}]"))));
            out.push(edit(source, &edits));
        }
        let mut edits = drops;
        edits.push((us, ue, cs(&format!("({remainder})"))));
        out.push(edit(source, &edits));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "signed_pow2_mod_collapse.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collapses_signed_pow2_mod() {
        let src = cs(
            "s16 func(s32 x) {\n    s32 v;\n    v = x;\n    if (x < 0) {\n        v = x + 0xFFF;\n    }\n    return x - ((v >> 0xC) << 0xC);\n}\n",
        );
        let res = variants(&src, &cs("func"));
        assert!(res.iter().any(|(_, t)| to_string(t).contains("(x % 0x1000)")));
    }

    #[test]
    fn collapses_masked_remainder_into_table_index() {
        // m2c's spelling of `tab[(t + 3) % 4]` once a search had split the steps.
        let src = cs("void f(u8 *p) {\n    u8 t;\n    s32 a;\n    s32 b;\n    t = *p;\n    do {\n        b = t;\n        b += 3;\n        a = b;\n    } while (0);\n    if (!(b >= 0)) {\n        a = t;\n        a += 6;\n    }\n    g(*((b - (a & 0x1FC)) + tab));\n}\n");
        let res = variants(&src, &cs("f"));
        let texts: Vec<String> = res.iter().map(|(_, t)| to_string(t)).collect();
        assert!(texts.iter().any(|t| t.contains("g(tab[(t + 3) % 4]);") && !t.contains("a = t") && !t.contains("b += 3")), "{texts:?}");
        assert!(texts.iter().any(|t| t.contains("g(*(((t + 3) % 4) + tab));")));
    }

    #[test]
    fn masked_remainder_from_m2c_draft() {
        let src = cs("void f(u8 x) {\n    s32 t;\n    s32 v;\n    t = x + 1;\n    v = t;\n    if (t < 0) {\n        v = x + 4;\n    }\n    g(*((t - (v & 0x1FC)) + tab));\n}\n");
        let texts: Vec<String> = variants(&src, &cs("f")).iter().map(|(_, t)| to_string(t)).collect();
        assert!(texts.iter().any(|t| t.contains("g(tab[(x + 1) % 4]);")), "{texts:?}");
    }

    #[test]
    fn masked_remainder_needs_matching_bias() {
        // x + 5 is not t + 3: no remainder by 4 there.
        let src = cs("void f(u8 x) {\n    s32 t;\n    s32 v;\n    t = x + 1;\n    v = t;\n    if (t < 0) {\n        v = x + 5;\n    }\n    g(*((t - (v & 0x1FC)) + tab));\n}\n");
        assert!(variants(&src, &cs("f")).is_empty());
    }
}
