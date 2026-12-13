//! byte_mask_local_halfword: a `u8` local set only from a small mask (`x = E & 0x1F;`, the mask below 0xFF) declared
//! `u16` or `s16` instead.
//!
//! The case (a quad-drawing routine of an N64 game, SN GCC 2.7.2 -O2, 3719 instructions): a palette index
//! `clut = q->c3[3] & 0x1F;` used as a table subscript. The target masks twice, `andi 0x1F` then `andi 0xFF`, and keeps
//! the value in a register across the texture-page arithmetic; a `u8 clut` produced one `andi` and a different
//! register and scheduling for the rest of the block (score 6109). `s16 clut` or `u16 clut` gave the target's code in
//! all six copies of the block (1994 at that step, and the last step of the match).
//! `byte_mask_halfword_local` covers the same shape when the source spells the byte as `(u8)` or `& 0xFF`; this one is
//! for the plain small mask, where that module finds no byte to keep.
//!
//! The assignments may sit in the function or in a `#define` body the function expands (the case's did): every
//! assignment found must be a small mask, and the local must never be incremented, compound-assigned or have its
//! address taken.

use super::csource::{code_only, find};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "byte_mask_local_halfword",
    families: &["byte_mask_local_halfword"],
    needs: &["source", "name"],
    order: 158,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "byte_mask_local_halfword";

fn word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn number(s: &str) -> Option<u64> {
    let s = s.trim().trim_end_matches(['u', 'U', 'l', 'L']);
    if let Some(h) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        u64::from_str_radix(h, 16).ok()
    } else if !s.is_empty() && s.chars().all(|c| c.is_ascii_digit()) && !(s.len() > 1 && s.starts_with('0')) {
        s.parse().ok()
    } else {
        None
    }
}

/// `E & M` at the top level with `0 < M < 0xFF`.
fn small_mask(rhs: &str) -> bool {
    let b: Vec<char> = rhs.chars().collect();
    let mut depth = 0i32;
    let mut at = None;
    for (i, &c) in b.iter().enumerate() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '&' if depth == 0 => {
                if b.get(i + 1) == Some(&'&') || (i > 0 && b[i - 1] == '&') {
                    return false;
                }
                at = Some(i);
            }
            '|' | '^' | '?' | '=' | ',' if depth == 0 => return false,
            _ => {}
        }
    }
    let Some(at) = at else { return false };
    let left: String = b[..at].iter().collect();
    let right: String = b[at + 1..].iter().collect();
    if left.trim().is_empty() {
        return false;
    }
    matches!(number(&right), Some(m) if m > 0 && m < 0xFF)
}

/// Every use of `name` as a word in `text`: `(position, kind)` where kind is `'='` (plain assignment, with its
/// right-hand side), `'x'` (a write we refuse) or `'r'` (a read).
fn uses(text: &str, name: &str) -> Vec<(char, String)> {
    let b: Vec<char> = text.chars().collect();
    let n: Vec<char> = name.chars().collect();
    let mut out = vec![];
    let mut k = 0;
    while k + n.len() <= b.len() {
        let hit = b[k..k + n.len()] == *n && (k == 0 || !word(b[k - 1])) && (k + n.len() >= b.len() || !word(b[k + n.len()]));
        if !hit {
            k += 1;
            continue;
        }
        let member = k >= 1 && (b[k - 1] == '.' || (k >= 2 && b[k - 2] == '-' && b[k - 1] == '>'));
        let mut p = k;
        while p > 0 && b[p - 1] == ' ' {
            p -= 1;
        }
        let address = p > 0 && b[p - 1] == '&' && {
            let mut q = p - 1;
            while q > 0 && b[q - 1] == ' ' {
                q -= 1;
            }
            !(q > 0 && (b[q - 1] == '&' || word(b[q - 1]) || b[q - 1] == ')' || b[q - 1] == ']'))
        };
        let pre_inc = p > 1 && ((b[p - 1] == '+' && b[p - 2] == '+') || (b[p - 1] == '-' && b[p - 2] == '-'));
        let mut e = k + n.len();
        while e < b.len() && b[e] == ' ' {
            e += 1;
        }
        let two: String = b[e..(e + 2).min(b.len())].iter().collect();
        if member {
        } else if address || pre_inc || two == "++" || two == "--" || (two.len() == 2 && "+-*/%&|^".contains(&two[..1]) && &two[1..] == "=")
            || two == "<<" && b.get(e + 2) == Some(&'=')
            || two == ">>" && b.get(e + 2) == Some(&'=')
        {
            out.push(('x', String::new()));
        } else if b.get(e) == Some(&'=') && b.get(e + 1) != Some(&'=') {
            let mut s = e + 1;
            let mut depth = 0i32;
            while s < b.len() {
                match b[s] {
                    '(' | '[' => depth += 1,
                    ')' | ']' => depth -= 1,
                    ';' if depth <= 0 => break,
                    _ => {}
                }
                if depth < 0 {
                    break;
                }
                s += 1;
            }
            let rhs: String = b[e + 1..s].iter().collect();
            out.push(('=', rhs.replace("\\\n", " ")));
        } else {
            out.push(('r', String::new()));
        }
        k += n.len();
    }
    out
}

fn defines(source: &str) -> String {
    let mut out = String::new();
    let mut inside = false;
    for line in source.lines() {
        if line.trim_start().starts_with("#define") || inside {
            out.push_str(line);
            out.push('\n');
            inside = line.trim_end().ends_with('\\');
        }
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((start, end)) = find(source, name) else { return vec![] };
    let clean = code_only(source);
    if clean.len() != source.len() {
        return vec![];
    }
    let body: String = clean[start..end].iter().collect();
    let macros = defines(&source.iter().collect::<String>());
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    // Declarations `u8 NAME;` / `unsigned char NAME;` alone on their statement.
    let b: Vec<char> = clean[start..end].to_vec();
    let mut k = 0;
    while k < b.len() {
        if k > 0 && !"{;\n".contains(b[k - 1]) && b[k - 1] != ' ' && b[k - 1] != '\t' {
            k += 1;
            continue;
        }
        let rest: String = b[k..(k + 64).min(b.len())].iter().collect();
        let ty = if rest.starts_with("u8 ") {
            "u8"
        } else if rest.starts_with("unsigned char ") {
            "unsigned char"
        } else {
            k += 1;
            continue;
        };
        if k > 0 && word(b[k - 1]) {
            k += 1;
            continue;
        }
        let after = &rest[ty.len()..];
        let lead = after.len() - after.trim_start().len();
        let v: String = after.trim_start().chars().take_while(|&c| word(c)).collect();
        let tail = after.trim_start()[v.len()..].trim_start();
        if v.is_empty() || !tail.starts_with(';') {
            k += 1;
            continue;
        }
        let decl_end = k + ty.len() + lead + v.len();
        let mut all = uses(&body[body.char_indices().nth(decl_end).map(|(i, _)| i).unwrap_or(body.len())..], &v);
        all.extend(uses(&macros, &v));
        let sets: Vec<&String> = all.iter().filter(|(c, _)| *c == '=').map(|(_, r)| r).collect();
        let ok = !sets.is_empty() && all.iter().all(|(c, _)| *c != 'x') && sets.iter().all(|r| small_mask(r));
        if ok {
            for wide in ["u16", "s16"] {
                let mut child = source.to_vec();
                child.splice(start + k..start + k + ty.len(), cs(wide));
                out.push((cs(FAMILY), child));
            }
        }
        k = decl_end;
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "byte_mask_local_halfword.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(v: &[(Vec<char>, Vec<char>)]) -> Vec<String> {
        v.iter().map(|(_, t)| t.iter().collect()).collect()
    }

    const SRC: &str = "extern unsigned short T[];
extern unsigned char *P;
int f(void) {
    u8 clut;
    int page;
    clut = P[3] & 0x1F;
    page = T[clut];
    return page;
}
";

    #[test]
    fn widens_a_small_masked_byte() {
        let out = texts(&variants(&cs(SRC), &cs("f")));
        assert_eq!(out.len(), 2);
        assert!(out[0].contains("    u16 clut;\n"));
        assert!(out[1].contains("    s16 clut;\n"));
    }

    #[test]
    fn follows_assignments_in_a_macro_body() {
        let src = "#define SET(q) \\\n    clut = (q)[3] & 0x1F; \\\n    page = T[clut];\nextern unsigned short T[];\nint f(unsigned char *P) {\n    u8 clut;\n    int page;\n    SET(P)\n    return page;\n}\n";
        assert_eq!(variants(&cs(src), &cs("f")).len(), 2);
        let bad = src.replace("& 0x1F", "+ 1");
        assert!(variants(&cs(&bad), &cs("f")).is_empty());
    }

    #[test]
    fn leaves_other_bytes() {
        for (a, b) in [
            ("P[3] & 0x1F", "P[3] & 0xFF"),
            ("P[3] & 0x1F", "P[3]"),
            ("page = T[clut];", "clut++; page = T[clut];"),
            ("page = T[clut];", "page = T[*&clut];"),
        ] {
            let src = SRC.replace(a, b);
            assert!(variants(&cs(&src), &cs("f")).is_empty(), "{b}");
        }
    }
}
