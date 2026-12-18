//! Use an existing S-first helper where another helper writes the same texture fields.
use super::c_scan::enclosing_block;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, contains, finditer, group, re, re_m, span};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "reuse_s_first_uv_helper";
type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 137,
    lanes: &["local", "beam"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn spelling(text: &[char]) -> String {
    text.iter().collect()
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "writeProjectedQuadUv") || !contains(source, "writeTriangleUv") {
        return vec![];
    }
    let Some(function) = view(source, name) else { return vec![] };
    let Some((signature, _)) = super::csource::find(source, name) else { return vec![] };
    let clean = &function.clean;
    let prefix = &clean[..signature];
    let context = [header, &['\n'], prefix].concat();
    let macros = re_m(&format!(r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+({IDENT})\b"));
    let macros = macros.find_all(&context);
    let macro_name = |name: &[char]| macros.iter().any(|hit| group(&context, hit, 1) == name);
    let declares = |name: &str| macro_name(&cs(name));
    let arch = cs("mips");
    let scalar = |name: &str| super::integer_abi::scalar(&cs(name), &context, Some(&arch), &[]);
    if contains(&context, "##") || scalar("s16") != Some((16, true))
        || scalar("u16") != Some((16, false)) || scalar("s32") != Some((32, true))
        || ["static", "__inline__", "s16", "u16", "s32", "s", "t", "sOut", "tOut",
            "normalizeVertexHalfword", "writeProjectedQuadUv", "writeTriangleUv"]
            .iter().any(|name| declares(name))
    {
        return vec![];
    }
    let helpers = [
        r"\bstatic\s+__inline__\s+s16\s+normalizeVertexHalfword\(s32 ({})\)\s*\{\s*return \(s16\)\(u16\)\1;\s*\}",
        r"\bstatic\s+__inline__\s+void\s+writeTriangleUv\(s16 \*sOut, s16 \*tOut, s16 s, s16 t\)\s*\{\s*\*sOut = s;\s*\*tOut = t;\s*\}",
        r"\bstatic\s+__inline__\s+void\s+writeProjectedQuadUv\(s16 \*tOut, s16 \*sOut, s16 t, s16 s\)\s*\{\s*\*tOut = t;\s*\*sOut = normalizeVertexHalfword\(s\);\s*\}",
    ];
    for pattern in helpers {
        let pattern = re(&pattern.replace("{}", IDENT));
        if pattern.find_all(prefix).len() != 1 {
            return vec![];
        }
    }

    let call = re_m(&format!(
        r"^([ \t]*)writeProjectedQuadUv\((?&)({IDENT})->t, (?&)\2->s, ({IDENT}), ({IDENT})\);\r?$"
    ));
    let start = function.opening;
    let end = function.end;
    let local_short = |name: &[char], read: usize| {
        if macro_name(name) {
            return false;
        }
        let name = spelling(name);
        let declaration = re_m(&format!(r"^[ \t]*s16 ({name});\r?$"));
        let shadow = re(&format!(
            r"(?:^|[;:{{}}(,])\s*(?:(?:{IDENT}\s+)*{IDENT}\s+|(?:{IDENT}\s+)*{IDENT}\s*\*\s*)\**{name}\s*(?:[,;=\[)])"
        ));
        let valid = |at: usize| {
            enclosing_block(clean, at as isize, start as isize)
                .and_then(|block| close(clean, block as usize, '{', '}'))
                .is_some_and(|limit| at < read && read < limit)
        };
        let candidates = finditer(&declaration, clean, start, end);
        // Qualifiers or another spelling can hide a declaration from the
        // exact short pattern. Refuse it rather than changing a volatile read.
        finditer(&shadow, clean, signature, end).len() == candidates.len()
            && candidates.iter().any(|hit| valid(span(hit, 1).0))
    };
    let mut proposals = Vec::new();
    for hit in finditer(&call, clean, start, end) {
        let (lo, hi) = span(&hit, 0);
        let cursor = spelling(group(clean, &hit, 2));
        let t = group(clean, &hit, 3);
        let s = group(clean, &hit, 4);
        if source[lo..hi] != clean[lo..hi] || declares(&cursor) || !local_short(t, lo) || !local_short(s, lo) {
            continue;
        }
        let pointer = re(&format!(r"\bextern\s+({IDENT})\s*\*\s*{cursor}\s*;"));
        let pointers = pointer.find_all(&context);
        let [pointer] = pointers.as_slice() else { continue };
        let kind = spelling(group(&context, pointer, 1));
        if declares(&kind) || re(&format!(
            r"(?:^|[;:{{}}(,])\s*(?:{IDENT}\s+)*(?:{IDENT}\s+|{IDENT}\s*\*\s*)\**\s*{cursor}\s*(?:[,;=\[)])"
        )).search(&clean[signature..end], 0).is_some() {
            continue;
        }
        let record = re(&format!(r"\btypedef\s+struct\s*\{{([^{{}}]+)\}}\s*{kind}\s*;"));
        let records = record.find_all(&context);
        let [record] = records.as_slice() else { continue };
        let members = group(&context, record, 1);
        if contains(members, "volatile") || re(r"\bs16\s+(?:[A-Za-z_]\w*\s*,\s*)*s\s*,\s*t\s*(?:[,;])")
            .search(members, 0).is_none()
        {
            continue;
        }
        let indent = spelling(group(clean, &hit, 1));
        let (s, t) = (spelling(s), spelling(t));
        let line_end = if clean[hi - 1] == '\r' { "\r" } else { "" };
        let replacement = format!("{indent}writeTriangleUv(&{cursor}->s, &{cursor}->t, {s}, {t});{line_end}");
        proposals.push((cs(FAMILY), edit(source, &[(lo, hi, cs(&replacement))])));
        if proposals.len() == 8 {
            break;
        }
    }
    proposals
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    let [source, function, header] = args else { return None };
    (name == "reuse_s_first_uv_helper.variants").then(|| {
        list(&variants(&text(source), &text(function), &text(header)),
             |(family, source)| tuple(&[s(family), s(source)]))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const HELPERS: &str = concat!(
        "typedef struct {s16 x, s, t, rg;} Vertex;\nextern Vertex *out;\n",
        "static __inline__ s16 normalizeVertexHalfword(s32 v) {return (s16)(u16)v;}\n",
        "static __inline__ void writeTriangleUv(s16 *sOut, s16 *tOut, s16 s, s16 t) {\n*sOut = s;\n*tOut = t;\n}\n",
        "static __inline__ void writeProjectedQuadUv(s16 *tOut, s16 *sOut, s16 t, s16 s) {\n*tOut = t;\n*sOut = normalizeVertexHalfword(s);\n}\n",
        "void draw(int kind) {\ns16 tCoord;\nswitch (kind) {\ncase 1:\n{\ns16 sCoord;\n",
        "sCoord = vertex_s();\ntCoord = vertex_t();\n",
        "writeProjectedQuadUv(&out->t, &out->s, tCoord, sCoord);\n",
        "}\nbreak;\ncase 2:\n{\ns16 sCoord;\nsCoord = 0;\nother(sCoord);\n}\nbreak;\n}\n}\n",
    );
    const TYPES: &str = "typedef signed short s16; typedef unsigned short u16; typedef int s32;";

    #[test]
    fn uses_the_existing_helper_with_typed_distinct_fields_and_values() {
        let propose = |source: &str, header: &str| variants(&cs(source), &cs("draw"), &cs(header));
        let expected = HELPERS.replace(
            "writeProjectedQuadUv(&out->t, &out->s, tCoord, sCoord);",
            "writeTriangleUv(&out->s, &out->t, sCoord, tCoord);",
        );
        assert_eq!(propose(HELPERS, TYPES), vec![(cs(FAMILY), cs(&expected))]);
        for change in [
            HELPERS.replace("&out->s, tCoord", "&otherOut->s, tCoord"),
            HELPERS.replace("s16 x, s, t", "volatile s16 x, s, t"),
            HELPERS.replace("s16 tCoord;", "volatile s16 tCoord;"),
            HELPERS.replace("normalizeVertexHalfword(s);", "normalizeVertexHalfword(s + 1);"),
            HELPERS.replace("*sOut = s;", "*sOut = s + 1;"),
        ] {
            assert!(propose(&change, TYPES).is_empty(), "{change}");
        }
        assert!(propose(HELPERS, &format!("{TYPES}\n#define sCoord observable")).is_empty());
    }
}
