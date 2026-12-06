//! rmw_store_barrier: a compound update through a pointer (`*p += 1;`, `p[i] |= m;`, `(*p)++;`) written as its sum in
//! a local, an empty `do { } while (0);`, then the store: `{ T v; v = *p + 1; do { } while (0); *p = v; }`.
//!
//! Why: GCC 2.7.2's scheduler (sched.c `sched_analyze`) turns a loop note into a barrier on the next insn, which then
//! depends on everything before it and is depended on by every later register set. The store after the empty loop is
//! that barrier, so the block's later constant loads (a `lui/addiu` of a callback address) can no longer climb into the
//! load-delay slot of the update's `lw`; they keep the order the first scheduler gave them, after the next argument's
//! `lhu`. A KMC 2.7.2 `-O2 -g` function (268 instructions, a sprite-group spawner) was 120 with only those four rows
//! reordered, and 0 with the fence; no statement order, extern type, local or volatile reached it.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m};
use super::{cs, escape, RustRepairMeta};

type Text = Vec<char>;

const FAMILY: &str = "rmw_store_barrier";
const LIMIT: usize = 8;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "rmw_store_barrier",
    families: &["rmw_store_barrier"],
    needs: &["source", "name", "header"],
    order: 162,
    lanes: &["beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// The element type of pointer or array `base`: a `T *base` declaration (a local or parameter) or an `extern T
/// base[]`, in the source first, then the header. `None` when unknown or `volatile` (a volatile access is already a
/// barrier of its own and its type is not a plain scalar).
fn element_type(texts: [&[char]; 2], base: &[char]) -> Option<String> {
    let b = esc(base);
    let pats = [
        re(&format!(r"(?:^|[;{{(,\s])((?:(?:unsigned|signed|const|volatile)\s+)*[A-Za-z_]\w*)\s*\*\s*{b}\s*[;,=)\[]")),
        re_m(&format!(r"^\s*extern\s+((?:(?:unsigned|signed|const|volatile)\s+)*[A-Za-z_]\w*)\s+{b}\s*\[")),
    ];
    for text in texts {
        for pat in &pats {
            if let Some(hit) = pat.search(text, 0) {
                let kind: String = group(text, &hit, 1).iter().collect();
                let kind = kind.trim().to_string();
                if kind.split_whitespace().any(|w| w == "volatile" || w == "return" || w == "struct") || kind == "void" {
                    return None;
                }
                return Some(kind);
            }
        }
    }
    None
}

/// `variants(source, name, header)`: `[(FAMILY, source)]`, one child per compound update through a pointer.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    // `*p op= e;`, `p[i] op= e;`, `(*p)++;`, `++*p;`, `*p += 1;` alone on its line.
    let pat = re_m(&format!(
        r"^(?P<lead>[ \t]*)(?:(?P<lv>\*\s*(?P<b1>{IDENT})|(?P<b2>{IDENT})\s*\[[^\]\n;]+\])\s*(?P<op><<|>>|[-+|&^*])=\s*(?P<rhs>[^;{{}}\n]+);|\(\s*(?P<lv2>\*\s*(?P<b3>{IDENT}))\s*\)\s*(?P<inc>\+\+|--)\s*;|(?P<inc2>\+\+|--)\s*(?P<lv3>\*\s*(?P<b4>{IDENT}))\s*;)[ \t]*$"
    ));
    let mut out = vec![];
    for hit in finditer(&pat, clean, part.opening + 1, part.end.saturating_sub(1)) {
        if out.len() >= LIMIT {
            break;
        }
        let present = |k: usize| hit[2 * k].is_some();
        let (lv, base, op, rhs): (String, Text, String, String) = if present(2) {
            let base = if present(3) { group(clean, &hit, 3) } else { group(clean, &hit, 4) };
            // The lvalue as written in the source (not the blanked text): array indexes may hold literals.
            let lv_start = hit[4].unwrap();
            let op_start = hit[10].unwrap();
            let lv: String = source[lv_start..op_start].iter().collect::<String>().trim_end().to_string();
            let rhs: String = source[hit[12].unwrap()..hit[13].unwrap()].iter().collect::<String>().trim().to_string();
            (lv, base.to_vec(), group(clean, &hit, 5).iter().collect(), rhs)
        } else if present(7) {
            let lv: String = source[hit[14].unwrap()..hit[15].unwrap()].iter().collect();
            let op = if group(clean, &hit, 9) == ['+', '+'] { "+" } else { "-" };
            (lv, group(clean, &hit, 8).to_vec(), op.to_string(), "1".to_string())
        } else {
            let lv: String = source[hit[22].unwrap()..hit[23].unwrap()].iter().collect();
            let op = if group(clean, &hit, 10) == ['+', '+'] { "+" } else { "-" };
            (lv, group(clean, &hit, 12).to_vec(), op.to_string(), "1".to_string())
        };
        // A string or call on the right could read the stored object again; keep to plain expressions.
        if rhs.contains('(') && rhs.contains(')') && re(r"[A-Za-z_]\w*\s*\(").search(&cs(&rhs), 0).is_some() {
            continue;
        }
        let Some(kind) = element_type([source, header], &base) else { continue };
        let mut v = cs("rmw_v");
        while re(&format!(r"\b{}\b", esc(&v))).search(clean, 0).is_some() {
            v.push('_');
        }
        let v: String = v.iter().collect();
        let lead: String = group(clean, &hit, 1).iter().collect();
        let simple = re(&format!(r"^(?:{IDENT}|(?:0[xX])?[0-9A-Fa-f]+[uUlL]*)$")).search(&cs(&rhs), 0).is_some();
        let rhs = if simple { rhs } else { format!("({rhs})") };
        let text = format!("{lead}{{\n{lead}    {kind} {v};\n{lead}    {v} = {lv} {op} {rhs};\n{lead}    do {{ }} while (0);\n{lead}    {lv} = {v};\n{lead}}}");
        out.push((FAMILY.to_string(), edit(source, &[(hit[0].unwrap(), hit[1].unwrap(), cs(&text))])));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "rmw_store_barrier.variants" => {
            let header = if a.len() > 2 { text(a[2]) } else { vec![] };
            let r = variants(&text(a[0]), &text(a[1]), &header);
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str, header: &str) -> Vec<String> {
        variants(&cs(src), &cs("f"), &cs(header)).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn fences_a_pointer_increment_before_its_store() {
        let src = "extern s32 A;\nextern s32 B;\nvoid g();\nvoid f(s32 k) {\n    s32 *p;\n    if (k) {\n        p = &A;\n    } else {\n        p = &B;\n    }\n    *p += 1;\n    g(k);\n}\n";
        let out = run(src, "");
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("    {\n        s32 rmw_v;\n        rmw_v = *p + 1;\n        do { } while (0);\n        *p = rmw_v;\n    }\n    g(k);"), "{}", out[0]);
    }

    #[test]
    fn indexed_and_postincrement_forms() {
        let src = "extern u16 T[];\nvoid f(s32 i, s32 *q) {\n    T[i + 1] |= 0x80;\n    (*q)++;\n}\n";
        let out = run(src, "");
        assert_eq!(out.len(), 2);
        assert!(out[0].contains("u16 rmw_v;\n        rmw_v = T[i + 1] | 0x80;"), "{}", out[0]);
        assert!(out[1].contains("s32 rmw_v;\n        rmw_v = *q + 1;\n        do { } while (0);\n        *q = rmw_v;"), "{}", out[1]);
    }

    #[test]
    fn declines_unknown_volatile_and_calls() {
        assert!(run("void f(void) {\n    *p += 1;\n}\n", "").is_empty());
        assert!(run("void f(volatile s32 *p) {\n    *p += 1;\n}\n", "").is_empty());
        assert!(run("s32 h();\nvoid f(s32 *p) {\n    *p += h();\n}\n", "").is_empty());
    }

    #[test]
    fn type_from_header() {
        let out = run("void f(s32 i) {\n    D_8000[i] -= 2;\n}\n", "extern s16 D_8000[];\n");
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("s16 rmw_v;"));
    }
}
