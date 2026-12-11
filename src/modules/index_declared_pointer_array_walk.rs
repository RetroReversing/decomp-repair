//! Index an already declared pointer array using the walk's synchronized counter.
//!
//! The counted and pointer inductions start together and advance exactly
//! once on the same guarded latch. This leaves the array declaration,
//! element loads, other cursor and control flow intact.
use super::integer_repair_support::{edit, plain_repair_view, IDENT, NUMBER};
use super::jutil::named;
use super::pattern_repairs::{re, re_m, span};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "index_declared_pointer_array_walk";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn s(t: &[char]) -> String {
    t.iter().collect()
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let header = s(header);
    let directives: Text = header.lines().filter(|l| l.trim_start().starts_with('#'))
        .flat_map(|l| l.chars().chain(std::iter::once('\n'))).collect();
    // Keep the standard field macro and screen every other visible macro.
    // Blanking its definition in the analysis copy preserves edit offsets.
    let field = re_m(r"^[ \t]*#\s*define\s+M2C_FIELD([^\n]*)");
    let defs = field.find_all(source);
    let [def] = defs.as_slice() else { return vec![] };
    let macro_body = &source[def[2].unwrap()..def[3].unwrap()];
    if macro_body.iter().filter(|c| !c.is_whitespace()).collect::<String>()
        != "(expr,type_ptr,offset)(*(type_ptr)((s8*)(expr)+(offset)))"
    {
        return vec![];
    }
    let mut screened = source.to_vec();
    let (a, b) = span(def, 0);
    screened[a..b].fill(' ');
    let Some(part) = plain_repair_view(&screened, name, &directives) else { return vec![] };
    let body = part.body();
    let shape = re(&format!(concat!(
        r"\A\s*s32\s+(?P<index>{id})\s*;\n",
        r"(?P<declaration>[ \t]*void\s*\*\s*\*\s*(?P<cursor>{id})\s*;[ \t]*\n)",
        r"\s*void\s*\*\s*(?P<row>{id})\s*;\s*",
        r"(?P=row)\s*=\s*(?P<parameter>{id})\s*;\s*(?P=index)\s*=\s*0\s*;\n",
        r"(?P<initial>[ \t]*(?P=cursor)\s*=\s*(?P<table>{id})\s*;[ \t]*\n)",
        r"\s*for\s*\(\s*;\s*;\s*\)\s*\{{\s*if\s*\(\s*(?P=index)\s*<\s*(?P<bound>{id})\s*\)\s*\{{\s*",
        r"if\s*\(\s*M2C_FIELD\(\s*M2C_FIELD\(\s*(?P<read>\*\s*(?P=cursor))\s*,\s*void\s*\*\s*\*\s*,\s*{num}\s*\)\s*,\s*s32\s*\*\s*,\s*{num}\s*\)\s*==\s*0\s*\)\s*\{{\s*",
        r"M2C_FIELD\(\s*(?P=row)\s*,\s*s8\s*\*\s*,\s*{num}\s*\)\s*=\s*0\s*;\s*\}}\s*",
        r"(?P=row)\s*\+=\s*{num}\s*;\n",
        r"(?P<step>[ \t]*(?P=cursor)\s*\+=\s*1\s*;[ \t]*\n)",
        r"\s*(?P=index)\s*\+=\s*1\s*;\s*continue\s*;\s*\}}\s*break\s*;\s*\}}\s*\}}?\s*\Z"
    ), id = IDENT, num = NUMBER));
    let Some(hit) = shape.match_at(body, 0) else { return vec![] };
    let g = |key| named(&shape, body, &hit, key).unwrap();
    let (index, cursor, row, parameter, table) = (s(g("index")), s(g("cursor")), s(g("row")), s(g("parameter")), s(g("table")));
    let bound = s(g("bound"));
    let identifiers = [&index, &cursor, &row, &parameter, &table, &bound];
    if identifiers.iter().enumerate().any(|(i, name)| identifiers[..i].contains(name)) {
        return vec![];
    }
    let signature = re(&format!(r"\bvoid\s+{}\s*\(\s*void\s*\*\s*{parameter}\s*\)\s*\{{", s(name)));
    let scope = &part.clean[..part.opening + 1];
    let declaration = re_m(&format!(r"^[ \t]*extern\s+void\s*\*\s*{table}\s*\[\s*(?:{NUMBER})?\s*\]\s*;"));
    if signature.search(scope, 0).is_none() || declaration.find_all(scope).len() != 1 {
        return vec![];
    }
    let table_mentions = re(&format!(r"\b{table}\b"));
    if table_mentions.find_all(body).len() != 1 || table_mentions.find_all(scope).len() != 1
        || table_mentions.search(&cs(&header), 0).is_some()
        || re_m(r"^[ \t]*#\s*undef\s+M2C_FIELD\b").search(source, 0).is_some()
    {
        return vec![];
    }
    let lo = part.opening + 1;
    let mut edits: Vec<_> = ["declaration", "initial", "step"].iter().map(|key| {
        let (a, b) = span(&hit, shape.names[*key]);
        (lo + a, lo + b, vec![])
    }).collect();
    let (a, b) = span(&hit, shape.names["read"]);
    edits.push((lo + a, lo + b, cs(&format!("{table}[{index}]"))));
    vec![(cs(FAMILY), edit(source, &edits))]
}

pub fn dispatch(function: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    if function != "index_declared_pointer_array_walk.variants" {
        return None;
    }
    let children = variants(&text(args[0]), &text(args[1]), &text(args[2]));
    Some(list(&children, |(family, child)| tuple(&[s(family), s(child)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))
extern s32 count;
extern void *table[];
void f(void *initial) {
    s32 i;
    void **item;
    void *row;
    row = initial;
    i = 0;
    item = table;
    for (;;) {
        if (i < count) {
            if (M2C_FIELD(M2C_FIELD(*item, void **, 4), s32 *, 8) == 0) {
                M2C_FIELD(row, s8 *, 12) = 0;
            }
            row += 16;
            item += 1;
            i += 1;
            continue;
        }
        break;
    }
}
";

    fn trials(source: &str) -> Vec<(Text, Text)> {
        variants(&cs(source), &cs("f"), &[])
    }

    #[test]
    fn indexed_walk_preserves_the_array_and_other_induction() {
        let found = trials(SOURCE);
        assert_eq!(found.len(), 1);
        let expected = SOURCE.replace("    void **item;\n", "")
            .replace("    item = table;\n", "")
            .replace("            item += 1;\n", "")
            .replace("*item, void", "table[i], void");
        assert_eq!(s(&found[0].1), expected);
    }

    #[test]
    fn requires_the_declared_array_identity() {
        for source in [
            SOURCE.replace("*table[]", "*table").replace("item = table", "item = &table"),
            SOURCE.replace("extern void *table[];", "extern void *volatile table[];"),
        ] {
            assert!(trials(&source).is_empty());
        }
        assert!(variants(&cs(SOURCE), &cs("f"), &cs("extern void *table;")).is_empty());
    }

    #[test]
    fn requires_synchronized_initialization_and_latch() {
        for source in [
            SOURCE.replace("i = 0", "i = 1"),
            SOURCE.replace("item += 1", "item += 2"),
            SOURCE.replace("i += 1", "i += 2"),
            SOURCE.replace("            item += 1;", "            if (other) continue;\n            item += 1;"),
            SOURCE.replace("i < count", "i < item"),
        ] {
            assert!(trials(&source).is_empty());
        }
    }
}
