//! Rust-only repair: word locals that copy one another and are only read through a mask, declared narrow together, with
//! the calls that passed them from stale argument registers cut back to the arguments the target sets.
//!
//! m2c types a halfword counter and the halfword flag copied from it `s32`, writes the flag's test as `flag & 0xFFFF`,
//! and, when the two still sit in `$a1`/`$a2` at a call to an unprototyped or variadic callee, passes them:
//!
//! ```text
//! s32 count; s32 bad;                                   u16 count; u16 bad;
//! bad = 0; count = 0; node = LIST; prev = NULL;         bad = 0; count = 0; node = LIST; prev = NULL;
//! ... if (node->prev != prev) { bad = count; } ...      ... if (node->prev != prev) { bad = count; } ...
//! if (bad & 0xFFFF) { print(MSG, count, bad); }         if (bad) { print(MSG); }
//! ```
//!
//! After register allocation this compiler rewrites a constant as a copy of a hard register that already holds it in the
//! same mode (read in the `.lreg` and `.greg` dumps): while the locals are words, the pointer cleared next copies their
//! zero (`addu $a0, $a1, $zero`); halfwords hold it in another mode, so the pointer gets a zero of its own
//! (`addu $a0, $zero, $zero`), as in the target. The dropped arguments and the types only pay off together: a halfword
//! passed to the call is masked first (`andi $a1, $a1, 0xffff`).
//!
//! The evidence: a 41-instruction N64 list check (SN GCC 2.7.2 build 0006, `-G0 -mips3 -O2`) at 10 under that profile:
//! the arguments dropped alone 10, the types alone 170, together exact. `masked_reads_narrow` and
//! `masked_read_local_narrow` take one local at a time and decline a plain copy and an unmasked read.
//!
//! Same program: every read of the group is masked, cast narrow, or a copy inside the group, and every update is one
//! whose low bits depend on low bits alone. An argument is dropped only when it is the call's last, no prototype
//! asks for it, and the target sets its register nowhere between the last label or call and this one.
//!
//! A module and not a JSON rule: the locals to retype are the closure of the plain copies, every use of each of them has
//! to be classified over the whole function, and which arguments go is computed from the target's own calls. A rule's
//! sites are fixed patterns that share no names, and its gate only says that an instruction occurs somewhere.
//! Families:
//! * `masked_copy_web_narrow`: each group unsigned with its full-width masks removed, then signed with the masks kept;
//!   with several groups, all of them unsigned first.
use super::call_arity_from_registers::{instruction, note, Regs};
use super::csource::blank;
use super::integer_repair_support::{edit, locals_for, split_args, view, View};
use super::narrow_parameter_copy_pair::{copies_into, is_word, mentions, read_width, st, statement_start, words};
use super::pattern_repairs::{close, group, re, rstrip, slice, Edit};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "masked_copy_web_narrow",
    families: &["masked_copy_web_narrow"],
    needs: &["source", "name", "header", "asm"],
    order: 170,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "masked_copy_web_narrow";
const LIMIT: usize = 7;

type Text = Vec<char>;
type Span = (usize, usize);

/// A group of word locals: their type spans, the width their reads use, the full masks and the arguments to remove.
struct Web {
    types: Vec<Span>,
    bits: u32,
    masks: Vec<(u32, Span)>,
    drops: Vec<Span>,
}

/// (callee, argument registers written since the last label or call) of each `jal`, in order. A write above a branch or
/// in its delay slot still counts: the call may be on the path that keeps it.
fn calls(asm: &[char]) -> Vec<(String, Regs)> {
    let (mut out, mut regs): (Vec<(String, Regs)>, Regs) = (vec![], [None; 4]);
    let mut pending: Option<String> = None;
    for line in st(asm).lines() {
        let Some(ins) = instruction(line) else { continue };
        if ins.ends_with(':') {
            regs = [None; 4];
            continue;
        }
        note(&mut regs, &ins);
        if let Some(callee) = pending.take() {
            out.push((callee, regs));
            regs = [None; 4];
            continue;
        }
        let mut parts = ins.split_whitespace();
        if parts.next() == Some("jal") {
            pending = parts.next().map(str::to_string);
        }
    }
    out
}

/// How many arguments the prototypes of `callee` in `text` (blanked) ask for: 0 when there is none, or only `()`.
fn required(text: &[char], callee: &str) -> usize {
    let proto = re(&format!(r"(?<![\w.>]){callee}\s*\(([^()]*)\)\s*[;{{]"));
    proto.find_all(text).iter().map(|m| {
        let list = group(text, m, 1);
        let named = |&&(a, b): &&Span| {
            let t = st(slice(list, a, b));
            !matches!(t.trim(), "" | "void" | "...")
        };
        split_args(list).iter().filter(named).count()
    }).max().unwrap_or(0)
}

/// The span from the preceding comma to the call's last argument, when the mention at `s..e` is one of the trailing
/// arguments that are all members of the group and that the target never sets.
fn stale_argument(part: &View, header: &[char], asm: &[(String, Regs)], members: &[String], s: usize) -> Option<Span> {
    let clean = &part.clean;
    // The parenthesis around the mention.
    let mut depth = 0i64;
    let open = (part.opening..s).rev().find(|&i| {
        match clean[i] {
            ')' | ']' => depth += 1,
            '(' | '[' => depth -= 1,
            ';' | '{' | '}' => depth = i64::MIN / 2,
            _ => {}
        }
        depth == -1
    })?;
    let end = close(clean, open, '(', ')')? - 1;
    let callee = re(r"(?<![\w.>])([A-Za-z_]\w*)\s*$").search(slice(clean, part.opening, open), 0)?;
    let at = part.opening + callee[0]?;
    let callee = st(group(slice(clean, part.opening, open), &callee, 1));
    if !statement_start(part, at) || matches!(callee.as_str(), "if" | "while" | "for" | "switch" | "return" | "sizeof") {
        return None;
    }
    let args: Vec<Span> = split_args(slice(clean, open + 1, end)).iter().map(|&(a, b)| (open + 1 + a, open + 1 + b)).collect();
    let is_member = |&(a, b): &Span| members.contains(&st(slice(clean, a, b)).trim().to_string());
    let kept = args.iter().rposition(|a| !is_member(a))? + 1;
    let index = args.iter().position(|&(a, b)| a <= s && s < b)?;
    if index < kept || args.len() > 4 {
        return None;
    }
    if required(header, &callee).max(required(slice(clean, 0, part.opening), &callee)) > kept {
        return None;
    }
    if !asm.is_empty() {
        let site = re(&format!(r"(?<![\w.>]){callee}\s*\("));
        let sites = site.find_all(slice(clean, 0, part.end)).iter().filter(|m| m[0].unwrap() > part.opening).map(|m| m[0].unwrap()).collect::<Vec<_>>();
        let targets: Vec<&Regs> = asm.iter().filter(|(c, _)| *c == callee).map(|(_, r)| r).collect();
        if sites.len() != targets.len() {
            return None;
        }
        let regs = targets[sites.iter().position(|&p| p == at)?];
        if (kept..args.len()).any(|k| regs[k].is_some()) {
            return None;
        }
    }
    Some((args[kept - 1].1, end))
}

/// The locals joined to `first` by plain copies, in either direction.
fn joined(part: &View, first: &str, names: &[String]) -> Vec<String> {
    let mut members = vec![first.to_string()];
    let copy = re(r"(?<![\w.>])([A-Za-z_]\w*)\s*=\s*([A-Za-z_]\w*)\s*;");
    let pairs: Vec<(String, String)> = copy.find_all(part.body()).iter()
        .map(|m| (st(group(part.body(), m, 1)), st(group(part.body(), m, 2)))).collect();
    let mut at = 0;
    while at < members.len() {
        for (a, b) in &pairs {
            for (from, to) in [(a, b), (b, a)] {
                if *from == members[at] && names.contains(to) && !members.contains(to) {
                    members.push(to.clone());
                }
            }
        }
        at += 1;
    }
    members
}

/// The edits that narrow `members`; `None` when one of them is read whole or there is nothing for this family to do.
fn web(part: &View, header: &[char], asm: &[(String, Regs)], members: &[String], locals: &[(String, Span, Span)]) -> Option<Web> {
    let clean = &part.clean;
    let update = re(r"^\s*(?:[-+*&|^]?=(?!=)|(?:\+\+|--)\s*[;)])");
    let masked = re(r"^\s*&(?!&)\s*(0[xX][0-9A-Fa-f]+|\d+)[uU]?");
    let mut out = Web { types: vec![], bits: 0, masks: vec![], drops: vec![] };
    for member in members {
        let mut own = locals.iter().filter(|(n, _, _)| n == member);
        let (_, kind, named) = own.next()?;
        if own.next().is_some() {
            return None; // two locals of one name: a mention does not say which
        }
        out.types.push(*kind);
        for (s, e) in mentions(part, member) {
            let after = slice(clean, e, part.end);
            if s == named.0 || copies_into(part, s, e, members) {
                continue;
            }
            if statement_start(part, s) && update.match_at(after, 0).is_some() {
                continue;
            }
            let before = rstrip(slice(clean, part.opening, s));
            let prefixed = before.ends_with(&['+', '+']) || before.ends_with(&['-', '-']);
            if prefixed && re(r"^\s*[;)]").match_at(after, 0).is_some()
                && statement_start(part, part.opening + before.len() - 2) {
                continue;
            }
            if let Some(bits) = read_width(part, s, e) {
                out.bits = out.bits.max(bits);
                if let Some(m) = masked.match_at(after, 0) {
                    out.masks.push((bits, (e, e + m[1].unwrap())));
                }
                continue;
            }
            let drop = stale_argument(part, header, asm, members, s)?;
            if !out.drops.contains(&drop) {
                out.drops.push(drop);
            }
        }
    }
    // One local with only masked reads is `masked_reads_narrow`'s.
    (out.bits > 0 && (members.len() > 1 || !out.drops.is_empty())).then_some(out)
}

impl Web {
    fn edits(&self, part: &View, signed: bool) -> Vec<Edit> {
        let kind = cs(&format!("{}{}", if signed { "s" } else { "u" }, self.bits));
        let mut edits: Vec<Edit> = self.types.iter().map(|&(a, b)| (a, b, kind.clone())).collect();
        edits.extend(self.drops.iter().map(|&(a, b)| (a, b, vec![])));
        if !signed {
            // Only a mask of the whole new type says nothing: `x & 0x7F` stays.
            let full = if self.bits == 8 { 0xFF } else { 0xFFFF };
            for &(_, (a, b)) in &self.masks {
                let text = st(slice(&part.clean, a, b));
                let digits = text.trim().trim_start_matches('&').trim().trim_end_matches(['u', 'U']).to_lowercase();
                let value = match digits.strip_prefix("0x") {
                    Some(h) => u64::from_str_radix(h, 16),
                    None => digits.parse(),
                };
                if value == Ok(full) {
                    edits.push((a, b, vec![]));
                }
            }
        }
        edits
    }
}

/// `variants(source, name, header, asm)`: (family, source) children; an empty `asm` skips the argument registers' check.
pub fn variants(source: &[char], name: &[char], header: &[char], asm: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\b(?:asm|__asm__)\b").search(part.body(), 0).is_some() {
        return vec![];
    }
    let locals: Vec<(String, Span, Span)> = locals_for(&part).iter()
        .filter(|d| is_word(&words(d.type_(&part))))
        .map(|d| (st(d.name(&part)), d.type_span, d.name_span))
        .collect();
    let names: Vec<String> = locals.iter().map(|(n, _, _)| n.clone()).collect();
    let (header, calls) = (blank(header), calls(asm));
    let (mut seen, mut webs): (Vec<String>, Vec<Web>) = (vec![], vec![]);
    for first in &names {
        if seen.contains(first) {
            continue;
        }
        let members = joined(&part, first, &names);
        seen.extend(members.iter().cloned());
        webs.extend(web(&part, &header, &calls, &members, &locals));
    }
    let mut out: Vec<(String, Text)> = vec![];
    let mut push = |edits: Vec<Edit>| out.push((FAMILY.to_string(), edit(source, &edits)));
    if webs.len() > 1 && distinct_drops(&webs) {
        push(webs.iter().flat_map(|w| w.edits(&part, false)).collect());
    }
    for signed in [false, true] {
        for w in &webs {
            push(w.edits(&part, signed));
        }
    }
    out.truncate(LIMIT);
    out
}

/// Whether no two groups cut the same call (each cut is one span, and overlapping edits cannot be applied together).
fn distinct_drops(webs: &[Web]) -> bool {
    let drops: Vec<&Span> = webs.iter().flat_map(|w| &w.drops).collect();
    drops.iter().enumerate().all(|(i, a)| drops[i + 1..].iter().all(|b| a.1 != b.1))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "masked_copy_web_narrow.variants" => {
            let given = |i: usize| a.get(i).filter(|t| **t != "none").map_or(vec![], |t| text(t));
            let v = variants(&text(a[0]), &text(a[1]), &given(2), &given(3));
            Some(list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ASM: &str = "glabel f\n  addu $a2, $zero, $zero\n  addu $a1, $a2, $zero\n  beqz $v1, .L2\n  nop\n.L1:\n  bnel $v0, $a0, .L3\n  addu $a2, $a1, $zero\n.L3:\n  bnez $v1, .L1\n  addiu $a1, $a1, 0x1\n.L2:\n  andi $v0, $a2, 0xFFFF\n  beqz $v0, .L4\n  lui $a0, %hi(MSG)\n  jal print\n  addiu $a0, $a0, %lo(MSG)\n.L4:\n  jr $ra\n  nop\n";
    const SRC: &str = "s32 print();\nvoid f(void) {\n    s32 count;\n    s32 bad;\n    Node *node;\n    Node *prev;\n    bad = 0;\n    count = 0;\n    node = LIST;\n    prev = 0;\n    if (node != 0) {\n        do {\n            if (node->prev != prev) {\n                bad = count;\n            }\n            prev = node;\n            node = node->next;\n            count += 1;\n        } while (node != 0);\n    }\n    if (bad & 0xFFFF) {\n        print(&MSG, count, bad);\n    }\n}\n";

    fn with(source: &str, header: &str, asm: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"), &cs(header), &cs(asm)).iter().map(|(_, t)| st(t)).collect()
    }

    fn run(source: &str) -> Vec<String> {
        with(source, "", ASM)
    }

    #[test]
    fn narrows_the_copied_locals_and_drops_the_stale_arguments_in_one_child() {
        let out = run(SRC);
        let call = SRC.replace("print(&MSG, count, bad)", "print(&MSG)");
        assert_eq!(out, vec![
            call.replace("s32 count", "u16 count").replace("s32 bad", "u16 bad").replace("bad & 0xFFFF", "bad"),
            call.replace("s32 count", "s16 count").replace("s32 bad", "s16 bad"),
        ]);
        assert_eq!(with(SRC, "", ""), out);
    }

    #[test]
    fn a_register_the_target_sets_keeps_the_argument_and_so_the_words() {
        assert!(with(SRC, "", &ASM.replace("  jal print", "  addu $a1, $s0, $zero\n  jal print")).is_empty());
        assert!(with(SRC, "", &ASM.replace("  lui $a0, %hi(MSG)", "  addiu $a2, $zero, 1")).is_empty());
        assert!(with(SRC, "", &ASM.replace("jal print", "jal other")).is_empty());
    }

    #[test]
    fn a_prototype_that_asks_for_the_arguments_keeps_them() {
        assert!(run(&SRC.replace("print();", "print(s32 *, s32, s32);")).is_empty());
        assert!(with(SRC, "void print(s32 *text, s32 a);\n", ASM).is_empty());
        assert_eq!(with(SRC, "void print(s32 *text, ...);\n", ASM).len(), 2);
    }

    #[test]
    fn a_whole_read_declines() {
        for (old, new) in [("bad & 0xFFFF", "bad"), ("bad & 0xFFFF", "bad & 0xFFFF0"), ("count += 1;", "count >>= 1;"),
                           ("count += 1;", "G = count;"), ("print(&MSG, count, bad)", "print(count, &MSG)"),
                           ("print(&MSG, count, bad)", "print(&MSG, count + 1)"), ("print(&MSG, count, bad)", "G = print(&MSG, bad)")] {
            assert!(run(&SRC.replace(old, new)).is_empty(), "{new}");
        }
        // A local whose address is taken stays a word, whatever its copy becomes.
        assert!(run(&SRC.replace("count += 1;", "h(&count);")).iter().all(|t| t.contains("s32 count;")));
    }

    #[test]
    fn a_group_without_calls_narrows_and_keeps_a_smaller_mask() {
        let source = SRC.replace("print(&MSG, count, bad)", "G = 1").replace("count += 1;", "count++;").replace("bad = 0;", "bad = count & 0x7F;");
        let out = run(&source);
        assert_eq!(out.len(), 2);
        assert!(out[0].contains("bad = count & 0x7F;") && out[0].contains("if (bad) {") && out[0].contains("u16 count;"), "{}", out[0]);
    }

    #[test]
    fn one_masked_local_alone_is_left_to_the_other_families() {
        let alone = SRC.replace("bad = count;", "bad = 1;").replace("print(&MSG, count, bad)", "G = 1");
        assert!(run(&alone).is_empty());
        let passed = SRC.replace("bad = count;", "bad = 1;").replace("print(&MSG, count, bad)", "print(&MSG, bad)");
        assert_eq!(run(&passed).len(), 2);
    }

    #[test]
    fn dispatch_answers_with_the_family_name() {
        use super::super::fmt::{s, tuple};
        let hex = |t: &str| s(&cs(t))[2..].to_string(); // an argument is the bare text, an answer's carries `s:`
        let answer = dispatch("masked_copy_web_narrow.variants", &[&hex(SRC), &hex("f"), &hex(""), &hex(ASM)]).unwrap();
        assert!(answer.contains(&tuple(&[s(&cs(FAMILY)), s(&cs(&run(SRC)[0]))])), "{answer}");
        assert!(dispatch("masked_copy_web_narrow.other", &[]).is_none());
    }
}
