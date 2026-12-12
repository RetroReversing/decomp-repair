//! Stage one bounded word view of a record made of adjacent halfword arrays.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, contains, finditer, group, re, re_m, span, Edit};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "stage_adjacent_record_words";
type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 123,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn string(text: &[char]) -> String {
    text.iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "typedef struct") || !contains(source, "do {") {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let records = re_m(&format!(
        concat!(
            r"^[ \t]*typedef struct\s*\{{\s*u16\s+({id})\[([34])\],\s*",
            r"({id})\[\2\];\s*\}}\s*({id})\s*;"
        ), id = IDENT
    ));
    let loops = re_m(r"^([ \t]*)do[ \t]*\{[ \t]*\r?\n");
    let all_loops = finditer(&loops, clean, part.opening + 1, part.end);
    let mut proposals = vec![];
    if re(r"\bfaceTexture\b").search(clean, 0).is_some() {
        return proposals;
    }
    for record in finditer(&records, clean, 0, part.opening) {
        let first = string(group(clean, &record, 1));
        let second = string(group(clean, &record, 3));
        let kind = string(group(clean, &record, 4));
        let count = group(clean, &record, 2)[0].to_digit(10).unwrap_or(0) as isize;
        let references = re(&format!(
            r"\(\({kind} \*\)({IDENT})\)->({first}|{second})\[([0-7])\]"
        ));
        let mut edits: Vec<Edit> = vec![];
        for loop_head in &all_loops {
            let (start, body_start) = span(loop_head, 0);
            let Some(open) = clean[start..body_start].iter().position(|&c| c == '{') else { continue };
            let Some(end) = close(clean, start + open, '{', '}') else { continue };
            let hits = finditer(&references, clean, body_start, end);
            if hits.len() < 4 {
                continue;
            }
            let cursor = string(group(clean, &hits[0], 1));
            let declaration = re_m(&format!(r"^[ \t]*u8\s*\*\s*{cursor}\s*;"));
            let write = re(&format!(r"\b{cursor}\s*(?:\+\+|--|[+\-*/%&|^]?=(?!=))"));
            let prefix = re(&format!(r"(?:&|\+\+|--)\s*\(?\s*{cursor}\b"));
            let step = re_m(&format!(r"^[ \t]*{cursor}\s*\+=\s*(?:{}|0x{:X});", count * 4, count * 4));
            let body = &clean[body_start..end];
            let Some(step_location) = step.search(body, 0) else { continue };
            if declaration.find_all(part.body()).len() != 1
                || write.find_all(body).len() != 1
                || prefix.search(body, 0).is_some()
            {
                continue;
            }
            let step_start = body_start + span(&step_location, 0).0;
            let label = re_m(&format!(r"^[ \t]*({IDENT})\s*:"));
            if label.find_all(body).iter().any(|m| {
                let name = string(group(body, m, 1));
                let jump = re(&format!(r"\bgoto\s+{name}\s*;"));
                jump.find_all(part.body()).len() != jump.find_all(body).len()
            }) {
                continue;
            }
            let mut local_edits = vec![];
            let mut used_both = [false; 2];
            let anchor = count + if count == 4 { 1 } else { 0 };
            let modifying = re(r"^\s*(?:\+\+|--|[+\-*/%&|^]?=(?!=))");
            for reference in &hits {
                let (from, to) = span(reference, 0);
                let field = if string(group(clean, reference, 2)) == second { 1 } else { 0 };
                let index = group(clean, reference, 3)[0].to_digit(10).unwrap_or(8) as isize;
                if string(group(clean, reference, 1)) != cursor || index >= count || to > step_start
                    || modifying.search(&clean[to..step_start], 0).is_some()
                {
                    local_edits.clear();
                    break;
                }
                if field == 0 && index == 0 {
                    continue;
                }
                used_both[field] = true;
                let offset = count * field as isize + index - anchor;
                local_edits.push((from, to, cs(&format!("faceTexture[{offset}]"))));
            }
            if !used_both.into_iter().all(|used| used) || local_edits.is_empty() {
                continue;
            }
            let indent = string(group(clean, loop_head, 1));
            local_edits.push((body_start, body_start, cs(&format!(
                "{indent}const u16 *faceTexture = *(const u16 (*)[{}]){cursor} + {anchor};\n",
                count * 2
            ))));
            edits.extend(local_edits);
        }
        if !edits.is_empty() {
            proposals.push((cs(FAMILY), edit(source, &edits)));
        }
    }
    proposals
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "stage_adjacent_record_words.variants" {
        return None;
    }
    let [source, function] = args else { return None };
    Some(list(&variants(&text(source), &text(function)), |(family, source)| tuple(&[s(family), s(source)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "typedef struct { u16 indices[3], texture[3]; } Face;
void draw(void) {
u8 *cursor;
cursor = records;
do {
use(((Face *)cursor)->indices[0]);
use(((Face *)cursor)->indices[2]);
use(((Face *)cursor)->texture[2]);
use(((Face *)cursor)->texture[0]);
cursor += 0xC;
} while (more());
}";

    #[test]
    fn encoded_registry_arguments_offer_the_repair() {
        use super::super::fmt::wire;
        let output = dispatch("stage_adjacent_record_words.variants", &[&wire(SOURCE), &wire("draw")]);
        assert!(output.is_some_and(|answer| answer != "[]"));
    }

    #[test]
    fn stages_word_view_at_each_record_and_preserves_first_word_access() {
        let got = variants(&cs(SOURCE), &cs("draw"));
        assert_eq!(got.len(), 1);
        let output = string(&got[0].1);
        assert!(output.contains("*(const u16 (*)[6])cursor + 3;"));
        assert!(output.contains("use(((Face *)cursor)->indices[0]);"));
        assert!(output.contains("use(faceTexture[-1]);"));
        assert!(output.contains("use(faceTexture[2]);"));
        assert!(output.contains("cursor += 0xC;"));
    }

    #[test]
    fn declines_when_a_field_is_written() {
        let altered = SOURCE.replace("use(((Face *)cursor)->indices[2]);", "((Face *)cursor)->indices[2] = 1;");
        assert!(variants(&cs(&altered), &cs("draw")).is_empty());
    }

    #[test]
    fn declines_when_a_write_changes_the_record_address_during_use() {
        let altered = SOURCE.replace("use(((Face *)cursor)->indices[2]);", "cursor += 2;\nuse(((Face *)cursor)->indices[2]);");
        assert!(variants(&cs(&altered), &cs("draw")).is_empty());
    }
}
