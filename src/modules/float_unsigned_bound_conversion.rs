//! m2c's expansion of a float converted to an unsigned integer whose 2^31 bound is not the literal: a local that only
//! ever holds it, or the overlay's raw pool read (`*(f32 *)0x217E20`), compared either way round:
//!
//! ```c
//! if (!(lm <= e)) { u = (s32)e; } else { u = (s32)(e - lm) | 0x80000000; }
//! sp160[0][3] = u;
//! ```
//!
//! is `sp160[0][3] = (u32) e;` (or `u = (u32) e;` when `u` is read elsewhere). `float_unsigned_conversion` only knows
//! the literal `2.1474836e9f` with the value on the left. Written back as the conversion, the compiler hoists its own
//! 2^31 constant out of the loop, which is what kept the target's float registers in order: in a 1003-instruction SN
//! GCC 2.8.1 ring effect the draw loop's two conversions (and a third in another branch) went from 68 differing rows to
//! 20 together, and the colour stores folded into the conversion took the last temporaries' registers with them.
//! Children: every site at once with the single stores folded and a bound local left unread dropped (the combination
//! the function needed), every site without the folds, then each site alone.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, close_paren, re, slice, Edit};
use super::{cs, escape, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "float_unsigned_bound_conversion",
    families: &["float_unsigned_bound_conversion"],
    needs: &["source", "name"],
    order: 158,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "float_unsigned_bound_conversion";
/// The spellings of 2^31 as a float literal.
const BIG: &str = r"(?:2\.1474836[0-9]*e\+?9f?|2147483648(?:\.0*)?f?|2\.147483648e\+?9f?)";
/// A raw read of a float from a constant address (an overlay's unrelocated pool).
const RAW: &str = r"\*\s*\(\s*(?:f32|float)\s*\*\s*\)\s*0[xX][0-9a-fA-F]+";
/// The converted value: a plain lvalue (no operators).
const VALUE: &str = r"[A-Za-z_][\w.]*(?:\s*(?:->\s*\w+|\[[^\[\]]*\]|\.\s*\w+))*";
const LIMIT: usize = 4;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn esc(t: &[char]) -> String {
    st(&escape(t))
}

fn trim(t: &[char]) -> &[char] {
    let a = t.iter().position(|c| !c.is_whitespace()).unwrap_or(t.len());
    let b = t.iter().rposition(|c| !c.is_whitespace()).map_or(a, |p| p + 1);
    &t[a..b.max(a)]
}

/// One rewritable conversion: the `if`/`else` span, the result variable, the converted value and the bound.
struct Site {
    start: usize,
    end: usize,
    var: Text,
    value: Text,
    bound: Text,
}

/// `(value, bound, then_is_low)` for `x < B`, `x >= B`, `B > x`, `B <= x`, each optionally negated with `!( )`.
fn condition(text: &[char]) -> Option<(Text, Text, bool)> {
    let text = trim(text);
    let (negated, inner) = match re(r"!\s*\(").match_at(text, 0) {
        Some(m) => {
            let open = m[1].unwrap() - 1;
            let close_at = close_paren(text, open)?;
            if trim(&text[close_at..]).is_empty() {
                (true, trim(&text[open + 1..close_at - 1]))
            } else {
                return None;
            }
        }
        None => (false, text),
    };
    let bound = format!(r"({IDENT}|{RAW}|{BIG})");
    let value = format!(r"({VALUE})");
    let left = re(&format!(r"^\s*{value}\s*(<|>=)\s*{bound}\s*$"));
    let right = re(&format!(r"^\s*{bound}\s*(>|<=)\s*{value}\s*$"));
    let (v, b, low) = if let Some(m) = left.match_at(inner, 0) {
        let g = |k: usize| inner[m[2 * k].unwrap()..m[2 * k + 1].unwrap()].to_vec();
        (g(1), g(3), g(2) == cs("<"))
    } else if let Some(m) = right.match_at(inner, 0) {
        let g = |k: usize| inner[m[2 * k].unwrap()..m[2 * k + 1].unwrap()].to_vec();
        (g(3), g(1), g(2) == cs(">"))
    } else {
        return None;
    };
    if v == b {
        return None;
    }
    Some((v, b, low != negated))
}

/// The variable `v` when `low` is `v = (s32) x;` and `high` is `v = (s32)(x - B) | 0x80000000;` (or the same split
/// into `v = (s32)(x - B); v |= 0x80000000;` / `v = v | 0x80000000;`).
fn arms(low: &[char], high: &[char], value: &[char], bound: &[char]) -> Option<Text> {
    let (x, b) = (esc(value), esc(bound));
    let low_re = re(&format!(r"^\s*({IDENT})\s*=(?!=)\s*\(\s*s32\s*\)\s*\(?\s*{x}\s*\)?\s*;\s*$"));
    let lm = low_re.match_at(low, 0)?;
    let var = low[lm[2].unwrap()..lm[3].unwrap()].to_vec();
    let v = esc(&var);
    let sub = format!(r"\(\s*s32\s*\)\s*\(\s*{x}\s*-\s*{b}\s*\)");
    let one = re(&format!(r"^\s*{v}\s*=(?!=)\s*\(?\s*{sub}\s*\)?\s*\|\s*0x80000000[uU]?\s*;\s*$"));
    let two = re(&format!(
        r"^\s*{v}\s*=(?!=)\s*{sub}\s*;\s*{v}\s*(?:\|=\s*|=\s*{v}\s*\|\s*)0x80000000[uU]?\s*;\s*$"
    ));
    if one.match_at(high, 0).is_some() || two.match_at(high, 0).is_some() {
        Some(var)
    } else {
        None
    }
}

/// Every assignment of the identifier `name` in `body` is a 2^31 literal or a raw pool read (`*(f32 *)0x217E58`: the
/// `(x - B) | 0x80000000` arm already says B is 2^31), and there is at least one.
fn bound_local(body: &[char], name: &[char]) -> bool {
    let n = esc(name);
    let assigns = re(&format!(r"(?<![\w.>])\b{n}\s*=(?!=)\s*([^;]*);")).find_all(body);
    if assigns.is_empty() {
        return false;
    }
    let big = re(&format!(r"^\s*\(?\s*(?:{BIG}|{RAW})\s*\)?\s*$"));
    assigns.iter().all(|m| big.match_at(&body[m[2].unwrap()..m[3].unwrap()], 0).is_some())
}

fn sites(clean: &[char], opening: usize, end: usize) -> Vec<Site> {
    let body = slice(clean, opening, end);
    let mut out: Vec<Site> = vec![];
    for hit in re(r"\bif\s*\(").find_all(body) {
        let start = opening + hit[0].unwrap();
        let open = opening + hit[1].unwrap() - 1;
        let Some(cond_close) = close_paren(clean, open) else { continue };
        let Some((value, bound, then_low)) = condition(&clean[open + 1..cond_close - 1]) else { continue };
        let Some(t) = re(r"\s*\{").match_at(clean, cond_close) else { continue };
        let then_open = t[1].unwrap() - 1;
        let Some(then_close) = close(clean, then_open, '{', '}') else { continue };
        let Some(e) = re(r"\s*else\s*\{").match_at(clean, then_close) else { continue };
        let else_open = e[1].unwrap() - 1;
        let Some(else_close) = close(clean, else_open, '{', '}') else { continue };
        if else_close > end {
            continue;
        }
        let then_arm = &clean[then_open + 1..then_close - 1];
        let else_arm = &clean[else_open + 1..else_close - 1];
        let (low, high) = if then_low { (then_arm, else_arm) } else { (else_arm, then_arm) };
        let Some(var) = arms(low, high, &value, &bound) else { continue };
        let is_ident = re(&format!(r"^{IDENT}$")).match_at(&bound, 0).is_some();
        let is_literal = re(&format!(r"^{BIG}$")).match_at(&bound, 0).is_some();
        if is_ident && !is_literal && !bound_local(body, &bound) {
            continue;
        }
        out.push(Site { start, end: else_close, var, value, bound });
    }
    out
}

/// The statement `D = var;` after `at`, when `D` does not name `var`: `(start, end, D)`, `start` taking in the
/// whitespace before it. Up to two statements may come between when they are call-free and mention neither `var` nor
/// `D`'s base (the ring effect's `e = b - s * 20.0f;` sat between its second conversion and the store): the store then
/// moves up to the conversion, which reads the value before those statements change it.
fn folded_store(clean: &[char], at: usize, var: &[char]) -> Option<(usize, usize, Text)> {
    let v = esc(var);
    let store = re(&format!(r"\s*([^;{{}}=!<>]+?)\s*=(?!=)\s*{v}\s*;"));
    let other = re(r"\s*[^;{}]*;");
    let mut start = at;
    for _ in 0..3 {
        if let Some(m) = store.match_at(clean, start) {
            let dest = clean[m[2].unwrap()..m[3].unwrap()].to_vec();
            if re(&format!(r"\b{v}\b")).search(&dest, 0).is_some() {
                return None;
            }
            let base = re(&format!(r"^\s*\**\s*({IDENT})")).match_at(&dest, 0)?;
            let base = esc(&dest[base[2].unwrap()..base[3].unwrap()]);
            let between = &clean[at..start];
            if re(&format!(r"\b{base}\b|\w\s*\(")).search(between, 0).is_some() {
                return None;
            }
            return Some((start, m[1].unwrap(), trim(&dest).to_vec()));
        }
        let m = other.match_at(clean, start)?;
        let statement = &clean[start..m[1].unwrap()];
        if re(&format!(r"(?<![\w.>])\b{v}\b|\b(?:if|while|for|do|return|goto|switch)\b")).search(statement, 0).is_some() {
            return None;
        }
        start = m[1].unwrap();
    }
    None
}

/// `var` is also used outside its sites (`u = lim; n = u;`), but every such read has its own assignment as the closest
/// mention before it, so no value a site makes reaches it and the sites' stores can take the conversion directly.
const DECLARED: &str = r"\b(?:[su](?:8|16|32|64)|f32|f64|float|double|int|unsigned|signed|char|short|long)\s*\**\s*\Z";

fn reused_apart(
    clean: &[char],
    opening: usize,
    end: usize,
    found: &[Site],
    stores: &[Option<(usize, usize, Text)>],
    var: &[char],
) -> bool {
    let v = esc(var);
    let mut spans: Vec<(usize, usize)> = vec![];
    for (site, store) in found.iter().filter(|o| o.var == var).zip(stores) {
        let Some((_, store_end, _)) = store else { return false };
        spans.push((site.start, *store_end));
    }
    let inside = |p: usize| spans.iter().any(|&(a, b)| a <= p && p < b);
    let mentions: Vec<(usize, bool)> = re(&format!(r"(?<![\w.>])\b{v}\b"))
        .find_all(slice(clean, opening, end))
        .iter()
        .map(|m| {
            let at = opening + m[0].unwrap();
            let assigned = re(r"\s*=(?!=)").match_at(clean, opening + m[1].unwrap()).is_some();
            (at, assigned)
        })
        // the declaration is not a mention
        .filter(|&(at, _)| re(DECLARED).search(&clean[opening..at], 0).is_none())
        .collect();
    for (k, &(at, assigned)) in mentions.iter().enumerate() {
        if assigned || inside(at) {
            continue;
        }
        match mentions[..k].iter().rev().find(|&&(p, _)| p < at) {
            Some(&(p, true)) if !inside(p) => {}
            _ => return false,
        }
    }
    true
}

/// Mentions of `name` in `text`, its declarations (`f32 lm;`, `u32 u, v;`) left out.
fn count(text: &[char], name: &[char]) -> usize {
    let n = esc(name);
    let all = re(&format!(r"(?<![\w.>])\b{n}\b")).find_all(text).len();
    let decl = re(&format!(r"\b(?:[su](?:8|16|32|64)|f32|f64|float|double|int|unsigned|char|short|long)\s+(?:[^;{{}}()=]*,\s*)?\**\s*{n}\s*[;,]"));
    all - decl.find_all(text).len()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (opening, end) = (part.opening + 1, part.end.saturating_sub(1).min(clean.len()));
    let found = sites(clean, opening, end);
    if found.is_empty() {
        return vec![];
    }
    let body = slice(clean, opening, end);
    let plain = |s: &Site| (s.start, s.end, cs(&format!("{} = (u32) {};", st(&s.var), st(&s.value))));
    // A result variable is folded into its stores only when every mention of it is in a site or its store.
    let mut folded: Vec<Edit> = vec![];
    for s in &found {
        let sites_of_var = found.iter().filter(|o| o.var == s.var).count();
        let stores: Vec<Option<(usize, usize, Text)>> =
            found.iter().filter(|o| o.var == s.var).map(|o| folded_store(clean, o.end, &o.var)).collect();
        let only_temp = stores.iter().all(|x| x.is_some())
            && (count(body, &s.var) == sites_of_var * 3 || reused_apart(clean, opening, end, &found, &stores, &s.var));
        match (only_temp, folded_store(clean, s.end, &s.var)) {
            (true, Some((store_start, store_end, dest))) => {
                let text = cs(&format!("{} = (u32) {};", st(&dest), st(&s.value)));
                if store_start == s.end {
                    folded.push((s.start, store_end, text));
                } else {
                    folded.push((s.start, s.end, text));
                    folded.push((store_start, store_end, vec![]));
                }
            }
            _ => folded.push(plain(s)),
        }
    }
    // A bound local whose reads were all in the rewritten sites: drop its assignments.
    let mut bounds: Vec<Text> = vec![];
    for s in &found {
        if re(&format!(r"^{IDENT}$")).match_at(&s.bound, 0).is_some()
            && re(&format!(r"^{BIG}$")).match_at(&s.bound, 0).is_none()
            && !bounds.contains(&s.bound)
        {
            bounds.push(s.bound.clone());
        }
    }
    for b in &bounds {
        let reads_in_sites = found.iter().filter(|s| &s.bound == b).count() * 2;
        let assigns = re(&format!(r"(?<![\w.>])\b{}\s*=(?!=)[^;]*;", esc(b))).find_all(body);
        if count(body, b) == reads_in_sites + assigns.len() {
            for m in assigns {
                let (a, z) = (opening + m[0].unwrap(), opening + m[1].unwrap());
                if !found.iter().any(|s| s.start <= a && z <= s.end) {
                    let line_start = clean[..a].iter().rposition(|&c| c == '\n').map_or(a, |p| p + 1);
                    let whole = clean[line_start..a].iter().all(|c| c.is_whitespace())
                        && clean.get(z) == Some(&'\n');
                    folded.push(if whole { (line_start, z + 1, vec![]) } else { (a, z, vec![]) });
                }
            }
        }
    }
    let mut out: Vec<(Text, Text)> = vec![];
    let mut push = |edits: &[Edit]| {
        let text = edit(source, edits);
        if text != source && !out.iter().any(|(_, t)| *t == text) {
            out.push((cs(FAMILY), text));
        }
    };
    push(&folded);
    let all: Vec<Edit> = found.iter().map(plain).collect();
    push(&all);
    for s in found.iter().take(LIMIT) {
        push(&[plain(s)]);
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_unsigned_bound_conversion.variants" => {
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

    const LOCAL: &str = "void f(f32 s, u8 *c) {\n    f32 lm;\n    f32 e;\n    u32 u;\n    lm = 2.1474836e9f;\n    e = s * 190.0f;\n    if (!(lm <= e))\n    {\n      u = (s32)e;\n    }\n    else\n    {\n      u = (s32)(e - lm) | 0x80000000;\n    }\n    c[3] = u;\n    e = s * 20.0f;\n    if (!(lm <= e))\n    {\n      u = (s32)e;\n    }\n    else\n    {\n      u = (s32)(e - lm) | 0x80000000;\n    }\n    c[7] = u;\n}\n";

    #[test]
    fn folds_bound_local_sites_and_stores_together() {
        let out = run(LOCAL);
        assert!(!out.is_empty());
        let first = &out[0];
        assert!(first.contains("c[3] = (u32) e;"), "{first}");
        assert!(first.contains("c[7] = (u32) e;"), "{first}");
        assert!(!first.contains("0x80000000"));
        assert!(!first.contains("lm = 2.1474836e9f;"), "{first}");
        assert!(out.iter().any(|t| t.contains("u = (u32) e;\n    c[3] = u;") && t.contains("u = (u32) e;\n    c[7] = u;")));
        assert!(out.iter().any(|t| t.matches("0x80000000").count() == 1));
    }

    #[test]
    fn store_after_an_unrelated_statement_moves_up() {
        let src = "void f(f32 s, f32 b, u8 *c, f32 *o) {\n    f32 e;\n    u32 u;\n    e = s * 190.0f;\n    if (e < 2.1474836e9f)\n    {\n        u = (s32)e;\n    }\n    else\n    {\n        u = (s32)(e - 2.1474836e9f) | 0x80000000;\n    }\n    e = b - s * 20.0f;\n    c[7] = u;\n    o[0] = e;\n}\n";
        let out = run(src);
        assert!(out[0].contains("    c[7] = (u32) e;\n    e = b - s * 20.0f;\n    o[0] = e;"), "{}", out[0]);
        let called = src.replace("e = b - s * 20.0f;", "e = g(c);");
        assert!(run(&called).iter().all(|t| !t.contains("c[7] = (u32) e;")));
        let mentions = src.replace("e = b - s * 20.0f;", "e = c[0];");
        assert!(run(&mentions).iter().all(|t| !t.contains("c[7] = (u32) e;")));
    }

    #[test]
    fn temp_reused_apart_still_folds() {
        let src = "void f(f32 s, u8 *c, u32 *n, u32 lim) {\n    f32 e;\n    u32 u;\n    u = lim;\n    n[0] = u;\n    e = s * 190.0f;\n    if (e < 2.1474836e9f)\n    {\n        u = (s32)e;\n    }\n    else\n    {\n        u = (s32)(e - 2.1474836e9f) | 0x80000000;\n    }\n    c[3] = u;\n}\n";
        let out = run(src);
        assert!(out[0].contains("    c[3] = (u32) e;\n}") && out[0].contains("n[0] = u;"), "{}", out[0]);
        let read_later = src.replace("    c[3] = u;\n", "    c[3] = u;\n    n[1] = u;\n");
        assert!(run(&read_later).iter().all(|t| !t.contains("c[3] = (u32) e;")));
    }

    #[test]
    fn bound_local_read_from_the_pool() {
        let src = "void f(f32 s, u8 *c) {\n    f32 lm;\n    f32 e;\n    u32 u;\n    lm = *(f32 *)0x217E58;\n    e = s * 190.0f;\n    if (!(lm <= e))\n    {\n        u = (s32)e;\n    }\n    else\n    {\n        u = (s32)(e - lm) | 0x80000000;\n    }\n    c[3] = u;\n}\n";
        let out = run(src);
        assert!(!out.is_empty(), "{out:?}");
        assert!(out[0].contains("c[3] = (u32) e;") && !out[0].contains("lm = "), "{}", out[0]);
    }

    #[test]
    fn raw_pool_bound_written_back() {
        let src = "void f(f32 lim, s16 count) {\n    u32 u;\n    u32 n;\n    if (!(*(f32 *)0x217E20 <= lim))\n    {\n      u = (s32)lim;\n    }\n    else\n    {\n      u = (s32)(lim - *(f32 *)0x217E20) | 0x80000000;\n    }\n    n = u;\n    if (count != 0) { n /= count; }\n    g(n, u);\n}\n";
        let out = run(src);
        assert!(out.iter().any(|t| t.contains("u = (u32) lim;\n    n = u;")), "{out:?}");
        assert!(out.iter().all(|t| !t.contains("n = (u32) lim;")), "u is read again: no fold");
    }

    #[test]
    fn left_value_forms_and_split_or() {
        let src = "void f(f32 x) {\n    u32 v;\n    if (x < 2147483648.0f) { v = (s32) x; } else { v = (s32)(x - 2147483648.0f); v |= 0x80000000; }\n    g(v);\n}\n";
        let out = run(src);
        assert!(out.iter().any(|t| t.contains("v = (u32) x;\n    g(v);")), "{out:?}");
    }

    #[test]
    fn leaves_other_bounds_alone() {
        // a local that is not always 2^31, and a bound with the arms the wrong way round
        let a = "void f(f32 x, f32 k) {\n    u32 v;\n    if (!(k <= x)) { v = (s32)x; } else { v = (s32)(x - k) | 0x80000000; }\n    g(v);\n}\n";
        assert!(run(a).is_empty());
        let b = "void f(f32 x) {\n    u32 v;\n    if (x >= 2.1474836e9f) { v = (s32)x; } else { v = (s32)(x - 2.1474836e9f) | 0x80000000; }\n    g(v);\n}\n";
        assert!(run(b).is_empty());
    }
}
