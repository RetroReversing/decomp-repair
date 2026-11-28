//! float_stack_call_reuse.py: reuse the two float loads the target stores to its stack and passes to a call.
//! `None` (keep the Python): the function has no `{` inside its span (Python then slices from index -1).
use super::{cs, rx};
use crate::modules::csource;
use crate::pyre::{Regex, MULTILINE};
use std::collections::HashSet;

type Text = Vec<char>;

const ID: &str = r"[A-Za-z_]\w*";
const FLOAT: &str = r"(?:float|f32)";

fn grp<'a>(t: &'a [char], c: &[Option<usize>], n: usize) -> &'a [char] {
    &t[c[2 * n].unwrap()..c[2 * n + 1].unwrap()]
}

fn join(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

fn pat(p: &str, flags: u32) -> Regex {
    rx(&[&cs(p)], flags)
}

fn reads_float(clean: &[char], helper: &str) -> bool {
    let decl = pat(&format!(r"\bstatic\s+const\s+{FLOAT}\s+{helper}\(\s*const\s+{FLOAT}\s*\*\s*({ID})\s*,\s*int\s+({ID})\s*\)"), 0);
    let Some(d) = decl.search(clean, 0) else { return false };
    let base: String = grp(clean, &d, 1).iter().collect();
    let offset: String = grp(clean, &d, 2).iter().collect();
    let re = pat(
        &format!(
            r"\s*\{{\s*return\s+\*\(\s*\(\s*const\s+{FLOAT}\s*\*\s*\)\s*\(\s*\(\s*\(\s*char\s*\*\s*\)\s*{base}\s*\)\s*\+\s*{offset}\s*\)\s*\)\s*;\s*\}}"
        ),
        0,
    );
    re.match_at(&clean[d[1].unwrap()..], 0).is_some()
}

fn leading_ws(t: &[char]) -> Text {
    t.iter().copied().take_while(|&c| c != '\n' && crate::scan::py_isspace(c)).collect()
}

/// `variants(source, name, arch, asm, header='')`.
pub fn variants(source: &[char], name: &[char], arch: &[char], asm: &[char], header: &[char]) -> Option<Vec<(Text, Text)>> {
    let family = cs("float_stack_call_reuse");
    if arch != cs("mips").as_slice() {
        return Some(vec![]);
    }
    let (arg0, arg1, off) = (r"(?:\$fa0|\$f12)", r"(?:\$fa1|\$f14)", r"(?:0[xX][\da-fA-F]+|\d+)");
    let approx = pat(
        &format!(
            r"^\s*lwc1\s+{arg0},\s*(?:0x0|0)?\((\$\w+)\)\s*\n\s*swc1\s+{arg0},\s*{off}\(\$sp\)\s*\n\s*lwc1\s+(\$\w+),\s*(?:4|0x4)\(\1\)\s*\n\s*swc1\s+\2,\s*{off}\(\$sp\)\s*\n\s*lwc1\s+{arg1},\s*(?:8|0x8)\(\1\)\s*\n\s*jal\s+{ID}\s*\n\s*swc1\s+{arg1},\s*{off}\(\$sp\)"
        ),
        MULTILINE,
    );
    let mut stripped = vec![];
    let mut at = 0;
    for m in pat(r"/\*[^\n]*?\*/", 0).find_all(asm) {
        stripped.extend_from_slice(&asm[at..m[0].unwrap()]);
        at = m[1].unwrap();
    }
    stripped.extend_from_slice(&asm[at..]);
    if approx.search(&stripped, 0).is_none() {
        return Some(vec![]);
    }
    let Some(span) = csource::find(source, name) else { return Some(vec![]) };
    let clean = csource::blank(source);
    let copy_re = pat(
        &format!(
            r"({ID})\s*=\s*({ID})\(\s*({ID})\s*,\s*0\s*\)\s*;\s*({ID})\s*=\s*\2\(\s*\3\s*,\s*4\s*\)\s*;\s*({ID})\s*=\s*(\2)\(\s*\3\s*,\s*8\s*\)\s*;"
        ),
        0,
    );
    let limited = &clean[..span.1];
    let mut pos = span.0;
    while let Some(copy) = copy_re.search(limited, pos) {
        pos = copy[1].unwrap();
        let (first, middle, last) = (grp(limited, &copy, 1), grp(limited, &copy, 4), grp(limited, &copy, 5));
        let base = grp(limited, &copy, 3);
        let helper: String = grp(limited, &copy, 2).iter().collect();
        let names: HashSet<&[char]> = [first, middle, last].into_iter().collect();
        if names.len() != 3 || !reads_float(&clean, &helper) {
            continue;
        }
        let before = &clean[span.0..copy[0].unwrap()];
        let mut ends = vec![];
        for var in [first, middle, last] {
            let v: String = var.iter().collect();
            match pat(&format!(r"\bvolatile\s+{FLOAT}\s+{v}\s*;"), 0).search(before, 0) {
                Some(m) => ends.push(m[1].unwrap()),
                None => break,
            }
        }
        if ends.len() != 3 {
            continue;
        }
        let opening = clean[span.0..span.1].iter().position(|&c| c == '{')? + span.0;
        let b: String = base.iter().collect();
        if pat(&format!(r"\bconst\s+{FLOAT}\s*\*\s*{b}\b"), 0).search(&clean[span.0..opening], 0).is_none() {
            continue;
        }
        let ce = copy[1].unwrap();
        let Some(rel) = clean[ce..span.1].iter().position(|&c| c == ';') else { continue };
        let stmt_end = ce + rel;
        let region = &clean[ce..stmt_end];
        let call = pat(
            &format!(r"\b{ID}\(\s*{}\s*,\s*({ID}\(\s*{b}\s*\[\s*0\s*\]\s*,\s*{b}\s*\[\s*2\s*\]\s*\))\s*\)", middle.iter().collect::<String>()),
            0,
        );
        let Some(c) = call.search(region, 0) else { continue };
        if pat(&format!(r"\b{ID}\s*\("), 0).search(&clean[ce..ce + c[0].unwrap()], 0).is_some() {
            continue;
        }
        let both = join(&[&clean, &cs("\n"), header]);
        let used: HashSet<Text> = pat(ID, 0).find_all(&both).iter().map(|m| both[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
        let (mut x, mut z, mut result) = (cs("__repair_float_x"), cs("__repair_float_z"), cs("__repair_float_call"));
        while used.contains(&x) || used.contains(&z) || used.contains(&result) {
            x.push('_');
            z.push('_');
            result.push('_');
        }
        let (inner_start, inner_end) = (ce + c[2].unwrap(), ce + c[3].unwrap());
        let inner = grp(region, &c, 1);
        let callee = &inner[..inner.iter().position(|&ch| ch == '(').unwrap()];
        let cs0 = copy[0].unwrap();
        let line = |upto: usize| source[..upto].iter().rposition(|&ch| ch == '\n').map_or(0, |p| p + 1);
        let indent = leading_ws(&source[line(cs0)..]);
        let declaration_end = span.0 + ends.iter().max().unwrap();
        let declaration_indent = leading_ws(&source[line(declaration_end)..]);
        let text = join(&[
            &source[..declaration_end], &cs("\n"), &declaration_indent, &cs("float "), &x, &cs(", "), &z, &cs(", "), &result, &cs(";"),
            &source[declaration_end..copy[4].unwrap()], &x, &cs(" = "),
            &source[copy[4].unwrap()..copy[12].unwrap()], &z, &cs(" = "),
            &source[copy[12].unwrap()..ce], &cs("\n"), &indent, &result, &cs(" = "), callee, &cs("("), &x, &cs(", "), &z, &cs(");"),
            &source[ce..inner_start], &result, &source[inner_end..],
        ]);
        return Some(vec![(family, text)]);
    }
    Some(vec![])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_stack_call_reuse.variants" => {
            let header = if a.len() > 4 { text(a[4]) } else { vec![] };
            let r = variants(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3]), &header)?;
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
