//! Rust-only repair: a narrow local shifted the same way in several statements of one block (`(r << 8)` in every
//! vertex's colour store), staged once in a word local before the first of them and read from it after.
//!
//! ```text
//! v[0].rg = (r << 8) + g;              s32 r_shl;
//! v[0].ba = (b << 8) + a;              ..
//! v[1].rg = (r << 8) + g;      ->      r_shl = r << 8;
//! v[1].ba = (b << 8) + a;              v[0].rg = r_shl + g;
//!                                      ..
//! ```
//!
//! On a 643-instruction particle renderer (SN GCC 2.7.2 `-G0 -mips3 -O2`, N64; `r`, `b` are u16) the target zero-extends
//! `r` (`andi rX, 0xffff`) before the `sll 8` and adds `g` without extending it: combine drops the zero-extension of a
//! value that only reaches a halfword store inside one insn, but not across a word pseudo, so the shift lived in a word
//! local of its own and the sum did not. Staging both shifts: 1440 -> 1185 (only `b`: 1280; only `r`: 1675, so both
//! together are offered first). `dead_local_stage` stages one statement at a time with a local per statement, and
//! staging the whole colour word in a word local zero-extends `g` too (1790).
//!
//! The rewrite is the same program: `v << K` of a narrow integer is computed in `int` either way, the local is a word,
//! and `v` is not assigned anywhere from the first shift to the last.

use super::cs;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{re, Edit};
use super::RustRepairMeta;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "repeated_narrow_shift_stage",
    families: &["repeated_narrow_shift_stage"],
    needs: &["source", "name"],
    order: 97,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "repeated_narrow_shift_stage";
const LIMIT: usize = 8;

type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn has_word(text: &[char], word: &str) -> bool {
    let w: Text = cs(word);
    (0..text.len().saturating_sub(w.len() - 1)).any(|i| {
        text[i..].starts_with(&w) && (i == 0 || !ident_char(text[i - 1])) && (i + w.len() >= text.len() || !ident_char(text[i + w.len()]))
    })
}

/// A shift to stage: every `(v << k)` of one narrow local `v`, and the block they share.
struct Group {
    var: Text,
    k: Text,
    at: Vec<(usize, usize)>,
    block: (usize, usize),
    /// Where the first shift's statement line starts, and its indentation.
    line: usize,
    indent: Text,
}

/// The innermost `{ .. }` of `clean[lo..hi]` holding every position in `at`.
fn enclosing(clean: &[char], lo: usize, hi: usize, at: &[(usize, usize)]) -> (usize, usize) {
    let mut stack = vec![];
    let mut best = (lo - 1, hi);
    for i in lo..hi {
        match clean[i] {
            '{' => stack.push(i),
            '}' => {
                if let Some(o) = stack.pop() {
                    if at.iter().all(|&(a, b)| o < a && b <= i) && o > best.0 {
                        best = (o, i);
                    }
                }
            }
            _ => {}
        }
    }
    best
}

fn groups(clean: &[char], lo: usize, hi: usize) -> Vec<Group> {
    let shift = re(r"\(\s*([A-Za-z_]\w*)\s*<<\s*(\d+)\s*\)");
    let body = &clean[lo..hi];
    let mut found: Vec<(Text, Text, Vec<(usize, usize)>)> = vec![];
    for m in shift.find_all(body) {
        let var = body[m[2].unwrap()..m[3].unwrap()].to_vec();
        let k = body[m[4].unwrap()..m[5].unwrap()].to_vec();
        let span = (lo + m[0].unwrap(), lo + m[1].unwrap());
        match found.iter_mut().find(|(v, kk, _)| *v == var && *kk == k) {
            Some(e) => e.2.push(span),
            None => found.push((var, k, vec![span])),
        }
    }
    let mut out = vec![];
    for (var, k, at) in found {
        if at.len() < 2 {
            continue;
        }
        let v = s(&var);
        // declared as a narrow integer in this function
        let decl = re(&format!(
            r"(?m)^[ \t]*(?:(?:unsigned|signed)[ \t]+)?(?:u8|s8|u16|s16|char|short)\b[^;=(){{}}]*(?<![\w.>]){v}\b[^;(){{}}]*;"
        ));
        if decl.search(body, 0).is_none() {
            continue;
        }
        // never assigned (or its address taken) from the first shift to the last
        let (first, last) = (at[0].0, at.last().unwrap().1);
        let set = re(&format!(r"(?<![\w.>]){v}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?<![\w.>]){v}\s*(?:\+\+|--)|(?:\+\+|--|(?&))\s*{v}\b"));
        if set.search(&clean[first..last], 0).is_some() {
            continue;
        }
        let block = enclosing(clean, lo, hi, &at);
        let line = clean[..first].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        // the first shift's statement stands directly in that block, as a line of its own
        let mut depth = 0i32;
        for &c in &clean[block.0 + 1..line] {
            match c {
                '{' => depth += 1,
                '}' => depth -= 1,
                _ => {}
            }
        }
        if depth != 0 || line <= block.0 {
            continue;
        }
        let indent: Text = clean[line..].iter().take_while(|c| **c == ' ' || **c == '\t').copied().collect();
        let starts = clean[line + indent.len()..].first().copied().unwrap_or(' ');
        if !(ident_char(starts) || starts == '*' || starts == '(') {
            continue;
        }
        let head = s(&clean[line + indent.len()..first]);
        if ["if", "for", "while", "switch", "return", "case", "else", "do"].iter().any(|w| has_word(&cs(&head), w)) {
            continue;
        }
        out.push(Group { var, k, at, block, line, indent });
    }
    out
}

fn fresh(source: &[char], var: &[char], taken: &[Text]) -> Text {
    let base = format!("{}_shl", s(var));
    let mut name = base.clone();
    let mut n = 2;
    while has_word(source, &name) || taken.iter().any(|t| s(t) == name) {
        name = format!("{base}{n}");
        n += 1;
    }
    cs(&name)
}

fn rewrite(source: &[char], clean: &[char], chosen: &[&Group]) -> Text {
    let mut edits: Vec<Edit> = vec![];
    let mut names: Vec<Text> = vec![];
    // the declarations open their block (C89: before its statements), in the order of the shifts
    let mut decls: Vec<(usize, Text)> = vec![];
    for g in chosen {
        let name = fresh(source, &g.var, &names);
        let open_line_end = g.block.0 + clean[g.block.0..].iter().position(|&c| c == '\n').unwrap_or(0) + 1;
        let mut decl: Text = g.indent.clone();
        decl.extend(cs(&format!("s32 {};\n", s(&name))));
        match decls.iter_mut().find(|(at, _)| *at == open_line_end) {
            Some(e) => e.1.extend(decl),
            None => decls.push((open_line_end, decl)),
        }
        let mut set: Text = g.indent.clone();
        set.extend(cs(&format!("{} = {} << {};\n", s(&name), s(&g.var), s(&g.k))));
        edits.push((g.line, g.line, set));
        for &(a, b) in &g.at {
            edits.push((a, b, name.clone()));
        }
        names.push(name);
    }
    for (at, text) in decls {
        edits.push((at, at, text));
    }
    edit(source, &edits)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = part.clean.clone();
    let Some(closing) = clean[..part.end.min(clean.len())].iter().rposition(|&c| c == '}') else { return vec![] };
    let (lo, hi) = (part.opening + 1, closing);
    let found = groups(&clean, lo, hi);
    let mut out: Vec<Text> = vec![];
    // every shift of one block together first, then each on its own
    let mut blocks: Vec<(usize, usize)> = vec![];
    for g in &found {
        if !blocks.contains(&g.block) {
            blocks.push(g.block);
        }
    }
    for b in &blocks {
        let together: Vec<&Group> = found.iter().filter(|g| g.block == *b).collect();
        if together.len() > 1 {
            out.push(rewrite(source, &clean, &together));
        }
    }
    for g in &found {
        out.push(rewrite(source, &clean, &[g]));
    }
    let mut seen: Vec<Text> = vec![];
    out.into_iter()
        .filter(|t| t.as_slice() != source && !seen.contains(t) && {
            seen.push(t.clone());
            true
        })
        .take(LIMIT)
        .map(|t| (cs(FAMILY), t))
        .collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "repeated_narrow_shift_stage.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| s(&t)).collect()
    }

    const SRC: &str = "void f(Vtx *v) {\n    u16 r, g, b;\n    s16 a;\n\n    r = v->r;\n    g = v->g;\n    b = v->b;\n    a = v->a;\n    {\n        s32 z;\n\n        z = v->z;\n        v[0].rg = (r << 8) + g;\n        v[0].ba = (b << 8) + a;\n        v[1].rg = (r << 8) + g;\n        v[1].ba = (b << 8) + a;\n        v[1].z = z;\n    }\n}\n";

    #[test]
    fn stages_every_repeated_shift_of_the_block_together_then_each_alone() {
        let k = kids(SRC);
        let want = "void f(Vtx *v) {\n    u16 r, g, b;\n    s16 a;\n\n    r = v->r;\n    g = v->g;\n    b = v->b;\n    a = v->a;\n    {\n        s32 r_shl;\n        s32 b_shl;\n        s32 z;\n\n        z = v->z;\n        r_shl = r << 8;\n        v[0].rg = r_shl + g;\n        b_shl = b << 8;\n        v[0].ba = b_shl + a;\n        v[1].rg = r_shl + g;\n        v[1].ba = b_shl + a;\n        v[1].z = z;\n    }\n}\n";
        assert_eq!(k[0], want, "{k:#?}");
        assert_eq!(k.len(), 3, "{k:#?}");
        assert!(k[1].contains("        r_shl = r << 8;\n") && k[1].contains("(b << 8) + a;"), "{k:#?}");
        assert!(k[2].contains("        b_shl = b << 8;\n") && k[2].contains("(r << 8) + g;"), "{k:#?}");
    }

    #[test]
    fn declines_a_variable_set_between_the_shifts_a_wide_one_and_a_single_shift() {
        let set = SRC.replace("        v[1].rg = (r << 8) + g;\n", "        r += 1;\n        v[1].rg = (r << 8) + g;\n");
        let k = kids(&set);
        assert!(k.iter().all(|t| !t.contains("r_shl")), "{k:#?}");
        let wide = SRC.replace("    u16 r, g, b;\n", "    s32 r;\n    u16 g, b;\n");
        assert!(kids(&wide).iter().all(|t| !t.contains("r_shl")), "{:#?}", kids(&wide));
        let once = SRC.replace("        v[1].rg = (r << 8) + g;\n", "        v[1].rg = g;\n");
        assert!(kids(&once).iter().all(|t| !t.contains("r_shl")), "{:#?}", kids(&once));
    }

    #[test]
    fn needs_the_first_shift_as_a_statement_of_the_block() {
        let nested = SRC.replace("        v[0].rg = (r << 8) + g;\n", "        if (z) v[0].rg = (r << 8) + g;\n");
        // `r`'s first shift sits in an `if`: only `b` is staged
        let k = kids(&nested);
        assert_eq!(k.len(), 1, "{k:#?}");
        assert!(k[0].contains("b_shl = b << 8;") && !k[0].contains("r_shl"), "{k:#?}");
    }
}
