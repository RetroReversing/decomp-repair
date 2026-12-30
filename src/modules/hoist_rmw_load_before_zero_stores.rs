//! Rust-only repair: hoist a read-modify-write field load before sibling zero-stores.
//!
//! When target loads `lw $a0, 0x8($v1)` before zeroing sibling fields (`0x0`, `0x4`, `0xC`)
//! and stores the masked result last (`p->m8 = p->m8 & ~0x17;`), hoisting
//! `s32 __rmw_val = p->m8;` before the zero-stores matches the exact schedule.
use super::integer_repair_support::{view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "hoist_rmw_load_before_zero_stores",
    families: &["hoist_rmw_load_before_zero_stores"],
    needs: &["source", "name"],
    order: 89,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "hoist_rmw_load_before_zero_stores";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let body = to_string(&clean[part.opening..part.end]);
    if body.contains("__rmw_val") {
        return vec![];
    }
    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    let mut push = |cand: Vec<char>| {
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    };

    // Find `M2C_FIELD(PTR, s32 *, OFF) = ... M2C_FIELD(PTR, s32 *, OFF) (&|\|) MASK;`
    // or `PTR->FIELD = ... PTR->FIELD (&|\|) MASK;` preceded by at least two `= 0;` stores.
    let zero_store_re = re(&format!(
        r"(?:M2C_FIELD\({IDENT},\s*[^,]+,\s*[^)]+\)|\(\(\([^)]+\)\s*{IDENT}\)->{IDENT}\)|{IDENT}->{IDENT})\s*=\s*0\s*;"
    ));
    let zero_matches = finditer(&zero_store_re, clean, part.opening, part.end);
    if zero_matches.len() < 2 {
        return vec![];
    }
    let last_zero_end = zero_matches.last().unwrap()[1].unwrap();

    let rmw_re = re(
        r"((?:M2C_FIELD\([^)]+\)|\(\(\([^)]+\)\s*[A-Za-z_][A-Za-z0-9_]*\)->[A-Za-z_][A-Za-z0-9_]*\)|[A-Za-z_][A-Za-z0-9_]*->[A-Za-z_][A-Za-z0-9_]*))\s*=\s*(?:\(s32\)\s*)?\(?\s*\1\s*(&|\|)\s*([^;\n)]+)\)?\s*;",
    );
    for m in finditer(&rmw_re, clean, last_zero_end, part.end) {
        let lhs = to_string(group(clean, &m, 1));
        let op = to_string(group(clean, &m, 2));
        let mask = to_string(group(clean, &m, 3)).trim().to_string();
        // the load moves up only through straight statements: no block, label or call, and its pointer not set there
        let at = m[0].unwrap();
        let stop = re(r"[{}:]|(?<!\w)(?!(?:M2C_FIELD|M2C_BITWISE|sizeof)\b)[A-Za-z_]\w*\s*\(").find_all(&clean[last_zero_end.min(at)..at]).len();
        let lead = &clean[..at];
        let block = re(r"[{}:]|(?<!\w)(?!(?:M2C_FIELD|M2C_BITWISE|sizeof)\b)[A-Za-z_]\w*\s*\(").find_all(lead).last().map_or(part.opening, |h| h[1].unwrap());
        let Some(first_zero_start) = zero_matches.iter().map(|z| z[0].unwrap()).find(|&z| z >= block && z < at) else { continue };
        if stop > 0 || zero_matches.iter().filter(|z| z[0].unwrap() >= block && z[0].unwrap() < at).count() < 2 {
            continue;
        }
        let pointer = re(r"^(?:M2C_FIELD\(|\(\(\([^)]+\)\s*)?([A-Za-z_]\w*)").match_at(&cs(&lhs), 0).map_or(lhs.clone(), |h| to_string(group(&cs(&lhs), &h, 1)));
        let moved = &clean[first_zero_start..at];
        let field = to_string(&crate::modules::escape(&cs(&lhs)));
        if re(&format!(r"(?<![\w.>]){pointer}\s*(?:(?:[-+*/%&|^]|<<|>>)?=(?!=)|\+\+|--)")).search(moved, 0).is_some()
            || re(&format!(r"{field}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)")).search(moved, 0).is_some()
        {
            continue;
        }
        let mut cand = String::new();
        cand.push_str(&to_string(&source[..first_zero_start]));
        cand.push_str(&format!("{{ s32 __rmw_val = {lhs}; "));
        cand.push_str(&to_string(&source[first_zero_start..m[0].unwrap()]));
        cand.push_str(&format!("{lhs} = __rmw_val {op} {mask}; }}"));
        cand.push_str(&to_string(&source[m[1].unwrap()..]));
        push(cs(&cand));
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "hoist_rmw_load_before_zero_stores.variants" => {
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
    fn hoists_rmw_load_before_sibling_zero_stores() {
        let src = cs(
            "void func(Rec *p) {\n    p->m0 = 0;\n    p->m4 = 0;\n    p->mC = 0;\n    p->m8 = p->m8 & ~0x17;\n}\n",
        );
        let res = variants(&src, &cs("func"));
        assert!(res.iter().any(|(_, t)| {
            let s = to_string(t);
            s.contains("s32 __rmw_val = p->m8;") && s.contains("p->m8 = __rmw_val & ~0x17;")
        }));
    }
    #[test]
    fn a_load_does_not_cross_a_call_or_a_block() {
        for between in ["g(p);", "if (x) {\n    }"] {
            let src = format!("void func(Rec *p) {{\n    p->m0 = 0;\n    p->m4 = 0;\n    {between}\n    p->m8 = p->m8 & ~0x17;\n}}\n");
            assert!(variants(&cs(&src), &cs("func")).is_empty(), "{between}");
        }
    }
    #[test]
    fn the_pointer_may_be_set_ahead_of_the_stores() {
        let made = |between: &str| variants(&cs(&format!("void func(void) {{\n    p = D_1;\n    p->m0 = 0;\n    p->m4 = 0;\n{between}    p->m8 = p->m8 & ~0x17;\n}}\n")), &cs("func")).len();
        assert!(made("") > 0);
        assert_eq!(made("    p = D_2;\n"), 0);
        assert_eq!(made("    p->m8 = x;\n"), 0);
    }
}
