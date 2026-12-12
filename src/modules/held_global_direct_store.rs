//! Give repeated direct scalar stores a local pointer to the same object.
//! Some MIPS targets retain the symbol's high half across calls and use its
//! low relocation as each store displacement, without forming a full address.
use super::csource::blank;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{group, re, re_m};
use super::target_guarded_record_byte_offset::assembly_lines;
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "held_global_direct_store";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header", "asm"],
    order: 1001,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn held_word_symbols(asm: &[char]) -> Vec<String> {
    let lines: String = assembly_lines(asm).into_iter().collect();
    let high = re(&format!(r"\Alui (\$s[0-7]),%hi\(({IDENT})\)\Z"));
    let mut symbols = Vec::new();
    for (i, line) in lines.lines().enumerate() {
        let (op, _) = line.split_once(' ').unwrap_or((line, ""));
        if op.starts_with(['b', 'j']) {
            break;
        }

        let text = cs(line);
        let Some(load) = high.match_at(&text, 0) else { continue };
        let reg: String = group(&text, &load, 1).iter().collect();
        let sym: String = group(&text, &load, 2).iter().collect();
        let mut stores = 0;
        let mut called = false;
        let store_suffix = format!(",%lo({sym})({reg})");
        for instruction in lines.lines().skip(i + 1) {
            let (op, args) = instruction.split_once(' ').unwrap_or((instruction, ""));
            let first = args.split(',').next().unwrap_or("");
            if first == reg && !op.starts_with('b') && !matches!(op, "sb" | "sh" | "sw" | "sd") {
                break;
            }
            called |= matches!(op, "jal" | "jalr" | "bal");
            if op == "sw" && args.ends_with(&store_suffix) {
                stores += 1;
                if stores >= 2 && called {
                    symbols.push(sym);
                    break;
                }
            }
        }
    }
    symbols.sort();
    symbols.dedup();
    symbols
}

pub fn variants(source: &[char], name: &[char], header: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let Some((start, _)) = super::csource::find(source, name) else { return vec![] };
    let context = blank(&[header, &['\n'], source].concat());
    if re_m(r"^[ \t]*#\s*(?:include(?:_next)?|import)\b|\\[ \t]*\n|##|\b(?:asm|__asm__|__LINE__|__COUNTER__)\b")
        .search(&context, 0).is_some()
    {
        return vec![];
    }
    let body = part.body();
    let body_start = part.opening + 1;
    let decls = re(&format!(r"\A(?:\s*(?:void|int|[su](?:8|16|32))\b\s*\**\s*{IDENT}\s*;)*"));
    let insert = body_start + decls.match_at(body, 0).unwrap()[1].unwrap();
    let mut out = Vec::new();

    for sym in held_word_symbols(asm) {
        let word = re(&format!(r"\b{sym}\b"));
        let local = format!("held_store_{sym}");
        if word.search(&part.clean[start..part.opening], 0).is_some()
            || re(&format!(r"\b{local}\b")).search(&context, 0).is_some()
            || re_m(&format!(r"^[ \t]*#[^\n]*\b{sym}\b")).search(&context, 0).is_some()
            || re_m(r"^[ \t]*#\s*(?:define|undef)\s+(?:s32|u32|int|signed|unsigned)\b")
                .search(&context, 0).is_some()
        {
            continue;
        }

        let before = blank(&[header, &['\n'], &part.clean[..start]].concat());
        let declaration = re_m(&format!(r"^[ \t]*extern\s+(s32|u32|(?:signed\s+|unsigned\s+)?int)\s+{sym}\s*;"));
        let declarations = declaration.find_all(&before);
        let [decl] = declarations.as_slice() else { continue };
        let prefix = &before[..decl[0].unwrap()];
        if word.find_all(&before).len() != 1
            || prefix.iter().filter(|&&c| c == '{').count() != prefix.iter().filter(|&&c| c == '}').count()
        {
            continue;
        }

        let direct = re(&format!(r"(?:\A|[{{}};])\s*({sym})\s*=(?!=)"));
        let stores = direct.find_all(body);
        if stores.len() < 2 || word.find_all(body).len() != stores.len() {
            continue;
        }
        let mut edits = Vec::new();
        let ty: String = group(&before, decl, 1).iter().collect();
        edits.push((insert, insert, cs(&format!("\n    {ty} *{local} = &{sym};"))));
        for store in stores {
            edits.push((
                body_start + store[2].unwrap(),
                body_start + store[3].unwrap(),
                cs(&format!("*{local}")),
            ));
        }
        out.push((cs(FAMILY), edit(source, &edits)));
    }
    out
}

pub fn dispatch(function: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    if function != "held_global_direct_store.variants" {
        return None;
    }
    let variants = variants(&text(args[0]), &text(args[1]), &text(args[2]), &text(args[3]));
    Some(list(&variants, |(family, source)| tuple(&[s(family), s(source)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "extern int shared;\nvoid run(void) {\n    int test;\nagain:\n    test = poll();\n    if (test) {\n        shared = 0;\n        work();\n        shared = 1;\n    }\n    goto again;\n}\n";
    const ASM: &str = "lui $s0,%hi(shared)\n.Lloop:\njal poll\nnop\nsw $zero,%lo(shared)($s0)\njal work\nnop\nsw $a0,%lo(shared)($s0)\nb .Lloop\nnop\n";

    fn children(source: &str, asm: &str) -> Vec<String> {
        variants(&cs(source), &cs("run"), &[], &cs(asm)).into_iter()
            .map(|(_, c)| c.into_iter().collect()).collect()
    }

    #[test]
    fn keeps_the_same_object_and_store_order() {
        let found = children(SRC, ASM);
        assert_eq!(found, [SRC.replace("    int test;", "    int test;\n    int *held_store_shared = &shared;")
            .replace("shared = 0", "*held_store_shared = 0")
            .replace("shared = 1", "*held_store_shared = 1")]);
    }

    #[test]
    fn initializes_before_an_entry_goto() {
        let before = SRC.replace("    int test;", "    int test;\n    goto again;");
        let found = children(&before, ASM);
        assert_eq!(found.len(), 1);
        assert!(found[0].contains("&shared;\n    goto again;"));
    }

    #[test]
    fn declines_unproven_object_identity_and_lifetime() {
        for source in [
            SRC.replace("extern int", "extern volatile int"),
            SRC.replace("        shared = 0;", "        int shared = 0;"),
            SRC.replace("run(void)", "run(int shared)"),
            SRC.replace("shared = 1;", "shared = 1 + shared;"),
            SRC.replace("        shared = 1;", "        if (test) shared = 1;"),
            SRC.replace("extern int shared;", "extern int shared[2];"),
            SRC.replace("extern int shared;", "#define PTR(x) x ## ared\nextern int shared;"),
        ] {
            assert!(children(&source, ASM).is_empty(), "{source}");
        }
        for asm in [
            ASM.replace("%lo(shared)", "%lo(neighbor)"),
            ASM.replace("$s0", "$a1"),
            ASM.replace("jal work", "addu $s0,$a1,$zero\njal work"),
        ] {
            assert!(children(SRC, &asm).is_empty(), "{asm}");
        }
    }
}
