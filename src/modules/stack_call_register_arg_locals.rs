//! Rust-only repair: a call with stack arguments (five or more) whose register arguments read struct fields,
//! with those reads staged in block-scoped locals: `{ s32 a = R.m0, b = R.m4; f(buf, fmt, a, b, R.m8); }`.
//!
//! A 205-instruction N64 status-line builder (SN64 GCC 2.8.1, `-G0 -mips3 -O2`) printed three fields of one record
//! with `sprintfToBuffer(buf, fmt, R.m0, R.m4, R.m8)` in two `switch` arms. Written inline, the format string's
//! `lui $a1` came after the record's `lui/lw/addiu` base; the target had it right after the base's `lui`. Staging the
//! two register-argument field reads in locals of a block around the call moved it there in both arms (120 -> 0; one
//! arm alone was 60, so the child stages every such call at once). Hypothesis, not checked in sched.c: the locals'
//! copies into `$a2`/`$a3` change the first scheduler's dependence chains around the fifth argument's stack store.
//! No other family stages a call's field arguments. Children: every qualifying call with its register-argument field
//! reads staged; every qualifying call with all its field reads staged; and each call alone (register reads).
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re, re_m};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "stack_call_register_arg_locals",
    families: &["stack_call_register_arg_locals"],
    needs: &["source", "name"],
    order: 90,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "stack_call_register_arg_locals";
const IDENT: &str = r"[A-Za-z_]\w*";
const TYPES: &str = r"(?:f32|f64|float|double|s8|u8|s16|u16|s32|u32|s64|u64|int|long|short|char|void|[A-Za-z_]\w*)";

type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

/// The arguments of a call, split at top-level commas (None when the brackets do not balance).
fn split_args(text: &str) -> Option<Vec<String>> {
    let (mut depth, mut cur, mut out) = (0i32, String::new(), vec![]);
    for c in text.chars() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            ',' if depth == 0 => {
                out.push(cur.trim().to_string());
                cur.clear();
                continue;
            }
            _ => {}
        }
        if depth < 0 {
            return None;
        }
        cur.push(c);
    }
    if depth != 0 {
        return None;
    }
    if !cur.trim().is_empty() {
        out.push(cur.trim().to_string());
    }
    Some(out)
}

/// The declared type of a field read `X.f` / `X->f` (`f`'s member declaration in the source), or None.
fn field_type(source: &[char], arg: &str) -> Option<String> {
    let a = cs(arg);
    let m = finditer(&re(&format!(r"^{IDENT}(?:\.|->)({IDENT})$")), &a, 0, a.len()).into_iter().next()?;
    let field = s(&a[m[2]?..m[3]?]);
    let decl = re(&format!(r"(?<![\w.>])({TYPES}(?:\s*\*)*)\s*\b{field}\s*;"));
    let hit = finditer(&decl, source, 0, source.len()).into_iter().next()?;
    let ty = s(&source[hit[2].unwrap()..hit[3].unwrap()]);
    let ty = ty.split_whitespace().collect::<Vec<_>>().join(" ");
    if ty == "return" || ty == "void" || ty == "struct" {
        return None;
    }
    Some(ty)
}

struct Site {
    start: usize,
    end: usize,
    indent: String,
    callee: String,
    args: Vec<String>,
    /// (argument index, type) of each field read
    fields: Vec<(usize, String)>,
}

fn staged(site: &Site, body: &[char], register_only: bool) -> Option<String> {
    let picked: Vec<&(usize, String)> = site.fields.iter().filter(|(i, _)| !register_only || *i < 4).collect();
    if picked.is_empty() {
        return None;
    }
    let mut args = site.args.clone();
    let mut decls = vec![];
    for (i, ty) in picked {
        let mut local = format!("arg{i}");
        while !finditer(&re(&format!(r"(?<![\w.>]){local}\b")), body, 0, body.len()).is_empty() {
            local.push('_');
        }
        decls.push(format!("{ty} {local} = {};", args[*i]));
        args[*i] = local;
    }
    let ind = &site.indent;
    Some(format!("{ind}{{\n{ind}    {}\n{ind}    {}({});\n{ind}}}", decls.join(&format!("\n{ind}    ")), site.callee, args.join(", ")))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let body = &clean[part.opening..part.end];
    let call = re_m(&format!(r"^([ \t]*)({IDENT})\s*\(([^;\n]*)\)\s*;[ \t]*$"));
    let mut sites = vec![];
    for m in finditer(&call, clean, part.opening, part.end) {
        let g = |k: usize| -> String { s(&source[m[2 * k].unwrap()..m[2 * k + 1].unwrap()]) };
        let callee = g(2);
        if ["if", "while", "for", "switch", "return", "sizeof"].contains(&callee.as_str()) {
            continue;
        }
        let Some(args) = split_args(&g(3)) else { continue };
        if args.len() < 5 {
            continue;
        }
        let fields: Vec<(usize, String)> =
            args.iter().enumerate().filter_map(|(i, a)| field_type(source, a).map(|t| (i, t))).collect();
        if !fields.iter().any(|(i, _)| *i < 4) {
            continue;
        }
        sites.push(Site { start: m[0].unwrap(), end: m[1].unwrap(), indent: g(1), callee, args, fields });
    }
    let mut out: Vec<(Text, Text)> = vec![];
    let mut seen = std::collections::HashSet::new();
    let mut push = |edits: Vec<(usize, usize, Text)>, out: &mut Vec<(Text, Text)>| {
        if edits.is_empty() {
            return;
        }
        let cand = edit(source, &edits);
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    };
    for register_only in [true, false] {
        let edits = sites
            .iter()
            .filter_map(|site| staged(site, body, register_only).map(|t| (site.start, site.end, cs(&t))))
            .collect();
        push(edits, &mut out);
    }
    if sites.len() > 1 {
        for site in &sites {
            if let Some(t) = staged(site, body, true) {
                push(vec![(site.start, site.end, cs(&t))], &mut out);
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stack_call_register_arg_locals.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "typedef struct { s32 m0; s32 m4; s32 m8; } Rec;\nextern Rec R;\nvoid f(void) {\n    char b[8];\n    switch (k) {\n    case 1:\n        out(b, F, R.m0, R.m4, R.m8);\n        break;\n    case 2:\n        out(b, F, R.m0, R.m4, R.m8);\n        out(b, G, R.m4);\n        break;\n    }\n}\n";

    #[test]
    fn stages_register_field_reads_of_every_stack_call() {
        let res = variants(&cs(SRC), &cs("f"));
        assert_eq!(res.len(), 4);
        let all = s(&res[0].1);
        let block = "        {\n            s32 arg2 = R.m0;\n            s32 arg3 = R.m4;\n            out(b, F, arg2, arg3, R.m8);\n        }\n";
        assert_eq!(all.matches(block).count(), 2, "{all}");
        assert!(all.contains("        out(b, G, R.m4);\n"), "{all}");
        let wide = s(&res[1].1);
        assert!(wide.contains("            s32 arg4 = R.m8;\n            out(b, F, arg2, arg3, arg4);\n"), "{wide}");
        assert_eq!(s(&res[2].1).matches(block).count(), 1);
    }

    #[test]
    fn needs_a_stack_argument_and_a_typed_register_field() {
        let four = "typedef struct { s32 m0; s32 m4; } Rec;\nvoid f(void) {\n    out(b, F, R.m0, R.m4);\n}\n";
        assert!(variants(&cs(four), &cs("f")).is_empty());
        let untyped = "void f(void) {\n    out(b, F, R.m0, R.m4, R.m8);\n}\n";
        assert!(variants(&cs(untyped), &cs("f")).is_empty());
    }
}
