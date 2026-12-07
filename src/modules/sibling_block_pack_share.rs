//! Rust-only repair: a halfword-packing pair `(hi << K) | (lo & M)` whose `lo` local every sibling block declares on
//! its own, with `lo` declared once at the top of the function, and the shift done in place on `hi` (`hi <<= K;`).
//!
//! KMC GCC 2.7.2 (`-O2 -g`): in `su = (s32)u; sv = (s32)v; w1 = (su << 16) | (sv & 0xFFFF);` with `sv` declared
//! in the loop block, `sv` is set once, dies at the `and`, and lives in one block, so local-alloc ties it to the
//! `and`'s result (one register for the `mfc1` and the `andi`). The target used two (`mfc1 $a1; andi $v0,$a1`). One
//! `s32 sv;` shared by the two loops that pack texture coordinates makes it a global pseudo, which is never tied; but
//! a pseudo set twice is no longer "birthing" in sched1's `adjust_priority`, so `sv`'s conversion lost its raised
//! priority and the `v` chain moved ahead of `u` (20 -> 1530). Doing the shift in place (`su <<= 16;`) sets `su`
//! twice as well, both conversions lose the raise together and the order comes back: 20 -> 0 on a 303-instruction N64
//! display-list builder. Either edit alone is worse (1530, 810), so a greedy chain never finds the pair: this family
//! proposes both together, and the hoist alone.
//!
//! The rewrite is the same program: `lo` is written before it is read in every block that declared it (it is
//! declared without an initializer and assigned before the packing), and `hi` is a word integer of the same block
//! read once after the shift.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re, Edit};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "sibling_block_pack_share",
    families: &["sibling_block_pack_share"],
    needs: &["source", "name"],
    order: 97,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "sibling_block_pack_share";
const LIMIT: usize = 6;

/// Word-sized integer types: a shift in place stores exactly what `(x << K)` computes.
const WORD_TYPES: &[&str] = &["s32", "u32", "int", "unsigned", "unsigned int", "signed int", "long", "unsigned long"];

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Offsets in `t[lo..hi]` of the whole word `w` (members `a.w`, `a->w` excluded).
fn words(t: &[char], lo: usize, hi: usize, w: &[char]) -> Vec<usize> {
    let mut out = vec![];
    let mut i = lo;
    while i + w.len() <= hi {
        if t[i..i + w.len()] == w[..] && (i == 0 || !is_word(t[i - 1])) && t.get(i + w.len()).is_none_or(|c| !is_word(*c)) {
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

/// The `}` closing the block opened at `open`.
fn block_end(t: &[char], open: usize, hi: usize) -> Option<usize> {
    let mut depth = 0i64;
    for (k, &c) in t.iter().enumerate().take(hi).skip(open) {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(k);
                }
            }
            _ => {}
        }
    }
    None
}

/// The `{` of the innermost block holding `at`.
fn block_open(t: &[char], lo: usize, at: usize) -> Option<usize> {
    let mut depth = 0i64;
    let mut i = at;
    while i > lo {
        i -= 1;
        match t[i] {
            '}' => depth += 1,
            '{' if depth == 0 => return Some(i),
            '{' => depth -= 1,
            _ => {}
        }
    }
    None
}

/// One block-level declaration statement `T a, b;`.
struct Decl {
    ty: String,
    names: Vec<Text>,
    start: usize,
    end: usize,
    open: usize,
    close: usize,
}

fn trimmed(t: &[char]) -> Text {
    let s: String = t.iter().collect();
    cs(s.trim())
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let t = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end.saturating_sub(1));
    let decl = re(r"(?<=[;{}])[ \t]*((?:unsigned|signed)?\s*[A-Za-z_]\w*)[ \t]+([A-Za-z_]\w*(?:[ \t]*,[ \t]*[A-Za-z_]\w*)*)[ \t]*;");
    let mut decls: Vec<Decl> = vec![];
    for m in finditer(&decl, t, lo, hi) {
        let ty: String = group(t, &m, 1).iter().collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ");
        if !WORD_TYPES.contains(&ty.as_str()) {
            continue;
        }
        let (start, end) = (m[2].unwrap(), m[1].unwrap());
        let Some(open) = block_open(t, part.opening, start) else { continue };
        if open == part.opening {
            continue; // the top level: nothing to share
        }
        let Some(close) = block_end(t, open, part.end) else { continue };
        let names = group(t, &m, 2).split(|&c| c == ',').map(trimmed).collect();
        decls.push(Decl { ty, names, start, end, open, close });
    }
    // a name the function already has outside these blocks (a parameter, a top-level local, another use) is one
    // pseudo already, or another variable: leave it
    let sig = (0..part.opening).rev().find(|&i| matches!(t[i], ';' | '}')).map_or(0, |p| p + 1);
    let outside = |x: &[char], blocks: &[&Decl]| {
        words(t, sig, part.end, x).into_iter().filter(|&p| !blocks.iter().any(|b| p > b.open && p < b.close)).count()
    };
    let mut out: Vec<(Text, Text)> = vec![];
    let mut seen: Vec<Text> = vec![];
    for d in &decls {
        for lo_name in &d.names {
            if out.len() >= LIMIT || seen.contains(lo_name) {
                continue;
            }
            seen.push(lo_name.clone());
            let blocks: Vec<&Decl> = decls.iter().filter(|e| e.ty == d.ty && e.names.contains(lo_name)).collect();
            if blocks.len() < 2 || outside(lo_name, &blocks) > 0 {
                continue;
            }
            // every block: `hi` of the same declaration, `lo` assigned before `(hi << K) | (lo & M)`
            let mut hoist: Vec<Edit> = vec![];
            let mut shift: Vec<Edit> = vec![];
            let mut ok = true;
            for b in &blocks {
                let Some((h, k, at, stmt)) = packing(t, b, lo_name) else {
                    ok = false;
                    break;
                };
                // the declaration loses `lo` (or goes, when `lo` was all it named)
                let rest: Vec<String> = b.names.iter().filter(|n| *n != lo_name).map(|n| n.iter().collect()).collect();
                let new = if rest.is_empty() { String::new() } else { format!(" {} {};", b.ty, rest.join(", ")) };
                let mut s = b.start;
                if rest.is_empty() {
                    while s > 0 && (t[s - 1] == ' ' || t[s - 1] == '\t') {
                        s -= 1;
                    }
                }
                let lead: String = t[b.start..b.end].iter().take_while(|c| **c == ' ' || **c == '\t').collect();
                let new = if rest.is_empty() { new } else { format!("{lead}{}", new.trim_start()) };
                hoist.push((s, b.end, cs(&new)));
                let hs: String = h.iter().collect();
                shift.push((stmt, stmt, cs(&format!("{hs} <<= {k}; "))));
                shift.push((at.0, at.1, h.clone()));
            }
            if !ok {
                continue;
            }
            let ty = &d.ty;
            let ls: String = lo_name.iter().collect();
            let line = part.opening + 1;
            let indent = if t.get(line) == Some(&'\n') { "\n    " } else { " " };
            let top: Edit = (line, line, cs(&format!("{indent}{ty} {ls};")));
            let mut a = hoist.clone();
            a.push(top.clone());
            let mut both = a.clone();
            both.extend(shift);
            let child = edit(source, &both);
            if child != source {
                out.push((cs(FAMILY), child));
            }
            let child = edit(source, &a);
            if child != source {
                out.push((cs(FAMILY), child));
            }
        }
    }
    out
}

/// In block `b`: `(hi << K) | (lo & M)` with `hi` another name of `b`'s declaration, both assigned in the block
/// before it, `hi` read nowhere else in the block. Returns `hi`, `K`, the span of `(hi << K)` and the start of the
/// statement holding it.
fn packing(t: &[char], b: &Decl, lo_name: &[char]) -> Option<(Text, String, (usize, usize), usize)> {
    let pack = re(r"\(\s*([A-Za-z_]\w*)\s*<<\s*(\d+)\s*\)\s*\|\s*\(\s*([A-Za-z_]\w*)\s*&\s*(?:0[xX][0-9A-Fa-f]+|\d+)[uU]?\s*\)");
    for m in finditer(&pack, t, b.end, b.close) {
        let h = group(t, &m, 1).to_vec();
        if group(t, &m, 3) != lo_name || !b.names.contains(&h) || h == lo_name {
            continue;
        }
        let k: String = group(t, &m, 2).iter().collect();
        let at = (m[0].unwrap(), m[1].unwrap());
        // the `(hi << K)` part: from `(` to the `)` before `|`
        let bar = (at.0..at.1).find(|&i| t[i] == '|')?;
        let shift_end = (at.0..bar).rev().find(|&i| t[i] == ')')? + 1;
        let stmt = {
            let mut s = (b.end..at.0).rev().find(|&i| matches!(t[i], ';' | '{' | '}')).map_or(b.end, |p| p + 1);
            while s < at.0 && t[s].is_whitespace() {
                s += 1;
            }
            s
        };
        // both assigned (plainly) before the statement, `hi` only there and here
        let assigned = |x: &[char]| words(t, b.end, stmt, x).iter().any(|&p| {
            let mut e = p + x.len();
            while e < t.len() && t[e] == ' ' {
                e += 1;
            }
            t.get(e) == Some(&'=') && t.get(e + 1) != Some(&'=')
        });
        if !assigned(&h) || !assigned(lo_name) {
            continue;
        }
        if words(t, b.end, b.close, &h).len() != 2 || words(t, b.end, b.close, lo_name).len() != 2 {
            continue;
        }
        return Some((h, k, (at.0, shift_end), stmt));
    }
    None
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "sibling_block_pack_share.variants" => {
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

    // the display-list builder's two texture-coordinate packing loops (20 -> 0 with both edits)
    const BODY: &str = "    for (i = 0; i < n; i++) {\n        f32 u, v; s32 su, sv;\n        u = uv[i * 2] * 32.0f;\n        v = uv[i * 2 + 1] * 32.0f;\n        su = (s32)u; sv = (s32)v;\n        p[i].w1 = (su << 16) | (sv & 0xFFFF);\n    }\n";

    fn two() -> String {
        format!("void f(Pkt *p, f32 *uv, s32 n) {{\n    s32 i;\n{BODY}{BODY}}}\n")
    }

    #[test]
    fn the_low_half_is_shared_and_the_shift_done_in_place() {
        let out = run(&two());
        assert_eq!(out.len(), 2, "{out:?}");
        let both = &out[0];
        assert!(both.starts_with("void f(Pkt *p, f32 *uv, s32 n) {\n    s32 sv;\n    s32 i;\n"), "{both}");
        assert_eq!(both.matches("f32 u, v; s32 su;\n").count(), 2, "{both}");
        assert_eq!(both.matches("su <<= 16; p[i].w1 = su | (sv & 0xFFFF);").count(), 2, "{both}");
        let hoist = &out[1];
        assert_eq!(hoist.matches("p[i].w1 = (su << 16) | (sv & 0xFFFF);").count(), 2, "{hoist}");
        assert!(!hoist.contains("<<="), "{hoist}");
    }

    #[test]
    fn one_block_is_left() {
        let src = format!("void f(Pkt *p, f32 *uv, s32 n) {{\n    s32 i;\n{BODY}}}\n");
        assert!(run(&src).is_empty());
    }

    #[test]
    fn a_high_half_read_again_is_left() {
        let src = two().replace("(sv & 0xFFFF);\n", "(sv & 0xFFFF);\n        g(su);\n");
        assert!(run(&src).is_empty());
    }

    #[test]
    fn a_narrow_local_is_left() {
        let src = two().replace("s32 su, sv;", "s16 su, sv;");
        assert!(run(&src).is_empty());
    }

    #[test]
    fn a_name_already_at_the_top_is_left() {
        let src = two().replace("    s32 i;\n", "    s32 i, sv;\n");
        assert!(run(&src).is_empty());
    }
}
