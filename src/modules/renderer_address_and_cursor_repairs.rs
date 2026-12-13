//! Recover invariant cache bases and the source cursor behind adjacent stepped offsets.
use super::integer_repair_support::{edit, view, View, IDENT, NUMBER};
use super::pattern_repairs::{close, finditer, group, py_int, re, re_m, Edit};
use super::{cs, RustRepairMeta};

const CACHE_BASE: &str = "shared_projection_cache_base";
const CURSOR: &str = "collapse_parallel_face_cursors";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "renderer_address_and_cursor_repairs",
    families: &[CACHE_BASE, CURSOR],
    needs: &["source", "name"],
    order: 113,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

fn string(slice: &[char]) -> String {
    slice.iter().collect()
}

fn literal(text: &[char]) -> Option<i128> {
    let end = text.iter().rposition(|ch| !matches!(ch, 'u' | 'U' | 'l' | 'L'))? + 1;
    let digits = &text[..end];
    let base = if digits.iter().any(|ch| matches!(ch, 'x' | 'X')) { 16 } else { 10 };
    py_int(digits, base)
}

fn shared_cache_base(source: &[char], part: &View) -> Option<Text> {
    let clean = &part.clean;
    if re(r"\bprojectionCache\b").search(clean, part.opening).is_some() {
        return None;
    }
    let cache_test = re(&format!(
        r"\(&({IDENT})\)\[\s*{IDENT}\s*\]\s*==\s*0"
    ));
    let hits = finditer(&cache_test, clean, part.opening, part.end);
    let first = hits.first()?;
    let symbol = string(group(clean, first, 1));
    if hits.len() < 2 || hits.iter().any(|hit| string(group(clean, hit, 1)) != symbol) {
        return None;
    }
    let declared = re_m(&format!(r"^[ \t]*extern\s+u8\s+{symbol}\s*;"));
    if declared.search(&clean[..part.opening], 0).is_none() {
        return None;
    }
    let access = re(&format!(r"\(&{symbol}\)(?=\[)"));
    let publish = re_m(&format!(r"^[ \t]*\(&{symbol}\)\[[^;\n]+\]\s*=\s*1\s*;"));
    if finditer(&publish, clean, part.opening, part.end).len() < 2 {
        return None;
    }
    let mut edits: Vec<Edit> = finditer(&access, clean, part.opening, part.end)
        .iter()
        .filter_map(|m| Some((m[0]?, m[1]?, cs("projectionCache"))))
        .collect();
    let opening = part.opening + 1;
    edits.push((
        opening,
        opening,
        cs(&format!("\nu8 *projectionCache = &{symbol};\n")),
    ));
    Some(edit(source, &edits))
}

fn collapse_face_cursors(source: &[char], part: &View) -> Option<Text> {
    let clean = &part.clean;
    let start = re_m(&format!(
        r"^[ \t]*({IDENT}) = ({IDENT}) \+ ({NUMBER});[ \t]*\n[ \t]*do[ \t]*\{{"
    ));
    let signature = clean[..part.opening]
        .iter()
        .rposition(|ch| matches!(ch, ';' | '}'))
        .map_or(0, |end| end + 1);
    let mut all_edits = Vec::new();
    for m in finditer(&start, clean, part.opening, part.end) {
        let secondary = string(group(clean, &m, 1));
        let primary = string(group(clean, &m, 2));
        if secondary == primary {
            continue;
        }
        let offset = literal(group(clean, &m, 3))?;
        let (head, opener) = (m[0]?, m[1]? - 1);
        let byte_pointer = |name: &str| {
            re(&format!(r"\b(?:u8|s8|char|void)\s*\*\s*{name}\b"))
                .search(&clean[signature..head], 0)
                .is_some()
        };
        if !byte_pointer(&primary) || !byte_pointer(&secondary) {
            continue;
        }
        let Some(end) = close(clean, opener, '{', '}') else { continue };
        let body = &clean[opener + 1..end - 1];
        let step = re_m(&format!(
            r"^[ \t]*{secondary} \+= ({NUMBER});[ \t]*\n[ \t]*{primary} \+= \1;[ \t]*\n"
        ));
        let Some(tail) = step.search(body, 0) else { continue };
        let before_step = &body[..tail[0]?];
        let primary_change = re(&format!(
            r"(?&)\s*{primary}\b|(?:\+\+|--)\s*{primary}\b|\b{primary}\s*(?:(?:\+\+|--)|[-+*/%&|^]?=(?!=))"
        ));
        if primary_change.search(before_step, 0).is_some()
            || primary_change.search(&body[tail[1]?..], 0).is_some()
        {
            continue;
        }
        let cursor_site = re(&format!(r"\b{secondary}\b"));
        // One declaration, one initialization, and every other reference inside this loop.
        if finditer(&cursor_site, clean, part.opening, part.end).len()
            != cursor_site.find_all(body).len() + 2
        {
            continue;
        }
        let field = re(&format!(
            r"M2C_FIELD\({secondary}, ((?:u16|s16) \*), (-?{NUMBER})\)|\*\(((?:u16|s16) \*)\){secondary}\b"
        ));
        let fields = field.find_all(before_step);
        if fields.is_empty() || fields.len() != cursor_site.find_all(before_step).len() {
            continue;
        }
        let base = opener + 1;
        let tail_start = base + tail[0]?;
        let tail_end = base + tail[1]?;
        let Some(line) = clean[tail_start..tail_end].iter().position(|&ch| ch == '\n') else { continue };
        let mut edits: Vec<Edit> = Vec::new();
        for hit in &fields {
            let (ty, delta) = if hit[2].is_some() {
                (string(group(before_step, hit, 1)), literal(group(before_step, hit, 2))?)
            } else {
                (string(group(before_step, hit, 3)), 0)
            };
            let combined = offset.checked_add(delta)?;
            edits.push((
                base + hit[0]?,
                base + hit[1]?,
                cs(&format!("M2C_FIELD({primary}, {ty}, {combined})")),
            ));
        }
        if cursor_site.find_all(body).len() != fields.len() + 1 {
            continue;
        }
        let Some(newline) = clean[head..opener].iter().position(|&ch| ch == '\n') else { continue };
        edits.push((head, head + newline + 1, Vec::new()));
        edits.push((tail_start, tail_start + line + 1, Vec::new()));
        all_edits.extend(edits);
    }
    (!all_edits.is_empty()).then(|| edit(source, &all_edits))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return Vec::new() };
    [
        (CACHE_BASE, shared_cache_base(source, &part)),
        (CURSOR, collapse_face_cursors(source, &part)),
    ]
    .into_iter()
    .filter_map(|(family, candidate)| Some((cs(family), candidate?)))
    .collect()
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "renderer_address_and_cursor_repairs.variants" {
        return None;
    }
    let choices = variants(&text(args[0]), &text(args[1]));
    Some(list(&choices, |(family, source)| tuple(&[s(family), s(source)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn binds_one_cache_base_for_repeated_tests_and_stores() {
        let c = cs("extern u8 valid;\nvoid f(int i, int j) {\nif ((&valid)[i] == 0) (&valid)[i] = 1;\n(&valid)[i] = 1;\nif ((&valid)[j] == 0) (&valid)[j] = 1;\n(&valid)[j] = 1;\n}\n");
        let p = view(&c, &cs("f")).unwrap();
        let out = string(&shared_cache_base(&c, &p).unwrap());
        assert!(out.contains("u8 *projectionCache = &valid;"));
        assert!(out.contains("projectionCache[j] = 1;"));
    }

    #[test]
    fn collapses_the_offsets_and_declines_an_escaping_cursor() {
        let c = "void f(char *p, int n) {\nchar *q;\nq = p + 0xA;\ndo {\ns = M2C_FIELD(q, u16 *, -4);\nt = M2C_FIELD(q, u16 *, 2);\nq += 0x10;\np += 0x10;\n} while (--n);\n}\n";
        let clean = cs(c);
        let p = view(&clean, &cs("f")).unwrap();
        let out = string(&collapse_face_cursors(&clean, &p).unwrap());
        assert!(out.contains("M2C_FIELD(p, u16 *, 6);"));
        assert!(out.contains("M2C_FIELD(p, u16 *, 12);"));
        assert!(!out.contains("q +="));
        let bad = cs(&c.replace("q += 0x10;", "call(q);\nq += 0x10;"));
        let p = view(&bad, &cs("f")).unwrap();
        assert!(collapse_face_cursors(&bad, &p).is_none());
        let wide = cs(&c.replace("char *p", "int *p"));
        let p = view(&wide, &cs("f")).unwrap();
        assert!(collapse_face_cursors(&wide, &p).is_none());
    }
}
