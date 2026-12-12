//! Keep a bounded header index separate from the halfword address calculation.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, contains, finditer, group, re, re_m, span};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "stage_guarded_halfword_index";
type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 124,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn string(text: &[char]) -> String {
    text.iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "& 0x1F") || !contains(source, "*(u16 *)") {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    if re(r"\bfacePalette\b").search(clean, 0).is_some() {
        return vec![];
    }
    let guards = re_m(&format!(
        concat!(
            r"^([ \t]*)(if \(({id}) > 0\) \{{\r?\n)",
            r"[ \t]*({id}) = \(\(({id}) >> 8\) & 0x1F\) \* 2;\r?\n"
        ), id = IDENT
    ));
    let mut out = vec![];
    for matched in finditer(&guards, clean, part.opening + 1, part.end) {
        let (start, finish) = span(&matched, 0);
        let indent = string(group(clean, &matched, 1));
        let statement = string(group(source, &matched, 2));
        let offset = string(group(clean, &matched, 4));
        let header = string(group(clean, &matched, 5));
        let offset_decl = re_m(&format!(r"^[ \t]*s32 {offset};"));
        let header_decl = re_m(&format!(r"^[ \t]*u16 {header};"));
        let offsets = finditer(&offset_decl, clean, part.opening + 1, start);
        let [decl] = offsets.as_slice() else { continue };
        if finditer(&header_decl, clean, part.opening + 1, start).len() != 1
            || re(&format!(r"\b{offset}\b")).find_all(part.body()).len() != 3
            || re(&format!(r"(?<!&)&(?!&)\s*\(?\s*{header}\b")).search(part.body(), 0).is_some()
        {
            continue;
        }
        let (decl_start, decl_end) = span(decl, 0);
        let scope_open = clean[part.opening..decl_start].iter().rposition(|&c| c == '{');
        let Some(scope_open) = scope_open.map(|at| at + part.opening) else { continue };
        if close(clean, scope_open, '{', '}').is_none_or(|end| end < finish) {
            continue;
        }
        let initialized = re_m(&format!(r"^[ \t]*{header}\s*=\s*[^;{{}}\n]+;"));
        let before_guard = &clean[scope_open + 1..start];
        let initializations = initialized.find_all(before_guard);
        let Some(initialization) = initializations.last() else { continue };
        let following = &before_guard[span(initialization, 0).1..];
        if following.iter().any(|&ch| matches!(ch, '{' | '}' | ':')) {
            continue;
        }
        let guard_open = start + clean[start..finish].iter().position(|&c| c == '{').unwrap();
        let Some(guard_end) = close(clean, guard_open, '{', '}') else { continue };
        let access = re(&format!(r"\*\(u16 \*\)\({offset} \+ ({IDENT})\)"));
        let accesses = finditer(&access, clean, finish, guard_end);
        let [use_site] = accesses.as_slice() else { continue };
        let base = string(group(clean, use_site, 1));
        let (read_start, read_end) = span(use_site, 0);
        let decl_indent = clean[decl_start..decl_end].iter().take_while(|&&ch| matches!(ch, ' ' | '\t')).collect::<String>();
        let rewritten = edit(source, &[
            (decl_start, decl_end, cs(&format!("{decl_indent}u16 facePalette;"))),
            (start, finish, cs(&format!("{indent}facePalette = ({header} >> 8) & 0x1F;\n{indent}{statement}"))),
            (read_start, read_end, cs(&format!("((u16 *){base})[facePalette]"))),
        ]);
        out.push((cs(FAMILY), rewritten));
    }
    out
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "stage_guarded_halfword_index.variants" {
        return None;
    }
    let [source, function] = args else { return None };
    Some(list(&variants(&text(source), &text(function)), |(family, source)| tuple(&[s(family), s(source)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "void draw(s32 count) {
u16 tag;
{
s32 offset;
tag = get_header();
if (count > 0) {
offset = ((tag >> 8) & 0x1F) * 2;
do {
use(*(u16 *)(offset + palette));
} while (--count > 0);
}
}
}";

    #[test]
    fn encoded_registry_arguments_offer_the_repair() {
        use super::super::fmt::wire;
        let output = dispatch("stage_guarded_halfword_index.variants", &[&wire(SOURCE), &wire("draw")]);
        assert!(output.is_some_and(|answer| answer != "[]"));
    }

    #[test]
    fn extracts_the_index_before_the_count_guard() {
        let got = variants(&cs(SOURCE), &cs("draw"));
        assert_eq!(got.len(), 1);
        let output = string(&got[0].1);
        assert!(output.contains("u16 facePalette;\ntag = get_header();\nfacePalette = (tag >> 8) & 0x1F;\nif (count > 0)"));
        assert!(output.contains("use(((u16 *)palette)[facePalette]);"));
    }

    #[test]
    fn leaves_an_offset_with_another_consumer_alone() {
        let source = SOURCE.replace("use(*(u16 *)(offset + palette));", "use(*(u16 *)(offset + palette));\nuse(offset);");
        assert!(variants(&cs(&source), &cs("draw")).is_empty());
    }
}
