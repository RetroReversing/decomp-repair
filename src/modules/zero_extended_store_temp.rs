//! A value that is only stored, carried in a zero-extended 64-bit temporary: `s32 v = p->a; q->b = v;` becomes
//! `s64 v = (u32)p->a; q->b = v;`, and a plain member copy `q->b = p->a;` becomes
//! `{ s64 wide = (u32)p->a; q->b = wide; }`.
//!
//! Why (GCC 2.7.2 for 32-bit MIPS, SN64 `sn-n64-272-0001`, measured on one N64 table-reset loop): a target whose
//! copy loop reads `lh $a1; move $v1, $a1; sh $v1` keeps a register copy that every 32-bit spelling of the temporary
//! loses. The first cse swaps a copy `w = x` into the insn that set `x` when `w` is the class's canonical register,
//! otherwise it substitutes `x` into the store; combine then folds what is left, and local-alloc ties a copy whose
//! source dies in it. A zero extension to a two-word value is expanded word by word inside a no-conflict block
//! (`CLOBBER`, `low = x`, `high = 0`): cse records nothing inside the block, and local-alloc refuses to tie a one-word
//! source to the low word of a two-word pseudo (`combine_regs`: `usize + offset < ssize`), so the `move` into the low
//! word survives, and the narrow store reads that low word. Measured: 170 -> 140 on that loop (the declared form) and
//! 365 -> 140 (the direct copy); the extra `move $v0, $zero` of the high word is the part left over (hypothesis: no
//! two-word spelling avoids it, see the evidence note `zero-extended-store-temp-keeps-copy`).
//!
//! The rewrite is faithful for the stores it touches: a store of 32 bits or fewer reads only the low word, and the
//! low word of the zero extension is the value itself. A temporary read anywhere but as the whole right-hand side of a
//! plain assignment (a compare, an argument, arithmetic, a second assignment) is left alone.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, span, Edit};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "zero_extended_store_temp";
/// At most this many children: one per candidate statement, then all of them at once.
const LIMIT: usize = 6;

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 120,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

/// A one-word integer type a temporary is declared with.
const WORD: &str = r"(?:(?:signed|unsigned)\s+(?:char|short|int|long)|unsigned|[su](?:8|16|32)|char|short|int|long)";
/// A postfix chain that reads memory through a member: `p->a`, `t[i]->a`, `s.a[2]`.
const MEMBER: &str = r"[A-Za-z_]\w*(?:\s*\[[^\[\];{}]*\])*(?:\s*(?:->|\.)\s*[A-Za-z_]\w*(?:\s*\[[^\[\];{}]*\])*)+";

fn text(chars: &[char]) -> String {
    chars.iter().collect()
}

/// `expr` as the operand of a cast: bare when it is one postfix chain, else in parentheses.
fn operand(expr: &str) -> String {
    let chain = re(&format!(r"\A(?:{MEMBER}|[A-Za-z_]\w*(?:\s*\[[^\[\];{{}}]*\])*)\Z"));
    if chain.search(&cs(expr), 0).is_some() {
        expr.to_string()
    } else {
        format!("({expr})")
    }
}

/// Every word of `name` in `clean[lo..hi]`: (start, end).
fn words(clean: &[char], lo: usize, hi: usize, name: &str) -> Vec<(usize, usize)> {
    let word = re(&format!(r"\b{name}\b"));
    finditer(&word, clean, lo, hi).iter().map(|m| span(m, 0)).collect()
}

/// The declared temporaries `T v = expr;` whose every later read is a whole right-hand side `= v;`.
fn declared(source: &[char], clean: &[char], opening: usize, end: usize) -> Vec<Vec<Edit>> {
    let decl = re_m(&format!(r"^[ \t]*({WORD})\s+({IDENT})\s*=\s*([^;{{}}=]+?)\s*;"));
    let store = re(&format!(r"(?:->|\.|\]|\w)\s*\s=\s*({IDENT})\s*;|[^=!<>+\-*/%&|^]=\s*({IDENT})\s*;"));
    let mut out = vec![];
    for hit in finditer(&decl, clean, opening + 1, end) {
        let name = text(group(clean, &hit, 2));
        if matches!(name.as_str(), "return" | "goto" | "case" | "else") {
            continue;
        }
        let (_, decl_end) = span(&hit, 0);
        let all = words(clean, opening + 1, end, &name);
        // Declared once in the body, and read after the declaration only as `= v;`.
        let (name_start, _) = span(&hit, 2);
        if all.iter().any(|&(s, _)| s < name_start) {
            continue;
        }
        let reads: Vec<(usize, usize)> = all.iter().copied().filter(|&(s, _)| s >= decl_end).collect();
        if reads.is_empty() {
            continue;
        }
        let stores: Vec<(usize, usize)> = finditer(&store, clean, decl_end, end)
            .iter()
            .filter_map(|m| {
                let k = if m[2].is_some() { 1 } else if m[4].is_some() { 2 } else { return None };
                (text(group(clean, m, k)) == name).then(|| span(m, k))
            })
            .collect();
        if stores.len() != reads.len() || reads.iter().any(|r| !stores.contains(r)) {
            continue;
        }
        let (type_start, type_end) = span(&hit, 1);
        let (init_start, init_end) = span(&hit, 3);
        let init = text(&source[init_start..init_end]);
        out.push(vec![
            (type_start, type_end, cs("s64")),
            (init_start, init_end, cs(&format!("(u32){}", operand(init.trim())))),
        ]);
    }
    out
}

/// The plain member copies `lhs = p->a;` as a statement of their own.
fn copies(source: &[char], clean: &[char], opening: usize, end: usize) -> Vec<Vec<Edit>> {
    let copy = re_m(&format!(r"^([ \t]*)({MEMBER})\s*=\s*({MEMBER})\s*;[ \t]*$"));
    let mut taken: Vec<String> = re(IDENT).find_all(clean).iter().map(|m| text(group(clean, m, 0))).collect();
    taken.sort();
    let mut fresh = String::from("wide");
    let mut n = 2;
    while taken.binary_search(&fresh).is_ok() {
        fresh = format!("wide{n}");
        n += 1;
    }
    finditer(&copy, clean, opening + 1, end)
        .iter()
        .map(|hit| {
            let (lo, hi) = span(hit, 0);
            let indent = text(group(source, hit, 1));
            let lhs = text(group(source, hit, 2));
            let rhs = text(group(source, hit, 3));
            vec![(lo, hi, cs(&format!("{indent}{{ s64 {fresh} = (u32){}; {} = {fresh}; }}", rhs.trim(), lhs.trim())))]
        })
        .collect()
}

/// `variants(source, name)`: one child per stored temporary or member copy, then all of them together.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let (clean, opening, end) = (&part.clean, part.opening, part.end);
    let mut sites = declared(source, clean, opening, end);
    sites.extend(copies(source, clean, opening, end));
    let mut children: Vec<Text> = sites.iter().map(|edits| edit(source, edits)).collect();
    if sites.len() > 1 {
        children.push(edit(source, &sites.concat()));
    }
    let mut out: Vec<(Text, Text)> = vec![];
    for child in children {
        if child != source && !out.iter().any(|(_, c)| *c == child) {
            out.push((cs(FAMILY), child));
        }
    }
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "zero_extended_store_temp.variants" => {
            Some(list(&variants(&super::fmt::text(a[0]), &super::fmt::text(a[1])), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::{self, Context};

    const SEED: &str = "void reset(void) {
    s32 i;

    for (i = 0; i < 0x80; i++) {
        if (D_801C46A0[i] != 0) {
            s32 v = D_801C46A0[i]->start;
            D_801C46A0[i]->cur = v;
            D_801C46A0[i]->count = 0;
        }
    }
}
";

    fn run(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("reset")).iter().map(|(_, t)| text(t)).collect()
    }

    #[test]
    fn carries_a_stored_temporary_in_a_zero_extended_two_word_local() {
        // The 170 -> 140 step of an N64 table-reset loop (SN64 GCC 2.7.2): the copy `move $v1, $a1` appears.
        let out = run(SEED);
        assert_eq!(out, vec![SEED.replace("s32 v = D_801C46A0[i]->start;", "s64 v = (u32)D_801C46A0[i]->start;")]);
    }

    #[test]
    fn writes_a_direct_member_copy_through_a_new_wide_local() {
        let seed = SEED.replace("            s32 v = D_801C46A0[i]->start;\n            D_801C46A0[i]->cur = v;\n",
                                "            D_801C46A0[i]->cur = D_801C46A0[i]->start;\n");
        let out = run(&seed);
        assert_eq!(out, vec![seed.replace("            D_801C46A0[i]->cur = D_801C46A0[i]->start;",
            "            { s64 wide = (u32)D_801C46A0[i]->start; D_801C46A0[i]->cur = wide; }")]);
    }

    #[test]
    fn leaves_a_temporary_read_as_a_value_alone() {
        for read in ["if (v > 2) D_801C46A0[i]->end = 1;", "D_801C46A0[i]->end = v + 1;", "use(v);", "v = 3;",
                     "D_801C46A0[i]->end = v == 2;"] {
            let seed = SEED.replace("D_801C46A0[i]->count = 0;", &format!("D_801C46A0[i]->count = 0;\n            {read}"));
            assert!(run(&seed).iter().all(|c| c.contains("s32 v = ")), "{read}");
        }
    }

    #[test]
    fn offers_each_site_then_all_of_them() {
        let seed = SEED.replace("            D_801C46A0[i]->count = 0;\n", "            D_801C46A0[i]->end = D_801C46A0[i]->start;\n");
        let out = run(&seed);
        assert_eq!(out.len(), 3);
        assert!(out[2].contains("s64 v = (u32)") && out[2].contains("s64 wide = (u32)"));
    }

    #[test]
    fn runs_through_the_registry() {
        let context = Context::new(SEED, "reset");
        let children = registry::run(FAMILY, &context).unwrap();
        assert_eq!(children.len(), 1);
    }
}
