//! Rust-only repair: a result copied into a second local, `T = f(..); V = T;`, folded into `V = f(..);` with the
//! later reads of `T` moved to `V`.
//!
//! m2c names every value it sees a new `temp_*`: a call's result goes to `temp_v0`, is copied into the variable the
//! function returns (`var_s1 = temp_v0;`), and the next lines test and pass `temp_v0`. IDO 7.1 allocates the two
//! locals separately and the target's one result variable gets a `move $s0, $v0` too many (105 -> 0 on an N64
//! function with two such switch arms: `var_s1 = f(..); if (var_s1 != 0) { g(var_s1, ..); }`).
//!
//! Same program when `T` and `V` are locals of one type declared on their own lines, the copy follows the assignment
//! at once, `T` is not read in its own right-hand side, and every read of `T` that follows (down to its next
//! assignment, the end of the block, or a write to `V`) is rewritten, with no read of `T` after that point before an
//! assignment. Offered one site at a time and every site at once; `T`'s declaration goes when nothing mentions it.
//! Families:
//! * `copied_result_fold`.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::Edit;
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "copied_result_fold",
    families: &["copied_result_fold"],
    needs: &["source", "name"],
    order: 94,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "copied_result_fold";
const SITES: usize = 8;

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Whole-word occurrences of `w` in `t[lo..hi]`, members (`a.w`, `a->w`) left out.
fn words(t: &[char], lo: usize, hi: usize, w: &[char]) -> Vec<usize> {
    let mut out = vec![];
    let mut i = lo;
    while i + w.len() <= hi {
        if t[i..i + w.len()] == w[..] && (i == 0 || !is_word(t[i - 1])) && t.get(i + w.len()).is_none_or(|c| !is_word(*c)) {
            let mut b = i;
            while b > 0 && t[b - 1] == ' ' {
                b -= 1;
            }
            if !(b > 0 && (t[b - 1] == '.' || (b > 1 && t[b - 1] == '>' && t[b - 2] == '-'))) {
                out.push(i);
            }
            i += w.len();
        } else {
            i += 1;
        }
    }
    out
}

/// Is the word at `t[at..at + len]` written to (assigned, compound-assigned, stepped) or has its address taken?
fn written(t: &[char], at: usize, len: usize) -> bool {
    let mut b = at;
    while b > 0 && t[b - 1] == ' ' {
        b -= 1;
    }
    if b > 0 && t[b - 1] == '&' && !(b > 1 && t[b - 2] == '&') {
        return true;
    }
    if b > 1 && ((t[b - 1] == '+' && t[b - 2] == '+') || (t[b - 1] == '-' && t[b - 2] == '-')) {
        return true;
    }
    let mut e = at + len;
    while e < t.len() && t[e] == ' ' {
        e += 1;
    }
    let rest: String = t[e..(e + 3).min(t.len())].iter().collect();
    if rest.starts_with("++") || rest.starts_with("--") {
        return true;
    }
    if rest.starts_with("==") {
        return false;
    }
    rest.starts_with('=')
        || (rest.len() >= 2 && rest.ends_with('=') == false && rest.as_bytes()[1] == b'=' && "+-*/%&|^".contains(&rest[..1]))
        || rest.starts_with("<<=")
        || rest.starts_with(">>=")
}

struct Body {
    /// `(start, end)` of each line, `end` before the newline.
    lines: Vec<(usize, usize)>,
    /// Brace depth at the start of each line.
    depth: Vec<i64>,
}

fn body_lines(t: &[char], lo: usize, hi: usize) -> Body {
    let mut lines = vec![];
    let mut depth = vec![];
    let mut d = 0i64;
    let mut s = lo;
    for i in lo..=hi {
        if i == hi || t[i] == '\n' {
            lines.push((s, i));
            depth.push(d);
            for &c in &t[s..i] {
                d += (c == '{') as i64 - (c == '}') as i64;
            }
            s = i + 1;
        }
    }
    Body { lines, depth }
}

fn trimmed(t: &[char], (a, b): (usize, usize)) -> (usize, usize) {
    let (mut a, mut b) = (a, b);
    while a < b && t[a].is_whitespace() {
        a += 1;
    }
    while b > a && t[b - 1].is_whitespace() {
        b -= 1;
    }
    (a, b)
}

/// A line `NAME = REST;`: the name's span and the right-hand side's span.
fn plain_assign(t: &[char], line: (usize, usize)) -> Option<((usize, usize), (usize, usize))> {
    let (a, b) = trimmed(t, line);
    if b <= a || t[b - 1] != ';' || !(t[a].is_ascii_alphabetic() || t[a] == '_') {
        return None;
    }
    let mut e = a;
    while e < b && is_word(t[e]) {
        e += 1;
    }
    let mut k = e;
    while k < b && t[k] == ' ' {
        k += 1;
    }
    if k >= b || t[k] != '=' || t.get(k + 1) == Some(&'=') {
        return None;
    }
    let rhs = trimmed(t, (k + 1, b - 1));
    if rhs.0 >= rhs.1 || t[rhs.0..rhs.1].iter().any(|c| matches!(c, ';' | '{' | '}')) {
        return None;
    }
    Some(((a, e), rhs))
}

/// A top-level declaration line `TYPE [*]NAME;`: (type without spaces, name).
fn declaration(t: &[char], line: (usize, usize)) -> Option<(String, String)> {
    let (a, b) = trimmed(t, line);
    if b <= a + 3 || t[b - 1] != ';' {
        return None;
    }
    let text: String = t[a..b - 1].iter().collect();
    if text.contains(['=', '(', ')', ',', '[', '{', '}']) {
        return None;
    }
    let name: String = text.chars().rev().take_while(|&c| is_word(c)).collect::<Vec<_>>().into_iter().rev().collect();
    let ty = text[..text.len() - name.len()].trim().to_string();
    if name.is_empty() || ty.is_empty() || matches!(ty.split_whitespace().next(), Some("return" | "goto" | "case" | "else" | "do")) {
        return None;
    }
    Some((ty.replace(' ', ""), name))
}

/// Fold the `site`th copy (in source order) of `source`; `None` when there is no such site.
fn fold(source: &[char], name: &[char], site: usize) -> Option<Text> {
    let part = view(source, name)?;
    let t = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end.saturating_sub(1));
    let body = body_lines(t, lo, hi);
    let decls: Vec<(usize, String, String)> = (0..body.lines.len())
        .filter(|&i| body.depth[i] == 0)
        .filter_map(|i| declaration(t, body.lines[i]).map(|(ty, n)| (i, ty, n)))
        .collect();
    let find = |n: &str| decls.iter().find(|d| d.2 == n);
    let mut seen = 0;
    for i in 0..body.lines.len().saturating_sub(1) {
        let (Some((tn, rhs)), Some((vn, copy))) = (plain_assign(t, body.lines[i]), plain_assign(t, body.lines[i + 1])) else {
            continue;
        };
        let (tw, vw, cw): (Text, Text, Text) =
            (t[tn.0..tn.1].to_vec(), t[vn.0..vn.1].to_vec(), t[copy.0..copy.1].to_vec());
        if cw != tw || tw == vw {
            continue;
        }
        let (Some(td), Some(vd)) = (find(&tw.iter().collect::<String>()), find(&vw.iter().collect::<String>())) else {
            continue;
        };
        if td.1 != vd.1 || !words(t, rhs.0, rhs.1, &tw).is_empty() {
            continue;
        }
        // The region the copy's name is replaced in.
        let d0 = body.depth[i];
        let mut reads: Vec<(usize, usize)> = vec![];
        let mut stop = body.lines.len();
        for j in i + 2..body.lines.len() {
            if body.depth[j] < d0 {
                stop = j;
                break;
            }
            let (s, e) = body.lines[j];
            if let Some((n, _)) = plain_assign(t, body.lines[j]) {
                if t[n.0..n.1] == tw[..] {
                    stop = j;
                    break;
                }
            }
            if words(t, s, e, &vw).iter().any(|&w| written(t, w, vw.len())) {
                stop = j;
                break;
            }
            for w in words(t, s, e, &tw) {
                if written(t, w, tw.len()) {
                    return None;
                }
                reads.push((w, w + tw.len()));
            }
        }
        // After the region the next mention of the copy must be an assignment.
        let after = if stop < body.lines.len() { body.lines[stop].0 } else { hi };
        let later = words(t, after, hi, &tw);
        if let Some(&w) = later.first() {
            let line = body.lines.iter().position(|&(s, e)| s <= w && w <= e).unwrap_or(0);
            let ok = plain_assign(t, body.lines[line]).is_some_and(|(n, _)| n.0 == w);
            if !ok {
                continue;
            }
        }
        // a read above the copy, in code that runs again, takes the copy's value the next time round
        let again = super::pure_value_chain_inline::repeated(t, lo, hi);
        let carried = words(t, lo, tn.0, &tw).iter().any(|&w| {
            let line = body.lines.iter().position(|&(s, e)| s <= w && w <= e).unwrap_or(0);
            !plain_assign(t, body.lines[line]).is_some_and(|(n, _)| n.0 == w)
                && declaration(t, body.lines[line]).is_none()
                && again.iter().any(|&(a, b)| a < w && tn.0 < b)
        });
        if carried {
            continue;
        }
        seen += 1;
        if seen - 1 != site {
            continue;
        }
        let mut edits: Vec<Edit> = vec![(tn.0, tn.1, vw.clone())];
        // The copy's line goes, with its newline.
        let (cs_, ce) = body.lines[i + 1];
        edits.push((cs_, (ce + 1).min(source.len()), vec![]));
        for (a, b) in reads {
            edits.push((a, b, vw.clone()));
        }
        // The declaration goes when nothing else mentions the copy.
        let mentions = words(t, lo, hi, &tw).len();
        let handled = edits.iter().filter(|e| e.1 - e.0 == tw.len() && source[e.0..e.1] == tw[..]).count();
        if mentions == handled + 2 + 0 {
            let (ds, de) = body.lines[td.0];
            edits.push((ds, (de + 1).min(source.len()), vec![]));
        }
        return Some(edit(source, &edits));
    }
    None
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let mut out: Vec<(Text, Text)> = vec![];
    for site in 0..SITES {
        match fold(source, name, site) {
            Some(c) if c != source && !out.iter().any(|(_, o)| *o == c) => out.push((cs(FAMILY), c)),
            Some(_) => {}
            None => break,
        }
    }
    // Every site at once.
    let mut all = source.to_vec();
    for _ in 0..SITES {
        match fold(&all, name, 0) {
            Some(c) if c != all => all = c,
            _ => break,
        }
    }
    if all != source && !out.iter().any(|(_, o)| *o == all) {
        out.push((cs(FAMILY), all));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "copied_result_fold.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "s32 f(s32 a) {\n    s32 temp_v0;\n    s32 var_s1;\n\n    var_s1 = 0;\n    switch (a) {\n    case 1:\n        temp_v0 = g(a + 1);\n        var_s1 = temp_v0;\n        if (temp_v0 != 0) {\n            h(temp_v0, 1);\n        }\n        break;\n    case 2:\n        temp_v0 = g(a + 2);\n        var_s1 = temp_v0;\n        if (temp_v0 != 0) {\n            h(var_s1, 2);\n        }\n        break;\n    }\n    return var_s1;\n}\n";

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn one_site_and_every_site() {
        let out = run(SRC);
        let all = out.last().unwrap();
        assert!(all.contains("var_s1 = g(a + 1);\n        if (var_s1 != 0) {\n            h(var_s1, 1);"));
        assert!(all.contains("var_s1 = g(a + 2);\n        if (var_s1 != 0) {"));
        assert!(!all.contains("temp_v0"), "{all}");
        let first = &out[0];
        assert!(first.contains("var_s1 = g(a + 1);") && first.contains("temp_v0 = g(a + 2);") && first.contains("s32 temp_v0;"));
    }

    #[test]
    fn a_read_of_the_copy_after_the_block_keeps_it() {
        let src = "s32 f(s32 a) {\n    s32 t;\n    s32 v;\n\n    if (a != 0) {\n        t = g(a);\n        v = t;\n        h(v);\n    }\n    return t;\n}\n";
        assert!(run(src).is_empty());
    }

    #[test]
    fn a_write_to_the_variable_ends_the_region() {
        let src = "s32 f(s32 a) {\n    s32 t;\n    s32 v;\n\n    t = g(a);\n    v = t;\n    v = v + 1;\n    return t;\n}\n";
        assert!(run(src).is_empty());
    }

    #[test]
    fn different_types_are_left_alone() {
        let src = "s32 f(s32 a) {\n    s32 t;\n    u8 v;\n\n    t = g(a);\n    v = t;\n    h(t);\n    return v;\n}\n";
        assert!(run(src).is_empty());
    }
    #[test]
    fn a_read_at_the_head_of_a_goto_loop_keeps_the_copy() {
        let src = "void f(s32 a) {\n    s32 t;\n    s32 v;\n\n    t = 3;\nloop:\n    g(t);\n    t = h(a);\n    v = t;\n    if (v > 0) {\n        goto loop;\n    }\n}\n";
        assert!(run(src).is_empty());
    }

}
