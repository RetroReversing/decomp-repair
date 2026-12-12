//! uninit_declaration_hoist: move an uninitialized local declaration ahead of earlier initialized
//! declarations in a function's leading declaration block.
//!
//! Existing declaration-order families (`declaration_front`, `byte_spill_declaration_order`,
//! `ido_sp_declaration_order`) stop scanning the leading declaration block at the first line
//! containing `=`, so a function whose first declaration is initialized (e.g. `u8 *home = &arg0;`
//! followed by `s32 idx;`) gets zero declaration-order proposals. Moving an uninitialized
//! declaration ahead of an earlier initialized declaration preserves C semantics and evaluation
//! order while changing local stack-slot / pseudo allocation order.
//!
//! Measured on IDO 7.1 (`-O2 -mips2 -G 0 -non_shared -Xcpluscomm -Wab,-r4300_mul -woff 649,838,712`),
//! moving `s32 idx;` ahead of `u8 *home = &arg0;` shifted `idx`'s spill slot across a call from
//! `0x18($sp)` to `0x1c($sp)` (2 stack rows -> 0, exact match).
use super::csource::find;
use super::declaration_front::is_declaration;
use super::{cs, RustRepairMeta};

const FAMILY: &str = "uninit_declaration_hoist";
const LIMIT: usize = 24;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 162,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const KEYWORDS: &[&str] = &[
    "return", "goto", "break", "continue", "case", "default", "if", "else", "for", "while", "do",
    "switch", "typedef", "extern",
];

fn is_ident(w: &str) -> bool {
    let mut chars = w.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    (first.is_ascii_alphabetic() || first == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// An initialized local declaration line: `T name = expr;` or `T *name = expr;`.
/// Rejects assignments (`x = 1;`, `p->x = 1;`, `a[i] = 1;`, `*p = 1;`), comparisons (`==`),
/// compound assignments (`+=`), and control-flow lines.
fn is_init_declaration(line: &str) -> bool {
    let t = line.trim();
    if !t.ends_with(';') || t.contains('{') || t.contains('}') {
        return false;
    }
    let Some(eq) = t.find('=') else {
        return false;
    };
    // Reject `==`, `!=`, `<=`, `>=`, `+=`, `-=`, etc.
    if t[eq + 1..].starts_with('=') {
        return false;
    }
    let lhs = t[..eq].trim();
    if lhs.is_empty()
        || lhs.ends_with(['!', '<', '>', '+', '-', '*', '/', '%', '&', '|', '^'])
        || lhs.starts_with('*')
        || lhs.contains(['(', ')', '.', '[', ']', ','])
        || lhs.contains("->")
    {
        return false;
    }
    let words: Vec<&str> = lhs
        .split(|c: char| c.is_whitespace() || c == '*')
        .filter(|w| !w.is_empty())
        .collect();
    if words.len() < 2 || KEYWORDS.contains(&words[0]) {
        return false;
    }
    words.iter().all(|w| is_ident(w))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DeclKind {
    Uninit,
    Init,
}

/// Scan the function's leading declaration block, allowing both uninitialized and initialized
/// single-line declarations. Returns `(lines, start_idx, kinds)` where `kinds[i]` describes
/// `lines[start_idx + i]`.
fn mixed_declaration_block(body: &str) -> Option<(Vec<String>, usize, Vec<DeclKind>)> {
    let lines: Vec<String> = body.split_inclusive('\n').map(|s| s.to_string()).collect();
    let open = lines.iter().position(|l| l.contains('{'))?;
    let mut a = open + 1;
    while a < lines.len() && lines[a].trim().is_empty() {
        a += 1;
    }
    let mut kinds = Vec::new();
    let mut b = a;
    while b < lines.len() {
        if is_declaration(&lines[b]) {
            kinds.push(DeclKind::Uninit);
            b += 1;
        } else if is_init_declaration(&lines[b]) {
            kinds.push(DeclKind::Init);
            b += 1;
        } else {
            break;
        }
    }
    if kinds.len() < 2 {
        return None;
    }
    Some((lines, a, kinds))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((s, e)) = find(source, name) else {
        return vec![];
    };
    let body: String = source[s..e].iter().collect();
    let Some((lines, a, kinds)) = mixed_declaration_block(&body) else {
        return vec![];
    };

    let mut out: Vec<(Vec<char>, Vec<char>)> = Vec::new();
    for k in 1..kinds.len() {
        if kinds[k] != DeclKind::Uninit {
            continue;
        }
        // Only emit when at least one earlier declaration is initialized; pure-uninit blocks
        // are already covered by `declaration_front`.
        let init_positions: Vec<usize> = (0..k).filter(|&j| kinds[j] == DeclKind::Init).collect();
        if init_positions.is_empty() {
            continue;
        }
        // Try placing this uninitialized declaration right before each earlier initialized
        // declaration (front-most first).
        let mut targets = vec![0usize];
        for &j in &init_positions {
            if !targets.contains(&j) {
                targets.push(j);
            }
        }
        for dst in targets {
            if out.len() >= LIMIT {
                return out;
            }
            let mut ls = lines.clone();
            let moved = ls.remove(a + k);
            ls.insert(a + dst, moved);
            let text: String = ls.concat();
            let mut t: Vec<char> = source[..s].to_vec();
            t.extend(text.chars());
            t.extend_from_slice(&source[e..]);
            if t != source && !out.iter().any(|(_, prev)| prev == &t) {
                out.push((cs(FAMILY), t));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "uninit_declaration_hoist.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f"))
            .into_iter()
            .map(|(_, t)| t.iter().collect())
            .collect()
    }

    #[test]
    fn hoists_uninit_decl_before_init_decl() {
        let src = "void f(u8 arg0, s32 arg1) {\n    u8 *home = &arg0;\n    s32 idx;\n    s32 n = gNum;\n    idx = *home;\n}\n";
        let out = all(src);
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("{\n    s32 idx;\n    u8 *home = &arg0;\n    s32 n = gNum;\n"));
    }

    #[test]
    fn ignores_pure_uninit_and_assignments() {
        // Pure uninit declarations are handled by declaration_front.
        assert!(all("void f(void) {\n    s32 a;\n    s32 b;\n    a = 1;\n}\n").is_empty());
        // Assignment before uninit declaration (not C89 decl) must not be treated as init decl.
        assert!(all("void f(s32 *p) {\n    *p = 1;\n    s32 a;\n}\n").is_empty());
        assert!(all("void f(s32 a) {\n    a = 1;\n    s32 b;\n}\n").is_empty());
    }

    #[test]
    fn tries_multiple_init_insert_points() {
        let src = "void f(s32 x) {\n    s32 a = x;\n    s32 b = 1;\n    s32 c;\n    g(a, b, c);\n}\n";
        let out = all(src);
        assert_eq!(out.len(), 2);
        assert!(out[0].contains("{\n    s32 c;\n    s32 a = x;\n    s32 b = 1;\n"));
        assert!(out[1].contains("{\n    s32 a = x;\n    s32 c;\n    s32 b = 1;\n"));
    }
}
