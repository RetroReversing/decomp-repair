//! frame_array_slot_copies_from_target: element copies of a frame array that the target makes and the draft lacks.
//!
//! ```text
//! lw $v0, 0x28($sp)        slot[2].p = slot[3].p;             slot[2].p = slot[3].p;
//! lw $v1, 0x18($sp)                                    ->     slot[0].p = slot[1].p;
//! sw $v0, 0x20($sp)
//! sw $v1, 0x10($sp)
//! ```
//!
//! A function that copies temporaries of a small record type from one to the next (C++ iterator temporaries are the
//! usual case) keeps each copy as a load from one frame slot and a store to another. m2c drops a copy whose store is
//! `sw reg, 0x10($sp)` before a call (it reads as an outgoing fifth argument), and a store nothing reads back. Where
//! the draft has the slots as one local array and already has one such copy, that copy and the target's load/store
//! pairs say where the array lies in the frame and how large an element is; every other pair of the target that lies
//! on the array's elements is a copy the draft lacks, written after the copy the target stores it behind.
//!
//! One child, with every missing copy. Nothing when the place of the array is not certain: the existing copies must
//! each be one of the target's pairs under one placement only, and every element the draft stores into must be
//! stored by the target at its place. Case: a 62-instruction N64 menu event handler (SN GCC 2.8.1 -O2), 770 -> 560
//! alone and 0 with adjacent_global_stores_as_base_record_members.
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "frame_array_slot_copies_from_target",
    families: &["frame_array_slot_copies_from_target"],
    needs: &["source", "name", "asm"],
    order: 122,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "frame_array_slot_copies_from_target";
/// How many instructions may stand between a copy's load and its store.
const REACH: usize = 6;

type Text = Vec<char>;

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn is_name(s: &str) -> bool {
    !s.is_empty() && s.chars().all(is_ident) && !s.starts_with(|c: char| c.is_ascii_digit())
}

fn number(text: &str) -> Option<i64> {
    let t = text.trim();
    match t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        Some(h) => i64::from_str_radix(h, 16).ok(),
        None if t.is_empty() => Some(0),
        None => t.parse().ok(),
    }
}

/// One instruction of the listing: (mnemonic, operands), its `/* offset address word */` prefix and comment left out.
fn instructions(asm: &str) -> Vec<(String, Vec<String>)> {
    let mut out = vec![];
    for line in asm.lines() {
        let code = line.rsplit_once("*/").map_or(line, |(_, c)| c);
        let code = code.split('#').next().unwrap_or("").trim();
        if code.is_empty() {
            continue;
        }
        let (op, rest) = code.split_once(char::is_whitespace).unwrap_or((code, ""));
        if op.ends_with(':') || op.starts_with('.') || matches!(op, "glabel" | "endlabel" | "nonmatching") {
            continue;
        }
        out.push((op.to_string(), rest.split(',').map(|a| a.trim().to_string()).collect()));
    }
    out
}

/// `K($sp)` as K.
fn frame_offset(operand: &str) -> Option<i64> {
    number(operand.strip_suffix("($sp)")?)
}

/// The frame offsets the target stores a word to.
fn word_stores(code: &[(String, Vec<String>)]) -> Vec<i64> {
    code.iter().filter(|(op, _)| op == "sw").filter_map(|(_, a)| frame_offset(a.get(1)?)).collect()
}

/// The target's frame word copies, in the order of their stores: (offset loaded, offset stored).
fn slot_copies(code: &[(String, Vec<String>)]) -> Vec<(i64, i64)> {
    let mut out: Vec<(usize, i64, i64)> = vec![];
    for (i, (op, a)) in code.iter().enumerate() {
        if op != "lw" || a.len() != 2 {
            continue;
        }
        let Some(from) = frame_offset(&a[1]) else { continue };
        let reg = a[0].as_str();
        // A scratch register: a saved one loaded from the frame is the epilogue's.
        if !(reg.starts_with("$v") || reg.starts_with("$a") || reg.starts_with("$t")) {
            continue;
        }
        let mut call = None;
        for (k, (op2, b)) in code.iter().enumerate().skip(i + 1).take(REACH) {
            // A call ends a scratch register's value once its delay slot has run; a branch or a jump ends the search.
            if call.is_some_and(|c| k > c + 1) {
                break;
            }
            if op2.starts_with("jal") {
                call = Some(k);
            } else if op2.starts_with('b') || op2.starts_with('j') {
                call = call.or(Some(k));
            }
            if op2 == "sw" && b.len() == 2 && b[0] == reg {
                if let Some(to) = frame_offset(&b[1]).filter(|to| *to != from) {
                    out.push((k, from, to));
                }
                break;
            }
            // Anything else that names the register ends the copy: it is used or set anew.
            if b.iter().any(|x| x == reg || x.ends_with(&format!("({reg})"))) {
                break;
            }
        }
    }
    out.sort();
    out.into_iter().map(|(_, from, to)| (from, to)).collect()
}

/// Byte positions of the whole word `word` in `text`, a member of that name left out.
fn hits(text: &str, word: &str) -> Vec<usize> {
    let mut out = vec![];
    for (i, _) in text.match_indices(word) {
        let before = text[..i].chars().next_back();
        let after = text[i + word.len()..].chars().next();
        if before.is_some_and(is_ident) || after.is_some_and(is_ident) {
            continue;
        }
        let head = text[..i].trim_end();
        if head.ends_with('.') || head.ends_with("->") {
            continue;
        }
        out.push(i);
    }
    out
}

/// The braces of the body of `name`'s definition.
fn definition(src: &str, name: &str) -> Option<(usize, usize)> {
    for at in hits(src, name) {
        if !src[at + name.len()..].trim_start().starts_with('(') {
            continue;
        }
        let mut depth = 0i32;
        let mut close = None;
        for (i, c) in src[at..].char_indices() {
            depth += i32::from(c == '(') - i32::from(c == ')');
            if c == ')' && depth == 0 {
                close = Some(at + i);
                break;
            }
        }
        let close = close?;
        let after = src[close + 1..].trim_start();
        if !after.starts_with('{') {
            continue;
        }
        let brace = src.len() - after.len();
        let mut depth = 0i32;
        for (i, c) in src[brace..].char_indices() {
            depth += i32::from(c == '{') - i32::from(c == '}');
            if c == '}' && depth == 0 {
                return Some((brace, brace + i));
            }
        }
    }
    None
}

/// The local arrays the body declares on a line of their own, `T name[N];`: (name, N).
fn arrays(body: &str) -> Vec<(String, i64)> {
    let mut out = vec![];
    for line in body.lines() {
        let Some(decl) = line.trim().strip_suffix(';') else { continue };
        if decl.contains(['=', '(', '*', ',']) || decl.starts_with("extern ") || decl.starts_with("static ") {
            continue;
        }
        let Some((head, dim)) = decl.split_once('[') else { continue };
        let Some(name) = head.split_whitespace().last() else { continue };
        let Some(n) = dim.strip_suffix(']').and_then(number) else { continue };
        if is_name(name) && head.split_whitespace().count() >= 2 && n >= 2 {
            out.push((name.to_string(), n));
        }
    }
    out
}

/// `name[i]` or `name[i].member` with a literal index, and nothing else: (i, `.member` or "").
fn element<'a>(text: &'a str, name: &str) -> Option<(i64, &'a str)> {
    let rest = text.trim().strip_prefix(name)?.strip_prefix('[')?;
    let (index, member) = rest.split_once(']')?;
    let member = member.trim();
    let fine = member.is_empty() || member.strip_prefix('.').is_some_and(is_name);
    (fine && index.trim().chars().all(|c| c.is_ascii_hexdigit() || c == 'x' || c == 'X')).then_some((number(index)?, member))
}

/// A copy line of the body, `name[i].m = name[j].m;`: (i, j, member).
fn copy<'a>(line: &'a str, name: &str) -> Option<(i64, i64, &'a str)> {
    let (to, from) = line.trim().strip_suffix(';')?.split_once(" = ")?;
    let (i, m) = element(to, name)?;
    let (j, m2) = element(from, name)?;
    (m == m2 && i != j).then_some((i, j, m))
}

/// The body with the copies of `name`'s elements that the target makes and the body lacks.
fn with_copies(body: &str, name: &str, count: i64, pairs: &[(i64, i64)], stored: &[i64]) -> Option<String> {
    let lines: Vec<&str> = body.split_inclusive('\n').collect();
    let have: Vec<(usize, (i64, i64, &str))> =
        lines.iter().enumerate().filter_map(|(n, l)| copy(l, name).map(|c| (n, c))).collect();
    let member = have.first()?.1 .2;
    if have.iter().any(|(_, c)| c.2 != member) {
        return None;
    }
    // Each placement an existing copy and a pair of the target allow: (element size, the frame offset of element 0).
    let mut places: Vec<(i64, i64)> = vec![];
    for (_, (i, j, _)) in &have {
        for (from, to) in pairs {
            let (bytes, steps) = (from - to, j - i);
            if bytes % steps != 0 || bytes / steps < 4 || (bytes / steps) % 4 != 0 {
                continue;
            }
            let place = (bytes / steps, to - i * (bytes / steps));
            if !places.contains(&place) {
                places.push(place);
            }
        }
    }
    let at = |place: &(i64, i64), offset: i64| -> Option<i64> {
        let d = offset - place.1;
        (d % place.0 == 0 && (0..count).contains(&(d / place.0))).then_some(d / place.0)
    };
    // The elements the body stores into, with that member.
    let written: Vec<i64> = lines
        .iter()
        .filter_map(|l| l.trim().split_once(" = ").and_then(|(to, _)| element(to, name)))
        .filter(|(_, m)| *m == member)
        .map(|(i, _)| i)
        .collect();
    places.retain(|p| {
        p.1 >= 0
            && have.iter().all(|(_, (i, j, _))| pairs.iter().any(|(f, t)| at(p, *f) == Some(*j) && at(p, *t) == Some(*i)))
            && written.iter().all(|i| stored.contains(&(p.1 + i * p.0)))
    });
    let [place] = places.as_slice() else { return None };
    let place = *place;
    // The target's copies on the array, in its order; those the body lacks go behind the one before them.
    let on_array: Vec<(i64, i64)> = pairs.iter().filter_map(|(f, t)| Some((at(&place, *t)?, at(&place, *f)?))).collect();
    let mut add: Vec<(usize, String)> = vec![]; // (the line it follows, the statement)
    let mut after: Option<usize> = None;
    for (i, j) in &on_array {
        if let Some((n, _)) = have.iter().find(|(_, c)| c.0 == *i && c.1 == *j) {
            after = Some(*n);
            continue;
        }
        // Before the first copy the body has: the order there is not known from one line, so leave it.
        let n = after?;
        add.push((n, format!("{name}[{i}]{member} = {name}[{j}]{member};")));
    }
    if add.is_empty() {
        return None;
    }
    let mut out = String::new();
    for (n, line) in lines.iter().enumerate() {
        out.push_str(line);
        let indent = &line[..line.len() - line.trim_start().len()];
        for (_, statement) in add.iter().filter(|(k, _)| *k == n) {
            if !line.ends_with('\n') {
                out.push('\n');
            }
            out.push_str(&format!("{indent}{statement}\n"));
        }
    }
    Some(out)
}

/// One child: every element copy of a frame array that the target makes and the function lacks.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let src: String = source.iter().collect();
    let fname: String = name.iter().collect();
    let listing: String = asm.iter().collect();
    let code = instructions(&listing);
    let pairs = slot_copies(&code);
    if pairs.len() < 2 {
        return vec![];
    }
    let stored = word_stores(&code);
    let Some((brace, end)) = definition(&src, &fname) else { return vec![] };
    let body = &src[brace..=end];
    for (array, count) in arrays(body) {
        if let Some(b) = with_copies(body, &array, count, &pairs, &stored) {
            return vec![(cs(FAMILY), cs(&format!("{}{}{}", &src[..brace], b, &src[end + 1..])))];
        }
    }
    vec![]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "frame_array_slot_copies_from_target.variants" => {
            let asm = text(a.get(2).copied().unwrap_or(""));
            let v = variants(&text(a[0]), &text(a[1]), &asm);
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "struct Rec { void *p; s32 q; };\n\ns32 open_it(void *list) {\n    struct Rec loc[5];\n\n    loc[1].p = list;\n    loc[4].p = list;\n    loc[3].p = list;\n    insert(list, &loc[4]);\n    loc[2].p = loc[3].p;\n    queue(list, 0);\n    return 0;\n}\n";
    const ASM: &str = "addiu $sp, $sp, -0x48\nsw $ra, 0x44($sp)\nsw $a0, 0x18($sp)\nsw $a0, 0x30($sp)\nsw $a0, 0x28($sp)\njal insert\naddiu $a1, $sp, 0x30\nlw $v0, 0x28($sp)\nlw $v1, 0x18($sp)\naddu $a1, $zero, $zero\nsw $v0, 0x20($sp)\njal queue\nsw $v1, 0x10($sp)\nlw $ra, 0x44($sp)\njr $ra\naddiu $sp, $sp, 0x48\n";

    fn texts(src: &str, asm: &str) -> Vec<String> {
        variants(&cs(src), &cs("open_it"), &cs(asm)).iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn the_copy_the_target_stores_behind_the_known_one_is_added() {
        let t = texts(SRC, ASM);
        assert_eq!(t.len(), 1, "{t:?}");
        assert!(t[0].contains("    loc[2].p = loc[3].p;\n    loc[0].p = loc[1].p;\n    queue(list, 0);\n"), "{}", t[0]);
        // With it the draft has every copy of the target.
        assert!(texts(&t[0], ASM).is_empty());
    }

    #[test]
    fn reads_a_listing_with_its_word_prefix() {
        let asm: String = ASM.lines().map(|l| format!("    /* 10 80000010 00000000 */  {l}\n")).collect();
        assert_eq!(texts(SRC, &asm).len(), 1);
    }

    #[test]
    fn nothing_when_the_array_cannot_be_placed() {
        // No copy in the draft to place the array by.
        assert!(texts(&SRC.replace("    loc[2].p = loc[3].p;\n", ""), ASM).is_empty());
        // Two placements fit the one copy and the stores, and the other pair lies off the array under both.
        let short = "struct Rec { void *p; s32 q; };\n\ns32 open_it(void *list) {\n    struct Rec loc[3];\n\n    loc[2].p = list;\n    loc[1].p = loc[2].p;\n    return 0;\n}\n";
        assert!(texts(short, ASM).is_empty());
        // The target stores no word where the draft's element 4 would lie.
        assert!(texts(SRC, &ASM.replace("sw $a0, 0x30($sp)\n", "")).is_empty());
        // One copy in the target only: nothing is missing.
        assert!(texts(SRC, &ASM.replace("lw $v1, 0x18($sp)\n", "").replace("sw $v1, 0x10($sp)\n", "nop\n")).is_empty());
        // A call stands between the second load and its store, which is not in its delay slot.
        assert!(texts(SRC, &ASM.replace("jal queue\nsw $v1, 0x10($sp)\n", "jal queue\nnop\nsw $v1, 0x10($sp)\n")).is_empty());
        // The second register is used between its load and the store.
        assert!(texts(SRC, &ASM.replace("addu $a1, $zero, $zero", "addu $v1, $zero, $zero")).is_empty());
        assert!(texts("void open_it(void) {\n}\n", ASM).is_empty());
    }
}
