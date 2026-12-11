//! Name the byte row in repeated stores to parallel arrays sharing one index.
//! SN GCC can then schedule each computed row and its store as a pair.

use super::arm_flow_kit::{matching, units};
use super::csource::find;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, rstrip, span, Edit};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "staged_row_store_run",
    families: &["staged_row_store_run"],
    needs: &["source", "name"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|[0-9]+)";
const MACROS: &[&str] = &[
    "#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))",
    "#define M2C_FIELD(expr, type_ptr, offset) (((struct { __typeof__(*(type_ptr)0) v; } *)((s8 *)(expr) + (offset)))->v)",
];

fn text(s: &[char]) -> String {
    s.iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let Some((start, _)) = find(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let Some(close) = matching(clean, part.opening) else {
        return vec![];
    };
    let prefix = &clean[..start];
    if !prefix
        .split(|&c| c == '\n')
        .any(|line| MACROS.iter().any(|m| line == cs(m)))
    {
        return vec![];
    }
    let Some(row) = ["row", "store_row"]
        .into_iter()
        .find(|name| re(&format!(r"\b{name}\b")).search(clean, 0).is_none())
    else {
        return vec![];
    };
    // Place the new local after the existing leading declarations, where it
    // stays in C89 declaration order and leaves their relative order intact.
    let plain_decl = re(&format!(
        r"^{IDENT}[ \t]+(?:\*[ \t]*)*{IDENT}(?:\s*\[[0-9]+\])?\s*;$"
    ));
    let Some(top) = units(clean, part.opening + 1, close) else {
        return vec![];
    };
    let declaration_at = top
        .iter()
        .take_while(|&&(a, b)| plain_decl.match_at(&clean[a..b], 0).is_some())
        .last()
        .map_or(part.opening + 1, |&(_, b)| b);
    let declaration = (
        declaration_at,
        declaration_at,
        cs(&format!("\n    char *{row};")),
    );
    let field = re_m(&format!(
        r"^([ \t]*)M2C_FIELD\s*\(\s*\(\s*({IDENT})\s*\+\s*({IDENT})\s*\)\s*,\s*(s16|u16|s32|u32)\s*\*\s*,\s*({NUMBER})\s*\)\s*=\s*({IDENT}|-?{NUMBER})\s*;"
    ));
    let stores = finditer(&field, clean, part.opening + 1, close);
    let mut runs: Vec<Edit> = Vec::new();
    let mut next = 0;
    while let Some(first) = stores.get(next) {
        let (start, end) = span(first, 0);
        next += 1;
        if !matches!(
            rstrip(&clean[part.opening..start]).last(),
            Some(';' | '{' | '}')
        ) {
            continue;
        }
        let index = text(group(clean, first, 2));
        let local = re_m(&format!(r"^[ \t]*s32\s+{index}\s*;"));
        if local.search(part.body(), 0).is_none() {
            continue;
        }
        let indent = group(clean, first, 1);
        let mut stop = end;
        let mut run = vec![first];
        while let Some(m) = stores.get(next) {
            let (a, b) = span(m, 0);
            if group(clean, m, 1) != indent
                || group(clean, m, 2) != group(clean, first, 2)
                || clean[stop..a].iter().any(|c| !c.is_whitespace())
            {
                break;
            }
            run.push(m);
            stop = b;
            next += 1;
        }
        if run.len() < 2 {
            continue;
        }
        let indent = text(indent);
        let mut code = Vec::new();
        for m in run {
            let base = text(group(clean, m, 3));
            let array = re_m(&format!(r"^[ \t]*extern\s+char\s+{base}\s*\[\s*\]\s*;"));
            let shadow = re_m(&format!(
                r"^[ \t]*{IDENT}[ \t]+(?:\*[ \t]*)*{base}\s*(?:;|=|\[)"
            ));
            if array.search(prefix, 0).is_none() || shadow.search(part.body(), 0).is_some() {
                code.clear();
                break;
            }
            let kind = text(group(clean, m, 4));
            let offset = text(group(clean, m, 5));
            let value = text(group(clean, m, 6));
            code.push(format!("{indent}{row} = {base} + {index};\n{indent}*({kind} *)({row} + {offset}) = {value};"));
        }
        if !code.is_empty() {
            runs.push((start, stop, cs(&code.join("\n"))));
            if runs.len() == 8 {
                break;
            }
        }
    }
    let mut out = Vec::new();
    if runs.len() > 1 {
        let mut all = runs.clone();
        all.push(declaration.clone());
        out.push((cs(REPAIR_META.module), edit(source, &all)));
    }
    out.extend(runs.into_iter().map(|run| {
        (
            cs(REPAIR_META.module),
            edit(source, &[declaration.clone(), run]),
        )
    }));
    out
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "staged_row_store_run.variants" => {
            let v = variants(&text(args[0]), &text(args[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seed() -> String {
        format!("{}\nextern char left[];\nextern char right[];\nvoid f(s32 count) {{\n    s32 offset;\n    offset = count * 16;\n    M2C_FIELD((offset + left), s32 *, 4) = 0;\n    M2C_FIELD((offset + right), s32 *, 4) = 1;\n}}\n",MACROS[0])
    }

    #[test]
    fn stages_two_rows_with_one_local() {
        let out = variants(&cs(&seed()), &cs("f"));
        assert_eq!(out.len(), 1);
        let t = text(&out[0].1);
        assert!(t.contains("s32 offset;\n    char *row;\n    offset = count * 16;"));
        assert!(t.contains("row = left + offset;\n    *(s32 *)(row + 4) = 0;\n    row = right + offset;\n    *(s32 *)(row + 4) = 1;"));
    }

    #[test]
    fn rejects_wide_array_and_split_run() {
        assert!(variants(&cs(&seed().replace("char right", "s32 right")), &cs("f")).is_empty());
        assert!(variants(
            &cs(&seed().replace(
                "    M2C_FIELD((offset + right)",
                "    finish();\n    M2C_FIELD((offset + right)"
            )),
            &cs("f")
        )
        .is_empty());
    }
}
