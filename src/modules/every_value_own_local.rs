//! Each value a local holds in turn, written in a local of its own, where two or more locals of the function are reused.
//!
//! KMC GCC 2.7.2 (`-O2`), an N64 vehicle step that works out `ratio`, `slow`, `level` and a body pointer twice: one set
//! of function-level locals makes each a pseudo alive over both runs, allocated by global-alloc; the target's are apart,
//! as locals declared in a block around each run are (880 -> 120; the block form 95).
//!
//! A value starts at `name = ...;` as a whole statement of the function's own block that does not read `name`. With no
//! `goto` or `switch`, and no loop around that block, every later mention reads that value or a later one, so renaming
//! from there on keeps the meaning. A local whose address is taken, or that a macro of the file names, is left alone.
use super::cs;
use super::integer_repair_support::{address_taken, edit, view, IDENT};
use super::pattern_repairs::{finditer, re, slice, Edit};

const FAMILY: &str = "every_value_own_local";

pub const REPAIR_META: super::RustRepairMeta = super::RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 190,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    if re(r"\b(?:goto|asm|__asm__|setjmp|switch)\b").search(part.body(), 0).is_some() {
        return vec![];
    }
    let decl = re(&format!(r"(?<=[;{{}}])\s*((?:(?:unsigned|signed)\s+)?(?!(?:return|else|case|static|extern|volatile|typedef|goto)\b){IDENT})(?:\s+|\s*(\*+)\s*)({IDENT})\s*(?=;)"));
    let depth = |at: usize| clean[part.opening..at].iter().fold(0i32, |d, &c| d + (c == '{') as i32 - (c == '}') as i32);
    let mut edits: Vec<Edit> = vec![];
    let mut split = 0;
    let source_text: String = source.iter().collect();
    for m in finditer(&decl, clean, part.opening + 1, part.end) {
        if depth(m[0].unwrap()) != 1 {
            continue;
        }
        let name: String = clean[m[6].unwrap()..m[7].unwrap()].iter().collect();
        let word = re(&format!(r"(?<![\w.])(?<!->){name}(?!\w)"));
        let macros = re(&format!(r"(?m:^)[ \t]*#[ \t]*define[^\n]*(?<![\w.>]){name}(?!\w)"));
        if address_taken(part.body(), &cs(&name)) || macros.search(source, 0).is_some() {
            continue;
        }
        // where a value starts: `name = ...;` as a whole statement of the function's own block, not reading the name
        let start = re(&format!(r"(?<=[;{{}}])\s*{name}\s*=(?!=)([^;{{}}]*);"));
        let starts: Vec<usize> = finditer(&start, clean, m[1].unwrap(), part.end)
            .iter()
            .filter(|s| depth(s[0].unwrap()) == 1 && word.search(slice(clean, s[2].unwrap(), s[3].unwrap()), 0).is_none())
            .map(|s| s[0].unwrap())
            .collect();
        if starts.len() < 2 {
            continue;
        }
        let uses: Vec<usize> = finditer(&word, clean, m[7].unwrap(), part.end).iter().filter_map(|u| u[0]).collect();
        let fresh: Vec<String> = (1..starts.len()).map(|k| format!("{name}_v{k}")).collect();
        if fresh.iter().any(|f| source_text.contains(f.as_str())) {
            continue;
        }
        for &u in &uses {
            let web = starts.iter().filter(|&&s| s <= u).count();
            if web >= 2 {
                edits.push((u, u + name.chars().count(), cs(&fresh[web - 2])));
            }
        }
        let kind: String = clean[m[2].unwrap()..m[3].unwrap()].iter().collect();
        let stars: String = match (m[4], m[5]) {
            (Some(a), Some(b)) => clean[a..b].iter().collect(),
            _ => String::new(),
        };
        let more: String = fresh.iter().map(|f| format!(" {kind} {stars}{f};")).collect();
        edits.push((m[1].unwrap() + 1, m[1].unwrap() + 1, cs(&more)));
        split += 1;
    }
    if split < 2 {
        return vec![];
    }
    edits.sort_by_key(|e| e.0);
    vec![(FAMILY.into(), edit(source, &edits))]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "every_value_own_local.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(body: &str) -> Vec<String> {
        let source = format!("void f(S *p) {{\n    f32 a;\n    f32 b;\n{body}}}\n");
        variants(&cs(&source), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    const RUN: &str = "    a = p->x;\n    b = a * 2.0f;\n    p->y = b;\n";

    #[test]
    fn splits_each_run() {
        let got = run(&format!("{RUN}    a = p->z;\n    b = a + p->a;\n    p->w = b;\n"));
        assert_eq!(got.len(), 1);
        assert!(got[0].contains("f32 a; f32 a_v1;") && got[0].contains("    a_v1 = p->z;\n    b_v1 = a_v1 + p->a;\n    p->w = b_v1;"), "{}", got[0]);
        assert!(got[0].contains("    a = p->x;\n    b = a * 2.0f;"), "{}", got[0]);
    }

    #[test]
    fn declines() {
        // one local, a start that reads the value, a start under a condition, a goto, a switch, an address
        for body in [
            format!("{RUN}    a = p->z;\n    p->w = a;\n"),
            format!("{RUN}    a = a + 1.0f;\n    b = b + a;\n"),
            format!("{RUN}    if (p->n) {{\n        a = p->z;\n        b = a;\n    }}\n    p->w = b;\n"),
            format!("{RUN}    if (p->n)\n        a = p->z;\n    else\n        b = 1.0f;\n    p->w = b;\n"),
            format!("{RUN}    a = p->z;\n    b = a;\n    goto out;\nout:\n    p->w = b;\n"),
            format!("{RUN}    a = p->z;\n    b = a;\n    g(&a, &b);\n"),
        ] {
            assert!(run(&body).is_empty(), "{body}");
        }
    }
}
