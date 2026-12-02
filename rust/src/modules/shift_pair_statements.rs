//! shift_pair_statements: a sign-extending shift pair written as two statements,
//! `v = (s32) (E << 0x10) >> 0x15;` -> `v = E << 0x10; v = v >> 0x15;`.
//!
//! The last step of a 2011-instruction N64 player update (SN GCC 2.8.1, `-G0 -mips3 -O2 ... -mfp32`, 10 -> 0): the
//! value is an argument (`absS32(v)`) that the target computes in `$a0`, the left shift's result too (`sll $a0,$a3,16;
//! sra $a0,$a0,21`). Written as one expression the intermediate is a temporary pseudo that local-alloc puts in `$v0`;
//! as two assignments to `v`, both are `v` and share its register.
use super::integer_repair_support::view;
use super::{cs, RustRepairMeta};

const FAMILY: &str = "shift_pair_statements";
const LIMIT: usize = 16;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 177,
    lanes: &["beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

fn is_ident(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') && !s.starts_with(|c: char| c.is_ascii_digit())
}

fn is_count(s: &str) -> bool {
    !s.is_empty() && (s.chars().all(|c| c.is_ascii_digit()) || (s.starts_with("0x") && s.len() > 2 && s[2..].chars().all(|c| c.is_ascii_hexdigit())))
}

/// `v = [(s32) ](E << K1) >> K2;`: (v, E << K1, K2).
fn split(line: &str) -> Option<(String, String, String)> {
    let t = line.trim().strip_suffix(';')?;
    let (v, rhs) = t.split_once(" = ")?;
    if !is_ident(v) {
        return None;
    }
    let rhs = rhs.strip_prefix("(s32) ").unwrap_or(rhs);
    if !rhs.starts_with('(') {
        return None;
    }
    let mut depth = 0;
    let mut close = None;
    for (k, c) in rhs.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    close = Some(k);
                    break;
                }
            }
            _ => {}
        }
    }
    let close = close?;
    let inner = &rhs[1..close];
    let k2 = rhs[close + 1..].strip_prefix(" >> ")?;
    let (_, k1) = inner.rsplit_once(" << ")?;
    if !is_count(k1) || !is_count(k2) || inner.contains('=') {
        return None;
    }
    Some((v.to_string(), inner.to_string(), k2.to_string()))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let body: String = part.body().iter().collect();
    let original: String = source[part.opening + 1..part.end - 1].iter().collect();
    let lines: Vec<&str> = original.split('\n').collect();
    let clean: Vec<&str> = body.split('\n').collect();
    if lines.len() != clean.len() {
        return vec![];
    }
    let mut out = Vec::new();
    for (i, l) in clean.iter().enumerate() {
        if l.len() != lines[i].len() {
            continue;
        }
        let Some((v, inner, k2)) = split(l) else { continue };
        if !clean.iter().any(|d| ["s32 ", "int ", "u32 "].iter().any(|ty| d.trim() == format!("{ty}{v};"))) {
            continue;
        }
        let indent: String = lines[i].chars().take_while(|c| c.is_whitespace()).collect();
        let mut all: Vec<String> = Vec::new();
        for (k, line) in lines.iter().enumerate() {
            if k == i {
                all.push(format!("{indent}{v} = {inner};"));
                all.push(format!("{indent}{v} = {v} >> {k2};"));
                continue;
            }
            all.push(line.to_string());
        }
        let mut child: Vec<char> = source[..part.opening + 1].to_vec();
        child.extend(all.join("\n").chars());
        child.extend(source[part.end - 1..].iter());
        out.push((cs(FAMILY), child));
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "shift_pair_statements.variants" if args.len() == 2 => {
            let children = variants(&text(args[0]), &text(args[1]));
            Some(list(&children, |(family, child)| tuple(&[s(family), s(child)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_the_shift_pair_as_two_statements() {
        let src = "void f(s32 a) {\n    s32 v;\n    v = (s32) ((a * T[a & 0xFF]) << 0x10) >> 0x15;\n    g(v);\n}\n";
        let out: Vec<String> = variants(&cs(src), &cs("f")).into_iter().map(|(_, c)| c.iter().collect()).collect();
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("    v = (a * T[a & 0xFF]) << 0x10;\n    v = v >> 0x15;\n    g(v);\n"), "{}", out[0]);
        let undeclared = src.replace("    s32 v;\n", "");
        assert!(variants(&cs(&undeclared), &cs("f")).is_empty());
    }
}
