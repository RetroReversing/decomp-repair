//! Rust-only repair: a call the target makes through libgcc's `_call_via_rN` thunk, written as a call through the pointer.
//!
//! agbcc and old_agbcc compile `callback(self)` for a Thumb function as `bl _call_via_rN`, where the thunk is one
//! `bx rN`. A disassembler that names a branch target after its address writes `bl sub_08020D3C`, so the decompiler
//! drafts a direct call to a function of that name and the pointer is only tested or stored, never called. The draft is
//! a few points off: the pointer lands in r0 where the target keeps it in the thunk's register, or the parameter is not
//! kept for the call.
//!
//! The evidence is in the target: the call comes right after the tested value (`cmp rT, #0; beq`) or a store
//! (`str rS, [..]`) that leaves a pointer in a register the call doesn't set. The pointer in the source is the condition
//! of the `if` the call opens, or what the statements just before the call assigned. A call through it that isn't the
//! thunk the target calls links elsewhere, so the judge rejects a wrong guess.
//!
//! A GBA game (old_agbcc, `-mthumb-interwork -O2`): five functions of 8 to 22 instructions, saved at 10, are exact
//! with `if (self->cb != 0) { sub_08020D3C(self); }` written as `((void (*)()) (self->cb))(self);` (one passes its
//! parameter where the draft passed nothing; one calls what the statement before stored).
//!
//! One child writes every such call through its first pointer; then the same with leading parameters passed to a call
//! that had no argument, the second pointer, and each call on its own.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{group, re, re_m, Edit};
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "arm_call_veneer_indirect",
    families: &["arm_call_veneer_indirect"],
    needs: &["source", "name", "asm"],
    order: 21,
    lanes: &["draft", "beam", "local"],
    archs: &["arm", "thumb"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "arm_call_veneer_indirect";
const LIMIT: usize = 12;
const PASSED: usize = 2;
const STORED: usize = 2;
type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

/// The names the target calls with a pointer left in a register just before: after `cmp rT, #0` and its branch, or
/// after a store, with at most argument moves between.
fn veneer_names(asm: &[char]) -> Vec<String> {
    let text = s(asm);
    let lines: Vec<Vec<String>> = text
        .lines()
        .map(|l| {
            let code = l.split('@').next().unwrap_or("").replace(',', " ");
            code.split_whitespace().map(str::to_string).collect::<Vec<_>>()
        })
        .filter(|w| !w.is_empty() && !w[0].ends_with(':') && !w[0].starts_with('.'))
        .collect();
    let mut names: Vec<String> = vec![];
    for (at, words) in lines.iter().enumerate() {
        if words[0] != "bl" || words.len() != 2 || words[1].starts_with("_call_via_") {
            continue;
        }
        let mut written: Vec<&str> = vec![];
        let mut k = at;
        while k > 0 {
            k -= 1;
            let w = &lines[k];
            let op = w[0].as_str();
            if matches!(op, "adds" | "add" | "movs" | "mov") && w.len() >= 3 {
                written.push(w[1].as_str());
                continue;
            }
            let held = if op.starts_with("str") && w.len() >= 3 {
                Some(w[1].as_str())
            } else if matches!(op, "beq" | "bne") && k > 0 && lines[k - 1][0] == "cmp" && lines[k - 1].len() == 3
                && lines[k - 1][2].trim_start_matches('#').trim_start_matches("0x").chars().all(|c| c == '0')
            {
                Some(lines[k - 1][1].as_str())
            } else {
                None
            };
            if held.is_some_and(|r| !written.contains(&r)) && !names.contains(&words[1]) {
                names.push(words[1].clone());
            }
            break;
        }
    }
    names
}

/// The parameters' names, read from the definition's list; stops at one that can't be named (a function type).
fn parameters(t: &[char], opening: usize) -> Vec<String> {
    let head = s(&t[..opening]);
    let Some(close) = head.rfind(')') else { return vec![] };
    let Some(open) = head[..close].rfind('(') else { return vec![] };
    let mut names = vec![];
    for piece in head[open + 1..close].split(',') {
        let word = piece.trim().rsplit(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).next().unwrap_or("");
        if word.is_empty() || word == "void" || piece.contains(')') {
            break;
        }
        names.push(word.to_string());
    }
    names
}

/// The index of the bracket that opens the one closed at `close`.
fn opener(t: &[char], close: usize, from: usize, pair: (char, char)) -> Option<usize> {
    let mut depth = 0i64;
    for i in (from..=close).rev() {
        if t[i] == pair.1 {
            depth += 1;
        } else if t[i] == pair.0 {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

fn back_space(t: &[char], mut at: usize) -> usize {
    while at > 0 && t[at - 1].is_whitespace() {
        at -= 1;
    }
    at
}

/// The condition's pointer when `call` is the first statement of an `if` (braced or not).
fn guard_pointer(t: &[char], top: usize, call: usize) -> Option<String> {
    let mut at = back_space(t, call);
    if at > top && t[at - 1] == '{' {
        at = back_space(t, at - 1);
    }
    if at <= top || t[at - 1] != ')' {
        return None;
    }
    let open = opener(t, at - 1, top, ('(', ')'))?;
    let keyword = back_space(t, open);
    if keyword < top + 2 || s(&t[keyword - 2..keyword]) != "if" {
        return None;
    }
    let condition = s(&t[open + 1..at - 1]);
    if condition.contains("&&") || condition.contains("||") {
        return None;
    }
    let condition = condition.trim();
    let mut value = condition;
    for tail in ["!=", "=="] {
        if let Some((left, right)) = condition.rsplit_once(tail) {
            let right = right.trim();
            if tail == "!=" && matches!(right, "0" | "NULL" | "0U") {
                value = left.trim();
            } else {
                return None;
            }
        }
    }
    (!value.is_empty() && !value.starts_with('!')).then(|| value.to_string())
}

/// What the statements just before `call` (in its block) assigned, nearest first.
fn stored_pointers(t: &[char], top: usize, call: usize) -> Vec<String> {
    let plain = re(r"(?s)^\s*(?P<left>[^=;{}]*?[^=!<>+\-*/%&|^\s])\s*=(?!=)\s*[^;{}]+$");
    let mut out = vec![];
    let mut end = back_space(t, call);
    while out.len() < STORED && end > top && t[end - 1] == ';' {
        let mut start = end - 1;
        let mut depth = 0i64;
        while start > top {
            match t[start - 1] {
                ')' => depth += 1,
                '(' => depth -= 1,
                ';' | '{' | '}' if depth == 0 => break,
                _ => {}
            }
            start -= 1;
        }
        let statement = &t[start..end - 1];
        let Some(found) = plain.search(statement, 0) else { break };
        let left = s(group(statement, &found, 1)).trim().to_string();
        // A declaration with an initialiser names a type and a variable; the variable is its last word.
        let simple = left.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == ' ' || c == '*');
        let left = if simple && !left.starts_with('*') {
            left.rsplit([' ', '*']).next().unwrap_or("").to_string()
        } else {
            left
        };
        if !left.is_empty() && !out.contains(&left) {
            out.push(left);
        }
        end = back_space(t, start);
    }
    out
}

struct Site {
    start: usize,
    end: usize,
    arguments: String,
    pointers: Vec<String>,
    used: bool,
}

fn written(site: &Site, choice: usize, passed: usize, names: &[String]) -> Edit {
    let pointer = &site.pointers[choice.min(site.pointers.len() - 1)];
    let kind = if site.used { "s32" } else { "void" };
    let arguments = if site.arguments.is_empty() && passed > 0 { names[..passed].join(", ") } else { site.arguments.clone() };
    (site.start, site.end, cs(&format!("(({kind} (*)()) ({pointer}))({arguments})")))
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let t = &part.clean;
    let (top, end) = (part.opening, part.end.saturating_sub(1));
    let names = parameters(t, part.opening);
    let own = s(name);
    let mut sites: Vec<Site> = vec![];
    for callee in veneer_names(asm) {
        if callee == own {
            continue;
        }
        let call = re_m(&format!(r"(?<![\w.>])\b{}\s*\(", escape(&cs(&callee)).iter().collect::<String>()));
        for hit in call.find_all(&t[top..end]) {
            let start = top + hit[0].unwrap_or(0);
            let open = top + hit[1].unwrap_or(0) - 1;
            let mut depth = 0i64;
            let Some(close) = (open..end).find(|&i| {
                match t[i] {
                    '(' => depth += 1,
                    ')' => depth -= 1,
                    _ => {}
                }
                depth == 0
            }) else {
                continue;
            };
            let before = back_space(t, start);
            let statement = before > 0 && matches!(t[before - 1], ';' | '{' | '}' | ')' | ':');
            let mut pointers: Vec<String> = guard_pointer(t, top, start).into_iter().collect();
            for p in stored_pointers(t, top, start) {
                if !pointers.contains(&p) {
                    pointers.push(p);
                }
            }
            if pointers.is_empty() {
                continue;
            }
            let arguments = s(&source[open + 1..close]).trim().to_string();
            sites.push(Site { start, end: close + 1, arguments, pointers, used: !statement });
        }
    }
    sites.sort_by_key(|x| x.start);
    let mut out: Vec<(Text, Text)> = vec![];
    if sites.is_empty() {
        return out;
    }
    let mut add = |edits: Vec<Edit>| {
        let next = edit(source, &edits);
        if out.len() < LIMIT && out.iter().all(|(_, other)| other != &next) {
            out.push((cs(FAMILY), next));
        }
    };
    let bare = sites.iter().any(|x| x.arguments.is_empty());
    let passes = if bare { names.len().min(PASSED) } else { 0 };
    for choice in 0..=STORED {
        if choice > 0 && sites.iter().all(|x| x.pointers.len() <= choice) {
            break;
        }
        for passed in 0..=passes {
            add(sites.iter().map(|x| written(x, choice, passed, &names)).collect());
        }
    }
    if sites.len() > 1 {
        for site in &sites {
            for passed in 0..=passes.min(1) {
                add(vec![written(site, 0, passed, &names)]);
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "arm_call_veneer_indirect.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GUARDED: &str = "push {lr}\n\tldr r1, [r0, #0x24]\n\tcmp r1, #0x00\n\tbeq _0800726C\n\tbl sub_08020D3C\n_0800726C:\n\tpop {r0}\n";

    #[test]
    fn calls_the_tested_pointer() {
        let src = "M2C_UNK sub_08020D3C();\n\nvoid f(void *arg0) {\n    if (M2C_FIELD(arg0, s32 *, 0x24) != 0) {\n        sub_08020D3C();\n    }\n}\n";
        let out = variants(&cs(src), &cs("f"), &cs(GUARDED));
        assert_eq!(out.len(), 2);
        assert_eq!(s(&out[0].1), src.replace("        sub_08020D3C();", "        ((void (*)()) (M2C_FIELD(arg0, s32 *, 0x24)))();"));
        assert_eq!(s(&out[1].1), src.replace("        sub_08020D3C();", "        ((void (*)()) (M2C_FIELD(arg0, s32 *, 0x24)))(arg0);"));
    }

    #[test]
    fn calls_what_the_statement_before_stored() {
        let src = "void f(Rec *self) {\n    if (g() != 0) {\n        self->a = &x;\n        self->b = &y;\n        sub_08020D3C(self);\n    }\n}\n";
        let asm = "bl g\n\tcmp r0, #0x00\n\tbeq _1\n\tstr r0, [r4, #0x24]\n\tstr r1, [r4, #0x20]\n\tadds r0, r4, #0x0\n\tbl sub_08020D3C\n_1:\n";
        let out = variants(&cs(src), &cs("f"), &cs(asm));
        assert_eq!(out.len(), 2);
        assert!(s(&out[0].1).contains("((void (*)()) (self->b))(self);"));
        assert!(s(&out[1].1).contains("((void (*)()) (self->a))(self);"));
    }

    #[test]
    fn keeps_a_used_result_and_needs_the_evidence() {
        let src = "s32 f(void *p) {\n    s32 r = 0;\n    if (*(s32 *)p) r = sub_08020D40(p);\n    return r;\n}\n";
        let asm = "ldr r2, [r0]\n\tcmp r2, #0\n\tbeq _1\n\tbl sub_08020D40\n_1:\n";
        // an assignment is not the first statement of the `if`, and nothing is stored before it
        assert!(variants(&cs(src), &cs("f"), &cs(asm)).iter().all(|(_, t)| s(t).contains("(s32 (*)())")));
        let plain = "adds r0, r4, #0x0\n\tbl sub_08020D40\n";
        assert!(variants(&cs(src), &cs("f"), &cs(plain)).is_empty());
        let overwritten = "ldr r0, [r4]\n\tcmp r0, #0\n\tbeq _1\n\tadds r0, r4, #0x0\n\tbl sub_08020D40\n_1:\n";
        assert!(variants(&cs(src), &cs("f"), &cs(overwritten)).is_empty());
    }
}
