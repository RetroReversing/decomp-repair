//! fence_to_struct_read: a `do { one; } while (0);` fence goes, and the scalar global read after it is read as a member
//! of a one-member record (`do { PKT(..); } while (0); d = width;` -> `PKT(..); d = ((struct { s16 v; } *)&width)->v;`).
//!
//! GCC 2.x lets a load of a plain scalar global pass stores through a record pointer (`MEM_IN_STRUCT_P` differs), so a
//! search fences the stores in. The fence also traps whatever follows them; a source that read a record member keeps the
//! stores ahead and leaves the rest free. An 833-instruction KMC 2.7.2 function scored 60 with the fence and 360 without
//! it, 60 with the member read, and 0 with both changes: neither is kept on its own.
//!
//! What keeps the meaning: the unfenced statement is one plain statement (no `if`, whose `else` could move to it), and the member is the same object at the same
//! address, type and (absent) qualifiers as the global.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, span, Edit};
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "fence_to_struct_read",
    families: &["fence_to_struct_read"],
    needs: &["source", "name"],
    order: 100,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

const FAMILY: &str = "fence_to_struct_read";
const LIMIT: usize = 24;
/// How far below the fence the read may be.
const NEAR: usize = 3;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `variants(source, name)`: one child per fence and global read just after it.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let fence = re(r"\bdo\s*\{(?P<one>[^{}]*;)\s*\}\s*while\s*\(\s*0\s*\)\s*;");
    let scalar = re(r"\bextern\s+(?P<type>(?:unsigned\s+|signed\s+)?(?:s8|u8|s16|u16|s32|u32|f32|char|short|int))\s+(?P<name>[A-Za-z_]\w*)\s*;");
    let globals: Vec<(String, String)> = finditer(&scalar, clean, 0, clean.len())
        .iter()
        .map(|m| (st(group(clean, m, 1)), st(group(clean, m, 2))))
        .collect();
    let mut out: Vec<(Text, Text)> = vec![];
    for found in finditer(&fence, clean, part.opening, part.end) {
        let (from, to) = span(&found, 0);
        let (a, b) = span(&found, 1);
        let one = st(&clean[a..b]);
        if one.matches(';').count() != 1 || re(r"\b(?:break|continue|goto|return|case|default|if|else|for|while|do|switch)\b|^\s*(?:s|u|f)\d+\s+\w").search(&cs(one.trim()), 0).is_some() {
            continue;
        }
        // The lines just below, up to the first brace that closes the block.
        let mut stop = to;
        let mut statements = 0;
        let mut depth = 0i32;
        while stop < part.end && statements < NEAR && depth >= 0 {
            match clean[stop] {
                '{' => depth += 1,
                '}' => depth -= 1,
                ';' => statements += 1,
                _ => {}
            }
            stop += 1;
        }
        for (kind, global) in &globals {
            let word = re(&format!(r"(?<![\w.>&]){}\b", st(&escape(&cs(global)))));
            for read in finditer(&word, clean, to, stop) {
                let (s, e) = span(&read, 0);
                let before = st(&clean[part.opening..s]);
                // A local of the same name is another object.
                if re(&format!(r"\b{IDENT}\s+\**{}\s*[;=,\[]", st(&escape(&cs(global))))).search(&cs(&before), 0).is_some() {
                    continue;
                }
                let edits: Vec<Edit> = vec![
                    (from, to, super::csource::strip(&source[a..b]).to_vec()),
                    (s, e, cs(&format!("((struct {{ {kind} v; }} *)&{global})->v"))),
                ];
                out.push((cs(FAMILY), edit(source, &edits)));
                if out.len() >= LIMIT {
                    return out;
                }
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "fence_to_struct_read.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "extern s16 width;\nvoid f(s32 *g) {\n    do { put(g); } while (0);\n    { s32 d = width; h(d); }\n}\n";

    fn kids(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| st(&t)).collect()
    }

    #[test]
    fn fence_and_read_change_together() {
        assert_eq!(kids(SRC), vec!["extern s16 width;\nvoid f(s32 *g) {\n    put(g);\n    { s32 d = ((struct { s16 v; } *)&width)->v; h(d); }\n}\n".to_string()]);
    }

    #[test]
    fn left_alone() {
        assert!(kids(&SRC.replace("put(g);", "put(g); put(g);")).is_empty());
        assert!(kids(&SRC.replace("put(g);", "break;")).is_empty());
        // Unfenced in an unbraced arm, an inner `if` would take the outer `else`.
        assert!(kids(&SRC.replace("do { put(g); } while (0);", "if (a) do { if (b) put(g); } while (0); else c();")).is_empty());
        assert!(kids(&SRC.replace("extern s16 width;", "extern volatile s16 width;")).is_empty());
        assert!(kids(&SRC.replace("extern s16 width;", "extern S width;")).is_empty());
    }
}
