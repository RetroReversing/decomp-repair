//! Share one inline helper for sibling texture writes that use the same T value.
use super::integer_repair_support::{edit, locals_for, view, IDENT};
use super::pattern_repairs::{contains, finditer, group, re, re_m, span};
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

const FAMILY: &str = "share_native_triangle_texture_store";
const HELPER: &str = "writeTriangleUv";
type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 136,
    lanes: &["local", "beam"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn spell(text: &[char]) -> String {
    text.iter().collect()
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "->s = (s16)") || !contains(source, "->t = (s16)") {
        return vec![];
    }
    let Some(function) = view(source, name) else {
        return vec![];
    };
    let Some((signature, _)) = super::csource::find(source, name) else {
        return vec![];
    };
    let clean = &function.clean;
    let context = [header, &['\n'], &clean[..function.opening]].concat();
    let macro_text = [header, &['\n'], clean.as_slice()].concat();
    let macro_pattern = re_m(&format!(r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+({IDENT})\b"));
    let macros: BTreeSet<_> = macro_pattern
        .find_all(&macro_text)
        .iter()
        .map(|hit| group(&macro_text, hit, 1).to_vec())
        .collect();
    let helper_token = re(&format!(r"\b{HELPER}\b"));
    if helper_token.search(&macro_text, 0).is_some()
        || ["s16", "s", "t", "sOut", "tOut", "static", "__inline__"]
            .iter()
            .any(|name| macros.contains(&cs(name)))
        || contains(&macro_text, "##")
        || re(r"\btypedef\b[^;{}]*\bvolatile\b[^;{}]*\bs16\s*;")
            .search(&context, 0)
            .is_some()
    {
        return vec![];
    }

    let body = function.body();
    let ordinary_declarations = locals_for(&function);
    let shared_declarator = |name: &str, scope: &[char]| {
        re(&format!(
            r"(?:^|[;:{{}}])\s*(?:{IDENT}\s+)+[^;{{}}()\r\n]*,\s*\**\s*{name}\s*(?:[,;=\[])"
        ))
        .search(scope, 0)
        .is_some()
    };
    let local = |name: &[char]| {
        let Some(declaration) = ordinary_declarations
            .iter()
            .find(|item| item.name(&function) == name && item.type_(&function) == cs("s16"))
        else {
            return false;
        };
        let prefix = &clean[function.opening + 1..declaration.start];
        let scope_depth = prefix.iter().fold(0_i32, |depth, byte| match byte {
            '{' => depth + 1,
            '}' => depth - 1,
            _ => depth,
        });
        if macros.contains(name) || scope_depth != 0 {
            return false;
        }
        let name = spell(name);
        let shadow = re(&format!(
            r"(?:^|[;:{{}}])\s*(?:{IDENT}\s+)*(?:{IDENT}\s+|{IDENT}\s*\*\s*)\**\s*{name}\s*(?:[,;=\[])"
        ));
        shadow.find_all(body).len() == 1 && !shared_declarator(&name, body)
    };
    let cursor_type = |cursor: &[char]| {
        if macros.contains(cursor) {
            return false;
        }
        let cursor = spell(cursor);
        let declaration = re(&format!(r"\bextern\s+({IDENT})\s*\*\s*{cursor}\s*;"));
        let Some(pointer) = declaration.search(&context, 0) else {
            return false;
        };
        let kind = spell(group(&context, &pointer, 1));
        if macros.contains(&cs(&kind))
            || shared_declarator(&cursor, body)
            || re(&format!(
                r"(?:^|[;:{{}}(,])\s*(?:{IDENT}\s+)*(?:{IDENT}\s+|{IDENT}\s*\*\s*)\**\s*{cursor}\s*(?:[,;=\[)])"
            ))
            .search(&clean[signature..function.end], 0)
            .is_some()
        {
            return false;
        }
        let record = re(&format!(
            r"\btypedef\s+struct\s*\{{([^{{}}]+)\}}\s*{kind}\s*;"
        ));
        let Some(record) = record.search(&context, 0) else {
            return false;
        };
        let members = group(&context, &record, 1);
        !contains(members, "volatile")
            && re(r"\bs16\s+(?:[A-Za-z_]\w*\s*,\s*)*s\s*,\s*t\s*(?:[,;])")
                .search(members, 0)
                .is_some()
    };

    // A complete depth assignment before the pair excludes a first store that
    // is itself the unbraced body of an if or loop.
    let pairs = re_m(&format!(
        concat!(
            r"^[ \t]*{id} = -\(s32\) \(u16\) {id}->z;\r?\n",
            r"(([ \t]*)({id})->s = \(s16\) ({id});\r?\n",
            r"[ \t]*\3->t = \(s16\) ({id});(\r?\n))"
        ),
        id = IDENT,
    ));
    let cases = finditer(
        &re_m(r"^[ \t]*(?:case[ \t]+(?:0[xX][a-fA-F0-9]+|[0-9]+)|default)[ \t]*:"),
        clean,
        function.opening + 1,
        function.end,
    );
    let mut groups: BTreeMap<(Text, Text), Vec<_>> = BTreeMap::new();
    let identifiers = re(IDENT);
    for hit in finditer(&pairs, clean, function.opening + 1, function.end) {
        let (begin, end) = span(&hit, 1);
        let (context_start, _) = span(&hit, 0);
        let Some(case) = cases.iter().rfind(|hit| span(hit, 0).0 < begin) else {
            continue;
        };
        let cursor = group(clean, &hit, 3);
        let s = group(clean, &hit, 4);
        let t = group(clean, &hit, 5);
        let region = &clean[context_start..end];
        if source[context_start..end] != *region
            || identifiers
                .find_all(region)
                .iter()
                .any(|token| macros.contains(group(region, token, 0)))
            || !local(s)
            || !local(t)
            || !cursor_type(cursor)
        {
            continue;
        }
        groups
            .entry((cursor.to_vec(), t.to_vec()))
            .or_default()
            .push((span(case, 0).0, hit));
    }

    let definition = format!(
        "static __inline__ void {HELPER}(s16 *sOut, s16 *tOut, s16 s, s16 t) {{\n    *sOut = s;\n    *tOut = t;\n}}\n"
    );
    let mut children = Vec::new();
    for ((cursor, t), sites) in groups {
        let [(first_case, first), (second_case, second)] = sites.as_slice() else {
            continue;
        };
        if first_case == second_case || group(clean, first, 4) == group(clean, second, 4) {
            continue;
        }
        let cursor = spell(&cursor);
        let t = spell(&t);
        let mut edits = vec![(signature, signature, cs(&definition))];
        for hit in [first, second] {
            let (begin, end) = span(hit, 1);
            let indent = spell(group(clean, hit, 2));
            let s = spell(group(clean, hit, 4));
            let newline = spell(group(clean, hit, 6));
            edits.push((
                begin,
                end,
                cs(&format!(
                    "{indent}{HELPER}(&{cursor}->s, &{cursor}->t, {s}, {t});{newline}"
                )),
            ));
        }
        children.push((cs(FAMILY), edit(source, &edits)));
    }
    children
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if name != "share_native_triangle_texture_store.variants" {
        return None;
    }
    let [source, name, header] = args else {
        return None;
    };
    Some(list(
        &variants(&text(source), &text(name), &text(header)),
        |(family, child)| tuple(&[s(family), s(child)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE: &str = "\
typedef struct { s16 x, y, z, s, t, rg, ba; } Vertex;
extern Vertex *out;
extern Vertex *screen;
void draw(int mode) {
s16 left;
s16 right;
s16 v;
s16 z;
v = 12;
switch (mode) {
case 1:
left = 32;
z = -(s32) (u16) screen->z;
out->s = (s16) left;
out->t = (s16) v;
out->z = z;
break;
case 3:
right = 64;
z = -(s32) (u16) screen->z;
out->s = (s16) right;
out->t = (s16) v;
out->z = z;
break;
}
}
";

    #[test]
    fn introduces_one_helper_and_replaces_both_pairs() {
        let output = variants(&cs(FIXTURE), &cs("draw"), &[]);
        assert_eq!(output.len(), 1);
        let (tag, source) = &output[0];
        assert_eq!(tag, &cs(FAMILY));
        let rewritten = spell(source);
        assert_eq!(
            rewritten
                .matches("static __inline__ void writeTriangleUv")
                .count(),
            1
        );
        assert!(rewritten.contains("writeTriangleUv(&out->s, &out->t, left, v);"));
        assert!(rewritten.contains("writeTriangleUv(&out->s, &out->t, right, v);"));
        assert_eq!(rewritten.matches("out->z = z;").count(), 2);
        assert!(!rewritten.contains("out->t = (s16)"));
    }

    #[test]
    fn rejects_unsafe_and_unpaired_sites() {
        for (from, to) in [
            ("s16 v;", "volatile s16 v;"),
            ("v = 12;", "v = 12; remember(&v);"),
            ("case 3:\n", ""),
            ("extern Vertex *out;", "extern Vertex *volatile out;"),
            (
                "s16 x, y, z, s, t, rg, ba;",
                "s16 x, y, z; volatile s16 s, t;",
            ),
            ("right = 64;", "volatile s16 right; right = 64;"),
            ("right = 64;", "Vertex *out; right = 64;"),
            ("right = 64;", "Vertex*out; right = 64;"),
            ("right = 64;", "s16 other, v; right = 64;"),
            ("out->s = (s16) right;", "if (mode)\nout->s = (s16) right;"),
            (
                "out->s = (s16) right;",
                "/* coordinate */ out->s = (s16) right;",
            ),
            (
                "extern Vertex *screen;",
                "extern Vertex *screen;\n#define t r",
            ),
        ] {
            let source = FIXTURE.replace(from, to);
            assert!(variants(&cs(&source), &cs("draw"), &[]).is_empty(), "{to}");
        }
        assert!(variants(&cs(FIXTURE), &cs("draw"), &cs("void writeTriangleUv();")).is_empty());
    }
}
