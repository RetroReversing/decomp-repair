//! Rust-only repair: a narrow field copy (`p->cur = p->start;`, or the same through a widened temporary,
//! `s64 v = (u32)p->start; p->cur = v;`) written through a local of the field's type stored by every arm of a guard
//! chain whose arms are all the same store: `{ s16 x = p->start; if (x < 5) { p->cur = x; } else if (x > 0) {
//! p->cur = x; } else { p->cur = x; } }`, alone, as a two-way `if (x)`, and with a cursor step of the enclosing loop
//! in a one-shot `do { } while (0)`.
//!
//! A 54-instruction N64 table reset (SN GCC 2.7.2, `-G0 -mips3 -O2`) copies each record's start halfword into its
//! current one, `lh $a1, 0($a0); move $v1, $a1; sh $v1, 4($a0)`, in a loop whose element, cursor and counter sit in
//! `$a0`, `$a2`, `$a3`. Every 32-bit copy is folded away (cse, combine, or a local-alloc tie), and the saved best kept
//! the `move` only through a zero-extended `s64` temporary, at the cost of a `move $v0, $zero` for its high word (140).
//! What the target needs, by the compiler's own rules (global.c, local-alloc.c, jump.c):
//! - the halfword local is set before a branch and read in more than one block, so combine cannot fold it into the
//!   store and it stays a separate (global) pseudo: the `move`;
//! - the extended load is tested in two blocks (`x < 5`, then `x > 0`), so it is global too; global.c then keeps it
//!   out of `$v0` (another pseudo prefers that register) and it takes `$a1`, which moves the cursor and the counter on;
//! - the first test needs an `slti` temporary in `$v0` that is live while the halfword local is, so that local takes
//!   `$v1`;
//! - after reload the arms are identical, so jump2 cross-jumps them into one store, the branches then jump to the next
//!   instruction and are deleted, and with them the `slti` that fed the first one. Nothing of the chain is left.
//! The cursor step `pp++;` in a `do { } while (0)` gives the cursor one more loop level of reference weight, so it
//! is allocated before the counter (`$a2` before `$a3`). Measured: the two-way `if (x)` alone 40; the chain alone 55;
//! the fence alone 65; the chain and the fence together 0, so they are offered as one child.
//!
//! The same program: every arm stores the same value to the same place, and the local has the destination field's
//! own type, so each arm stores what the plain copy stored; a widened temporary is only truncated again by the store.
//! Only a store whose destination is a field of a narrow integer type the source declares is rewritten, and its value
//! must be a plain read (no call, assignment or increment).
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, rstrip, slice, span};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "identical_arm_guard_chain",
    families: &["identical_arm_guard_chain"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "identical_arm_guard_chain";
const LIMIT: usize = 8;
/// Narrow integer types the local may take: the mechanism is a halfword or byte copy of a wider extended load.
const NARROW: &str = r"(?:s8|u8|s16|u16|short|unsigned\s+short|signed\s+short|char|unsigned\s+char|signed\s+char)";

type Text = Vec<char>;

/// A plain read or lvalue: `a`, `(*a)`, followed by `->m`, `.m` or `[i]` parts.
fn access() -> String {
    format!(r"(?:\(\s*\*\s*{IDENT}\s*\)|{IDENT})(?:\s*(?:->|\.)\s*{IDENT}|\s*\[\s*(?:{IDENT}|\d+)\s*\])*")
}

/// The member an access ends with (`cur` of `(*pp)->cur`), when it ends with one.
fn last_member(t: &[char]) -> Option<Text> {
    let m = re(&format!(r"(?:->|\.)\s*({IDENT})\s*$")).search(t, 0)?;
    Some(group(t, &m, 1).to_vec())
}

/// The declared type of member `member` in the source's struct declarations, when it is one narrow integer type.
fn member_type(clean: &[char], member: &[char]) -> Option<Text> {
    let m: String = member.iter().collect();
    let decl = re(&format!(r"[;{{]\s*({NARROW})\s+(?:{IDENT}\s*,\s*)*{m}\s*[;,]"));
    let found = finditer(&decl, clean, 0, clean.len());
    let mut kinds: Vec<Text> = found.iter().map(|f| group(clean, f, 1).iter().filter(|c| !c.is_whitespace()).copied().collect()).collect();
    kinds.dedup();
    if kinds.len() == 1 {
        Some(kinds.remove(0))
    } else {
        None
    }
}

/// The chain: a block with the local, then the guards. `three`: `x < 5`, `x > 0`, else; otherwise `if (x)`, else.
fn chain(ty: &[char], local: &str, value: &[char], dest: &[char], three: bool) -> Text {
    let ty: String = ty.iter().collect();
    let value: String = value.iter().collect();
    let dest: String = dest.iter().collect();
    let store = format!("{{ {dest} = {local}; }}");
    let guards = if three {
        format!("if ({local} < 5) {store} else if ({local} > 0) {store} else {store}")
    } else {
        format!("if ({local}) {store} else {store}")
    };
    cs(&format!("{{ {ty} {local} = {value}; {guards} }}"))
}

/// `variants(source, name)`: `[(family, new_source)]`, at most `LIMIT`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let read = access();
    // `dest = value;`, or `T v = (cast) value; dest = v;` with a temporary read nowhere else
    let plain = re(&format!(r"({read})\s*=\s*({read})\s*;"));
    let widened = re(&format!(
        r"(?:(?:un)?signed\s+)?{IDENT}(?:\s+{IDENT})?\s+({IDENT})\s*=\s*(?:\(\s*[A-Za-z_][\w\s]*\)\s*)?({read})\s*;\s*({read})\s*=\s*({IDENT})\s*;"
    ));
    let body = slice(clean, part.opening, part.end);
    let mut sites: Vec<(usize, usize, Text, Text)> = vec![]; // start, end, dest, value
    let starts_statement = |s: usize| matches!(rstrip(slice(clean, 0, s)).last(), Some(';') | Some('{') | Some('}'));
    for m in finditer(&widened, clean, part.opening + 1, part.end) {
        let (s, e) = span(&m, 0);
        let temp = group(clean, &m, 1);
        if !starts_statement(s) || temp != group(clean, &m, 4) {
            continue;
        }
        let word = re(&format!(r"(?<!->)(?<!\.)\b{}\b", temp.iter().collect::<String>()));
        if finditer(&word, body, 0, body.len()).len() != 2 {
            continue;
        }
        sites.push((s, e, group(clean, &m, 3).to_vec(), group(clean, &m, 2).to_vec()));
    }
    for m in finditer(&plain, clean, part.opening + 1, part.end) {
        let (s, e) = span(&m, 0);
        if !starts_statement(s) || sites.iter().any(|&(a, b, _, _)| s < b && a < e) {
            continue;
        }
        // not inside a `for (...)` header or a declaration's initialiser
        let before: String = rstrip(slice(clean, 0, s)).iter().rev().take(4).collect::<Vec<_>>().into_iter().rev().collect();
        if before.ends_with("for (") || before.ends_with("for(") {
            continue;
        }
        sites.push((s, e, group(clean, &m, 1).to_vec(), group(clean, &m, 2).to_vec()));
    }
    sites.sort();
    // the cursor steps that may get a fence: `p++;` statements not already in a one-shot scope
    let step = re(&format!(r"({IDENT})\s*\+\+\s*;"));
    let steps: Vec<(usize, usize, Text)> = finditer(&step, clean, part.opening + 1, part.end)
        .into_iter()
        .filter(|m| {
            let (s, _) = span(m, 0);
            let lead: String = rstrip(slice(clean, 0, s)).iter().rev().take(4).collect::<Vec<_>>().into_iter().rev().collect();
            starts_statement(s) && !lead.ends_with("do {") && !lead.ends_with("do{")
        })
        .map(|m| {
            let (s, e) = span(&m, 0);
            (s, e, group(clean, &m, 1).to_vec())
        })
        .collect();
    // a name for the local that the function does not use yet
    let Some(local) = ["x", "v", "val", "copy", "tmp"]
        .into_iter()
        .find(|n| re(&format!(r"\b{n}\b")).search(slice(clean, part.opening, part.end), 0).is_none())
    else {
        return vec![];
    };
    // unread local arrays (a search's frame padding, `s32 pad[2];`): the chain's leftover extension pseudo takes a
    // stack slot of its own, so the padding that stood in for it is dropped with the chain (one line each)
    let array = re(&format!(r"\n[ \t]*(?:(?:un)?signed[ \t]+)?{IDENT}[ \t]+({IDENT})[ \t]*\[[^\]\n]*\][ \t]*;[ \t]*(?=\n)"));
    let pads: Vec<(usize, usize, Text)> = finditer(&array, clean, part.opening + 1, part.end)
        .into_iter()
        .filter(|m| {
            let word = re(&format!(r"\b{}\b", group(clean, m, 1).iter().collect::<String>()));
            finditer(&word, body, 0, body.len()).len() == 1
        })
        .map(|m| {
            let (s, e) = span(&m, 0);
            (s, e, vec![])
        })
        .collect();
    let mut out: Vec<(Text, Text)> = vec![];
    let mut push = |changes: Vec<(usize, usize, Text)>, out: &mut Vec<(Text, Text)>| {
        let candidate = edit(source, &changes);
        if candidate.as_slice() != source && !out.iter().any(|(_, t)| *t == candidate) && out.len() < LIMIT {
            out.push((cs(FAMILY), candidate));
        }
    };
    for (s, e, dest, value) in &sites {
        let Some(member) = last_member(dest) else { continue };
        let Some(ty) = member_type(clean, &member) else { continue };
        let three = chain(&ty, local, value, dest, true);
        // the chain with each later cursor step fenced first (they only pay off together), then the chain, then `if (x)`
        for (ps, pe, p) in steps.iter().filter(|(ps, _, _)| ps > e) {
            let mut fence = cs("do { ");
            fence.extend_from_slice(p);
            fence.extend(cs("++; } while (0);"));
            let mut together = vec![(*s, *e, three.clone()), (*ps, *pe, fence)];
            if !pads.is_empty() {
                let mut dropped = together.clone();
                dropped.extend(pads.iter().cloned());
                push(dropped, &mut out);
            }
            push(std::mem::take(&mut together), &mut out);
        }
        push(vec![(*s, *e, three)], &mut out);
        push(vec![(*s, *e, chain(&ty, local, value, dest, false))], &mut out);
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "identical_arm_guard_chain.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEAD: &str = "typedef struct { s16 start; s16 end; s16 cur; s16 count; } Anim;\nextern Anim *T[];\n";

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn widened_temporary_becomes_the_chain_with_the_cursor_fence() {
        let src = format!(
            "{HEAD}void f(void) {{\n    s32 i;\n    Anim **pp;\n    Anim *a;\n    s32 pad[2];\n    i = 0;\n    pp = T;\n    do {{\n        a = *pp;\n        i++;\n        if (a != 0) {{\n            s64 v = (u32)a->start; a->cur = v;\n            (*pp)->count = 0;\n        }}\n        pp++;\n    }} while (i < 0x80);\n}}\n"
        );
        let got = run(&src);
        assert_eq!(got.len(), 4, "{got:#?}");
        let chain = "{ s16 x = a->start; if (x < 5) { a->cur = x; } else if (x > 0) { a->cur = x; } else { a->cur = x; } }";
        // the combined child first: the chain and the fence on the cursor step after it (i++ comes before the store)
        assert!(got[0].contains(chain) && got[0].contains("do { pp++; } while (0);") && got[0].contains("        i++;\n"), "{}", got[0]);
        assert!(!got[0].contains("s64 v") && !got[0].contains("pad"));
        assert!(got[1].contains(chain) && got[1].contains("do { pp++; } while (0);") && got[1].contains("s32 pad[2];"));
        assert!(got[2].contains(chain) && got[2].contains("        pp++;\n"));
        assert!(got[3].contains("{ s16 x = a->start; if (x) { a->cur = x; } else { a->cur = x; } }"));
    }

    #[test]
    fn plain_field_copy_is_rewritten() {
        let src = format!("{HEAD}void f(Anim *a) {{\n    a->cur = a->start;\n}}\n");
        let got = run(&src);
        assert_eq!(got.len(), 2, "{got:#?}");
        assert!(got[0].contains("if (x < 5)"));
        assert!(got[1].contains("if (x) { a->cur = x; }"));
    }

    #[test]
    fn leaves_what_it_cannot_prove() {
        // a wide destination, an unknown member, a call in the value, a temporary read again
        assert!(run("typedef struct { s32 a; s32 b; } W;\nvoid f(W *p) {\n    p->a = p->b;\n}\n").is_empty());
        assert!(run(&format!("{HEAD}void f(Anim *a) {{\n    a->zz = a->start;\n}}\n")).is_empty());
        assert!(run(&format!("{HEAD}void f(Anim *a) {{\n    a->cur = g(a);\n}}\n")).is_empty());
        // a temporary read again keeps its declaration (only the store itself is rewritten)
        let kept = run(&format!("{HEAD}void f(Anim *a) {{\n    s32 v = a->start; a->cur = v; h(v);\n}}\n"));
        assert!(!kept.is_empty() && kept.iter().all(|t| t.contains("s32 v = a->start;") && t.contains("h(v)")), "{kept:#?}");
    }
}
