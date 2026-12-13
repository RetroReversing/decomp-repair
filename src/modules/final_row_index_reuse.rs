//! Add a byte-array base directly to a dead scaled index at the end of a
//! store run, so SN GCC can use the index register for the address sum.

use super::arm_flow_kit::{skip_ws, units};
use super::csource::find;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, span, Edit};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "final_row_index_reuse",
    families: &["final_row_index_reuse"],
    needs: &["source", "name"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|[0-9]+)";

fn text(s: &[char]) -> String {
    s.iter().collect()
}

fn enclosing(clean: &[char], open: usize, at: usize) -> Option<usize> {
    let mut stack = Vec::new();
    for (i, c) in clean.iter().enumerate().take(at).skip(open) {
        match c {
            '{' => stack.push(i),
            '}' => {
                stack.pop();
            }
            _ => {}
        }
    }
    stack.pop()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let Some((start, _)) = find(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let body = part.body();
    if re(r"\b(?:goto|case|default|asm)\b")
        .search(body, 0)
        .is_some()
    {
        return vec![];
    }
    let arrays = &clean[..start];
    let pair = re_m(&format!(
        r"^([ \t]*)({IDENT})[ \t]*=[ \t]*({IDENT})\s*\+\s*({IDENT})\s*;[ \t]*\n[ \t]*\*\(\s*(s16|u16|s32|u32)\s*\*\s*\)\s*\(\s*\2\s*\+\s*({NUMBER})\s*\)\s*=\s*(-?{NUMBER})\s*;"
    ));
    let found = finditer(&pair, clean, part.opening + 1, part.end);
    let mut cuts: Vec<Edit> = Vec::new();
    for m in &found {
        let (a, b) = span(m, 0);
        if clean.get(skip_ws(clean, b)) != Some(&'}') {
            continue;
        }
        let row = text(group(clean, m, 2));
        let base = text(group(clean, m, 3));
        let idx = text(group(clean, m, 4));
        let kind = text(group(clean, m, 5));
        let offset = text(group(clean, m, 6));
        let value = text(group(clean, m, 7));
        let row_decl = re_m(&format!(r"^[ \t]*char\s*\*\s*{row}\s*;"));
        let index_decl = re_m(&format!(r"^[ \t]*s32\s+{idx}\s*;"));
        let external = re_m(&format!(r"^[ \t]*extern\s+char\s+{base}\s*\[\s*\]\s*;"));
        let index_use = re(&format!(r"\b{idx}\b"));
        let index_addr = re(&format!(r"(?&)\s*\(*\s*{idx}\b"));
        let row_use = re(&format!(r"\b{row}\b"));
        let row_pairs = found
            .iter()
            .filter(|hit| group(clean, hit, 2) == group(clean, m, 2))
            .count();
        if row_decl.search(body, 0).is_none()
            || index_decl.search(body, 0).is_none()
            || external.search(arrays, 0).is_none()
            || finditer(&row_use, body, 0, body.len()).len() != row_pairs * 2 + 1
            || index_use.search(&clean[b..part.end], 0).is_some()
            || index_addr.search(body, 0).is_some()
        {
            continue;
        }
        let Some(block) = enclosing(clean, part.opening, a) else {
            continue;
        };
        let initialized = re(&format!(r"^{idx}\s*=\s*{IDENT}\s*\*\s*{NUMBER}\s*;$"));
        let declaration = re(&format!(r"^{IDENT}[ \t]+(?:\*[ \t]*)*{IDENT}\s*;$"));
        let Some(preceding) = units(clean, block + 1, a) else {
            continue;
        };
        let first = preceding
            .into_iter()
            .find(|&(lo, hi)| declaration.match_at(&clean[lo..hi], 0).is_none());
        if !first.is_some_and(|(lo, hi)| initialized.match_at(&clean[lo..hi], 0).is_some()) {
            continue;
        }
        let indent = text(group(clean, m, 1));
        cuts.push((a,b,cs(&format!(
            "{indent}{idx} += (s32) {base};\n{indent}*({kind} *)((char *) {idx} + {offset}) = {value};"
        ))));
        if cuts.len() == 8 {
            break;
        }
    }
    let proposal = |edits| (cs(REPAIR_META.module), edit(source, edits));
    let mut out = Vec::new();
    if cuts.len() > 1 {
        out.push(proposal(cuts.as_slice()));
    }
    out.extend(cuts.iter().map(|cut| proposal(std::slice::from_ref(cut))));
    out
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "final_row_index_reuse.variants" => {
            let v = variants(&text(args[0]), &text(args[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "extern char front[];\nextern char back[];\nvoid f(s32 arg) {\n    char *row;\n    s32 off;\n    off = arg * 16;\n    row = front + off;\n    *(s32 *)(row + 4) = 2;\n    row = back + off;\n    *(s32 *)(row + 4) = 3;\n}\n";

    fn children(src: &str) -> Vec<(Vec<char>, Vec<char>)> {
        variants(&cs(src), &cs("f"))
    }

    #[test]
    fn overwrites_the_dead_index_only_for_the_final_store() {
        let out = children(SOURCE);
        assert_eq!(out.len(), 1);
        let s = text(&out[0].1);
        assert!(s.contains("row = front + off;"));
        assert!(s.contains("off += (s32) back;\n    *(s32 *)((char *) off + 4) = 3;"));
    }

    #[test]
    fn skips_an_escaping_index_or_reused_row() {
        let escaped = SOURCE.replace("off = arg * 16;", "off = arg * 16;\n    keep(&off);");
        assert!(children(&escaped).is_empty());
        let row_reused = SOURCE.replace(
            "*(s32 *)(row + 4) = 2;",
            "*(s32 *)(row + 4) = 2;\n    keep(row);",
        );
        assert!(children(&row_reused).is_empty());
    }
}
