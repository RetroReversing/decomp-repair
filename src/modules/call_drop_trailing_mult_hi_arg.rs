//! Rust-only repair: drop a bogus trailing `MULT_HI(...)` argument from a function call.
//!
//! Right after a division by a constant (e.g. `/ 10` using `mult` + `mfhi $a2`), m2c often
//! hallucinates the leftover `$a2`/`$a3` register as an extra trailing `MULT_HI(...)` argument.
//! Dropping it (and the trailing parameter from the callee's prototype) restores the exact call
//! (exact 0-score match on A Bug's Life `func_8001DE20`, 30 instructions).
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "call_drop_trailing_mult_hi_arg",
    families: &["call_drop_trailing_mult_hi_arg"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "call_drop_trailing_mult_hi_arg";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;

    let call_re = re(&format!(
        r"\b({IDENT})\s*\(([^;\n]+),\s*MULT_HI\([^)]*\)\s*\)"
    ));
    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();

    for m in finditer(&call_re, clean, part.opening, part.end) {
        let callee = to_string(group(clean, &m, 1));
        let prefix_args = to_string(group(clean, &m, 2));
        let mut edits = vec![(
            m[0].unwrap(),
            m[1].unwrap(),
            cs(&format!("{callee}({prefix_args})")),
        )];
        // Also trim the last parameter from the callee's prototype if present
        let proto_re = re(&format!(r"\b{callee}\s*\(([^;\n]+),\s*[^,);\n]+\)\s*;"));
        for pm in finditer(&proto_re, clean, 0, part.opening) {
            let p_prefix = to_string(group(clean, &pm, 1));
            edits.push((
                pm[0].unwrap(),
                pm[1].unwrap(),
                cs(&format!("{callee}({p_prefix});")),
            ));
        }
        let cand = edit(source, &edits);
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    }

    for cand in leaked(source, name) {
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    }

    out
}

/// The end of the call's argument list, `at` just past its `(`.
fn close_paren(text: &[char], at: usize) -> Option<usize> {
    let mut depth = 1;
    for (i, &c) in text.iter().enumerate().skip(at) {
        depth += i32::from(c == '(') - i32::from(c == ')');
        if depth == 0 {
            return Some(i);
        }
    }
    None
}

/// `x`, `s.x` or `p->x`.
fn is_path(word: &str) -> bool {
    word.replace("->", ".").split('.').all(|p| {
        !p.starts_with(|c: char| c.is_ascii_digit()) && !p.is_empty() && p.chars().all(|c| c.is_alphanumeric() || c == '_')
    })
}

/// `x % 100`'s unused high half and quotient read back as arguments of the next call
/// (`f(v / 100, MULTU_HI(v, 0x51EB851F))`): the call without them. With it, the `>> 5` m2c left on the value the
/// remainder is taken of (`v = (u32) g() >> 5; .. v % 100`), which is the multiply's own shift.
fn leaked(source: &[char], name: &[char]) -> Vec<Vec<char>> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let call = re(&format!(r"\b({IDENT})\s*\("));
    let high = re(r"MULTU?_HI\s*\(");
    let quotient = re(&format!(r"^\s*{IDENT}\s*/\s*(?:0x[0-9A-Fa-f]+|[0-9]+)[Uu]?\s*$"));
    let mut edits = vec![];
    let mut dividends: Vec<String> = vec![];
    for m in finditer(&call, clean, part.opening, part.end) {
        let callee = to_string(group(clean, &m, 1));
        let open = m[1].unwrap();
        let Some(end) = close_paren(clean, open) else { continue };
        if matches!(callee.as_str(), "if" | "while" | "switch" | "for" | "return" | "MULT_HI" | "MULTU_HI") {
            continue;
        }
        let mut args = vec![];
        let (mut depth, mut from) = (0, open);
        for i in open..end {
            depth += i32::from(clean[i] == '(') - i32::from(clean[i] == ')');
            if clean[i] == ',' && depth == 0 {
                args.push((from, i));
                from = i + 1;
            }
        }
        args.push((from, end));
        let leak = |&(a, z): &(usize, usize)| {
            let arg = &clean[a..z];
            let text = to_string(arg);
            let is_high = !finditer(&high, arg, 0, arg.len()).is_empty() && text.trim().starts_with("MULT");
            is_high || !finditer(&quotient, arg, 0, arg.len()).is_empty()
        };
        let keep = args.len() - args.iter().rev().take_while(|a| leak(a)).count();
        // A quotient alone is an ordinary argument: one of those dropped is the high half itself.
        if !args[keep..].iter().any(|&(a, z)| to_string(&clean[a..z]).trim().starts_with("MULT")) {
            continue;
        }
        for &(a, z) in &args[keep..] {
            let text = to_string(&clean[a..z]);
            let first = text.split(|c: char| c == '/' || c == '(' || c == ',').map(str::trim).find(|w| !w.is_empty() && !w.starts_with("MULT"));
            // The word goes into patterns: a name or a member path, never a piece of an expression (a cast's
            // `s16) M2C_FIELD` left a bracket open and the panic lost every child of this repair).
            if let Some(word) = first.filter(|w| is_path(w)) {
                dividends.push(word.to_string());
            }
        }
        let kept = if keep == 0 { open } else { args[keep - 1].1 };
        edits.push((kept, end, vec![]));
        // The prototype that gave the callee those parameters.
        let proto = re(&format!(r"\b{callee}\s*\(([^;{{}}\n]*)\)\s*;"));
        for p in finditer(&proto, clean, 0, part.opening) {
            let params = to_string(group(clean, &p, 1));
            let list: Vec<&str> = params.split(',').collect();
            if list.len() > keep && !params.trim().is_empty() && !params.contains('(') {
                let new = if keep == 0 { "void".to_string() } else { list[..keep].join(",") };
                edits.push((p[0].unwrap(), p[1].unwrap(), cs(&format!("{callee}({new});"))));
            }
        }
    }
    if edits.is_empty() {
        return vec![];
    }
    let dropped = edit(source, &edits);
    let mut out = vec![];
    for v in &dividends {
        let Some(part) = view(&dropped, name) else { break };
        let v = &to_string(&escape(&cs(v)));
        let shifted = re(&format!(r"\b{v}\s*=\s*([^;\n]*?)\s*>>\s*(?:0x[0-9A-Fa-f]+|[0-9]+)\s*;"));
        let Some(m) = finditer(&shifted, &part.clean, part.opening, part.end).into_iter().next() else { continue };
        // Read only as the value divided.
        let read = re(&format!(r"\b{v}\b(\s*[%/])?"));
        let others = finditer(&read, &part.clean, part.opening, part.end)
            .into_iter()
            .filter(|h| h[0].unwrap() != m[0].unwrap() && h[2].is_none())
            .count();
        // (its declaration)
        if others > 1 {
            continue;
        }
        let value = to_string(group(&part.clean, &m, 1));
        out.push(edit(&dropped, &[(m[0].unwrap(), m[1].unwrap(), cs(&format!("{v} = {value};")))]));
    }
    out.push(dropped);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "call_drop_trailing_mult_hi_arg.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drops_a_leaked_quotient_and_its_shift() {
        let src = cs("u32 g();\nvoid func(void) {\n    u32 v;\n    v = ((u32) (g())) >> 5;\n    h(v % 100);\n    h(g(v / 100, MULTU_HI(v, 0x51EB851F)) % 360);\n}\n");
        let res: Vec<String> = variants(&src, &cs("func")).iter().map(|(_, t)| to_string(t)).collect();
        assert!(res.iter().any(|s| s.contains("v = ((u32) (g()));") && s.contains("h(g() % 360);")), "{res:?}");
        let plain = cs("void func(s32 a) {\n    h(a / 100);\n}\n");
        assert!(variants(&plain, &cs("func")).is_empty());
    }

    #[test]
    fn a_dropped_cast_expression_is_not_a_dividend() {
        let src = cs("void func(s16 *p) {\n    h(MULTU_HI((s16) p[1], 0x51EB851F));\n}\n");
        let res = variants(&src, &cs("func"));
        assert!(res.iter().any(|(_, t)| to_string(t).contains("h();")), "{:?}", res.len());
    }

    #[test]
    fn drops_trailing_mult_hi_arg() {
        let src = cs(
            "void foo(s8 *, void *, s32);\nvoid func(s8 *a, void *b, s32 x) {\n    foo(a, b, MULT_HI(x, 0x66666667));\n}\n",
        );
        let res = variants(&src, &cs("func"));
        assert!(res.iter().any(|(_, t)| {
            let s = to_string(t);
            s.contains("void foo(s8 *, void *);") && s.contains("foo(a, b);")
        }));
    }
}
