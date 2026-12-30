//! Rust-only repair: sink a 0-arg void call `func();` past 1–3 consecutive constant global stores.
//!
//! When m2c emits `func_80014D54(); D_801C4694 = 1; D_800846CC = 1;` in the opposite order of the
//! original source, sinking the call past the following constant global stores restores the exact
//! `jal` position (exact 0-score match on A Bug's Life `func_80014758`).
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::mirror_local_drop::unseen_local;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "void_call_sink_past_const_stores",
    families: &["void_call_sink_past_const_stores"],
    needs: &["source", "name", "asm"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "void_call_sink_past_const_stores";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

/// Whether the listing stores every one of `symbols` between the call before a call of `callee` and that call, its
/// delay slot included.
fn stored_before(asm: &[char], callee: &str, symbols: &[String]) -> bool {
    let listing: String = asm.iter().collect();
    let lines: Vec<String> = listing.lines().filter_map(super::call_arity_from_registers::instruction).collect();
    let call = |l: &str| ["jal", "bl"].contains(&l.split_whitespace().next().unwrap_or(""));
    let mut from = 0;
    for (k, line) in lines.iter().enumerate() {
        if !call(line) {
            continue;
        }
        let segment = &lines[from..lines.len().min(k + 2)];
        from = k + 2;
        let stored = |s: &String| {
            segment.iter().any(|l| l.starts_with('s') && [format!("%lo({s})"), format!(" {s}@"), format!("({s})")].iter().any(|n| l.contains(n.as_str())))
        };
        if line.split_whitespace().nth(1) == Some(callee) && symbols.iter().all(stored) {
            return true;
        }
    }
    false
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;

    let call_re = re(&format!(r"([ \t]*)({IDENT})\s*\(\s*\)\s*;\n"));
    let store_re = re(&format!(r"([ \t]*{IDENT}\s*=\s*(?:0x[0-9A-Fa-f]+|-?[0-9]+)\s*;\n)"));

    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    let mut push = |cand: Vec<char>| {
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    };

    for m in finditer(&call_re, clean, part.opening, part.end) {
        let call_start = m[0].unwrap();
        // the call is its own statement: under an unbraced `if` the stores would take its place
        if !matches!(clean[..call_start].iter().rev().find(|c| !c.is_whitespace()), Some('{' | '}' | ';' | ':')) {
            continue;
        }
        let call_end = m[1].unwrap();
        let call_text = to_string(&source[call_start..call_end]);

        let mut cursor = call_end;
        let mut stores = vec![];
        for _ in 0..3 {
            let matches = finditer(&store_re, clean, cursor, part.end);
            let Some(sm) = matches.first() else {
                break;
            };
            if sm[0].unwrap() != cursor {
                break;
            }
            let st_end = sm[1].unwrap();
            stores.push(to_string(group(clean, sm, 1)));
            cursor = st_end;
            let callee = to_string(group(clean, &m, 2));
            let symbols: Vec<String> = stores.iter().filter_map(|s| s.split('=').next().map(|n| n.trim().to_string())).collect();
            let shared: Vec<String> = symbols.iter().filter(|s| !unseen_local(&part, &cs(s))).cloned().collect();
            if !shared.is_empty() && !stored_before(asm, &callee, &shared) {
                break;
            }
            let mut repl = stores.join("");
            repl.push_str(&call_text);
            push(edit(source, &[(call_start, cursor, cs(&repl))]));
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "void_call_sink_past_const_stores.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &if a.len() > 2 { text(a[2]) } else { vec![] });
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sinks_void_call_past_const_stores() {
        let src = cs(
            "void func(void) {\n    foo();\n    D_1 = 1;\n    D_2 = 1;\n}\n",
        );
        let asm = cs("sw $t0, %lo(D_1)($at)\nsw $t0, %lo(D_2)($at)\njal foo\nnop\n");
        for gone in ["", "jal foo\nnop\nsw $t0, %lo(D_1)($at)\nsw $t0, %lo(D_2)($at)\n"] {
            assert!(variants(&src, &cs("func"), &cs(gone)).is_empty(), "{gone}");
        }
        let res = variants(&src, &cs("func"), &asm);
        assert!(res.iter().any(|(_, t)| to_string(t).contains("D_1 = 1;\n    D_2 = 1;\n    foo();")));
    }
    #[test]
    fn a_local_nothing_points_at_crosses_the_call() {
        let made = |src: &str| variants(&cs(src), &cs("f"), &[]).len();
        assert_eq!(made("void f(void) {\n    s32 v;\n\n    g();\n    v = 1;\n    h(v);\n}\n"), 1);
        assert_eq!(made("void f(void) {\n    s32 v;\n\n    g();\n    v = 1;\n    h(&v);\n}\n"), 0);
        assert_eq!(made("void f(s32 a) {\n    s32 v;\n\n    if (a)\n    g();\n    v = 1;\n    h(v);\n}\n"), 0);
    }
}
