//! Give a short indexed minimum scan and a later pointer-based store the same
//! cursor. On legacy MIPS GCC, the multi-block cursor can retain the scan's
//! allocation at the later store without changing the instructions in the scan.
use super::csource::{blank, find};
use super::integer_repair_support::{edit, integer, locals_for, plain_repair_view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, span, Edit};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "array_scan_cursor_reuse";
const LIMIT: usize = 4;
const WORD: &str = r"(?:[su]32|int)";
const COUNT: &str = r"(?:[1-9][0-9]*|0[xX][0-9a-fA-F]+)";
const FLOAT: &str = r"-?(?:[0-9]+\.[0-9]*|\.[0-9]+)(?:[eE][+-]?[0-9]+)?[fF]?";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header", "asm"],
    order: 165,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn string(chars: &[char]) -> String {
    chars.iter().collect()
}

fn at_function_scope(prefix: &[char]) -> bool {
    prefix.iter().filter(|&&c| c == '{').count() == prefix.iter().filter(|&&c| c == '}').count()
}

fn named_pointer_type(context: &[char], symbol: &str, field: &str) -> Option<String> {
    let decl = re(&format!(r"\bextern\s+({IDENT})\s*\*\s*{symbol}\s*;"));
    let matches = decl.find_all(context);
    if matches.len() != 1 {
        return None;
    }
    let kind = string(group(context, &matches[0], 1));
    let structure = re(&format!(
        r"\btypedef\s+struct(?:\s+{IDENT})?\s*\{{([^{{}}]*)\}}\s*{kind}\s*;"
    ));
    let record = structure.search(context, 0)?;
    // A plain float member gives the record word alignment for the round trip.
    let member = re(&format!(r"(?:^|;)\s*(?:f32|float)\s+{field}\s*;"));
    member.search(group(context, &record, 1), 0)?;
    Some(kind)
}

fn target_uses_argument_register(asm: &[char], symbol: &str) -> bool {
    re(&format!(
        r"\blw[ \t]+(?:\$a0|\$4),[ \t]*%lo\({symbol}\)[^\n]*\n(?:[^\n]*\n){{0,3}}[^\n]*\bswc1[^\n]*\((?:\$a0|\$4)\)"
    )).search(asm, 0).is_some()
}

fn fresh_name(context: &[char]) -> String {
    for index in 0.. {
        let name = if index == 0 {
            "cursor".to_owned()
        } else {
            format!("scanCursor{index}")
        };
        if re(&format!(r"\b{name}\b")).search(context, 0).is_none() {
            return name;
        }
    }
    unreachable!()
}

fn header_for_plain_check(header: &[char], source: &[char]) -> Vec<char> {
    let mut clean = blank(header);
    let alias = re_m(&format!(
        r"^[ \t]*typedef[ \t]+(volatile)[ \t]+{IDENT}[ \t]+({IDENT})[ \t]*;"
    ));
    for hit in alias.find_all(&clean) {
        let name = string(group(&clean, &hit, 2));
        let references = re(&format!(r"\b{name}\b"));
        // Unused volatile aliases in the prelude are unrelated to the scan.
        if references.find_all(&clean).len() == 1 && references.search(source, 0).is_none() {
            let (start, end) = span(&hit, 1);
            clean[start..end].fill(' ');
        }
    }
    clean
}

pub fn variants(
    source: &[char],
    name: &[char],
    header: &[char],
    asm: &[char],
) -> Vec<(Vec<char>, Vec<char>)> {
    if re(r"\bswc1\b").search(asm, 0).is_none() {
        return vec![];
    }
    let checked_header = header_for_plain_check(header, source);
    let Some(part) = plain_repair_view(source, name, &checked_header) else {
        return vec![];
    };
    let Some((function_start, _)) = find(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let body = part.body();
    let mut context = blank(header);
    context.push('\n');
    context.extend_from_slice(clean);
    if re_m(r"\b(?:__attribute__|_Alignas|packed)\b|^[ \t]*#\s*pragma\b")
        .search(&context, 0)
        .is_some()
    {
        return vec![];
    }
    let store = re(&format!(
        r"\bdo\s*\{{\s*({IDENT})\s*->\s*({IDENT})\s*=\s*{FLOAT}\s*;\s*\}}\s*while\s*\(\s*0\s*\)\s*;"
    ));
    let stores = finditer(&store, clean, part.opening + 1, part.end);
    if stores.is_empty() {
        return vec![];
    }
    let scan = re(&format!(
        concat!(
            r"\bfor\s*\(\s*({IDENT})\s*=\s*0(\s*);\s*({IDENT})\s*<\s*({COUNT})\s*;\s*({IDENT})\s*\+\+(\s*)\)\s*\{{\s*",
            r"if\s*\(\s*(({IDENT})\s*\[\s*({IDENT})\s*\])\s*<\s*({IDENT})\s*\)\s*\{{\s*",
            r"({IDENT})\s*=\s*(({IDENT})\s*\[\s*({IDENT})\s*\])\s*;\s*",
            r"({IDENT})\s*=\s*({IDENT})\s*;\s*\}}\s*\}}"
        ),
        IDENT = IDENT,
        COUNT = COUNT
    ));
    let locals = locals_for(&part);
    let word_type = re(&format!(r"\A{WORD}\Z"));
    let cursor = fresh_name(&context);
    let mut out = vec![];
    for scan_site in finditer(&scan, clean, part.opening + 1, part.end) {
        let get = |n| group(clean, &scan_site, n);
        let index = string(get(1));
        let array = string(get(8));
        let best = string(get(10));
        let selected = string(get(15));
        if [3, 5, 9, 14, 16].iter().any(|&n| get(n) != get(1))
            || get(8) != get(13)
            || get(10) != get(11)
            || index == best
            || index == selected
            || best == selected
            || [&index, &best, &selected].iter().any(|var| {
                !locals.iter().any(|d| {
                    d.end < span(&scan_site, 0).0
                        && at_function_scope(&clean[part.opening + 1..d.start])
                        && d.name(&part).iter().copied().eq(var.chars())
                        && (*var != &index || word_type.search(d.type_(&part), 0).is_some())
                })
            })
        {
            continue;
        }
        let declaration = re(&format!(r"\b({WORD})\s+{array}\s*\[\s*({COUNT})\s*\]\s*;"));
        let Some(decl) = declaration.search(body, 0) else {
            continue;
        };
        let prefix = &body[..span(&decl, 0).0];
        // Only use an ordinary function-scope array with no possible local shadow.
        let mentions = re(&format!(r"\b{IDENT}\s+\**\s*{array}\s*(?:\[|[;=,])"));
        if !at_function_scope(prefix)
            || mentions.find_all(body).len() != 1
            || !matches!((integer(get(4)), integer(group(body, &decl, 2))),
                          (Some(bound), Some(size)) if 0 < bound && bound <= size && bound <= i128::from(i32::MAX))
        {
            continue;
        }
        let word = string(group(body, &decl, 1));
        for store_site in &stores {
            let (store_start, _) = span(store_site, 0);
            if store_start < span(&scan_site, 0).1 {
                continue;
            }
            let symbol = string(group(clean, store_site, 1));
            let field = string(group(clean, store_site, 2));
            let shadow = re(&format!(r"\b{IDENT}[\s*]+{symbol}\s*[,;)=\[]"));
            if shadow.search(&clean[function_start..part.end], 0).is_some()
                || !target_uses_argument_register(asm, &symbol)
            {
                continue;
            }
            let Some(kind) = named_pointer_type(&context, &symbol, &field) else {
                continue;
            };
            let mut edits: Vec<Edit> = vec![(
                part.opening + 1,
                part.opening + 1,
                cs(&format!("\n    {word} *{cursor};")),
            )];
            for (group, replacement) in [
                (2, format!(", {cursor} = {array}{}", string(get(2)))),
                (6, format!(", {cursor}++{}", string(get(6)))),
                (7, format!("*{cursor}")),
                (12, format!("*{cursor}")),
            ] {
                let (start, end) = span(&scan_site, group);
                edits.push((start, end, cs(&replacement)));
            }
            let (start, end) = span(store_site, 1);
            edits.push((
                start,
                end,
                cs(&format!(
                    "{cursor} = ({word} *){symbol}; (({kind} *){cursor})"
                )),
            ));
            out.push((cs(FAMILY), edit(source, &edits)));
            if out.len() == LIMIT {
                return out;
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "array_scan_cursor_reuse.variants" || a.len() != 4 {
        return None;
    }
    let result = variants(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3]));
    Some(list(&result, |(f, t)| tuple(&[s(f), s(t)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = r#"typedef struct { float speed; } Actor;
extern Actor *player;
int f(void) {
    int samples[4];
    int i;
    int best;
    int picked;
    fill(samples);
    best = 100;
    picked = 0;
    for (i = 0; i < 4; i++) {
        if (samples[i] < best) {
            best = samples[i];
            picked = i;
        }
    }
    do { player->speed = 2.0f; } while (0);
    return picked;
}"#;
    const ASM: &str = "lw $a0, %lo(player)($v0)\nlwc1 $f0, 4($at)\nswc1 $f0, 8($a0)\n";

    fn children(source: &str, header: &str, asm: &str) -> Vec<(Vec<char>, Vec<char>)> {
        variants(&cs(source), &cs("f"), &cs(header), &cs(asm))
    }

    #[test]
    fn combines_scan_and_store_in_one_child() {
        let result = children(SOURCE, "typedef volatile int unusedAlias;", ASM);
        assert_eq!(result.len(), 1);
        let child = string(&result[0].1);
        assert!(child.contains("int *cursor;"));
        assert!(child.contains("for (i = 0, cursor = samples; i < 4; i++, cursor++)"));
        assert!(child.contains("if (*cursor < best) {\n            best = *cursor;"));
        assert!(child.contains(
            "do { cursor = (int *)player; ((Actor *)cursor)->speed = 2.0f; } while (0);"
        ));
    }

    #[test]
    fn requires_assembly_evidence_and_plain_bounded_scan() {
        assert!(children(SOURCE, "", &ASM.replace("$a0", "$v0")).is_empty());
        assert!(children(&SOURCE.replace("i < 4", "i < 5"), "", ASM).is_empty());
        assert!(children(&SOURCE.replace("int i;", "short i;"), "", ASM).is_empty());
        assert!(children(&SOURCE.replace("int i;", "{ int i; }"), "", ASM).is_empty());
        assert!(children(&SOURCE.replace("int i;", "volatile int i;"), "", ASM).is_empty());
        assert!(children(SOURCE, "#define samples read_samples()\n", ASM).is_empty());
        assert!(children(SOURCE, "#pragma pack(1)\n", ASM).is_empty());
        assert!(children(SOURCE, "typedef volatile int alias;\nalias flag;", ASM).is_empty());
        assert!(children(&SOURCE.replace("fill(samples);", "Actor *player;"), "", ASM).is_empty());
    }
}
