//! A field read into a local and replaced when it is zero (`c = t->clut; ... if (c == 0) { c = alt; }`), written as
//! the two arms the original had: `if (t->clut != 0) { c = t->clut; } else { c = alt; }`.
//!
//! An N64 entity renderer (SN64 GCC 2.7.2): the target loads the palette word with `lh $v1`, branches on `$v1` with a
//! dead `move $a2, $v1` in the delay slot, and the fallback arm writes `$v1` again, so the value the call reads after
//! the join is the load's own register. Read into the local first, the load goes to a temporary that the local copies
//! (another register, `move $a3, $v1`) and every use after the join names the copy: 205 -> 125, the palette rows gone.
//! With the arms the other way round (`== 0` first) it was 335: both polarities are offered.
//!
//! Only plain reads are moved (`p->f`, `p.f`, `a[i]` chains, no calls) and only past simple assignments to other
//! locals that read neither the local nor change what the read names.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, rstrip, slice, span};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "zero_default_load_arms",
    families: &["zero_default_load_arms"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "zero_default_load_arms";
const LIMIT: usize = 6;
/// Statements allowed between the read and its zero test.
const BETWEEN: usize = 4;

type Text = Vec<char>;

fn text(t: &[char]) -> String {
    t.iter().collect()
}

/// The identifiers a read names (`t`, `i` in `t->row[i].f`); members (after `->` or `.`) are not names.
fn names(read: &str) -> Vec<String> {
    let ident = re(&format!(r"(?<![.>\w])({IDENT})"));
    let chars = cs(read);
    finditer(&ident, &chars, 0, chars.len())
        .iter()
        .map(|m| text(group(&chars, m, 1)))
        .collect()
}

/// `variants(source, name)`: `[(family, new_source)]`, at most `LIMIT`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let read = format!(r"{IDENT}(?:\s*(?:->|\.)\s*{IDENT}|\s*\[[^\[\];{{}}()]*\])+");
    let load = re(&format!(r"([ \t]*)({IDENT})\s*=(?!=)\s*({read})\s*;[ \t]*\n"));
    let simple = re(&format!(r"[ \t]*({IDENT})\s*=(?!=)([^;{{}}]*);[ \t]*\n"));
    let call = re(&format!(r"{IDENT}\s*\("));
    let mut out: Vec<(Text, Text)> = vec![];
    for hit in finditer(&load, clean, part.opening + 1, part.end) {
        let (hs, he) = span(&hit, 0);
        match rstrip(slice(clean, 0, hs)).last() {
            Some(';') | Some('{') | Some('}') => {}
            _ => continue,
        }
        let var = text(group(clean, &hit, 2));
        let expr = text(group(clean, &hit, 3));
        if ["return", "else", "case", "goto"].contains(&var.as_str()) {
            continue;
        }
        let word = re(&format!(r"\b{var}\b"));
        let read_names = names(&expr);
        if read_names.contains(&var) {
            continue;
        }
        // the simple assignments between the read and the test
        let mut at = he;
        let mut ok = true;
        for _ in 0..=BETWEEN {
            if re(r"[ \t]*if\s*\(").match_at(clean, at).is_some() {
                break;
            }
            let Some(m) = simple.match_at(clean, at) else {
                ok = false;
                break;
            };
            let lhs = text(group(clean, &m, 1));
            let rhs = group(clean, &m, 2);
            if lhs == var || read_names.contains(&lhs) || word.search(rhs, 0).is_some() || call.search(rhs, 0).is_some() {
                ok = false;
                break;
            }
            at = m[1].unwrap();
        }
        if !ok {
            continue;
        }
        let test = re(&format!(
            r"([ \t]*)if\s*\(\s*(?:{var}\s*==\s*(0|NULL)|!\s*{var})\s*\)\s*\{{\s*{var}\s*=(?!=)\s*([^;{{}}]+?)\s*;\s*\}}"
        ));
        let Some(t) = test.match_at(clean, at) else { continue };
        let (ts, te) = span(&t, 0);
        if re(r"\s*else\b").match_at(clean, te).is_some() {
            continue;
        }
        let alt = text(group(clean, &t, 3));
        if word.search(&cs(&alt), 0).is_some() {
            continue;
        }
        let zero = if t[4].is_some() { text(group(clean, &t, 2)) } else { "0".to_string() };
        let indent = text(group(clean, &t, 1));
        let inner = format!("{indent}    ");
        let loaded = format!("{inner}{var} = {expr};\n");
        let fallback = format!("{inner}{var} = {alt};\n");
        for arms in [
            format!("{indent}if ({expr} != {zero}) {{\n{loaded}{indent}}} else {{\n{fallback}{indent}}}"),
            format!("{indent}if ({expr} == {zero}) {{\n{fallback}{indent}}} else {{\n{loaded}{indent}}}"),
        ] {
            let candidate = edit(source, &[(hs, he, vec![]), (ts, te, cs(&arms))]);
            if candidate.as_slice() != source && !out.iter().any(|(_, c)| *c == candidate) {
                out.push((cs(FAMILY), candidate));
            }
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "zero_default_load_arms.variants" => Some(list(&variants(&text_arg(a[0]), &text_arg(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

fn text_arg(a: &str) -> Text {
    super::fmt::text(a)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn writes_the_palette_fallback_as_two_arms() {
        let src = "void f(Tex *tex, u16 tpage) {\n    s16 id;\n    s16 clut;\n    clut = tex->clut;\n    id = tex->id;\n    if (clut == 0) {\n        clut = tpage + id * 16;\n    }\n    g(id, clut >> 4);\n}\n";
        let got = run(src);
        assert_eq!(got.len(), 2);
        assert!(got[0].contains("    id = tex->id;\n    if (tex->clut != 0) {\n        clut = tex->clut;\n    } else {\n        clut = tpage + id * 16;\n    }\n    g(id, clut >> 4);"), "{}", got[0]);
        assert!(!got[0].contains("    clut = tex->clut;\n    id"));
        assert!(got[1].contains("    if (tex->clut == 0) {\n        clut = tpage + id * 16;\n    } else {\n        clut = tex->clut;\n    }"), "{}", got[1]);
    }

    #[test]
    fn accepts_the_negated_and_null_tests() {
        let got = run("void f(S *s) {\n    p = s->next;\n    if (!p) {\n        p = s;\n    }\n    g(p);\n}\n");
        assert!(got[0].contains("if (s->next != 0) {\n        p = s->next;\n    } else {\n        p = s;\n    }"), "{}", got[0]);
        let got = run("void f(S *s) {\n    p = s->next;\n    if (p == NULL) {\n        p = s;\n    }\n    g(p);\n}\n");
        assert!(got[0].contains("if (s->next != NULL) {"), "{}", got[0]);
    }

    #[test]
    fn leaves_what_would_change_the_read() {
        // the statement between reassigns the pointer the read goes through
        assert!(run("void f(Tex *tex) {\n    c = tex->clut;\n    tex = tex + 1;\n    if (c == 0) {\n        c = 3;\n    }\n    g(c);\n}\n").is_empty());
        // a call between may write the field
        assert!(run("void f(Tex *tex) {\n    c = tex->clut;\n    k = h();\n    if (c == 0) {\n        c = 3;\n    }\n    g(c);\n}\n").is_empty());
        // the fallback reads the local itself
        assert!(run("void f(Tex *tex) {\n    c = tex->clut;\n    if (c == 0) {\n        c = c + 1;\n    }\n    g(c);\n}\n").is_empty());
        // an else already there
        assert!(run("void f(Tex *tex) {\n    c = tex->clut;\n    if (c == 0) {\n        c = 3;\n    } else {\n        c = 4;\n    }\n}\n").is_empty());
    }
}
