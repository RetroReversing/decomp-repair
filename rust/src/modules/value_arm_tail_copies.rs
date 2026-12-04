//! Rust-only repair: a variable that only picks one of two values for the rest of its block, rewritten as two copies
//! of that rest, one in each arm of the `if`, each with its own block-scoped variable.
//!
//! ```text
//! if (c == 0) goto out_1;               if (c != 0) {
//! p = a;                                    T p = a;
//! back_1:                                   rest;
//! rest;                           ->    } else {
//! if (0) {                                  T p = b;
//! out_1:                                    rest;
//!     p = b;                            }
//!     goto back_1;
//! }
//! ```
//!
//! The plain `if (c) { p = a; } else { p = b; } rest;` form at the end of a block is rewritten the same way. The
//! program does the same; what changes is the register allocation. A function-wide `p` is a global pseudo register
//! (it lives across the join), so GCC's local allocator cannot tie the `%hi` half of the address to it: the game's
//! `lui $a0, %hi(tbl); addiu $a0, $a0, %lo(tbl)` came out as `lui $v0; addiu $a0, $v0`. With one block-scoped `p`
//! per arm both halves are local and tie, and the jump pass's cross-jumping folds the second copy of `rest` back into
//! the first (`j back; addiu $a0, $a0, %lo(tbl)`), which is the layout the goto form was written for. In a
//! 5,800-instruction N64 menu handler (SN GCC 2.8.1 `-O2`) choosing between two high-score name tables this way took
//! the judge from 3055 to 2825.
//!
//! `p` is a plain identifier declared at the top of the function (`T p;`, pointers too) and named nowhere else in the
//! function; `rest` holds no labels, `case`s or `goto`s. The goto form gives two children (the arms in either order),
//! the plain form one.
use super::arm_flow_kit::{has_label, is_label, keyword_at, matching, skip_ws, units, word_at, line_indent};
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::Edit;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "value_arm_tail_copies",
    families: &["value_arm_tail_copies"],
    needs: &["source", "name"],
    order: 98,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "value_arm_tail_copies";
const LIMIT: usize = 12;
const KEYWORDS: &[&str] = &[
    "if", "else", "for", "while", "do", "switch", "return", "goto", "break", "continue", "case", "default", "sizeof",
];

fn is_id(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn text(t: &[char]) -> String {
    t.iter().collect()
}

/// Every whole-word occurrence of `word` in `clean[lo..hi]`.
fn word_hits(clean: &[char], lo: usize, hi: usize, word: &str) -> Vec<usize> {
    let w: Vec<char> = word.chars().collect();
    let n = w.len();
    let mut out = vec![];
    let mut i = lo;
    while n > 0 && i + n <= hi {
        if clean[i..i + n] == w[..]
            && (i == 0 || !is_id(clean[i - 1]))
            && (i + n >= clean.len() || !is_id(clean[i + n]))
        {
            out.push(i);
            i += n;
        } else {
            i += 1;
        }
    }
    out
}

/// `name = expr;` filling the unit `(a, b)`: the name and the expression's span.
fn assignment(clean: &[char], a: usize, b: usize) -> Option<(String, usize, usize)> {
    let name = word_at(clean, a);
    if name.is_empty() || KEYWORDS.contains(&name.as_str()) || name.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        return None;
    }
    let eq = skip_ws(clean, a + name.chars().count());
    if clean.get(eq) != Some(&'=') || clean.get(eq + 1) == Some(&'=') {
        return None;
    }
    if b == 0 || clean[b - 1] != ';' || eq + 1 >= b - 1 {
        return None;
    }
    Some((name, eq + 1, b - 1))
}

/// `if (cond)` at `a`: the span of `cond` and the index just past `)`.
fn if_head(clean: &[char], a: usize) -> Option<(usize, usize, usize)> {
    if !keyword_at(clean, a, "if") {
        return None;
    }
    let p = skip_ws(clean, a + 2);
    if clean.get(p) != Some(&'(') {
        return None;
    }
    let close = matching(clean, p)?;
    Some((p + 1, close, close + 1))
}

/// `goto label;` at `i`, ending at `b`: the label.
fn goto_at(clean: &[char], i: usize, b: usize) -> Option<String> {
    let i = skip_ws(clean, i);
    if !keyword_at(clean, i, "goto") {
        return None;
    }
    let l = skip_ws(clean, i + 4);
    let label = word_at(clean, l);
    let semi = skip_ws(clean, l + label.chars().count());
    (!label.is_empty() && clean.get(semi) == Some(&';') && semi + 1 == b).then_some(label)
}

/// The units of the braced block at `i` (which must end exactly at `b`).
fn braced(clean: &[char], i: usize, b: usize) -> Option<(usize, Vec<(usize, usize)>)> {
    let o = skip_ws(clean, i);
    if clean.get(o) != Some(&'{') {
        return None;
    }
    let c = matching(clean, o)?;
    if c + 1 != b {
        return None;
    }
    Some((c, units(clean, o + 1, c)?))
}

/// The type text of the declaration `T name;` directly in the function's body (`lo..hi`), and its span.
fn declared_type(clean: &[char], lo: usize, hi: usize, name: &str) -> Option<(String, usize, usize)> {
    for h in word_hits(clean, lo, hi, name) {
        let semi = skip_ws(clean, h + name.chars().count());
        if clean.get(semi) != Some(&';') {
            continue;
        }
        // depth 1: directly inside the function body
        let mut depth = 0i64;
        for &c in &clean[lo..h] {
            match c {
                '{' => depth += 1,
                '}' => depth -= 1,
                _ => {}
            }
        }
        if depth != 0 {
            continue;
        }
        let mut s = h;
        while s > lo && !matches!(clean[s - 1], ';' | '{' | '}') {
            s -= 1;
        }
        let ty = text(&clean[s..h]);
        let ty = ty.trim();
        let first: String = ty.chars().take_while(|&c| is_id(c)).collect();
        if ty.is_empty()
            || KEYWORDS.contains(&first.as_str())
            || !ty.chars().next().is_some_and(|c| c.is_alphabetic() || c == '_')
            || !ty.chars().all(|c| is_id(c) || c == '*' || c.is_whitespace())
            || ty.ends_with(|c: char| is_id(c)) && !ty.contains(char::is_whitespace) && ty == first && first.is_empty()
        {
            continue;
        }
        // `T name;`: the type part must be at least one word
        return Some((ty.to_string(), s, semi + 1));
    }
    None
}

fn negate(cond: &str) -> String {
    let c = cond.trim();
    if !c.contains("&&") && !c.contains("||") && !c.contains('?') {
        let eqs = c.matches("==").count();
        let nes = c.matches("!=").count();
        if eqs + nes == 1 {
            if let Some(l) = c.strip_suffix("== 0").or_else(|| c.strip_suffix("==0")) {
                if eqs == 1 {
                    return format!("{} != 0", l.trim_end());
                }
            }
            if let Some(l) = c.strip_suffix("!= 0").or_else(|| c.strip_suffix("!=0")) {
                if nes == 1 {
                    return format!("{} == 0", l.trim_end());
                }
            }
        }
    }
    format!("!({})", c)
}

fn declare(ty: &str, name: &str, value: &str) -> String {
    if ty.ends_with('*') {
        format!("{}{} = {};", ty, name, value)
    } else {
        format!("{} {} = {};", ty, name, value)
    }
}

struct Site {
    start: usize,
    end: usize,
    var: String,
    cond: String,
    first: String,
    second: String,
    tail: (usize, usize),
    both_orders: bool,
}

fn build(source: &[char], s: &Site, ty: &str, swap: bool) -> Vec<char> {
    let ind: String = line_indent(source, s.start).iter().collect();
    let inner = format!("{}    ", ind);
    let tail = text(&source[s.tail.0..s.tail.1]);
    let (cond, a, b) = if swap { (negate(&s.cond), &s.second, &s.first) } else { (s.cond.clone(), &s.first, &s.second) };
    cs(&format!(
        "if ({}) {{\n{}{}\n{}{}\n{}}} else {{\n{}{}\n{}{}\n{}}}",
        cond,
        inner,
        declare(ty, &s.var, a),
        inner,
        tail,
        ind,
        inner,
        declare(ty, &s.var, b),
        inner,
        tail,
        ind
    ))
}

/// The goto form: `if (c) goto LA; p = a; LB: rest; if (0) { LA: p = b; goto LB; }` closing its block.
fn goto_form(clean: &[char], source: &[char], list: &[(usize, usize)]) -> Option<Site> {
    if list.len() < 5 {
        return None;
    }
    let n = list.len();
    // the out-of-line arm is the block's last unit
    let (za, zb) = list[n - 1];
    let (c0, c1, after) = if_head(clean, za)?;
    if text(&clean[c0..c1]).trim() != "0" {
        return None;
    }
    let (_, inner) = braced(clean, after, zb)?;
    if inner.len() != 3 || !is_label(clean, inner[0].0, inner[0].1) {
        return None;
    }
    let la = word_at(clean, inner[0].0);
    let (var, b0, b1) = assignment(clean, inner[1].0, inner[1].1)?;
    let lb = goto_at(clean, inner[2].0, inner[2].1)?;
    // find `if (c) goto LA; p = a; LB:` earlier in the block
    for k in 0..n.saturating_sub(4) {
        let (ia, ib) = list[k];
        let Some((d0, d1, after)) = if_head(clean, ia) else { continue };
        if goto_at(clean, after, ib).as_deref() != Some(la.as_str()) {
            continue;
        }
        let Some((v2, a0, a1)) = assignment(clean, list[k + 1].0, list[k + 1].1) else { continue };
        if v2 != var {
            continue;
        }
        let (la2, lb2) = list[k + 2];
        if !is_label(clean, la2, lb2) || word_at(clean, la2) != lb {
            continue;
        }
        let ts = list[k + 3].0;
        let te = list[n - 2].1;
        if k + 3 > n - 2 || has_label(clean, ts, te) || !word_hits(clean, ts, te, "goto").is_empty() {
            continue;
        }
        return Some(Site {
            start: ia,
            end: zb,
            var,
            cond: text(&source[d0..d1]),
            // the goto is taken when `c` holds: that is the out-of-line value
            first: text(&source[b0..b1]).trim().to_string(),
            second: text(&source[a0..a1]).trim().to_string(),
            tail: (ts, te),
            both_orders: true,
        });
    }
    None
}

/// The plain form: `if (c) { p = a; } else { p = b; } rest;` closing its block.
fn plain_form(clean: &[char], source: &[char], list: &[(usize, usize)], k: usize) -> Option<Site> {
    let n = list.len();
    if k + 1 >= n {
        return None;
    }
    let (ia, ib) = list[k];
    let (d0, d1, after) = if_head(clean, ia)?;
    let o = skip_ws(clean, after);
    if clean.get(o) != Some(&'{') {
        return None;
    }
    let c = matching(clean, o)?;
    let first = units(clean, o + 1, c)?;
    let e = skip_ws(clean, c + 1);
    if !keyword_at(clean, e, "else") {
        return None;
    }
    let (_, second) = braced(clean, e + 4, ib)?;
    if first.len() != 1 || second.len() != 1 {
        return None;
    }
    let (var, a0, a1) = assignment(clean, first[0].0, first[0].1)?;
    let (v2, b0, b1) = assignment(clean, second[0].0, second[0].1)?;
    if v2 != var {
        return None;
    }
    let ts = list[k + 1].0;
    let te = list[n - 1].1;
    if has_label(clean, ts, te) || !word_hits(clean, ts, te, "goto").is_empty() {
        return None;
    }
    Some(Site {
        start: ia,
        end: te,
        var,
        cond: text(&source[d0..d1]),
        first: text(&source[a0..a1]).trim().to_string(),
        second: text(&source[b0..b1]).trim().to_string(),
        tail: (ts, te),
        both_orders: false,
    })
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let open = part.opening;
    let Some(close) = matching(clean, open) else { return vec![] };
    let mut out = vec![];
    let mut sites = vec![];
    for o in open + 1..close {
        if clean[o] != '{' {
            continue;
        }
        let Some(c) = matching(clean, o) else { continue };
        let Some(list) = units(clean, o + 1, c) else { continue };
        if let Some(s) = goto_form(clean, source, &list) {
            sites.push(s);
        }
        for k in 0..list.len() {
            if let Some(s) = plain_form(clean, source, &list, k) {
                sites.push(s);
            }
        }
    }
    for s in sites {
        let Some((ty, da, db)) = declared_type(clean, open + 1, close, &s.var) else { continue };
        // the variable is named nowhere else in the function
        if word_hits(clean, open + 1, close, &s.var).iter().any(|&h| !(da <= h && h < db) && !(s.start <= h && h < s.end)) {
            continue;
        }
        let orders: &[bool] = if s.both_orders { &[true, false] } else { &[false] };
        for &swap in orders {
            let edits: Vec<Edit> = vec![(s.start, s.end, build(source, &s, &ty, swap))];
            let child = edit(source, &edits);
            if child != source {
                out.push((cs(FAMILY), child));
                if out.len() >= LIMIT {
                    return out;
                }
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "value_arm_tail_copies.variants" => {
            let v = variants(&super::fmt::text(a[0]), &super::fmt::text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn the_goto_form_becomes_two_scoped_copies() {
        let src = "extern s32 lk;\nextern s32 A[];\nextern s32 B[];\nvoid f(void) {\n    s32 *p;\n    if (k) {\n        if (lk == 0) goto out_1;\n        p = A;\n        back_1:\n        q = (u8 *)(r + (s32)p);\n        *q = 1;\n        if (0) {\n        out_1:\n            p = B;\n            goto back_1;\n        }\n    }\n}\n";
        let out = texts(src);
        assert_eq!(out.len(), 2);
        assert_eq!(
            out[0],
            "extern s32 lk;\nextern s32 A[];\nextern s32 B[];\nvoid f(void) {\n    s32 *p;\n    if (k) {\n        if (lk != 0) {\n            s32 *p = A;\n            q = (u8 *)(r + (s32)p);\n        *q = 1;\n        } else {\n            s32 *p = B;\n            q = (u8 *)(r + (s32)p);\n        *q = 1;\n        }\n    }\n}\n"
        );
        assert!(out[1].contains("if (lk == 0) {\n            s32 *p = B;"));
    }

    #[test]
    fn the_plain_form_too() {
        let out = texts("void f(void) {\n    s32 v;\n    if (k) {\n        if (c) {\n            v = 1;\n        } else {\n            v = 2;\n        }\n        g(v);\n    }\n}\n");
        assert_eq!(out.len(), 1);
        assert_eq!(
            out[0],
            "void f(void) {\n    s32 v;\n    if (k) {\n        if (c) {\n            s32 v = 1;\n            g(v);\n        } else {\n            s32 v = 2;\n            g(v);\n        }\n    }\n}\n"
        );
    }

    #[test]
    fn other_shapes_stay() {
        // the variable is read after the block
        assert!(texts("void f(void) {\n    s32 v;\n    if (k) {\n        if (c) {\n            v = 1;\n        } else {\n            v = 2;\n        }\n        g(v);\n    }\n    h(v);\n}\n").is_empty());
        // a label in the rest
        assert!(texts("void f(void) {\n    s32 v;\n    if (k) {\n        if (c) {\n            v = 1;\n        } else {\n            v = 2;\n        }\n        L: g(v);\n    }\n}\n").is_empty());
        // nothing follows
        assert!(texts("void f(void) {\n    s32 v;\n    if (k) {\n        if (c) {\n            v = 1;\n        } else {\n            v = 2;\n        }\n    }\n}\n").is_empty());
        // not declared in the function
        assert!(texts("void f(void) {\n    if (k) {\n        if (c) {\n            v = 1;\n        } else {\n            v = 2;\n        }\n        g(v);\n    }\n}\n").is_empty());
    }
}
