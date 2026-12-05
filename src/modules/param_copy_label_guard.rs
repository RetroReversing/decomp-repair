//! Rust-only repair: keep the target's re-copy of a parameter into `$a0` before a call by giving GCC 2.x a label to
//! stop at.
//!
//! The target copies its first parameter into a saved register in the prologue (`addu $s0, $a0, $zero`) and later
//! copies it back (`addu $a0, $s0, $zero`) for a call, although `$a0` still holds it. GCC 2.7.2's last jump pass
//! (jump2, `jump_optimize (insns, 1, 1, 0)`) deletes such a copy as a no-op: `find_equiv_reg` walks back from it, finds
//! the prologue copy and nothing in between that sets either register. The walk stops at a CODE_LABEL, so the copy
//! survives when a label lies between the two, and the only label that is still there at jump2 but leaves no trace in
//! the final code is the one after a conditional store that flow deleted as dead ("jumps to .+1 left by
//! dead-store-elimination", toplev.c): `if (p != 0) v = *p;` with `v` assigned again before it is read. The jump to
//! that label is removed by jump2 itself, after the no-op pass has already let the copy live.
//!
//! An N64 game's 99-instruction list walker (KMC GCC 2.7.2 -O2 -g) differed only in that copy, in a branch delay
//! slot before its first call: every spelling of the call compiled without it, and a dead guarded store of the
//! element count into the later loop counter, before the first test, matched it. The guard is a store that is never
//! read, so the program is unchanged; the store has to load from memory (a constant store is folded by the first
//! jump pass and its label goes with it).
use super::integer_repair_support::view;
use super::pattern_repairs::{re, re_m};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "param_copy_label_guard",
    families: &["param_copy_label_guard"],
    needs: &["source", "name", "asm"],
    order: 93,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "param_copy_label_guard";
/// Statement starts tried before the call, nearest first.
const POINTS: usize = 4;
/// Dead locals tried at each point.
const LOCALS: usize = 3;
const KEYWORDS: [&str; 12] = ["if", "while", "for", "switch", "return", "sizeof", "else", "do", "case", "goto", "break", "continue"];
const SCALARS: [&str; 16] = [
    "s8", "u8", "s16", "u16", "s32", "u32", "int", "short", "char", "long", "unsigned", "signed", "uint", "size_t", "M2C_UNK", "M2C_UNK32",
];

type Text = Vec<char>;

fn text(t: &[char]) -> String {
    t.iter().collect()
}

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// The saved register the prologue copies `$a0` into, when the target later copies it back into `$a0`.
fn recopied(asm: &str) -> bool {
    let first = re(r"(?:addu|or|daddu)\s+\$(s[0-8]|fp),\s*\$a0,\s*\$zero|move\s+\$(s[0-8]|fp),\s*\$a0\b");
    let t = cs(asm);
    let Some(m) = first.search(&t, 0) else { return false };
    let reg: String = match (m[2], m[3], m[4], m[5]) {
        (Some(s), Some(e), _, _) | (_, _, Some(s), Some(e)) => t[s..e].iter().collect(),
        _ => return false,
    };
    let back = re(&format!(r"(?:addu|or|daddu)\s+\$a0,\s*\${reg},\s*\$zero|move\s+\$a0,\s*\${reg}\b"));
    back.search(&t, m[1].unwrap()).is_some()
}

/// The first parameter's name, from the clean text before the body's `{`.
fn first_param(clean: &[char], opening: usize) -> Option<Text> {
    let close = clean[..opening].iter().rposition(|&c| c == ')')?;
    let mut depth = 0i32;
    let mut open = None;
    for i in (0..=close).rev() {
        match clean[i] {
            ')' => depth += 1,
            '(' => {
                depth -= 1;
                if depth == 0 {
                    open = Some(i);
                    break;
                }
            }
            _ => {}
        }
    }
    let params = &clean[open? + 1..close];
    let first: &[char] = params.split(|&c| c == ',').next()?;
    let trimmed: Text = first.iter().rev().skip_while(|c| c.is_whitespace()).cloned().collect::<Vec<_>>().into_iter().rev().collect();
    let name: Text = trimmed.iter().rev().take_while(|&&c| is_ident(c)).cloned().collect::<Vec<_>>().into_iter().rev().collect();
    if name.is_empty() || name.len() == trimmed.len() || text(&name) == "void" || name[0].is_ascii_digit() {
        return None;
    }
    Some(name)
}

/// Locals declared `TYPE name;` at any depth whose type is an integer or a pointer, as (type, name).
fn scalar_locals(body: &[char]) -> Vec<(Text, Text)> {
    let decl = re_m(r"^[ \t]*((?:unsigned\s+|signed\s+|const\s+)?[A-Za-z_]\w*(?:[ \t]+int)?[ \t]*\**)[ \t]*([A-Za-z_]\w*)[ \t]*;");
    let mut out: Vec<(Text, Text)> = vec![];
    for m in decl.find_all(body) {
        let ty: Text = body[m[2].unwrap()..m[3].unwrap()].to_vec();
        let name: Text = body[m[4].unwrap()..m[5].unwrap()].to_vec();
        let tys = text(&ty);
        let base: String = tys.split_whitespace().filter(|w| *w != "unsigned" && *w != "signed" && *w != "const").next().unwrap_or("").trim_end_matches('*').to_string();
        let pointer = tys.contains('*');
        if KEYWORDS.contains(&base.as_str()) || base == "return" || base == "goto" {
            continue;
        }
        if !(pointer || SCALARS.contains(&base.as_str()) || tys.starts_with("unsigned") || tys.starts_with("signed")) {
            continue;
        }
        if out.iter().all(|(_, n)| *n != name) {
            out.push((ty.iter().rev().skip_while(|c| c.is_whitespace()).cloned().collect::<Vec<_>>().into_iter().rev().collect(), name));
        }
    }
    out
}

/// Whether `name` occurs at `at` as a whole word.
fn word_at(t: &[char], at: usize, name: &[char]) -> bool {
    at + name.len() <= t.len()
        && &t[at..at + name.len()] == name
        && (at == 0 || !is_ident(t[at - 1]))
        && (at + name.len() == t.len() || !is_ident(t[at + name.len()]))
        && (at == 0 || !(t[at - 1] == '.' || (at >= 2 && t[at - 2] == '-' && t[at - 1] == '>')))
}

/// `name` is dead at `from`: its next occurrence is a plain assignment `name = ...`.
fn dead_at(t: &[char], from: usize, end: usize, name: &[char]) -> bool {
    let mut at = from;
    while at < end {
        if word_at(t, at, name) {
            let mut k = at + name.len();
            while k < end && t[k].is_whitespace() {
                k += 1;
            }
            return k + 1 < end && t[k] == '=' && t[k + 1] != '=';
        }
        at += 1;
    }
    false
}

/// The braces enclosing `at`, innermost last.
fn enclosing(t: &[char], opening: usize, at: usize) -> Vec<usize> {
    let mut stack = vec![];
    for i in opening..at {
        match t[i] {
            '{' => stack.push(i),
            '}' => {
                stack.pop();
            }
            _ => {}
        }
    }
    stack
}

/// Whether the `{` at `brace` opens a loop or switch body (a guard there would run more than once).
fn loop_brace(t: &[char], brace: usize) -> bool {
    let before: String = t[..brace].iter().collect();
    let before = before.trim_end();
    if before.ends_with("do") {
        return true;
    }
    if !before.ends_with(')') {
        return false;
    }
    let b: Vec<char> = before.chars().collect();
    let mut depth = 0i32;
    for i in (0..b.len()).rev() {
        match b[i] {
            ')' => depth += 1,
            '(' => {
                depth -= 1;
                if depth == 0 {
                    let head: String = b[..i].iter().collect();
                    let head = head.trim_end();
                    return head.ends_with("for") || head.ends_with("while") || head.ends_with("switch");
                }
            }
            _ => {}
        }
    }
    false
}

/// The first call that passes `param` as its first argument, at its start.
fn first_call(t: &[char], opening: usize, end: usize, param: &[char]) -> Option<usize> {
    let call = re(r"([A-Za-z_]\w*)[ \t]*\([ \t]*(?:\([^()]*\)[ \t]*)?");
    let mut at = opening;
    while let Some(m) = call.search(&t[..end], at) {
        let (s, e) = (m[0].unwrap(), m[1].unwrap());
        let callee = text(&t[m[2].unwrap()..m[3].unwrap()]);
        if !KEYWORDS.contains(&callee.as_str()) && word_at(t, e, param) {
            let mut k = e + param.len();
            while k < end && t[k].is_whitespace() {
                k += 1;
            }
            if k < end && (t[k] == ',' || t[k] == ')') {
                return Some(s);
            }
        }
        at = s + 1;
    }
    None
}

fn declaration() -> crate::pyre::Regex {
    re(r"(?:(?:unsigned|signed|const|static|volatile|struct|union|enum)\s+)*[A-Za-z_]\w*[\s*]+\**[A-Za-z_]\w*\s*(?:\[[^\]]*\]\s*)?(?:;|,|=[^=])")
}

/// Statement starts before `call` (just after a `;`, `{` or `}` and a newline), outside loops, nearest first.
fn points(t: &[char], opening: usize, call: usize) -> Vec<(usize, Text)> {
    let mut out = vec![];
    let mut i = call;
    while i > opening + 1 && out.len() < POINTS {
        i -= 1;
        if t[i] != '\n' {
            continue;
        }
        let start = i + 1;
        let indent: Text = t[start..call].iter().take_while(|&&c| c == ' ' || c == '\t').cloned().collect();
        let first = start + indent.len();
        if first > call || !(is_ident(t[first])) {
            continue;
        }
        let prev = t[opening..i].iter().rposition(|c| !c.is_whitespace()).map(|p| t[opening + p]);
        if !matches!(prev, Some(';') | Some('{') | Some('}')) {
            continue;
        }
        let word: String = t[first..].iter().take_while(|&&c| is_ident(c)).collect();
        if word == "else" || word == "case" || word == "default" {
            continue;
        }
        // A label line (`name:`) is a statement start too, but the guard goes after it, not before.
        let rest: String = t[first..].iter().take_while(|&&c| c != '\n').collect();
        if rest.trim_end().ends_with(':') && !rest.contains("?") {
            continue;
        }
        // C89: no statement before a declaration, so never insert ahead of one.
        let line: Vec<char> = t[first..].iter().take_while(|&&c| c != '\n').cloned().collect();
        if declaration().match_at(&line, 0).is_some() {
            continue;
        }
        if enclosing(t, opening, first).iter().any(|&b| b > opening && loop_brace(t, b)) {
            continue;
        }
        out.push((first, indent));
    }
    out
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    if asm.is_empty() || !recopied(&text(asm)) {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let t = &part.clean;
    let Some(param) = first_param(t, part.opening) else { return vec![] };
    let Some(call) = first_call(t, part.opening, part.end, &param) else { return vec![] };
    let locals: Vec<(Text, Text)> = scalar_locals(&t[part.opening..part.end]).into_iter().filter(|(_, n)| *n != param).collect();
    let mut out: Vec<(Text, Text)> = vec![];
    let mut seen: Vec<Text> = vec![source.to_vec()];
    for (at, indent) in points(t, part.opening, call) {
        let mut tried = 0;
        for (ty, local) in &locals {
            if tried >= LOCALS {
                break;
            }
            if !dead_at(t, at, part.end, local) {
                continue;
            }
            tried += 1;
            let mut guard = cs("if (");
            guard.extend_from_slice(&param);
            guard.extend(cs(" != 0) "));
            guard.extend_from_slice(local);
            guard.extend(cs(" = *("));
            guard.extend_from_slice(ty);
            guard.extend(cs(" *)"));
            guard.extend_from_slice(&param);
            guard.extend(cs(";\n"));
            guard.extend_from_slice(&indent);
            let mut cand = source[..at].to_vec();
            cand.extend(guard);
            cand.extend_from_slice(&source[at..]);
            if !seen.contains(&cand) {
                seen.push(cand.clone());
                out.push((cs(FAMILY), cand));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "param_copy_label_guard.variants" => {
            let asm = if a.len() > 2 { text_of(a[2]) } else { vec![] };
            let v = variants(&text_of(a[0]), &text_of(a[1]), &asm);
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

fn text_of(s: &str) -> Text {
    super::fmt::text(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "s32 g(void *, char *);\n\
s32 walk(Obj *p) {\n\
    char *a;\n\
    u32 i;\n\
    u32 k;\n\
    if (p->flags & 2) {\n\
        i = p->cur;\n\
        a = p->items;\n\
        if (i != -1U) {\n\
            g(p, a + (i << 6));\n\
        }\n\
        for (k = 0; k < p->n; k++) {\n\
            g(p, a);\n\
        }\n\
    }\n\
    return 1;\n\
}\n";

    const ASM: &str = "addiu $sp, $sp, -0x28\nsw $s0, 0x10($sp)\naddu $s0, $a0, $zero\nlw $v0, 0x0($s0)\n\
beq $a1, $s2, .L1\naddu $a0, $s0, $zero\njal g\nnop\n";

    #[test]
    fn guards_a_dead_local_before_the_first_call() {
        let out = variants(&cs(SRC), &cs("walk"), &cs(ASM));
        assert!(!out.is_empty());
        let texts: Vec<String> = out.iter().map(|(_, t)| text(t)).collect();
        // `k` is assigned by the later loop before it is read: dead before the first call, so the guard may store it.
        assert!(texts.iter().any(|t| t.contains("if (p != 0) k = *(u32 *)p;\nif (i != -1U) {")));
        // `i` and `a` are read after the guard: never stored.
        assert!(texts.iter().all(|t| !t.contains("if (p != 0) i = *(u32 *)p;\nif (i != -1U)")));
        assert!(texts.iter().all(|t| !t.contains("if (p != 0) a = *(char * *)p;\nif (i != -1U)")));
        assert!(out.iter().all(|(f, _)| text(f) == FAMILY));
    }

    #[test]
    fn needs_the_targets_recopy() {
        let asm = "addu $s0, $a0, $zero\njal g\naddu $a1, $s1, $zero\n";
        assert!(variants(&cs(SRC), &cs("walk"), &cs(asm)).is_empty());
        assert!(variants(&cs(SRC), &cs("walk"), &[]).is_empty());
    }

    #[test]
    fn never_before_a_declaration() {
        let src = "s32 g(void *);\ns32 f(Obj *p) {\n    s32 pad[4];\n    u32 k;\n    g(p);\n    for (k = 0; k < 3; k++) {}\n    return 1;\n}\n";
        let out = variants(&cs(src), &cs("f"), &cs(ASM));
        assert!(!out.is_empty());
        assert!(out.iter().all(|(_, t)| text(t).contains("    u32 k;\n    if (p != 0)")));
    }

    #[test]
    fn no_guard_inside_a_loop() {
        let src = "s32 g(void *);\ns32 f(Obj *p) {\n    u32 k;\n    while (p->n) {\n        k = 0;\n        g(p);\n    }\n    return 1;\n}\n";
        let out = variants(&cs(src), &cs("f"), &cs(ASM));
        assert!(out.iter().all(|(_, t)| !text(t).contains("        if (p != 0)")));
    }
}
