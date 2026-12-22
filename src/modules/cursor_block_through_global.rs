//! Rust-only repair: a block-scoped record pointer taken from a stepped global written through the global itself.
//!
//! `{ T *v = G++; v->a = x; v->b = y; }` (the shape `global_command_run` writes for command packets) as
//! `G->a = x; G->b = y; G++;`: SN GCC 2.7.2 stores through the reloaded global and steps it after. A 204-instruction
//! N64 glyph drawer's four vertices: 2015 -> 0. A rule cannot substitute inside the block it captured.
use super::pattern_repairs::{re, re_m};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "cursor_block_through_global",
    families: &["cursor_block_through_global"],
    needs: &["source", "name"],
    order: 173,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "cursor_block_through_global";

pub fn variants(source: &[char], _name: &[char]) -> Vec<(Text, Text)> {
    let block = re_m(r"^([ \t]*)\{\s*([A-Za-z_]\w*)\s*\*\s*([A-Za-z_]\w*)\s*=\s*([A-Za-z_]\w*)\+\+\s*;([^{}]*)\}[ \t]*$");
    let mut edits: Vec<(usize, usize, String)> = vec![];
    let mut kinds: Vec<String> = vec![];
    for m in block.find_all(source) {
        let part = |i: usize| source[m[2 * i].unwrap()..m[2 * i + 1].unwrap()].iter().collect::<String>();
        let (indent, kind, local, global, body) = (part(1), part(2), part(3), part(4), part(5));
        let body: Text = cs(body.trim());
        let mut through = String::new();
        let mut at = 0;
        let mut other = false;
        for hit in re(&format!(r"(?<![\w.>]){local}\b(\s*->)?")).find_all(&body) {
            // the local read any other way keeps the block
            if hit[2].is_none() {
                other = true;
                break;
            }
            through.extend(&body[at..hit[0].unwrap()]);
            through.push_str(&global);
            through.push_str("->");
            at = hit[1].unwrap();
        }
        if other || at == 0 {
            continue;
        }
        through.extend(&body[at..]);
        kinds.push(kind);
        edits.push((m[0].unwrap(), m[1].unwrap(), format!("{indent}{through} {global}++;")));
    }
    let apply = |chosen: &[(usize, usize, String)]| {
        let mut out = source.to_vec();
        for (a, b, t) in chosen.iter().rev() {
            out.splice(*a..*b, t.chars());
        }
        out
    };
    let mut out = vec![];
    // one record type's blocks together: a drawer's vertices go through the global while its packets stay blocks
    if kinds.iter().any(|k| *k != kinds[0]) {
        let mut seen: Vec<&String> = vec![];
        for kind in &kinds {
            if !seen.contains(&kind) {
                seen.push(kind);
                let same: Vec<_> = edits.iter().zip(&kinds).filter(|(_, k)| *k == kind).map(|(e, _)| e.clone()).collect();
                out.push((cs(FAMILY), apply(&same)));
            }
        }
    }
    if !edits.is_empty() {
        out.push((cs(FAMILY), apply(&edits)));
    }
    if edits.len() > 1 {
        out.extend(edits.iter().take(8).map(|e| (cs(FAMILY), apply(std::slice::from_ref(e)))));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "cursor_block_through_global.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_block_writes_through_the_global_and_steps_it() {
        let out = variants(&cs("void f(void) {\n    { Vtx *v = gPtr++; v->x = 1; v->y = 2; }\n}\n"), &cs("f"));
        let text: String = out[0].1.iter().collect();
        assert!(text.contains("    gPtr->x = 1; gPtr->y = 2; gPtr++;"), "{text}");
    }
}
