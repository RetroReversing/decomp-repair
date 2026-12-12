//! Rust-only repair: a "value, or a default when it is zero" ternary (`x = e ? e : d;`) written as a copy and a
//! guarded default (`x = e; if (x == 0) { x = d; }`).
//!
//! A 422-instruction N64 sprite-drawing routine (SN GCC 2.7.2, `-G0 -mips3 -O2`) picks a palette as a sprite's own
//! palette field, or one computed from its tile when the field is zero. The target loads the field into the argument
//! register and branches to the computation on zero, the copy sitting in a jump's delay slot (`lh $a2, 6($t6); beqz
//! $a2, L; ...; j J; move $a3, $a2`). The ternary reads the field twice and compiles to the opposite branch (`bnez`)
//! with a second load; written as a copy and a guarded default it gets the target's layout: 3150 -> 2120. Only one of
//! the routine's two palette picks wanted it, so each ternary is also offered alone. No family offered it:
//! `ternary_clamp_split` splits a compare against a bound, `guarded_constant_ternary` goes the other way for
//! constants.
//!
//! The same program: the value is a plain read (an identifier, a field, an element with a plain index) that the
//! default does not change, so reading it once is reading it twice; the variable it fills is a 32-bit local that does
//! not appear in the value or the default, so `x == 0` tests what `e` tested.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, rstrip, slice, span};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "nonzero_default_split",
    families: &["nonzero_default_split"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "nonzero_default_split";
const LIMIT: usize = 6;

type Text = Vec<char>;

fn squash(t: &[char]) -> String {
    t.iter().filter(|c| !c.is_whitespace()).collect()
}

/// The indentation of the line that holds `at`.
fn line_indent(clean: &[char], at: usize) -> Text {
    let start = clean[..at].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    clean[start..].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect()
}

/// `variants(source, name)`: `[(family, new_source)]`, at most `LIMIT`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    // a 32-bit integer local, declared alone or in a list (`s32 s0, tile, pal;`)
    let wide = |n: &[char]| {
        let n: String = n.iter().collect();
        let decl = re(&format!(
            r"(?<![\w])(?:s32|u32|int|signed\s+int|unsigned\s+int|unsigned|long|unsigned\s+long)\s+(?:{IDENT}\s*(?:=[^,;]*)?,\s*)*{n}\s*[,;=]"
        ));
        decl.search(slice(clean, part.opening, part.end), 0).is_some()
    };
    // a plain read: `a`, `a->b`, `a.b`, `a[i]`, chained
    let read = format!(r"{IDENT}(?:\s*(?:->|\.)\s*{IDENT}|\s*\[\s*(?:{IDENT}|\d+)\s*\])*");
    let pattern = re(&format!(
        r"({IDENT})\s*=\s*\(?\s*({read})\s*(?:!=\s*0\s*)?\)?\s*\?\s*({read})\s*:\s*([^;?{{}}]+?)\s*;"
    ));
    // the variable itself, not a field of the same name (`spr->pal` does not read `pal`)
    let word_of = |w: &[char]| re(&format!(r"(?<!->)(?<!\.)\b{}\b", w.iter().collect::<String>()));
    let mut sites: Vec<(usize, usize, Text)> = vec![];
    for m in finditer(&pattern, clean, part.opening + 1, part.end) {
        let (s, e) = span(&m, 0);
        if !matches!(rstrip(slice(clean, 0, s)).last(), Some(';') | Some('{') | Some('}')) {
            continue;
        }
        if s > 0 && (clean[s - 1].is_alphanumeric() || clean[s - 1] == '_') {
            continue;
        }
        let x = group(clean, &m, 1);
        let value = group(clean, &m, 2);
        let default = group(clean, &m, 4);
        if squash(value) != squash(group(clean, &m, 3)) || !wide(x) {
            continue;
        }
        let xw = word_of(x);
        if xw.search(value, 0).is_some() || xw.search(default, 0).is_some() {
            continue;
        }
        // the default must not change what the value reads: no call, assignment or increment
        let d: String = default.iter().collect();
        if d.contains('(') && re(&format!(r"{IDENT}\s*\(")).search(default, 0).is_some() {
            continue;
        }
        if d.contains("++") || d.contains("--") || re(r"(?<![=!<>])=(?!=)").search(default, 0).is_some() {
            continue;
        }
        let indent = line_indent(clean, s);
        let mut text: Text = x.to_vec();
        text.extend(cs(" = "));
        text.extend_from_slice(&source[span(&m, 2).0..span(&m, 2).1]);
        text.extend(cs(";\n"));
        text.extend_from_slice(&indent);
        text.extend(cs("if ("));
        text.extend_from_slice(x);
        text.extend(cs(" == 0) {\n"));
        text.extend_from_slice(&indent);
        text.extend(cs("    "));
        text.extend_from_slice(x);
        text.extend(cs(" = "));
        text.extend_from_slice(&source[span(&m, 4).0..span(&m, 4).1]);
        text.extend(cs(";\n"));
        text.extend_from_slice(&indent);
        text.push('}');
        sites.push((s, e, text));
    }
    let mut groups: Vec<Vec<usize>> = vec![(0..sites.len()).collect()];
    if sites.len() > 1 {
        groups.extend((0..sites.len()).map(|i| vec![i]));
    }
    let mut out: Vec<(Text, Text)> = vec![];
    for chosen in groups {
        if chosen.is_empty() {
            continue;
        }
        let changes: Vec<(usize, usize, Text)> = chosen.iter().map(|&i| sites[i].clone()).collect();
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
        "nonzero_default_split.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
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
    fn splits_each_palette_pick() {
        let src = "void f(S *spr, s32 tile, s32 tex) {\n    s32 pal;\n    s32 k, q;\n\n    pal = spr->pal ? spr->pal : tile + tex * 16;\n    g(pal);\n    q = (spr->pal != 0) ? spr->pal : tile;\n    g(q);\n}\n";
        let got = run(src);
        assert_eq!(got.len(), 3, "{got:#?}");
        assert_eq!(
            got[0],
            "void f(S *spr, s32 tile, s32 tex) {\n    s32 pal;\n    s32 k, q;\n\n    pal = spr->pal;\n    if (pal == 0) {\n        pal = tile + tex * 16;\n    }\n    g(pal);\n    q = spr->pal;\n    if (q == 0) {\n        q = tile;\n    }\n    g(q);\n}\n"
        );
        assert!(got[1].contains("if (pal == 0)") && got[1].contains("q = (spr->pal != 0) ? spr->pal : tile;"));
        assert!(got[2].contains("pal = spr->pal ? spr->pal : tile + tex * 16;") && got[2].contains("if (q == 0)"));
    }

    #[test]
    fn leaves_what_would_change_the_program() {
        // different reads, a narrow variable, a default with a call or an assignment, the variable in the value
        assert!(run("void f(S *p) {\n    s32 x;\n    x = p->a ? p->b : 1;\n}\n").is_empty());
        assert!(run("void f(S *p) {\n    s8 x;\n    x = p->a ? p->a : 1;\n}\n").is_empty());
        assert!(run("void f(S *p) {\n    s32 x;\n    x = p->a ? p->a : h();\n}\n").is_empty());
        assert!(run("void f(S *p) {\n    s32 x;\n    x = p->a ? p->a : (p->a = 1);\n}\n").is_empty());
        assert!(run("void f(s32 *p) {\n    s32 x;\n    x = p[x] ? p[x] : 1;\n}\n").is_empty());
        assert!(run("void f(S *p, s32 y) {\n    s32 x;\n    x = p->a ? p->a : y > x;\n}\n").is_empty());
    }
}
