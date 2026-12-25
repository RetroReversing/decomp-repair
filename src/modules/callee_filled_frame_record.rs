//! Rust-only repair: the stack words m2c reads but never sets, above a local whose address a call was given, are the
//! rest of the record that call fills: one record local at the lower home, the others its members.
//!
//! ```text
//!     s32 sp20;                                         struct { u8 unk0[0xC]; s32 unkC; s32 unk10; s32 unk14; } sp10;
//!     s32 sp1C;
//!     s32 sp24;
//!     u8 sp10;                                  ->
//!     ...                                               ...
//!     read(key, &sp10);                                 read(key, sp10.unk0);
//!     p = alloc(sp20 + 0x20);                           p = alloc(sp10.unk10 + 0x20);
//!     if (sp10 == 0x47 && sp24 > 0) {                   if (sp10.unk0[0] == 0x47 && sp10.unk14 > 0) {
//! ```
//!
//! m2c sees the address of one frame slot handed to a callee and, later, loads from the slots above it that nothing in
//! the function stored: it declares each as a local of its own. The compiler then has no record in the frame (the
//! words are uninitialised registers, the frame is short), where the target's local area is the record's size. The
//! existing rule `unset_word_inside_passed_buffer` writes one such word above an `s32` as an `s32` array; this is any
//! number of words, of any scalar types, above a home of any scalar type.
//!
//! Case: a 196-instruction save-entry loader (KMC GCC 2.7.2 -O2 -g) whose callee fills a 12-byte name and three
//! words. In the matched source with the record split back into m2c's four locals: 975 -> 0. On m2c's own draft of
//! the function the child alone scores worse (3207 -> 4504: the local area becomes exact, 0x18 bytes, while the
//! draft's goto loops then lose the three registers the unset words had taken); it pays once the loops are written.
//!
//! Faithfulness: the homes taken in are scalars the function never assigns, steps or takes the address of, each read
//! only after a call that received the lower home's address; the lower home keeps its type as the record's first
//! member (`&spLO` becomes that member, so the pointer's type is unchanged). Nothing else can have given those words
//! a value, so the child reads what the draft meant to read. The library only proposes; the judge decides.
//!
//! Why not a rule: the number of homes is open, each must be proven unset over the whole body, and the record's
//! members, pads and names are computed from the offsets in the homes' names.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};
use std::collections::BTreeMap;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "callee_filled_frame_record",
    families: &["callee_filled_frame_record"],
    needs: &["source", "name"],
    order: 97,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "callee_filled_frame_record";
/// A record longer than this is not guessed at.
const MOST: i64 = 0x100;

type Text = Vec<char>;

fn text(x: &[char]) -> String {
    x.iter().collect()
}

fn width(ty: &str) -> Option<i64> {
    match ty {
        "s8" | "u8" | "char" => Some(1),
        "s16" | "u16" => Some(2),
        "s32" | "u32" | "f32" | "M2C_UNK" => Some(4),
        _ => None,
    }
}

struct Home {
    name: String,
    decl: (usize, usize),
    ty: String,
    /// Declared as an array or a pointer: never part of a record guessed here.
    plain: bool,
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    build(source, name).unwrap_or_default()
}

fn build(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let part = view(source, name)?;
    let (start, end) = (part.opening + 1, part.end);
    let clean = &part.clean;
    let all = |rx: &str| finditer(&re(rx), clean, start, end);
    let mut homes: BTreeMap<i64, Home> = BTreeMap::new();
    for m in all(&format!(r"(?m)^[ \t]*(?P<t>{IDENT})(?P<p>[ \t]*\*+)?[ \t]+(?P<n>sp[0-9A-F]+)(?P<d>\[[^\]]*\])?;[ \t]*\n")) {
        let n = text(group(clean, &m, 3));
        let offset = i64::from_str_radix(&n[2..], 16).ok()?;
        let home = Home { name: n, decl: (m[0]?, m[1]?), ty: text(group(clean, &m, 1)), plain: m[4].is_none() && m[8].is_none() };
        if homes.insert(offset, home).is_some() {
            return None;
        }
    }
    let unset = |n: &str| {
        let set = re(&format!(r"(?&)\s*{n}\b|\b{n}\s*(?:=(?!=)|\+\+|--|(?:[-+*/%&|^]|<<|>>)=)|(?:\+\+|--)\s*{n}\b"));
        set.search(&clean[start..end], 0).is_none()
    };
    let mut out: Vec<(Text, Text)> = vec![];
    let mut taken: Vec<i64> = vec![];
    for (&lo, base) in &homes {
        if taken.contains(&lo) || !base.plain {
            continue;
        }
        let Some(w) = width(&base.ty) else { continue };
        // The first call that is handed `&spLO`.
        let handed = all(&format!(r"\b{IDENT}\s*\([^;{{}}]*?(?&)\s*{}\b", base.name));
        let Some(first) = handed.first().and_then(|m| m[1]) else { continue };
        // The unset scalars above it, up to the first home that is something else.
        let mut members: Vec<i64> = vec![];
        for (&hi, home) in homes.range(lo + 1..) {
            let fits = hi - lo < MOST && home.plain && width(&home.ty).is_some_and(|hw| (hi - lo) % hw == 0);
            if !fits || !unset(&home.name) {
                break;
            }
            let reads = all(&format!(r"\b{}\b", home.name));
            // (its declaration, then reads that all follow the call)
            if reads.len() < 2 || reads.iter().any(|r| r[0].is_some_and(|at| at < first && at >= home.decl.1)) {
                break;
            }
            members.push(hi);
        }
        let Some(&first_member) = members.first() else { continue };
        if (first_member - lo) % w != 0 {
            continue;
        }
        let count = (first_member - lo) / w;
        let head = if count > 1 { format!("{} unk0[0x{count:X}];", base.ty) } else { format!("{} unk0;", base.ty) };
        let mut fields = vec![head];
        let mut at = first_member;
        for &hi in &members {
            if hi < at {
                return None;
            }
            if hi > at {
                fields.push(format!("u8 pad{:X}[0x{:X}];", at - lo, hi - at));
            }
            fields.push(format!("{} unk{:X};", homes[&hi].ty, hi - lo));
            at = hi + width(&homes[&hi].ty)?;
        }
        let lead: String = clean[base.decl.0..base.decl.1].iter().take_while(|c| matches!(c, ' ' | '\t')).collect();
        let mut edits: Vec<(usize, usize, Text)> =
            vec![(base.decl.0, base.decl.1, cs(&format!("{lead}struct {{ {} }} {};\n", fields.join(" "), base.name)))];
        for m in all(&format!(r"(?P<amp>(?&)\s*)?\b{}\b", base.name)) {
            let (s, e) = (m[0]?, m[1]?);
            if s >= base.decl.0 && e <= base.decl.1 {
                continue;
            }
            let member = match (m[2].is_some(), count > 1) {
                (true, true) => format!("{}.unk0", base.name),
                (true, false) => format!("&{}.unk0", base.name),
                (false, true) => format!("{}.unk0[0]", base.name),
                (false, false) => format!("{}.unk0", base.name),
            };
            edits.push((s, e, cs(&member)));
        }
        for &hi in &members {
            let home = &homes[&hi];
            edits.push((home.decl.0, home.decl.1, vec![]));
            for m in all(&format!(r"\b{}\b", home.name)) {
                let (s, e) = (m[0]?, m[1]?);
                if s >= home.decl.0 && e <= home.decl.1 {
                    continue;
                }
                edits.push((s, e, cs(&format!("{}.unk{:X}", base.name, hi - lo))));
            }
        }
        taken.extend(&members);
        let child = edit(source, &edits);
        if child != source {
            out.push((cs(FAMILY), child));
        }
    }
    (!out.is_empty()).then_some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text as arg, tuple};
    let [source, function] = a else {
        return None;
    };
    if name != "callee_filled_frame_record.variants" {
        return None;
    }
    Some(list(&variants(&arg(source), &arg(function)), |(f, t)| tuple(&[s(f), s(t)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "s32 f(s32 key) {\n    s32 sp20;\n    s32 sp1C;\n    s32 sp24;\n    u8 sp10;\n    s32 n;\n\n    read(key, &sp10);\n    n = alloc(sp20 + 0x20);\n    if ((flags & sp1C) && (sp10 == 0x47) && (sp24 > 0)) {\n        return cmp(key, &sp10);\n    }\n    return n;\n}\n";

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).iter().map(|(_, t)| text(t)).collect()
    }

    #[test]
    fn unset_words_above_a_passed_home_are_one_record() {
        let got = run(SRC);
        assert_eq!(got.len(), 1, "{got:?}");
        let got = &got[0];
        assert!(got.contains("    struct { u8 unk0[0xC]; s32 unkC; s32 unk10; s32 unk14; } sp10;\n    s32 n;"), "{got}");
        assert!(!got.contains("s32 sp20;") && !got.contains("s32 sp1C;") && !got.contains("s32 sp24;"), "{got}");
        assert!(got.contains("read(key, sp10.unk0);") && got.contains("n = alloc(sp10.unk10 + 0x20);"), "{got}");
        assert!(got.contains("if ((flags & sp10.unkC) && (sp10.unk0[0] == 0x47) && (sp10.unk14 > 0)) {"), "{got}");
        assert!(got.contains("return cmp(key, sp10.unk0);"), "{got}");
    }

    #[test]
    fn a_gap_is_padded_and_a_one_element_head_stays_a_scalar() {
        let src = "void f(void) {\n    s16 sp1C;\n    s32 sp10;\n    u8 sp14;\n\n    get(&sp10);\n    use(sp10, sp14, sp1C);\n}\n";
        let got = run(src);
        assert_eq!(got.len(), 1, "{got:?}");
        assert!(got[0].contains("struct { s32 unk0; u8 unk4; u8 pad5[0x7]; s16 unkC; } sp10;"), "{}", got[0]);
        assert!(got[0].contains("get(&sp10.unk0);") && got[0].contains("use(sp10.unk0, sp10.unk4, sp10.unkC);"), "{}", got[0]);
    }

    #[test]
    fn stops_at_a_home_the_function_sets() {
        let src = SRC.replace("    n = alloc(", "    sp24 = 1;\n    n = alloc(");
        let got = run(&src);
        assert_eq!(got.len(), 1, "{got:?}");
        assert!(got[0].contains("struct { u8 unk0[0xC]; s32 unkC; s32 unk10; } sp10;") && got[0].contains("    s32 sp24;\n"), "{}", got[0]);
        assert!(got[0].contains("sp24 = 1;") && got[0].contains("(sp24 > 0)"), "{}", got[0]);
    }

    #[test]
    fn nothing_without_the_call_or_the_unset_word() {
        // the address is never handed to a call
        assert!(run(&SRC.replace("read(key, &sp10);", "sp10 = key;").replace("cmp(key, &sp10)", "cmp(key, sp10)")).is_empty());
        // the word is read before the call
        assert!(run(&SRC.replace("    read(key, &sp10);\n", "    n = sp1C;\n    read(key, &sp10);\n")).is_empty());
        // every word above is set here
        assert!(run(&SRC.replace("    read(key, &sp10);\n", "    sp1C = 0;\n    read(key, &sp10);\n")).is_empty());
        // its address is taken: a local of its own
        assert!(run(&SRC.replace("(flags & sp1C)", "check(&sp1C)")).is_empty());
        // an array above the home
        assert!(run(&SRC.replace("s32 sp1C;", "s32 sp1C[2];").replace("(flags & sp1C)", "(flags & sp1C[0])")).is_empty());
        // its own child
        assert!(run(&run(SRC)[0]).is_empty());
    }
}
