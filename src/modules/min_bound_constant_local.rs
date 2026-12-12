//! Rust-only repair: the literal bound of a `min` clamp, held in a local set once at the function's entry, with each
//! clamp written to compare against the variable it fills (`tw = 0x40; if (w < 0x40) tw = w;` and
//! `th = h < 0x40 ? h : 0x40;` -> `s32 bound = 0x40; ... tw = bound; if (w < tw) { tw = w; }` and
//! `th = bound; if (h < th) { th = h; }`).
//!
//! A 422-instruction N64 sprite-drawing routine (SN GCC 2.7.2, `-G0 -mips3 -O2`) clamps a tile's width and height to
//! 64 inside two nested loops. The target loads the bound into the clamped variable and compares two registers
//! (`li $s4, 0x40; slt $v0, $t4, $s4; bnel ...; move $s4, $t4`). With the literal in the compare, cse folds it into
//! an immediate (`slti`) and the clamped variable is set on each arm, which also shifts the register allocation of
//! the loop: 4670 -> 4375 on the first draft that had it, and 3675 -> 3150 later on (the same clamp spelling without
//! the entry local, `tw = 0x40; if (w < tw)`, stays at 3675). The local never gets a hard register of its own:
//! reload rematerialises the constant where it is read, so nothing else changes. No family offered it:
//! `constant_bound_local` holds a loop's bound, `sentinel_constant_local` only `==`/`!=` compares, and
//! `constant_local` writes a file-scope variable.
//!
//! The same program: each clamp's value and the variable it fills are plain identifiers, distinct, and the clamped
//! value is read the same number of times as before; the new local is a fresh name set to the literal and never
//! written again.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, py_int, re, rstrip, slice, span};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "min_bound_constant_local",
    families: &["min_bound_constant_local"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "min_bound_constant_local";
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|[0-9]+)[uU]?";
const LIMIT: usize = 6;

type Text = Vec<char>;

/// The literal's value, `None` for one that is not a plain non-negative `s32`.
fn value(text: &[char]) -> Option<i128> {
    let mut t = text;
    while let Some(&c) = t.last() {
        if c == 'u' || c == 'U' {
            return None; // an unsigned bound would make the local's compare unsigned too: leave it
        }
        if c.is_whitespace() {
            t = &t[..t.len() - 1];
        } else {
            break;
        }
    }
    let hex = t.len() >= 2 && t[0] == '0' && (t[1] == 'x' || t[1] == 'X');
    let v = if hex { py_int(&t[2..], 16)? } else { py_int(t, 10)? };
    (0..=0x7FFF_FFFF).contains(&v).then_some(v)
}

/// One clamp: the edits that write it through `L` (a placeholder name filled in later), and its bound.
struct Site {
    bound: i128,
    literal: Text,
    edits: Vec<(usize, usize, Text)>,
}

/// The indentation of the line that holds `at`.
fn line_indent(clean: &[char], at: usize) -> Text {
    let start = clean[..at].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    clean[start..].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect()
}

const HOLE: char = '\u{1}';

fn sites(clean: &[char], lo: usize, hi: usize) -> Vec<Site> {
    let mut out: Vec<Site> = vec![];
    let stmt = |at: usize| matches!(rstrip(slice(clean, 0, at)).last(), Some(';') | Some('{') | Some('}'));
    // `X = Y < K ? Y : K;` and `X = Y > K ? K : Y;`, the test optionally in parentheses
    let less = re(&format!(
        r"({IDENT})\s*=\s*\(?\s*({IDENT})\s*<\s*({NUMBER})\s*\)?\s*\?\s*({IDENT})\s*:\s*({NUMBER})\s*;"
    ));
    let more = re(&format!(
        r"({IDENT})\s*=\s*\(?\s*({IDENT})\s*>\s*({NUMBER})\s*\)?\s*\?\s*({NUMBER})\s*:\s*({IDENT})\s*;"
    ));
    for (pattern, swapped) in [(&less, false), (&more, true)] {
        for m in finditer(pattern, clean, lo, hi) {
            let (s, e) = span(&m, 0);
            if !stmt(s) || (s > 0 && (clean[s - 1].is_alphanumeric() || clean[s - 1] == '_')) {
                continue;
            }
            let x = group(clean, &m, 1);
            let y = group(clean, &m, 2);
            let (y2, k2) = if swapped { (group(clean, &m, 5), group(clean, &m, 4)) } else { (group(clean, &m, 4), group(clean, &m, 5)) };
            let k = group(clean, &m, 3);
            let (Some(a), Some(b)) = (value(k), value(k2)) else { continue };
            if a != b || y != y2 || x == y {
                continue;
            }
            let indent = line_indent(clean, s);
            let mut text: Text = x.to_vec();
            text.extend(cs(" = "));
            text.push(HOLE);
            text.extend(cs(";\n"));
            text.extend_from_slice(&indent);
            text.extend(cs("if ("));
            text.extend_from_slice(y);
            text.extend(cs(" < "));
            text.extend_from_slice(x);
            text.extend(cs(") {\n"));
            text.extend_from_slice(&indent);
            text.extend(cs("    "));
            text.extend_from_slice(x);
            text.extend(cs(" = "));
            text.extend_from_slice(y);
            text.extend(cs(";\n"));
            text.extend_from_slice(&indent);
            text.push('}');
            out.push(Site { bound: a, literal: k.to_vec(), edits: vec![(s, e, text)] });
        }
    }
    // `X = K; if (Y < K) X = Y;` (or `{ X = Y; }`, or `K > Y`)
    let guarded = re(&format!(
        r"({IDENT})\s*=\s*({NUMBER})\s*;\s*if\s*\(\s*(?:({IDENT})\s*<\s*({NUMBER})|({NUMBER})\s*>\s*({IDENT}))\s*\)\s*(\{{)?\s*({IDENT})\s*=\s*({IDENT})\s*;\s*(\}})?"
    ));
    for m in finditer(&guarded, clean, lo, hi) {
        let (s, _) = span(&m, 0);
        if !stmt(s) || (s > 0 && (clean[s - 1].is_alphanumeric() || clean[s - 1] == '_')) {
            continue;
        }
        if m[14].is_some() != m[20].is_some() {
            continue;
        }
        let x = group(clean, &m, 1);
        let (y, kk) = if m[6].is_some() { (3, 4) } else { (6, 5) };
        let yv = group(clean, &m, y);
        let (Some(a), Some(b)) = (value(group(clean, &m, 2)), value(group(clean, &m, kk))) else { continue };
        if a != b || x == yv || group(clean, &m, 8) != x || group(clean, &m, 9) != yv {
            continue;
        }
        let (ks, ke) = span(&m, 2);
        let (cs_, ce) = if m[6].is_some() { (span(&m, 3).0, span(&m, 4).1) } else { (span(&m, 5).0, span(&m, 6).1) };
        let mut cond: Text = yv.to_vec();
        cond.extend(cs(" < "));
        cond.extend_from_slice(x);
        out.push(Site { bound: a, literal: group(clean, &m, 2).to_vec(), edits: vec![(ks, ke, vec![HOLE]), (cs_, ce, cond)] });
    }
    out.sort_by_key(|site| site.edits[0].0);
    out
}

/// A name the function does not use yet.
fn fresh(body: &[char]) -> Text {
    for n in 0.. {
        let name = if n == 0 { "bound".to_string() } else { format!("bound{}", n + 1) };
        if re(&format!(r"\b{name}\b")).search(body, 0).is_none() {
            return cs(&name);
        }
    }
    unreachable!()
}

/// `variants(source, name)`: `[(family, new_source)]`, at most `LIMIT`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let found = sites(clean, part.opening + 1, part.end);
    if found.is_empty() {
        return vec![];
    }
    let local = fresh(slice(clean, part.opening, part.end));
    // the declaration goes first in the body, at the indentation of its first line
    let open = part.opening;
    let mut first = open + 1;
    while first < part.end && clean[first].is_whitespace() {
        first += 1;
    }
    let indent = line_indent(clean, first);
    let mut bounds: Vec<i128> = vec![];
    for site in &found {
        if !bounds.contains(&site.bound) {
            bounds.push(site.bound);
        }
    }
    let mut groups: Vec<Vec<usize>> = vec![];
    for &b in &bounds {
        let all: Vec<usize> = (0..found.len()).filter(|&i| found[i].bound == b).collect();
        if all.len() > 1 {
            groups.extend(all.iter().map(|&i| vec![i]));
        }
        groups.insert(0, all);
    }
    let mut out: Vec<(Text, Text)> = vec![];
    for chosen in groups {
        let literal = &found[chosen[0]].literal;
        let mut decl: Text = vec!['\n'];
        decl.extend_from_slice(&indent);
        decl.extend(cs("s32 "));
        decl.extend_from_slice(&local);
        decl.extend(cs(" = "));
        decl.extend_from_slice(literal);
        decl.push(';');
        let mut changes: Vec<(usize, usize, Text)> = vec![(open + 1, open + 1, decl)];
        for &i in &chosen {
            for (s, e, text) in &found[i].edits {
                let filled: Text = text.iter().flat_map(|&c| if c == HOLE { local.clone() } else { vec![c] }).collect();
                changes.push((*s, *e, filled));
            }
        }
        let candidate = edit(source, &changes);
        if candidate.as_slice() != source && !out.iter().any(|(_, t)| *t == candidate) {
            out.push((cs(FAMILY), candidate));
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "min_bound_constant_local.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn holds_the_bound_of_both_clamps_in_one_local() {
        let src = "void f(s32 w, s32 h) {\n    s32 tw;\n    s32 th;\n\n    do {\n        w -= tw;\n        tw = 0x40;\n        if (w < 0x40) tw = w;\n        h -= th;\n        th = h < 0x40 ? h : 0x40;\n    } while (h > 0);\n}\n";
        let got = run(src);
        assert_eq!(got.len(), 3, "{got:#?}");
        assert_eq!(
            got[0],
            "void f(s32 w, s32 h) {\n    s32 bound = 0x40;\n    s32 tw;\n    s32 th;\n\n    do {\n        w -= tw;\n        tw = bound;\n        if (w < tw) tw = w;\n        h -= th;\n        th = bound;\n        if (h < th) {\n            th = h;\n        }\n    } while (h > 0);\n}\n"
        );
        // and each clamp alone
        assert!(got[1].contains("tw = bound;\n        if (w < tw) tw = w;") && got[1].contains("th = h < 0x40 ? h : 0x40;"));
        assert!(got[2].contains("tw = 0x40;\n        if (w < 0x40) tw = w;") && got[2].contains("th = bound;"));
    }

    #[test]
    fn reads_the_other_spellings() {
        let got = run("void f(s32 h) {\n    s32 th;\n    th = (h > 64) ? 64 : h;\n    g(th);\n}\n");
        assert_eq!(got.len(), 1, "{got:#?}");
        assert!(got[0].contains("s32 bound = 64;") && got[0].contains("th = bound;\n    if (h < th) {\n        th = h;\n    }"), "{}", got[0]);
        let got = run("void f(s32 h) {\n    s32 th;\n    s32 bound;\n    th = 64;\n    if (64 > h) {\n        th = h;\n    }\n    g(th, bound);\n}\n");
        assert_eq!(got.len(), 1, "{got:#?}");
        assert!(got[0].contains("s32 bound2 = 64;") && got[0].contains("th = bound2;\n    if (h < th) {"), "{}", got[0]);
    }

    #[test]
    fn leaves_what_is_not_a_plain_clamp() {
        // different bounds, the clamped value is the target, an unsigned bound, a value that is not an identifier
        assert!(run("void f(s32 h) {\n    s32 th;\n    th = h < 64 ? h : 63;\n}\n").is_empty());
        assert!(run("void f(s32 h) {\n    h = h < 64 ? h : 64;\n}\n").is_empty());
        assert!(run("void f(u32 h) {\n    u32 th;\n    th = h < 64u ? h : 64u;\n}\n").is_empty());
        assert!(run("void f(s32 h) {\n    s32 th;\n    th = 64;\n    if (h < 64) th = h + 1;\n}\n").is_empty());
    }
}
