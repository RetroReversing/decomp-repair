//! Two adjacent word copies between 8-byte-aligned slots written as one `s64` copy:
//! `x = a->lo; y = a->hi; b->lo = x; b->hi = y;` (or `b->lo = a->lo; b->hi = a->hi;`) ->
//! `*(s64 *)&b->lo = *(s64 *)&a->lo;`.
//!
//! IDO 5.3 `-O3 -mips2` loads a 64-bit value into an even/odd temporary pair (`lw $t0; lw $t1; ... sw $t0; sw $t1`,
//! the next pair `$t8/$t9`), both loads before both stores. m2c splits it into two word copies, and no spelling of
//! those gives the pair: named word locals take `$a1/$a2` (they are uopt variables), a struct of two words copies
//! through `$at` one word at a time. On an N64 puzzle game's list walker (63 instructions, two records' 8-byte
//! position pairs copied) the saved best sat at 125 with register rows only; the `s64` copies alone scored 140 (the
//! record pointers m2c kept in locals still took `$v0/$v1`), and with those pointers read back at their uses
//! (`m2c_value_temporaries_readback`) it was exact. Hypothesis, not read in the compiler (IDO has no source): a
//! 64-bit value is one expression whose halves ugen allocates as a register pair from its temporary rotation.
//!
//! The pair is checked where the text allows it: `M2C_FIELD(base, T *, k)` / `*(T *)(base + k)` need `k % 8 == 0`
//! and the second at `k + 4`, `base[i]` an even `i` then `i + 1`; members of one base (`p->x`, `p->y`) can't be
//! checked without the layout, so they are offered and the judge decides (a wrong guess changes an offset and can't
//! match). Word locals in the local form must be dead after the copies (unread, or overwritten first).
//!
//! Children, in order: every site at once, each site alone, then each of those with the record pointers read back
//! (`m2c_value_temporaries_readback` applied to the child: the steps only paid off together).
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re, re_m};
use super::{cs, m2c_value_temporaries, RustRepairMeta};

const FAMILY: &str = "word_pair_doubleword_copy";
const LIMIT: usize = 8;
type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 163,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

struct Stmt {
    start: usize,
    end: usize,
    indent: String,
    lhs: String,
    rhs: String,
}

fn text(t: &[char]) -> String {
    t.iter().collect()
}

fn squash(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).collect()
}

fn is_ident(s: &str) -> bool {
    let mut it = s.chars();
    matches!(it.next(), Some(c) if c.is_ascii_alphabetic() || c == '_') && it.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn int(s: &str) -> Option<i64> {
    let s = s.trim().trim_end_matches(|c| matches!(c, 'u' | 'U' | 'l' | 'L'));
    if let Some(h) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        i64::from_str_radix(h, 16).ok()
    } else {
        s.parse().ok()
    }
}

/// Statements `lhs = rhs;` alone on their line, in body order.
fn statements(source: &[char], clean: &[char], opening: usize, end: usize) -> Vec<Stmt> {
    let rx = re_m(r"^([ \t]*)([^=;{}\n]+?)\s*=\s*([^=;{}\n]+?)\s*;[ \t]*$");
    let mut out = vec![];
    for hit in finditer(&rx, clean, opening + 1, end) {
        let lhs = text(group(source, &hit, 2));
        let head = lhs.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).next().unwrap_or("");
        if matches!(head, "if" | "while" | "for" | "switch" | "return" | "do" | "else" | "case") {
            continue;
        }
        if lhs.ends_with(|c| matches!(c, '+' | '-' | '*' | '/' | '%' | '&' | '|' | '^' | '<' | '>' | '!')) {
            continue;
        }
        out.push(Stmt {
            start: hit[0].unwrap(),
            end: hit[1].unwrap(),
            indent: text(group(source, &hit, 1)),
            lhs,
            rhs: text(group(source, &hit, 3)),
        });
    }
    out
}

/// A memory word: `(kind, base, position)` where the second word of a pair has position + 1 (members: the name).
enum Slot {
    Offset(String, i64),
    Member(String, String),
}

fn slot(e: &str) -> Option<Slot> {
    let s = squash(e);
    let word = r"(?:s32|u32|M2C_UNK|M2C_UNK32|int|unsignedint|unsigned)";
    let field = re(&format!(r"^M2C_FIELD\((.+),{word}\*,(0[xX][0-9A-Fa-f]+|\d+)\)$"));
    let plus = re(&format!(r"^\*\({word}\*\)\((.+)\+(0[xX][0-9A-Fa-f]+|\d+)\)$"));
    let index = re(r"^(.+)\[(0[xX][0-9A-Fa-f]+|\d+)\]$");
    let member = re(r"^(.+?)(->|\.)([A-Za-z_]\w*)$");
    let t: Text = cs(&s);
    for r in [&field, &plus] {
        if let Some(m) = r.search(&t, 0) {
            let k = int(&text(group(&t, &m, 2)))?;
            return (k % 4 == 0).then(|| Slot::Offset(text(group(&t, &m, 1)), k / 4));
        }
    }
    if let Some(m) = index.search(&t, 0) {
        return Some(Slot::Offset(text(group(&t, &m, 1)), int(&text(group(&t, &m, 2)))?));
    }
    if let Some(m) = member.search(&t, 0) {
        let base = format!("{}{}", text(group(&t, &m, 1)), text(group(&t, &m, 2)));
        // a base that is itself a sum or a product (`scale * tmp.`) is not the object the member belongs to
        let mut depth = 0i64;
        let compound = base.replace("->", ".").chars().any(|c| {
            depth += (c == '(') as i64 - (c == ')') as i64;
            depth == 0 && matches!(c, '*' | '/' | '+' | '-' | '&' | '|' | '^' | '<' | '>' | '?')
        });
        let cast_object = base.starts_with('(');
        if (!compound || cast_object) && base.matches('(').count() == base.matches(')').count() {
            return Some(Slot::Member(base, text(group(&t, &m, 3))));
        }
    }
    None
}

/// Whether `a` then `b` are the low and high words of one aligned doubleword.
fn pair(a: &str, b: &str) -> bool {
    let calls = re(r"([A-Za-z_]\w*)\s*\(");
    for e in [a, b] {
        let t = cs(e);
        if calls.find_all(&t).iter().any(|m| text(group(&t, m, 1)) != "M2C_FIELD") {
            return false;
        }
    }
    match (slot(a), slot(b)) {
        (Some(Slot::Offset(x, i)), Some(Slot::Offset(y, j))) => x == y && i % 2 == 0 && j == i + 1,
        // `unkN` names say where they are; other names are taken to be neighbours
        (Some(Slot::Member(x, m)), Some(Slot::Member(y, n))) => {
            let at = |member: &str| member.strip_prefix("unk").and_then(|h| i64::from_str_radix(h, 16).ok());
            x == y && m != n && at(&m).zip(at(&n)).map_or(true, |(i, j)| i % 8 == 0 && j == i + 4)
        }
        _ => false,
    }
}

/// The stored value with m2c's all-ones mask dropped (`y & 0xFFFFFFFFFFFFFFFFu` -> `y`).
fn stored(rhs: &str) -> String {
    let mask = re(r"^(.+?)\s*&\s*0[xX][fF]{8,16}[uUlL]*$");
    let t = cs(rhs.trim());
    match mask.search(&t, 0) {
        Some(m) => text(group(&t, &m, 1)),
        None => text(&t),
    }
}

/// Whether the local `name` is dead after `from`: never read again before being overwritten.
fn dead_after(clean: &[char], from: usize, end: usize, name: &str) -> bool {
    let word = re(&format!(r"(?<![\w.>]){name}(?!\w)"));
    let Some(m) = word.search_from(&clean[..end], from, false) else { return true };
    let after: String = clean[m[1].unwrap()..end].iter().collect();
    let rest = after.trim_start();
    rest.starts_with('=') && !rest.starts_with("==")
}

fn copy(indent: &str, dst: &str, src: &str) -> Text {
    cs(&format!("{indent}*(s64 *)&{} = *(s64 *)&{};", dst.trim(), src.trim()))
}

fn sites(source: &[char], clean: &[char], opening: usize, end: usize) -> Vec<(usize, usize, Text)> {
    let all = statements(source, clean, opening, end);
    let gap = |a: &Stmt, b: &Stmt| clean[a.end..b.start].iter().all(|c| c.is_whitespace());
    let mut out = vec![];
    let mut i = 0;
    while i < all.len() {
        if i + 3 < all.len() && (i..i + 3).all(|k| gap(&all[k], &all[k + 1])) {
            let (s0, s1, s2, s3) = (&all[i], &all[i + 1], &all[i + 2], &all[i + 3]);
            let (x, y) = (squash(&s0.lhs), squash(&s1.lhs));
            if is_ident(&x)
                && is_ident(&y)
                && x != y
                && squash(&stored(&s2.rhs)) == x
                && squash(&stored(&s3.rhs)) == y
                && pair(&s0.rhs, &s1.rhs)
                && pair(&s2.lhs, &s3.lhs)
                && ![&s2.lhs, &s3.lhs, &s1.rhs].iter().any(|e| re(&format!(r"(?<!\w)(?:{x}|{y})(?!\w)")).search(&cs(e), 0).is_some())
                && dead_after(clean, s3.end, end, &x)
                && dead_after(clean, s3.end, end, &y)
            {
                out.push((s0.start, s3.end, copy(&s0.indent, &s2.lhs, &s0.rhs)));
                i += 4;
                continue;
            }
        }
        if i + 1 < all.len() && gap(&all[i], &all[i + 1]) {
            let (s0, s1) = (&all[i], &all[i + 1]);
            if pair(&s0.lhs, &s1.lhs) && pair(&stored(&s0.rhs), &stored(&s1.rhs)) {
                // the first store must not change what the second copy reads
                let (d, r) = (squash(&s0.lhs), squash(&s1.rhs));
                if !r.contains(&d) {
                    out.push((s0.start, s1.end, copy(&s0.indent, &s0.lhs, &stored(&s0.rhs))));
                    i += 2;
                    continue;
                }
            }
        }
        i += 1;
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let body = &part.clean[part.opening..part.end];
    if re(r"\b(?:volatile|asm|__asm__)\b").search(body, 0).is_some() {
        return vec![];
    }
    let found = sites(source, &part.clean, part.opening, part.end);
    if found.is_empty() {
        return vec![];
    }
    let mut kids: Vec<Text> = vec![];
    if found.len() > 1 {
        kids.push(edit(source, &found));
    }
    for s in &found {
        kids.push(edit(source, std::slice::from_ref(s)));
    }
    let plain = kids.clone();
    for k in &plain {
        if let Some((_, t)) = m2c_value_temporaries::variants(k, name).into_iter().find(|(f, _)| f.ends_with("_readback")) {
            kids.push(t);
        }
    }
    // the combined readback child right after the combined plain one: the pair is what matched
    if kids.len() > plain.len() {
        let first = kids.remove(plain.len());
        kids.insert(1, first);
    }
    let mut out: Vec<(Text, Text)> = vec![];
    for k in kids {
        if k != source && !out.iter().any(|(_, t)| t == &k) {
            out.push((cs(FAMILY), k));
        }
    }
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "word_pair_doubleword_copy.variants" => {
            let v = variants(&super::fmt::text(a[0]), &super::fmt::text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    const WALKER: &str = "typedef struct R { s8 pad0[5]; u8 unk_5; u16 unk_8; s32 unk_10; s32 unk_14; u8 unk_38; s32 unk_48; s32 unk_4C; struct R *unk_74; } R;\n\
void f(void) {\n    R *o;\n    R *a;\n    R *b;\n    s32 x;\n    s32 y;\n    o = D;\n    do {\n        a = (R *) (((s8 *) o) + (o->unk_5 * 0x18));\n        if (a->unk_8 == 3) {\n            b = (R *) (((s8 *) o) + (o->unk_38 * 0x18));\n            x = a->unk_10;\n            y = a->unk_14;\n            b->unk_48 = x;\n            b->unk_4C = y & 0xFFFFFFFFFFFFFFFFu;\n            g(o);\n        }\n        o = o->unk_74;\n    } while (o != NULL);\n}\n";

    #[test]
    fn local_pair_becomes_one_doubleword_copy() {
        let out = run(WALKER);
        assert!(out[0].contains("            *(s64 *)&b->unk_48 = *(s64 *)&a->unk_10;\n            g(o);"), "{}", out[0]);
        assert!(!out[0].contains("x = a->unk_10"));
        // the readback child writes the record pointers at their uses as well
        assert!(
            out.iter().any(|t| t.contains("*(s64 *)&((R *) (((s8 *) o) + (o->unk_38 * 0x18)))->unk_48 = *(s64 *)&")),
            "{out:?}"
        );
    }

    #[test]
    fn dispatch_decodes_its_arguments() {
        let enc = |t: &str| format!("u:{}", t);
        let out = dispatch("word_pair_doubleword_copy.variants", &[&enc("void f(S *p, S *q) {\n    q->a = p->a;\n    q->b = p->b;\n}\n"), &enc("f")]).unwrap();
        // the answer names the family (an encoded string), so the source was decoded and a child came back
        assert!(out.contains(&super::super::fmt::s(&cs(FAMILY))), "{out}");
    }

    #[test]
    fn direct_and_offset_forms() {
        let out = run("void f(u8 *p, u8 *q) {\n    M2C_FIELD(q, s32 *, 0x48) = M2C_FIELD(p, s32 *, 0x10);\n    M2C_FIELD(q, s32 *, 0x4C) = M2C_FIELD(p, s32 *, 0x14);\n}\n");
        assert_eq!(out[0], "void f(u8 *p, u8 *q) {\n    *(s64 *)&M2C_FIELD(q, s32 *, 0x48) = *(s64 *)&M2C_FIELD(p, s32 *, 0x10);\n}\n");
        let idx = run("void f(s32 *p, s32 *q) {\n    q[2] = p[4];\n    q[3] = p[5];\n}\n");
        assert_eq!(idx[0], "void f(s32 *p, s32 *q) {\n    *(s64 *)&q[2] = *(s64 *)&p[4];\n}\n");
    }

    #[test]
    fn two_sites_combined_first() {
        let src = "void f(S *p, S *q) {\n    q->a = p->a;\n    q->b = p->b;\n    h();\n    q->c = p->c;\n    q->d = p->d;\n}\n";
        let out = run(src);
        assert!(out[0].contains("*(s64 *)&q->a = *(s64 *)&p->a;\n    h();\n    *(s64 *)&q->c = *(s64 *)&p->c;"), "{}", out[0]);
        assert!(out.len() >= 3);
    }

    #[test]
    fn declines_unaligned_live_and_unrelated() {
        // misaligned offset, not consecutive, a live local, different bases, an overlapping read, a call, volatile
        assert!(run("void f(u8 *p, u8 *q) {\n    M2C_FIELD(q, s32 *, 0x4C) = M2C_FIELD(p, s32 *, 0x14);\n    M2C_FIELD(q, s32 *, 0x50) = M2C_FIELD(p, s32 *, 0x18);\n}\n").is_empty());
        assert!(run("void f(s32 *p, s32 *q) {\n    q[2] = p[4];\n    q[4] = p[5];\n}\n").is_empty());
        assert!(run("void f(S *a, S *b) {\n    s32 x, y;\n    x = a->m;\n    y = a->n;\n    b->m = x;\n    b->n = y;\n    g(x);\n}\n").is_empty());
        assert!(run("void f(S *p, S *q, S *r) {\n    q->a = p->a;\n    q->b = r->b;\n}\n").is_empty());
        assert!(run("void f(S *p) {\n    p->a = p->b;\n    p->b = p->a;\n}\n").is_empty());
        assert!(run("void f(S *p, S *q) {\n    q->a = g(p)->a;\n    q->b = g(p)->b;\n}\n").is_empty());
        assert!(run("void f(S *p, S *q) {\n    volatile s32 v;\n    q->a = p->a;\n    q->b = p->b;\n}\n").is_empty());
    }
}
