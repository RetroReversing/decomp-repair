//! guard_symbol_block_pointer: an `if` whose test and body read fields of one global through m2c's
//! `M2C_FIELD(&G, T *, off)`, written in a block of its own with a byte pointer to the global (`{ u8 *q = (u8 *) &G;
//! if (M2C_FIELD(q, s32 *, 0x78) != 0) { ... M2C_FIELD(q, f32 *, 0x80) ... } }`).
//!
//! The case (SN64 GCC 2.8.1, `-O2`, a 1,060-instruction N64 frame update, 2075 -> 910): the target builds the global's
//! address once (`lui $v0; addiu $v1, $v0, %lo(G)`) and reads every field off it, with the `lui` placed in the delay
//! slot of the branch before the block; field reads off the symbol each rebuilt it. A pointer scoped to the block is a
//! pointer the target's scheduler places as the block's own first value (`symbol_run_pointer` names the run's pointer
//! at function scope, 1925). The value casts m2c put on the reads (`(f32) M2C_FIELD(...)` of an `f32` field) are dropped.
use super::csource::find;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "guard_symbol_block_pointer",
    families: &["guard_symbol_block_pointer"],
    needs: &["source", "name"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "guard_symbol_block_pointer";
const LIMIT: usize = 4;

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn close_of(text: &str, open: usize) -> Option<usize> {
    let mut depth = 0i32;
    for (i, c) in text[open..].char_indices() {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(open + i);
                }
            }
            _ => {}
        }
    }
    None
}

fn fresh(text: &str) -> String {
    for n in ["q", "q2", "q3", "rec_p"] {
        let b = text.as_bytes();
        let used = text.match_indices(n).any(|(s, _)| {
            let e = s + n.len();
            (s == 0 || !is_ident_char(b[s - 1] as char)) && (e >= b.len() || !is_ident_char(b[e] as char))
        });
        if !used {
            return n.to_string();
        }
    }
    "rec_ptr".to_string()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((s, e)) = find(source, name) else { return vec![] };
    let src: String = source.iter().collect();
    let pre: String = source[..s].iter().collect();
    let text: String = source[s..e.min(source.len())].iter().collect();
    let post: String = source[e.min(source.len())..].iter().collect();
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let mut at = 0;
    for line in &lines {
        let start = at;
        at += line.len();
        let t = line.trim();
        let Some(cond) = t.strip_prefix("if (").and_then(|c| c.strip_suffix(") {")) else { continue };
        let Some(f) = cond.find("M2C_FIELD(&") else { continue };
        let sym: String = cond[f + 11..].chars().take_while(|c| is_ident_char(*c)).collect();
        if sym.is_empty() {
            continue;
        }
        let open = start + line.rfind('{').unwrap();
        let Some(close) = close_of(&text, open) else { continue };
        let end = text[close..].find('\n').map_or(text.len(), |i| close + i + 1);
        let stmt = &text[start..end];
        // an `else` after the block would be cut off from its `if`
        if text[close + 1..].trim_start().starts_with("else") {
            continue;
        }
        let needle = format!("M2C_FIELD(&{sym},");
        if stmt.matches(&needle).count() < 2 {
            continue;
        }
        let q = fresh(&text);
        let ind: String = line.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
        let mut body = stmt.replace(&needle, &format!("M2C_FIELD({q},"));
        // m2c's value casts on the reads: `(T) M2C_FIELD(q, T *, ...)`
        for ty in ["f32", "s32", "u32", "s16", "u16", "s8", "u8"] {
            body = body.replace(&format!("({ty}) M2C_FIELD({q}, {ty} *,"), &format!("M2C_FIELD({q}, {ty} *,"));
        }
        let indented: String = body.split_inclusive('\n').map(|l| if l.trim().is_empty() { l.to_string() } else { format!("    {l}") }).collect();
        let new = format!("{ind}{{\n{ind}    u8 *{q} = (u8 *)&{sym};\n{indented}{ind}}}\n");
        let mut child = text.clone();
        child.replace_range(start..end, &new);
        let whole = format!("{pre}{child}{post}");
        if whole != src {
            out.push((cs(FAMILY), cs(&whole)));
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "guard_symbol_block_pointer.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    const SRC: &str = "void f(void) {\n    g();\n    if (M2C_FIELD(&D_8006A510, s32 *, 0x78) != 0) {\n        M2C_FIELD(&D_8007BE50, f32 *, 0) = (f32) M2C_FIELD(&D_8006A510, f32 *, 0x80);\n    }\n}\n";

    #[test]
    fn reads_the_fields_through_a_block_pointer() {
        let k = kids(SRC);
        assert_eq!(k.len(), 1);
        assert_eq!(k[0], "void f(void) {\n    g();\n    {\n        u8 *q = (u8 *)&D_8006A510;\n        if (M2C_FIELD(q, s32 *, 0x78) != 0) {\n            M2C_FIELD(&D_8007BE50, f32 *, 0) = M2C_FIELD(q, f32 *, 0x80);\n        }\n    }\n}\n");
    }

    #[test]
    fn one_read_or_an_else_is_left_alone() {
        assert!(kids(&SRC.replace("(f32) M2C_FIELD(&D_8006A510, f32 *, 0x80)", "1.0f")).is_empty());
        assert!(kids(&SRC.replace("    }\n}\n", "    } else {\n        h();\n    }\n}\n")).is_empty());
    }
}
