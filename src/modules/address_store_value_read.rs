//! Rust-only repair: a store whose value is the address of a word global, where the game stored the global's value.
//!
//! m2c reads a word global as `D_800B2FE0` and a global it only sees an address of as `&D_800B2FE0`. When a draft (a
//! saved best, or an earlier repair that took addresses for values) stores that address, gcc builds it (`lui; addiu
//! %lo(D_800B2FE0)`) where the target loads the word (`lui; lw %lo(D_800B2FE0)`) and stores it. A linked free-list
//! push on a KMC GCC 2.7.2 N64 object allocator (`-G0 -mips3 -mgp32 -mfp32 -O2`): written `= D_800B2FE0;` it matched.
//! The reverse spelling is the `global_value_address` module.
//!
//! Offered for `LV = &S;` and `LV = (T)&S;` (T a word integer type) when the source or header declares `extern T S;`
//! for a word scalar T: one child per such statement and one with all of them. An array, a pointer or a byte or
//! halfword global is never rewritten: its address is the value. Neither is a code label (`sub_08016398`), which m2c
//! declares `extern M2C_UNK` because it only knows the address: reading it would store instructions. Nor is the address
//! kept in a local or parameter declared a pointer (`int *base = &D_800B2FE0;`, a GBA handle resolve's staged base):
//! its type asks for the address, and the value put there is another program.
//!
//! The reverse for code: m2c declares a function it only sees an address of `extern M2C_UNK sub_08015DD4;`, so a bare
//! `LV = sub_08015DD4;` stores the first instructions where the game stored the address. Family `code_label_address`
//! writes `&` there, and on a bare code label passed as a call argument: one child each and one with all. A
//! 34-instruction GBA function (`old_agbcc -mthumb-interwork -O2`): 200 -> 0.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, re, slice, Edit};
use super::wave3_m_util::{grp, rfind_ch, span};
use super::{cs, escape, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "address_store_value_read",
    families: &["stored_address_value_read", "code_label_address"],
    needs: &["source", "name", "header", "asm"],
    order: 1000,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

/// A label that names code: its address is the value, there is no word to read.
fn code_label(symbol: &[char]) -> bool {
    let name: String = symbol.iter().collect();
    ["sub_", "func_", "_0"].iter().any(|prefix| {
        name.strip_prefix(prefix).is_some_and(|rest| rest.len() >= 4 && rest.chars().all(|c| c.is_ascii_hexdigit() || c == '_'))
    })
}

const FAMILY: &str = "stored_address_value_read";
const CODE_FAMILY: &str = "code_label_address";
const LIMIT: usize = 6;
const WORD: &str = r"(?:s32|u32|int|unsigned\s+int|M2C_UNK|M2C_UNK32)";

fn is_word(source: &[char], header: &[char], symbol: &[char]) -> bool {
    let mut both = source.to_vec();
    both.push('\n');
    both.extend_from_slice(header);
    let e: String = escape(symbol).iter().collect();
    re(&format!(r"\bextern\s+{WORD}\s+{e}\s*;")).search(&both, 0).is_some()
}

/// A name somebody gave a symbol m2c only saw the address of (`extern M2C_UNK initCursor;`): most are functions, their
/// `sub_X` renamed, and nothing here says otherwise. m2c's own `D_X` is data.
fn named_unknown(source: &[char], header: &[char], symbol: &[char]) -> bool {
    let e: String = escape(symbol).iter().collect();
    let unknown = re(&format!(r"\bextern\s+M2C_UNK(?:32)?\s+{e}\s*;"));
    !symbol.starts_with(&['D', '_']) && (unknown.search(source, 0).is_some() || unknown.search(header, 0).is_some())
}

/// A bare code label declared as a word, stored or passed where its address belongs: `&` written before it.
fn code_addresses(source: &[char], clean: &[char], body: (usize, usize), header: &[char]) -> Vec<(Text, Text)> {
    let store = re(&format!(r"(?<![=!<>+\-*/%&|^])=(?!=)\s*(?:\(\s*{WORD}\s*\)\s*)?(?P<s>{IDENT})\s*;"));
    let argument = re(&format!(r"(?<=[(,])\s*(?P<s>{IDENT})\s*(?=[,)])"));
    let mut edits: Vec<Edit> = vec![];
    for pattern in [&store, &argument] {
        for hit in finditer(pattern, clean, body.0, body.1) {
            let (a, b) = span(&hit, 1);
            let symbol = clean[a..b].to_vec();
            if !code_label(&symbol) || !is_word(source, header, &symbol) {
                continue;
            }
            let mut taken = vec!['&'];
            taken.extend(&symbol);
            edits.push((a, b, taken));
        }
    }
    edits.sort();
    let mut children: Vec<(Text, Text)> = edits.iter().take(LIMIT).map(|e| (cs(CODE_FAMILY), edit(source, std::slice::from_ref(e)))).collect();
    if edits.len() > 1 {
        children.push((cs(CODE_FAMILY), edit(source, &edits)));
    }
    children
}

/// Whether `target`, the text before a statement's `=`, is a plain name declared a pointer: here (`T *p`, `T a, *p`), or in the
/// function's `signature` or `body` when it is assigned by name alone.
fn pointer_name(target: &[char], signature: &[char], body: &[char]) -> bool {
    let kind = format!(r"(?:(?:const|volatile|static|register|struct|union|unsigned|signed)\s+)*{IDENT}(?:\s+const)?");
    let pointer = r"\*[\s*]*(?:const\s+)?";
    let declared = format!(r"{kind}(?:\s*{pointer}|\s[^;(){{}}]*,\s*{pointer})");
    if re(&format!(r"^\s*{declared}{IDENT}\s*$")).search(target, 0).is_some() {
        return true;
    }
    let name: String = target.iter().collect();
    let name = name.trim();
    if re(&format!(r"^{IDENT}$")).search(&cs(name), 0).is_none() {
        return false;
    }
    let e: String = escape(&cs(name)).iter().collect();
    re(&format!(r"[(,]\s*{kind}\s*{pointer}{e}\s*[,)]")).search(signature, 0).is_some()
        || re(&format!(r"[;{{}}]\s*{declared}{e}\s*[;,=]")).search(body, 0).is_some()
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let store = re(&format!(r"(?<![=!<>+\-*/%&|^])=(?!=)\s*(?P<rhs>(?:\(\s*{WORD}\s*\)\s*)?(?&)\s*(?P<s>{IDENT}))\s*;"));
    let mut edits: Vec<Edit> = vec![];
    for hit in finditer(&store, &part.clean, part.opening + 1, part.end) {
        let symbol = grp(&part.clean, &hit, 2).unwrap().to_vec();
        if code_label(&symbol) || !is_word(source, header, &symbol) || named_unknown(source, header, &symbol) {
            continue;
        }
        let hs = hit[0].unwrap();
        let line_start = [';', '{', '}'].iter().map(|&c| rfind_ch(&part.clean, c, 0, hs).map_or(-1, |p| p as isize)).max().unwrap() + 1;
        let sym: String = escape(&symbol).iter().collect();
        if re(&format!(r"\b{sym}\b")).search(slice(&part.clean, line_start as usize, hs), 0).is_some() {
            continue;
        }
        let target = slice(&part.clean, line_start as usize, hs);
        let signature = [';', '}'].iter().map(|&c| rfind_ch(&part.clean, c, 0, part.opening).map_or(0, |p| p + 1)).max().unwrap();
        if pointer_name(target, slice(&part.clean, signature, part.opening), slice(&part.clean, part.opening, part.end)) {
            continue;
        }
        // where the listing builds this address and never loads the word there, the address is what it stores
        let listed = |op: &str| re(&format!(r"\b(?:{op})\s[^\n]*%lo\({sym}\)")).search(asm, 0).is_some();
        if listed("addiu|ori") && !listed("lw") {
            continue;
        }
        let (a, b) = span(&hit, 1);
        edits.push((a, b, symbol));
    }
    let mut children: Vec<(Text, Text)> = edits.iter().take(LIMIT).map(|e| (cs(FAMILY), edit(source, std::slice::from_ref(e)))).collect();
    if edits.len() > 1 {
        children.push((cs(FAMILY), edit(source, &edits)));
    }
    children.extend(code_addresses(source, &part.clean, (part.opening + 1, part.end), header));
    children
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "address_store_value_read.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2]), &if a.len() > 3 { text(a[3]) } else { vec![] }), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "extern s32 D_800B2FE0;\nextern char D_802028E0[];\ns32 push(s32 off) {\n    *(s32 *)(D_802028E0 + off) = (s32)&D_800B2FE0;\n    return 0;\n}\n";

    fn children(source: &str, header: &str) -> Vec<String> {
        variants(&cs(source), &cs("push"), &cs(header), &[]).iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn the_word_is_stored_not_its_address() {
        assert_eq!(children(SOURCE, ""), [SOURCE.replace("(s32)&D_800B2FE0", "D_800B2FE0")]);
        let bare = SOURCE.replace("(s32)&", "&").replace("extern s32 D_800B2FE0;\n", "");
        assert!(children(&bare, "").is_empty());
        assert!(children(&bare, "extern u32 D_800B2FE0;")[0].contains("= D_800B2FE0;"));
    }

    #[test]
    fn a_renamed_function_keeps_its_address() {
        let source = |decl: &str, name: &str| format!("{decl}\ns32 push(void) {{\n    s32 v;\n    v = &{name};\n    return v;\n}}\n");
        assert!(children(&source("extern M2C_UNK initCursor;", "initCursor"), "").is_empty());
        assert!(children(&source("", "initCursor"), "extern M2C_UNK initCursor;").is_empty());
        assert_eq!(children(&source("extern s32 gCount;", "gCount"), "").len(), 1);
        assert_eq!(children(&source("extern M2C_UNK D_3000B38;", "D_3000B38"), "").len(), 1);
    }

    #[test]
    fn arrays_pointers_and_narrow_globals_keep_their_address() {
        for decl in ["extern u8 D_800B2FE0[];", "extern s32 *D_800B2FE0;", "extern u16 D_800B2FE0;"] {
            assert!(children(&SOURCE.replace("extern s32 D_800B2FE0;", decl), "").is_empty());
        }
    }

    #[test]
    fn a_pointer_local_keeps_the_address() {
        let run = |decl: &str, store: &str| children(&format!("extern int D_1;\ns32 push(int *a, s32 n) {{\n    s32 v;\n{decl}    {store}\n    return 0;\n}}\n"), "");
        // a handle resolve's base address, staged: in its declaration, by name, in a list, in a parameter
        assert!(run("", "{ Handle **s_ = &slot; int *b_ = &D_1; v = *b_; }").is_empty());
        assert!(run("    int *b;\n", "b = &D_1;").is_empty());
        assert!(run("    u32 x, *b;\n", "b = (s32)&D_1;").is_empty());
        assert!(run("", "int x, *b = &D_1;").is_empty());
        assert!(run("", "a = &D_1;").is_empty());
        // an integer, a store through a pointer and a product of the same name are no pointer declaration
        assert_eq!(run("", "v = (s32)&D_1;").len(), 1);
        assert_eq!(run("", "*a = (s32)&D_1;").len(), 1);
        assert_eq!(run("", "n = 2 * v; v = (s32)&D_1;").len(), 1);
    }

    #[test]
    fn a_code_label_keeps_its_address() {
        for label in ["sub_08016398", "func_80016398"] {
            let source = SOURCE.replace("D_800B2FE0", label).replace("extern s32", "extern M2C_UNK");
            assert!(children(&source, "").is_empty());
        }
    }

    #[test]
    fn a_bare_code_label_takes_its_address() {
        let source = "extern M2C_UNK sub_08015DD4;\nvoid push(void **p) {\n    p[0] = sub_08015DD4;\n    g(p, sub_08015DD4);\n    sub_08015DD4(p);\n}\n";
        let kids = children(source, "");
        assert_eq!(kids.len(), 3);
        assert_eq!(kids[0], source.replace("= sub_08015DD4;", "= &sub_08015DD4;"));
        assert!(kids[2].contains("= &sub_08015DD4;") && kids[2].contains("g(p, &sub_08015DD4);") && kids[2].contains("    sub_08015DD4(p);"));
        assert!(children(&source.replace("extern M2C_UNK sub_08015DD4;", "void sub_08015DD4(void **);"), "").is_empty());
    }

    #[test]
    fn one_child_each_and_all_together() {
        let two = SOURCE.replace("    return 0;", "    *(s32 *)(D_802028E0 + 4) = (s32)&D_800B2FE0;\n    return 0;");
        let kids = children(&two, "");
        assert_eq!(kids.len(), 3);
        assert!(!kids[2].contains("&D_800B2FE0"));
    }

    #[test]
    fn a_comparison_or_a_use_elsewhere_is_left_alone() {
        assert!(children(&SOURCE.replace(" = (s32)&D_800B2FE0;", " == (s32)&D_800B2FE0;"), "").is_empty());
        assert!(children(&SOURCE.replace("(s32)&D_800B2FE0;", "(s32)&D_800B2FE0 + 4;"), "").is_empty());
    }

    #[test]
    fn an_address_the_listing_builds_is_kept() {
        let source = cs("extern s32 D_800B2FE0;\nvoid push(s32 *p) {\n    *p = &D_800B2FE0;\n}\n");
        let made = |asm: &str| variants(&source, &cs("push"), &[], &cs(asm)).len();
        assert_eq!(made("lui $v0, %hi(D_800B2FE0)\naddiu $v0, $v0, %lo(D_800B2FE0)\n"), 0);
        assert_eq!(made("lui $v0, %hi(D_800B2FE0)\nlw $v0, %lo(D_800B2FE0)($v0)\n"), 1);
    }
}
