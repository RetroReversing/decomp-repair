//! addressed_scalar_as_array: a scalar `extern T g;` the target reaches through its formed address, declared `extern T
//! g[];` and used as `g[0]`.
//!
//! GCC 2.7.2 reads a scalar global with `%lo(g)` in the load itself (`lui; lw %lo(g)`), and an array element through the
//! address formed first (`lui; addiu %lo(g); lw 0(r)`), which it then keeps for the store back. So the second shape in
//! the target says the source had an array. The rule engine rewrites one declaration a child; a game's state block has
//! several such globals in one function, each of them a gain alone and all of them in one child here. Case: KMC GCC
//! 2.7.2 -O2, six globals of a display-list builder, 22969 -> 17070.
//!
//! What keeps the meaning: the object, its element type and every access are the same; only the declaration's shape and
//! the spelling of the reads and writes change. A global whose name is used any other way than as a value, or that the
//! function declares twice or also binds as a local, is left alone.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, span, Edit};
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "addressed_scalar_as_array",
    families: &["addressed_scalar_as_array"],
    needs: &["source", "name", "asm"],
    order: 100,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

const FAMILY: &str = "addressed_scalar_as_array";
const LIMIT: usize = 8;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// The listing as one instruction a line with single spaces.
fn instructions(asm: &[char]) -> Vec<String> {
    st(asm)
        .lines()
        .filter_map(|line| {
            let line = match (line.find("/*"), line.find("*/")) {
                (Some(a), Some(b)) if a < b => format!("{}{}", &line[..a], &line[b + 2..]),
                _ => line.to_string(),
            };
            let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
            (!line.is_empty() && !line.ends_with(':')).then_some(line)
        })
        .collect()
}

/// Whether the target forms `name`'s address in a register and reads or writes through it at offset 0.
fn formed(code: &[String], name: &str) -> bool {
    let low = format!("%lo({name})");
    code.iter().enumerate().any(|(at, line)| {
        let Some(rest) = line.strip_prefix("addiu ").filter(|r| r.ends_with(&low)) else { return false };
        let parts: Vec<&str> = rest.split(", ").collect();
        if parts.len() != 3 || parts[0] != parts[1] {
            return false;
        }
        let through = [format!(" 0x0({})", parts[0]), format!(" 0({})", parts[0])];
        // The scheduler may put a few instructions between, and none of these forms the address anew.
        code[at + 1..code.len().min(at + 7)].iter().any(|later| {
            (later.starts_with('l') || later.starts_with('s')) && through.iter().any(|t| later.ends_with(t.as_str()))
        })
    })
}

struct Global {
    name: String,
    declaration: (usize, usize),
    uses: Vec<(usize, usize, bool)>,
}

fn globals(source: &[char], name: &[char], asm: &[char]) -> Vec<Global> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let code = instructions(asm);
    let declaration = re_m(&format!(
        r"^[ \t]*extern[ \t]+(?:(?:volatile|const|unsigned|signed)[ \t]+)*(?:s8|u8|s16|u16|s32|u32|f32|char|short|int|long|float)(?:[ \t]*\*+[ \t]*|[ \t]+)({IDENT})[ \t]*;"
    ));
    let mut out = vec![];
    for found in finditer(&declaration, clean, 0, clean.len()) {
        let global = st(group(clean, &found, 1));
        if !formed(&code, &global) {
            continue;
        }
        let at = span(&found, 1);
        let mention = re(&format!(r"(?<![\w.])(?<!->){}\b", st(&escape(&cs(&global)))));
        let mut uses = vec![];
        let mut plain = true;
        for m in finditer(&mention, clean, 0, clean.len()) {
            let (s, e) = span(&m, 0);
            if (s, e) == at {
                continue;
            }
            let before = st(&clean[s.saturating_sub(40)..s]);
            let before = before.trim_end();
            // A second declaration, or a local or parameter of the name: a type stands before it.
            let typed = re(r"(?:\b(?:s8|u8|s16|u16|s32|u32|f32|char|short|int|long|float|void)|\b(?:struct|union)\s+\w+)[\s*]*$").search(&cs(before), 0).is_some();
            // `&g` is the array itself.
            let amp = before.ends_with('&') && !before.ends_with("&&") && {
                let rest = before[..before.len() - 1].trim_end();
                !rest.ends_with(|c: char| c.is_alphanumeric() || c == '_' || c == ']' || c == ')')
                    || re(r"\(\s*(?:const\s+|volatile\s+|struct\s+|unsigned\s+)*\w+\s*\**\s*\)$").search(&cs(rest), 0).is_some()
            };
            if typed || e <= at.0 {
                plain = false;
                break;
            }
            // `&g[1]`, `&g->m`: the `&` is of what follows the name, not of the array
            let after: String = clean[e..].iter().skip_while(|c| c.is_whitespace()).take(2).collect();
            let amp = amp && !(after.starts_with('[') || after.starts_with('.') || after.starts_with('(') || after == "->");
            let amp_at = amp.then(|| (0..s).rev().find(|&i| clean[i] == '&')).flatten();
            uses.push((amp_at.unwrap_or(s), e, amp_at.is_some()));
        }
        if plain && !uses.is_empty() {
            out.push(Global { name: global, declaration: at, uses });
        }
    }
    out
}

fn rewrite(source: &[char], chosen: &[&Global]) -> Text {
    let mut edits: Vec<Edit> = vec![];
    for g in chosen {
        edits.push((g.declaration.0, g.declaration.1, cs(&format!("{}[]", g.name))));
        for &(from, to, address) in &g.uses {
            let new = if address { g.name.clone() } else { format!("{}[0]", g.name) };
            edits.push((from, to, cs(&new)));
        }
    }
    edits.sort();
    edit(source, &edits)
}

/// `variants(source, name, asm)`: every such global at once, then each alone.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let found = globals(source, name, asm);
    let mut out = vec![];
    if found.len() > 1 {
        out.push((cs(FAMILY), rewrite(source, &found.iter().collect::<Vec<_>>())));
    }
    out.extend(found.iter().take(LIMIT).map(|g| (cs(FAMILY), rewrite(source, &[g]))));
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "addressed_scalar_as_array.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "extern s32 gTag;\nextern u8 *gImage;\nextern s32 gPlain;\n\nvoid f(s32 tag) {\n    if (tag != gTag) {\n        gTag = tag;\n        gImage = 0;\n    }\n    g(&gTag, gPlain);\n}\n";
    const ASM: &str = "    /* 0 0 0 */  lui        $v1, %hi(gTag)\n    /* 4 4 0 */  addiu      $v1, $v1, %lo(gTag)\n    /* 8 8 0 */  lw         $v0, 0x0($v1)\n  .L1:\n    addiu $a0, $a0, %lo(gImage)\n    nop\n    sw $zero, 0x0($a0)\n    lw $a1, %lo(gPlain)($at)\n";

    fn kids(src: &str, asm: &str) -> Vec<String> {
        variants(&cs(src), &cs("f"), &cs(asm)).into_iter().map(|(_, t)| st(&t)).collect()
    }

    #[test]
    fn all_and_each() {
        let k = kids(SRC, ASM);
        assert_eq!(k.len(), 3, "{k:?}");
        assert!(k[0].contains("extern s32 gTag[];") && k[0].contains("extern u8 *gImage[];") && k[0].contains("tag != gTag[0]"), "{}", k[0]);
        assert!(k[0].contains("gImage[0] = 0;") && k[0].contains("g(gTag, gPlain);") && k[0].contains("extern s32 gPlain;"), "{}", k[0]);
    }

    #[test]
    fn needs_the_formed_address() {
        assert!(kids(SRC, "lw $v0, %lo(gTag)($v1)\nlw $a1, %lo(gImage)($at)\n").is_empty());
        // The address alone, as for a call's argument, says nothing about the declaration.
        assert!(kids(SRC, "addiu $a0, $a0, %lo(gTag)\njal g\n").is_empty());
        // A local of the name is another object.
        assert!(!kids(&SRC.replace("void f(s32 tag) {\n", "void f(s32 tag) {\n    s32 gImage;\n"), ASM).iter().any(|c| c.contains("gImage[")));
    }


    #[test]
    fn the_address_of_an_element_or_a_member_keeps_its_ampersand() {
        let src = "extern s32 *D_1;\nvoid f(void) {\n    g(&D_1[1], &D_1->x, &D_1);\n}\n";
        let asm = "/* 0 */ lui $v0, %hi(D_1)\n/* 4 */ addiu $v0, $v0, %lo(D_1)\n/* 8 */ lw $a0, 0x0($v0)\n";
        let out = variants(&super::super::cs(src), &super::super::cs("f"), &super::super::cs(asm));
        assert_eq!(out[0].1.iter().collect::<String>(), "extern s32 *D_1[];\nvoid f(void) {\n    g(&D_1[0][1], &D_1[0]->x, D_1);\n}\n");
    }
}
