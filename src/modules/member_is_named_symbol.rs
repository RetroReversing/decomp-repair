//! A member of a record symbol that lies where another symbol of the source stands, spelled by that symbol: with
//! `extern Rec D_80002000;` whose `m40` is at 0x80002040, and `extern s32 D_80002040;` declared beside it, every
//! `D_80002000.m40` becomes `D_80002040`. A draft that declares both gives the compiler two objects for one address, and it
//! reloads or forwards across them differently from the game's one.
//!
//! Why the program means the same: both spellings name the same word, by the addresses their names carry, and the member
//! is a pointer or a word, as the symbol is. Where the two types differ, a use that would read the type (arithmetic, a
//! subscript, `->`) leaves the source alone. The listing must name the symbol: the target's own reference to it.
//! A rule can't say this: it takes a sum of two names' numbers checked against a third declaration and every use.
use super::cs;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{group, re, span, Edit};
use super::RustRepairMeta;

type Text = Vec<char>;
const FAMILY: &str = "member_is_named_symbol";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "asm"],
    order: 110,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// A declared word type with its spaces made one: `s32`, `void *`. None for anything else.
fn word(kind: &str) -> Option<String> {
    let kind = kind.split_whitespace().collect::<Vec<_>>().join(" ");
    let kind = kind.replace("* *", "**");
    let pointer = kind.ends_with('*');
    (pointer || matches!(kind.as_str(), "s32" | "u32" | "int" | "unsigned int" | "long" | "unsigned long")).then_some(kind)
}

/// The type member `m` of record type `record` is declared with.
fn member_type(clean: &[char], record: &str, member: &str) -> Option<String> {
    let body = re(&format!(r"typedef\s+struct(?:\s+\w+)?\s*\{{(?P<body>[^{{}}]*)\}}\s*{record}\s*;")).search(clean, 0)?;
    let text = group(clean, &body, 1);
    let hit = re(&format!(r"(?:^|;)\s*(?P<kind>(?:unsigned\s+)?\w+[\s*]+){member}\s*;")).search(text, 0)?;
    word(&st(group(text, &hit, 1)))
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let outer = &clean[..part.opening];
    let (start, end) = (part.opening + 1, part.end - 1);
    let body = &clean[start..end];
    let mut edits: Vec<Edit> = vec![];
    let records = re(r"(?m)^[ \t]*extern\s+(?P<record>[A-Za-z_]\w*)\s+(?P<name>(?:D|func|data)_(?P<at>[0-9A-F]{8})\w*)\s*;");
    for record in records.find_all(outer) {
        let (kind, object) = (st(group(outer, &record, 1)), st(group(outer, &record, 2)));
        let Ok(base) = u64::from_str_radix(&st(group(outer, &record, 3)), 16) else { continue };
        let uses = re(&format!(r"(?<![\w.>]){object}\s*\.\s*m(?P<offset>[0-9A-F]+)\b"));
        let mut members: Vec<String> = uses.find_all(body).iter().map(|m| st(group(body, m, 1))).collect();
        members.sort();
        members.dedup();
        for offset in members {
            let Ok(add) = u64::from_str_radix(&offset, 16) else { continue };
            let symbol = format!("D_{:08X}", base + add);
            if symbol == object || !st(asm).contains(&format!("%lo({symbol})")) {
                continue;
            }
            let declaration = re(&format!(r"(?m)^[ \t]*extern\s+(?P<kind>(?:unsigned\s+)?\w+[\s*]+){symbol}\s*;"));
            let Some(declared) = declaration.search(outer, 0).and_then(|d| word(&st(group(outer, &d, 1)))) else { continue };
            let Some(member) = member_type(outer, &kind, &format!("m{offset}")) else { continue };
            let found: Vec<(usize, usize)> = uses.find_all(body).iter().filter(|m| st(group(body, m, 1)) == offset).map(|m| span(m, 0)).collect();
            let plain = |&(a, b): &(usize, usize)| {
                let before = st(&body[..a]);
                let before = before.trim_end();
                let after = st(&body[b..]);
                let after = after.trim_start();
                let stored = (before.is_empty() || before.ends_with([';', '{', '}'])) && after.starts_with('=') && !after.starts_with("==");
                // A cast binds tighter than arithmetic, not than a subscript or a member.
                let cast = re(r"\(\s*(?:unsigned\s+)?\w+\s*\*+\s*\)\Z").search(&cs(before), 0).is_some()
                    && !(after.starts_with(['[', '.']) || after.starts_with("->") || after.starts_with("++") || after.starts_with("--"));
                let tested = (after.starts_with("!=") || after.starts_with("==")) && re(r"\A[!=]=\s*(?:0|NULL)\b").search(&cs(after), 0).is_some();
                let copied = before.ends_with('=') && after.starts_with(';');
                stored || cast || tested || copied
            };
            if declared != member && !found.iter().all(plain) {
                continue;
            }
            edits.extend(found.iter().map(|&(a, b)| (start + a, start + b, cs(&symbol))));
        }
    }
    if edits.is_empty() {
        return vec![];
    }
    vec![(cs(FAMILY), edit(source, &edits))]
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    (name == "member_is_named_symbol.variants").then(|| list(&variants(&text(args[0]), &text(args[1]), &text(args[2])), |(family, child)| tuple(&[s(family), s(child)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const DRAFT: &str = "typedef struct {\n    char pad0[0x40];\n    void *m40;\n} Rec;\nextern Rec D_80002000;\nextern int D_80002040;\nvoid f(void *p) {\n    D_80002000.m40 = p;\n    if (p != 0) {\n        *(s32 *) ((s8 *) D_80002000.m40 + 0x6C) = 1;\n    }\n}\n";
    const ASM: &str = "lui $at, %hi(D_80002040)\nsw $a0, %lo(D_80002040)($at)\n";

    fn all(source: &str, asm: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"), &cs(asm)).into_iter().map(|(_, t)| st(&t)).collect()
    }

    #[test]
    fn the_member_is_spelled_as_the_symbol_at_its_address() {
        let kids = all(DRAFT, ASM);
        assert_eq!(kids.len(), 1);
        assert!(kids[0].contains("    D_80002040 = p;") && kids[0].contains("*) D_80002040 + 0x6C) = 1;"), "{}", kids[0]);
    }

    #[test]
    fn another_address_another_type_or_no_reference_declines() {
        assert!(all(DRAFT, "").is_empty());
        assert!(all(&DRAFT.replace("extern int D_80002040;", "extern int D_80002044;"), ASM).is_empty());
        assert!(all(&DRAFT.replace("extern int D_80002040;", "extern f32 D_80002040;"), ASM).is_empty());
        assert!(all(&DRAFT.replace("(s8 *) D_80002000.m40 + 0x6C", "D_80002000.m40 + 0x6C"), ASM).is_empty());
    }
}
