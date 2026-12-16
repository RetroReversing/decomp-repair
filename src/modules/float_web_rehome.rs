//! Rust-only repair: one assignment web of a float local moved into another float local of the same type that is dead
//! there, alone and together with the later float locals that can then share that variable.
//!
//! ```text
//! f32 t;  f32 v;  f32 w;                           f32 t;  f32 v;
//! t = (f32) count1;                                t = (f32) count1;
//! v = 288.0f; if (t <= 64.0f) { v = 64.0f; } ...   v = 288.0f; if (t <= 64.0f) { v = 64.0f; } ...
//! draw(v / 288.0f);                                draw(v / 288.0f);
//! v = (f32) count2;                          ->    t = (f32) count2;
//! if (v < 2.0f) { v = 2.0f; } ...                  if (t < 2.0f) { t = 2.0f; } ...
//! draw(v / 288.0f);                                draw(t / 288.0f);
//! w = (f32) big;                                   t = (f32) big;
//! if (w < 2.0f) { w = 2.0f; } ...                  if (t < 2.0f) { t = 2.0f; } ...
//! draw(w / 288.0f);                                draw(t / 288.0f);
//! ```
//!
//! Why (IDO 5.3 `-O3 -mips2 -G 0`, a 227-instruction N64 status-bar routine that draws three clamped meters; 50 -> 0):
//! the target keeps every converted value in `$f2` and the clamp's constant in `$f0`, the registers the first block
//! gave its converted value; m2c named the second value after the first block's *result* (`v`, `$f0`) and the third
//! after a fresh local, and ours swapped `$f0`/`$f2` in the second and third meters. The game wrote all three converted
//! values in one variable. Moving the second web alone scores 135, merging the third local alone (what
//! `float_local_merge` offers) 50: only the two together give 0, so the combination is one child. Read from the
//! compiled output on one function (IDO's allocator is not public): a hypothesis that uopt colours one user variable's
//! webs alike.
//!
//! A web is the run of a local from a plain assignment at the function's top level (not reading the local) to the next
//! such assignment. It moves into a local that is not mentioned over it and whose next mention after it, if any, is
//! again a top-level plain assignment, so neither value is live across the other. Functions with `goto` are skipped.

use super::integer_repair_support::{edit, view};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "float_web_rehome",
    families: &["float_web_rehome"],
    needs: &["source", "name"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "float_web_rehome";
const LIMIT: usize = 24;
const TYPES: [&str; 4] = ["f32", "f64", "float", "double"];

fn ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

struct Local {
    name: Vec<char>,
    ty: String,
    /// The whole declaration line (with its newline) when it declares this local alone.
    line: Option<(usize, usize)>,
    mentions: Vec<usize>,
}

/// Float locals declared at the top of the body (depth 0), with their mentions after the last declaration.
fn locals(clean: &[char], lo: usize, hi: usize, depth: &[usize]) -> Vec<Local> {
    let mut found: Vec<Local> = vec![];
    let mut decl_end = lo;
    let mut i = lo;
    while i < hi {
        let line_end = clean[i..hi].iter().position(|&c| c == '\n').map(|p| i + p + 1).unwrap_or(hi);
        let line: String = clean[i..line_end].iter().collect();
        let t = line.trim();
        if depth[i - lo] == 0 {
            if let Some((ty, rest)) = t.split_once(|c: char| c == ' ' || c == '\t') {
                if TYPES.contains(&ty) && rest.ends_with(';') {
                    let names: Vec<&str> = rest[..rest.len() - 1].split(',').map(str::trim).collect();
                    if names.iter().all(|n| !n.is_empty() && n.chars().all(ident) && !n.starts_with(|c: char| c.is_ascii_digit())) {
                        for n in &names {
                            found.retain(|l| l.name != cs(n));
                            found.push(Local {
                                name: cs(n),
                                ty: ty.to_string(),
                                line: if names.len() == 1 { Some((i, line_end)) } else { None },
                                mentions: vec![],
                            });
                        }
                        decl_end = line_end;
                    }
                }
            }
        }
        i = line_end;
    }
    for l in found.iter_mut() {
        l.mentions = mentions(clean, &l.name, decl_end, hi);
    }
    found
}

fn mentions(clean: &[char], name: &[char], lo: usize, hi: usize) -> Vec<usize> {
    let n = name.len();
    let mut out = vec![];
    if n == 0 || hi < n {
        return out;
    }
    let mut i = lo;
    while i + n <= hi {
        if &clean[i..i + n] == name
            && (i == 0 || !(ident(clean[i - 1]) || clean[i - 1] == '.' || (clean[i - 1] == '>' && i >= 2 && clean[i - 2] == '-')))
            && (i + n >= clean.len() || !ident(clean[i + n]))
        {
            out.push(i);
            i += n;
        } else {
            i += 1;
        }
    }
    out
}

fn prev_char(clean: &[char], at: usize, lo: usize) -> Option<char> {
    clean[lo..at].iter().rev().find(|c| !c.is_whitespace()).copied()
}

fn address_taken(clean: &[char], lo: usize, l: &Local) -> bool {
    l.mentions.iter().any(|&m| {
        let mut j = m;
        while j > lo && clean[j - 1].is_whitespace() {
            j -= 1;
        }
        // `&x`, but not the logical and of `a && x`
        j > lo && clean[j - 1] == '&' && !(j >= 2 && clean[j - 2] == '&')
    })
}

/// `name = rhs;` at `at`, as a whole statement at the body's top level, `rhs` not reading `name`.
fn plain_top_assignment(clean: &[char], at: usize, name: &[char], lo: usize, hi: usize, depth: &[usize]) -> bool {
    if depth[at - lo] != 0 {
        return false;
    }
    match prev_char(clean, at, lo) {
        None | Some(';') | Some('{') | Some('}') => {}
        _ => return false,
    }
    let mut j = at + name.len();
    while j < hi && clean[j].is_whitespace() {
        j += 1;
    }
    if j + 1 >= hi || clean[j] != '=' || clean[j + 1] == '=' {
        return false;
    }
    let Some(semi) = clean[j..hi].iter().position(|&c| c == ';').map(|p| j + p) else { return false };
    mentions(clean, name, j + 1, semi).is_empty()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end - 1);
    if mentions(clean, &cs("goto"), lo, hi).len() > 0 {
        return vec![];
    }
    let mut depth = Vec::with_capacity(hi - lo + 1);
    let mut d = 0usize;
    for &c in &clean[lo..hi] {
        if c == '}' {
            d = d.saturating_sub(1);
        }
        depth.push(d);
        if c == '{' {
            d += 1;
        }
    }
    depth.push(0);
    let all = locals(clean, lo, hi, &depth);
    let usable: Vec<&Local> = all.iter().filter(|l| !l.mentions.is_empty() && !address_taken(clean, lo, l)).collect();
    if usable.len() < 2 {
        return vec![];
    }
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    let push = |text: Vec<char>, out: &mut Vec<(Vec<char>, Vec<char>)>| {
        if text != source && !out.iter().any(|(_, t)| *t == text) {
            out.push((cs(FAMILY), text));
        }
    };
    for a in &usable {
        let heads: Vec<usize> = a.mentions.iter().copied().filter(|&m| plain_top_assignment(clean, m, &a.name, lo, hi, &depth)).collect();
        for (k, &start) in heads.iter().enumerate() {
            let stop = heads.get(k + 1).copied().unwrap_or(hi);
            let web: Vec<usize> = a.mentions.iter().copied().filter(|&m| m >= start && m < stop).collect();
            if web.len() == a.mentions.len() {
                continue; // the whole local: float_local_merge's job
            }
            for b in &usable {
                if b.name == a.name || b.ty != a.ty {
                    continue;
                }
                if b.mentions.iter().any(|&m| m >= start && m < stop) {
                    continue;
                }
                if let Some(&next) = b.mentions.iter().find(|&&m| m >= stop) {
                    if !plain_top_assignment(clean, next, &b.name, lo, hi, &depth) {
                        continue;
                    }
                }
                let mut edits: Vec<(usize, usize, Vec<char>)> = web.iter().map(|&m| (m, m + a.name.len(), b.name.clone())).collect();
                push(edit(source, &edits), &mut out);
                // the later float locals that start after the new variable's last use share it too
                let mut last = b.mentions.iter().copied().chain(web.iter().copied()).max().unwrap_or(start);
                let mut later: Vec<&&Local> = usable
                    .iter()
                    .filter(|c| c.name != a.name && c.name != b.name && c.ty == a.ty && c.line.is_some())
                    .collect();
                later.sort_by_key(|c| c.mentions[0]);
                let mut merged = 0;
                for c in later {
                    let first = c.mentions[0];
                    if first > last && plain_top_assignment(clean, first, &c.name, lo, hi, &depth) {
                        let (ls, le) = c.line.unwrap();
                        edits.push((ls, le, vec![]));
                        edits.extend(c.mentions.iter().map(|&m| (m, m + c.name.len(), b.name.clone())));
                        last = *c.mentions.last().unwrap();
                        merged += 1;
                    }
                }
                if merged > 0 {
                    push(edit(source, &edits), &mut out);
                }
            }
        }
    }
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_web_rehome.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f"))
            .into_iter()
            .map(|(f, t)| {
                assert_eq!(f.iter().collect::<String>(), FAMILY);
                t.iter().collect()
            })
            .collect()
    }

    const METERS: &str = "\
void f(void *arg0) {
    f32 temp_fv1;
    f32 var_fv1;
    f32 var_fv1_2;
    u64 temp_ret;

    temp_fv1 = (f32) ((u32) (D_4 - D_0) / 9765U);
    var_fv1 = 288.0f;
    if (temp_fv1 <= 64.0f) {
        var_fv1 = 64.0f;
    }
    if ((temp_fv1 > 64.0f) && (temp_fv1 <= 128.0f)) {
        var_fv1 = 128.0f;
    }
    g(arg0, var_fv1 / 288.0f);
    var_fv1 = (f32) ((u32) (D_C - D_8) / 9765U);
    if (var_fv1 < 2.0f) {
        var_fv1 = 2.0f;
    }
    if (var_fv1 > 288.0f) {
        var_fv1 = 288.0f;
    }
    g(arg0, var_fv1 / 288.0f);
    temp_ret = h(D_10, D_14);
    var_fv1_2 = (f32)temp_ret;
    if (var_fv1_2 < 2.0f) {
        var_fv1_2 = 2.0f;
    }
    if (var_fv1_2 > 288.0f) {
        var_fv1_2 = 288.0f;
    }
    g(arg0, var_fv1_2 / 288.0f);
}
";

    #[test]
    fn second_web_moves_into_the_converted_local_with_the_later_local() {
        let out = texts(METERS);
        let both = "\
void f(void *arg0) {
    f32 temp_fv1;
    f32 var_fv1;
    u64 temp_ret;

    temp_fv1 = (f32) ((u32) (D_4 - D_0) / 9765U);
    var_fv1 = 288.0f;
    if (temp_fv1 <= 64.0f) {
        var_fv1 = 64.0f;
    }
    if ((temp_fv1 > 64.0f) && (temp_fv1 <= 128.0f)) {
        var_fv1 = 128.0f;
    }
    g(arg0, var_fv1 / 288.0f);
    temp_fv1 = (f32) ((u32) (D_C - D_8) / 9765U);
    if (temp_fv1 < 2.0f) {
        temp_fv1 = 2.0f;
    }
    if (temp_fv1 > 288.0f) {
        temp_fv1 = 288.0f;
    }
    g(arg0, temp_fv1 / 288.0f);
    temp_ret = h(D_10, D_14);
    temp_fv1 = (f32)temp_ret;
    if (temp_fv1 < 2.0f) {
        temp_fv1 = 2.0f;
    }
    if (temp_fv1 > 288.0f) {
        temp_fv1 = 288.0f;
    }
    g(arg0, temp_fv1 / 288.0f);
}
";
        assert!(out.iter().any(|t| t == both), "{out:#?}");
        // the move alone is offered too
        assert!(out.iter().any(|t| t.contains("    temp_fv1 = (f32) ((u32) (D_C - D_8) / 9765U);\n") && t.contains("    f32 var_fv1_2;\n")));
        // the first web (the result the first meter draws) never moves into temp_fv1, which is live there
        assert!(!out.iter().any(|t| t.contains("temp_fv1 = 288.0f;\n    if (temp_fv1 <= 64.0f)")));
    }

    #[test]
    fn a_local_live_across_the_web_is_not_a_home() {
        // t is read after v's second web: it is live over it
        let src = "void f(void) {\n    f32 t;\n    f32 v;\n\n    t = a();\n    v = b();\n    g(v);\n    v = c();\n    g(v);\n    g(t);\n}\n";
        let out = texts(src);
        assert!(!out.iter().any(|x| x.contains("    t = c();\n")), "{out:#?}");
    }

    #[test]
    fn conditional_assignments_do_not_start_a_web_and_goto_is_skipped() {
        let src = "void f(s32 x) {\n    f32 t;\n    f32 v;\n\n    t = a();\n    g(t);\n    v = b();\n    if (x) {\n        v = c();\n    }\n    g(v);\n}\n";
        // v has one web only (the conditional store is part of it): nothing to move
        assert!(texts(src).is_empty());
        let jump = "void f(void) {\n    f32 t;\n    f32 v;\n\n    t = a();\n    g(t);\n    v = b();\n    g(v);\n    v = c();\nL:\n    g(v);\n    goto L;\n}\n";
        assert!(texts(jump).is_empty());
    }

    #[test]
    fn address_taken_and_other_types_are_left_alone() {
        let src = "void f(void) {\n    f32 t;\n    f64 v;\n\n    t = a();\n    g(t);\n    v = b();\n    g(v);\n    v = c();\n    g(v);\n}\n";
        assert!(texts(src).is_empty());
        let addr = "void f(void) {\n    f32 t;\n    f32 v;\n\n    t = a();\n    g(&t);\n    v = b();\n    g(v);\n    v = c();\n    g(v);\n}\n";
        assert!(texts(addr).is_empty());
    }
}
