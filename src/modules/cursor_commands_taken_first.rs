//! Rust-only repair: a global display-list cursor's short command run, written as the game had it: every command's
//! pointer taken from a local copy of the cursor first, then the words stored, then the cursor written back.
//!
//! A two-command builder under SN GCC 2.8.1 -O2 (`-G0 -mips3 -mfp64`) loads the cursor once, copies it into `$a0`
//! and `$a1` with an `addiu ..., 8` after each copy, and only then stores the four words (`sw $v1, 0($a0)` ...
//! `sw $zero, 4($a1)`) before writing the cursor back in `jr $ra`'s delay slot. m2c's draft reads the global for
//! each store through a field view and keeps one `temp + 8`; it scored 335, and the library's per-command block
//! (`asm_cursor_commands`: `{ cmd = G++; cmd->w0 = ..; cmd->w1 = ..; }` per command) scores 590 because each
//! block's stores land between the cursor steps. One block per command on a local cursor (`cmd = cursor++;` then
//! its stores) gives the target's instructions with the stores interleaved (420). Taking every pointer before the
//! first store gives the target's order: 0.
//!
//! The commands are read from the target's own stores (`asm_cursor_commands::commands`), so the child is offered
//! only when the target's one straight-line stretch advances a single cursor by whole 8-byte commands whose words
//! are all known, and the function body is nothing but that run: plain statements without calls or control flow,
//! its large constants all words of the run, and at most a final `return` of the cursor, which is kept.
use super::asm_cursor_commands::{commands, Val};
use super::csource::blank;
use super::hand_found_support::{calls_in, mentions_of};
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{re, re_m, Edit};
use super::{cs, escape, RustRepairMeta};
use std::collections::BTreeSet;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "cursor_commands_taken_first",
    families: &["cursor_commands_taken_first"],
    needs: &["source", "name", "header", "asm"],
    order: 50,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "cursor_commands_taken_first";
type Text = Vec<char>;

fn g(t: &[char]) -> String {
    t.iter().collect()
}

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn word_in(word: &str, text: &[char]) -> bool {
    re(&format!(r"\b{}\b", escape(&cs(word)).iter().collect::<String>())).search(text, 0).is_some()
}

fn spell(value: &Val) -> Option<String> {
    Some(match value {
        Val::Const(n) => {
            if *n > 9 {
                format!("0x{:X}", n)
            } else {
                n.to_string()
            }
        }
        Val::Addr(s, add) => {
            let base = format!("(char *)&{}", g(s));
            if *add == 0 {
                format!("(unsigned int){base}")
            } else {
                format!("(unsigned int)({base} {} 0x{:X})", if *add < 0 { "-" } else { "+" }, add.abs())
            }
        }
        Val::Load(s, 0) => format!("(unsigned int){}", g(s)),
        Val::Load(s, add) => format!("(unsigned int)((char *){} {} 0x{:X})", g(s), if *add < 0 { "-" } else { "+" }, add.abs()),
        Val::Hi(_) => return None,
    })
}

fn fresh(base: &str, taken: &[char], used: &mut BTreeSet<String>) -> String {
    let mut name = base.to_string();
    while word_in(&name, taken) || used.contains(&name) {
        name.push('_');
    }
    used.insert(name.clone());
    name
}

/// The child, or `None` when the target or the source is not this shape.
pub fn variants(source: &[char], name: &[char], header: &[char], asm: &[char]) -> Vec<(String, Text)> {
    let Ok(found) = commands(asm) else { return vec![] };
    if found.len() != 1 {
        return vec![];
    }
    let (symbol, words) = &found[0];
    if words.len() < 2 {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let body = part.body().to_vec();
    if mentions_of(&body, symbol).is_empty() || !calls_in(&body, &[cs("M2C_FIELD"), cs("sizeof")]).is_empty() {
        return vec![];
    }
    if re(r"\b(?:if|else|for|while|do|switch|goto|case|default|asm|volatile)\b").search(&body, 0).is_some() {
        return vec![];
    }
    // The body is only the run: its large constants are all words the target stores.
    let mut wanted: BTreeSet<i128> = BTreeSet::new();
    let mut spelled: Vec<(String, String)> = vec![];
    for (w0, w1) in words {
        for v in [w0, w1] {
            if let Val::Const(n) = v {
                wanted.insert(*n);
            }
        }
        let (Some(a), Some(b)) = (spell(w0), spell(w1)) else { return vec![] };
        spelled.push((a, b));
    }
    for m in re(r"\b0[xX]([0-9a-fA-F]{5,8})\b").find_all(&body) {
        let digits = g(&body[m[2].unwrap()..m[3].unwrap()]);
        match i128::from_str_radix(&digits, 16) {
            Ok(n) if wanted.contains(&n) => {}
            _ => return vec![],
        }
    }
    // At most one `return`, the last statement, returning the cursor (cast or not).
    let returns = re(r"\breturn\b").find_all(&body);
    let mut tail = String::new();
    if !returns.is_empty() {
        if returns.len() != 1 {
            return vec![];
        }
        let at = returns[0][0].unwrap();
        let rest: String = g(&body[at..]);
        let pattern = format!(r"return\s*(?:\(\s*[A-Za-z_][\w\s]*\**\s*\)\s*)?\(?\s*{}\s*\)?\s*;\s*\}}*\s*", esc(symbol));
        if re(&format!("^(?:{pattern})$")).search(&cs(&rest), 0).is_none() {
            return vec![];
        }
        tail = rest.trim_end().trim_end_matches('}').trim().to_string();
    }
    let mut all = source.to_vec();
    all.push('\n');
    all.extend_from_slice(header);
    let mut used: BTreeSet<String> = BTreeSet::new();
    let kind = fresh("CursorCommand", &all, &mut used);
    let cursor = fresh("cursor", &all, &mut used);
    let locals: Vec<String> = (0..words.len()).map(|i| fresh(&format!("cmd{i}"), &all, &mut used)).collect();
    let typedef = format!("typedef struct {{ unsigned int w0; unsigned int w1; }} {kind};\n");
    let sym = g(symbol);
    let head = &part.clean[..part.opening];
    let declared = re_m(&format!(r"^[ \t]*extern\s+[^;()\[\]]*?\*\s*{}\s*;", esc(symbol))).find_all(head);
    let elsewhere = &part.clean[part.end..];
    let mut outside = head.to_vec();
    outside.push('\n');
    outside.extend(blank(header));
    let mut edits: Vec<Edit> = vec![];
    let global = if declared.len() == 1 && mentions_of(elsewhere, symbol).is_empty() && !word_in(&sym, &blank(header)) {
        let line = &declared[0];
        edits.push((line[0].unwrap(), line[1].unwrap(), cs(&format!("{typedef}extern {kind} *{sym};"))));
        sym.clone()
    } else if word_in(&sym, &outside) {
        let line_start = {
            let nat = (0..=part.opening.saturating_sub(name.len())).rev().find(|&i| i + name.len() <= part.opening && source[i..i + name.len()] == name[..]);
            let Some(nat) = nat else { return vec![] };
            source[..nat].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1)
        };
        edits.push((line_start, line_start, cs(&typedef)));
        format!("(*({kind} **)&{sym})")
    } else {
        return vec![];
    };
    let mut text = format!("\n    {{\n        {kind} *{cursor} = {global};\n");
    for l in &locals {
        text.push_str(&format!("        {kind} *{l} = {cursor}++;\n"));
    }
    for (l, (a, b)) in locals.iter().zip(&spelled) {
        text.push_str(&format!("        {l}->w0 = {a};\n        {l}->w1 = {b};\n"));
    }
    text.push_str(&format!("        {global} = {cursor};\n    }}\n"));
    if !tail.is_empty() {
        text.push_str(&format!("    {tail}\n"));
    }
    // The function's closing brace: `View.end` is past it, but read it from the source to be sure.
    let limit = (part.end + 1).min(source.len());
    let Some(brace) = source[..limit].iter().rposition(|&c| c == '}') else { return vec![] };
    if brace <= part.opening {
        return vec![];
    }
    edits.push((part.opening + 1, brace, cs(&text)));
    let child = edit(source, &edits);
    if child == source {
        return vec![];
    }
    vec![(FAMILY.to_string(), child)]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "cursor_commands_taken_first.variants" => {
            let opt = |i: usize| a.get(i).map_or(vec![], |h| if *h == "none" { vec![] } else { text(h) });
            let v = variants(&text(a[0]), &text(a[1]), &opt(2), &opt(3));
            Some(list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ASM: &str = "glabel func_8004DE50
    /* 4DE50 8004DE50 3C06800A */  lui        $a2, %hi(D_8009CC60)
    /* 4DE54 8004DE54 8CC2CC60 */  lw         $v0, %lo(D_8009CC60)($a2)
    /* 4DE58 8004DE58 3C03E900 */  lui        $v1, (0xE9000000 >> 16)
    /* 4DE5C 8004DE5C 00402021 */  addu       $a0, $v0, $zero
    /* 4DE60 8004DE60 24420008 */  addiu      $v0, $v0, 0x8
    /* 4DE64 8004DE64 00402821 */  addu       $a1, $v0, $zero
    /* 4DE68 8004DE68 24420008 */  addiu      $v0, $v0, 0x8
    /* 4DE6C 8004DE6C AC830000 */  sw         $v1, 0x0($a0)
    /* 4DE70 8004DE70 3C03B800 */  lui        $v1, (0xB8000000 >> 16)
    /* 4DE74 8004DE74 AC800004 */  sw         $zero, 0x4($a0)
    /* 4DE78 8004DE78 ACA30000 */  sw         $v1, 0x0($a1)
    /* 4DE7C 8004DE7C ACA00004 */  sw         $zero, 0x4($a1)
    /* 4DE80 8004DE80 03E00008 */  jr         $ra
    /* 4DE84 8004DE84 ACC2CC60 */   sw        $v0, %lo(D_8009CC60)($a2)
endlabel func_8004DE50
";

    const DRAFT: &str = "extern void *D_8009CC60;

typedef struct { s32 f0; s32 f4; s32 f8; } PtrRec_D_8009CC60;
typedef struct {
    char pad0[0x4];
    s32 m4;
} Rec_func_8004DE50_temp_v0;

s32 func_8004DE50(void) {
    void *temp_v0;

    { temp_v0 = (void *)(D_8009CC60); temp_v0 = (void *)((char *)temp_v0 + (s32)(8)); }
    ((PtrRec_D_8009CC60 *) D_8009CC60)->f4 = 0;
    ((PtrRec_D_8009CC60 *) D_8009CC60)->f0 = 0xE9000000;
    ((PtrRec_D_8009CC60 *) D_8009CC60)->f8 = 0xB8000000;
    (((Rec_func_8004DE50_temp_v0 *) temp_v0)->m4) = 0;
    D_8009CC60 = temp_v0 + 8;
    return D_8009CC60;
}
";

    #[test]
    fn takes_every_command_pointer_before_the_stores() {
        let v = variants(&cs(DRAFT), &cs("func_8004DE50"), &[], &cs(ASM));
        assert_eq!(v.len(), 1);
        let child: String = v[0].1.iter().collect();
        assert!(child.contains("extern CursorCommand *D_8009CC60;"), "{child}");
        let order = [
            "CursorCommand *cursor = D_8009CC60;",
            "CursorCommand *cmd0 = cursor++;",
            "CursorCommand *cmd1 = cursor++;",
            "cmd0->w0 = 0xE9000000;",
            "cmd0->w1 = 0;",
            "cmd1->w0 = 0xB8000000;",
            "cmd1->w1 = 0;",
            "D_8009CC60 = cursor;",
            "return D_8009CC60;",
        ];
        let mut at = 0;
        for line in order {
            let found = child[at..].find(line).unwrap_or_else(|| panic!("{line} missing in order:\n{child}"));
            at += found + line.len();
        }
        assert!(!child.contains("temp_v0 ="), "{child}");
        assert!(child.trim_end().ends_with("return D_8009CC60;\n}") || child.trim_end().ends_with('}'), "{child}");
        assert_eq!(child.matches('{').count(), child.matches('}').count(), "{child}");
    }

    #[test]
    fn declines_a_body_with_a_call_or_a_foreign_constant() {
        let called = DRAFT.replace("    return D_8009CC60;", "    func_80000000();\n    return D_8009CC60;");
        assert!(variants(&cs(&called), &cs("func_8004DE50"), &[], &cs(ASM)).is_empty());
        let foreign = DRAFT.replace("0xB8000000", "0xB7000000");
        assert!(variants(&cs(&foreign), &cs("func_8004DE50"), &[], &cs(ASM)).is_empty());
        assert!(variants(&cs(DRAFT), &cs("func_8004DE50"), &[], &[]).is_empty());
    }
}
