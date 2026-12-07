//! A call argument that is another call's result plus or minus a constant (`F(G(s) + 0x55, 0x1E, t);`), computed in
//! a local on its own line and the call put on the next line inside `do { } while (0)`:
//!
//! ```c
//! { s32 sum = G(s) + 0x55;
//!     do { F(sum, 0x1E, t); } while (0); }
//! ```
//!
//! IDO 7.1 `-O2` (a C++ game's print calls): ugen emits the sum under the earlier line's `.loc`, and as1 then schedules
//! it between the `lui`/`addiu` of the next argument's address (`lui a2; addiu a0,v0,0x55; addiu a2,a2,%lo`), where
//! the plain call keeps the address pair together. Both halves are needed: on one line the `.loc` never changes, and
//! without the new statement scope uopt sinks the sum back into the call (a display routine, 40 -> 0). Why the fence
//! keeps the sum where it was written is a hypothesis; the line dependence is measured.
//!
//! Children: every site at once, then each site alone.
use super::integer_repair_support::{split_args, view, IDENT, NUMBER};
use super::pattern_repairs::{close_paren, finditer, re, slice};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "call_result_sum_line_fence",
    families: &["call_result_sum_line_fence"],
    needs: &["source", "name"],
    order: 166,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "call_result_sum_line_fence";
const LIMIT: usize = 12;
const KEYWORDS: &[&str] = &["if", "while", "for", "switch", "return", "sizeof", "do", "else", "case"];

type Text = Vec<char>;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn trim(t: &[char]) -> &[char] {
    let mut a = 0;
    let mut b = t.len();
    while a < b && t[a].is_whitespace() {
        a += 1;
    }
    while b > a && t[b - 1].is_whitespace() {
        b -= 1;
    }
    &t[a..b]
}

/// An argument `G(...) + K` or `G(...) - K` with no assignment or increment inside the call.
fn sum_of_call(arg: &[char]) -> bool {
    let arg = trim(arg);
    let Some(m) = re(&format!(r"{IDENT}\s*\(")).match_at(arg, 0) else { return false };
    let callee = st(trim(&arg[..m[1].unwrap() - 1]));
    if KEYWORDS.contains(&callee.as_str()) {
        return false;
    }
    let Some(end) = close_paren(arg, m[1].unwrap() - 1) else { return false };
    let inner = &arg[m[1].unwrap()..end - 1];
    if re(r"\+\+|--|(?<![=!<>])=(?!=)").search(inner, 0).is_some() {
        return false;
    }
    let tail = &arg[end..];
    re(&format!(r"^\s*[-+]\s*{NUMBER}\s*$")).search(tail, 0).is_some()
}

/// A call statement in the body: (start, end after `;`, args start, args end, argument index).
type Site = (usize, usize, usize, usize, usize);

fn sites(clean: &[char], opening: usize, end: usize) -> Vec<Site> {
    let mut out = vec![];
    for m in finditer(&re(&format!(r"{IDENT}\s*\(")), clean, opening + 1, end) {
        let start = m[0].unwrap();
        if start > 0 && (clean[start - 1].is_alphanumeric() || clean[start - 1] == '_') {
            continue;
        }
        let callee = st(trim(&clean[start..m[1].unwrap() - 1]));
        if KEYWORDS.contains(&callee.as_str()) {
            continue;
        }
        // a statement start: the previous non-blank character ends a statement or opens a block
        let before = clean[opening..start].iter().rev().find(|c| !c.is_whitespace());
        if !matches!(before, Some(';') | Some('{') | Some('}')) {
            continue;
        }
        let open = m[1].unwrap() - 1;
        let Some(close) = close_paren(clean, open) else { continue };
        let mut semi = close;
        while semi < end && clean[semi].is_whitespace() {
            semi += 1;
        }
        if clean.get(semi) != Some(&';') {
            continue;
        }
        let args = &clean[open + 1..close - 1];
        for (i, (a, b)) in split_args(args).into_iter().enumerate() {
            if sum_of_call(&args[a..b]) {
                out.push((start, semi + 1, open + 1, close - 1, i));
                break;
            }
        }
    }
    out
}

fn fresh(clean: &[char]) -> Option<&'static str> {
    ["sum", "sum_", "csum", "callsum"].into_iter().find(|n| re(&format!(r"\b{n}\b")).search(clean, 0).is_none())
}

fn indent_of(source: &[char], at: usize) -> Text {
    let line = source[..at].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    source[line..at].iter().take_while(|c| **c == ' ' || **c == '\t').copied().collect()
}

fn rewrite(source: &[char], site: &Site, local: &str) -> Text {
    let (start, stop, a0, a1, index) = *site;
    let args = &source[a0..a1];
    let spans = split_args(args);
    let (sa, sb) = spans[index];
    let sum = trim(&args[sa..sb]).to_vec();
    let mut call = slice(source, start, a0 + sa).to_vec();
    call.extend(cs(local));
    call.extend_from_slice(slice(source, a0 + sb, stop));
    let indent = st(&indent_of(source, start));
    let mut text = cs(&format!("{{ s32 {local} = "));
    text.extend(sum);
    text.extend(cs(&format!(";\n{indent}    do {{ ")));
    text.extend(call);
    text.extend(cs(" } while (0); }"));
    text
}

fn apply(source: &[char], chosen: &[Site], local: &str) -> Text {
    let mut out = source.to_vec();
    for site in chosen.iter().rev() {
        let text = rewrite(source, site, local);
        out.splice(site.0..site.1, text);
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let found: Vec<Site> = sites(&part.clean, part.opening, part.end).into_iter().take(LIMIT).collect();
    if found.is_empty() {
        return vec![];
    }
    let Some(local) = fresh(&part.clean) else { return vec![] };
    let mut children: Vec<Text> = vec![apply(source, &found, local)];
    if found.len() > 1 {
        for site in &found {
            children.push(apply(source, std::slice::from_ref(site), local));
        }
    }
    let mut seen: Vec<Text> = vec![];
    for c in children {
        if c != source && !seen.contains(&c) {
            seen.push(c);
        }
    }
    seen.into_iter().map(|c| (cs(FAMILY), c)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "call_result_sum_line_fence.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "void draw(void *arg0) {\n    print(0x50, 0x1E, &D_80323984);\n    print(width(&D_80323984) + 0x55, 0x1E, &D_8032399C);\n    print(0x55, 0x14, &D_803239A8);\n    print(width(&D_803239A8) + 0x55, 0x14, &D_803239C0);\n    if (x) {}\n}\n";

    fn texts() -> Vec<String> {
        variants(&cs(SRC), &cs("draw")).into_iter().map(|(_, t)| st(&t)).collect()
    }

    #[test]
    fn hoists_every_sum_onto_its_own_line_and_fences_the_call() {
        let all = &texts()[0];
        assert!(all.contains(
            "    { s32 sum = width(&D_80323984) + 0x55;\n        do { print(sum, 0x1E, &D_8032399C); } while (0); }\n"
        ));
        assert!(all.contains(
            "    { s32 sum = width(&D_803239A8) + 0x55;\n        do { print(sum, 0x14, &D_803239C0); } while (0); }\n"
        ));
        assert!(all.contains("    print(0x50, 0x1E, &D_80323984);\n"));
    }

    #[test]
    fn offers_each_site_alone() {
        let t = texts();
        assert_eq!(t.len(), 3);
        assert!(t[1].contains("do { print(sum, 0x1E") && t[1].contains("print(width(&D_803239A8) + 0x55, 0x14"));
        assert!(t[2].contains("do { print(sum, 0x14") && t[2].contains("print(width(&D_80323984) + 0x55, 0x1E"));
    }

    #[test]
    fn leaves_other_calls_and_assignments_alone() {
        let src = "void f(void) {\n    x = g(a) + 1;\n    h(g(a = 1) + 2);\n    if (g(a) + 1) {}\n    h(g(a) * 2);\n}\n";
        assert!(variants(&cs(src), &cs("f")).is_empty());
    }
}
