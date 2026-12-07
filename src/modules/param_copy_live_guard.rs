//! Rust-only repair: the target copies a parameter into a scratch register (`addu $v1, $a1, $zero`, often in the
//! delay slot of the first early-exit branch) and reads the copy later; write the early exits as returns inside a
//! `do { } while (0)`, read the parameter through a local copied at entry, and keep the parameter itself live through
//! register allocation with a dead guarded store.
//!
//! Why each part (SN64 GCC 2.7.2 -O1, a 50-instruction sound-slot setter, `if (slot != -1 && enabled[slot]) { ... }`):
//! - The copy only survives when the local and the parameter are both live at once. global.c gives a copy the
//!   parameter's hard-register preference when the parameter dies in it (the REG_DEAD merge in `global_conflicts`'
//!   copy loop), so `x = arg1;` alone compiles to nothing. A guard that reads the parameter after the copy, around a
//!   store that flow deletes as dead (`if (arg1 > 0) f = 1;` with `f` assigned again before it is read), keeps the
//!   parameter live at allocation time without leaving code: jump2 removes the branch to `.+1` it leaves
//!   ("jumps to .+1 left by dead-store-elimination", toplev.c). The local then takes the lowest free register.
//! - The early exits as `return`s inside `do { } while (0)`: the loop's NOTE_INSN_LOOP_END ends cse's extended basic
//!   block (`cse_end_of_basic_block`), so the body re-extends a narrow parameter from its own register (the target's
//!   `sll $s0, $s0, 16; sra $s0, $s0, 16` after the tests) instead of reusing the extension the first test made, while
//!   both tests still branch straight to the epilogue.
//! Each part alone scored the same or worse (660 -> 205 with the loop, 205 with the copy, 205 with the guard); the
//! three together were exact, so they are offered as one child.
use super::integer_repair_support::view;
use super::pattern_repairs::re;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "param_copy_live_guard",
    families: &["param_copy_live_guard"],
    needs: &["source", "name", "asm"],
    order: 93,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "param_copy_live_guard";
/// Dead locals tried for the guard's store.
const LOCALS: usize = 3;
const KEYWORDS: [&str; 13] = ["if", "while", "for", "switch", "return", "sizeof", "else", "do", "case", "goto", "break", "continue", "default"];

type Text = Vec<char>;

fn text(t: &[char]) -> String {
    t.iter().collect()
}

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn trim(t: &str) -> String {
    t.trim().to_string()
}

/// Argument registers (`$aK`) the target copies into a caller-saved register other than `$aK` itself.
fn copied_args(asm: &str) -> Vec<usize> {
    let t = cs(asm);
    let pat = re(r"(?:(?:addu|or|daddu)\s+\$(v[01]|a[0-3]|t[0-9]),\s*\$a([0-3]),\s*\$zero|move\s+\$(v[01]|a[0-3]|t[0-9]),\s*\$a([0-3])\b)");
    let mut out = vec![];
    for m in pat.find_all(&t) {
        let (dest, arg) = match (m[2], m[3], m[4], m[5], m[6], m[7], m[8], m[9]) {
            (Some(a), Some(b), Some(c), Some(d), _, _, _, _) | (_, _, _, _, Some(a), Some(b), Some(c), Some(d)) => {
                (text(&t[a..b]), text(&t[c..d]))
            }
            _ => continue,
        };
        let k: usize = arg.parse().unwrap_or(9);
        if dest != format!("a{k}") && k < 4 && !out.contains(&k) {
            out.push(k);
        }
    }
    out
}

/// The parameters as (type, name), from the clean text before the body's `{`.
fn params(clean: &[char], opening: usize) -> Vec<(String, String)> {
    let Some(close) = clean[..opening].iter().rposition(|&c| c == ')') else { return vec![] };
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
    let Some(open) = open else { return vec![] };
    let list = text(&clean[open + 1..close]);
    let mut out = vec![];
    for piece in list.split(',') {
        let p = piece.trim();
        let name: String = p.chars().rev().take_while(|&c| is_ident(c)).collect::<Vec<_>>().into_iter().rev().collect();
        if name.is_empty() || name.len() == p.len() || name == "void" || p.contains('(') || p.contains('[') {
            return vec![];
        }
        let ty = p[..p.len() - name.len()].trim().to_string();
        out.push((ty, name));
    }
    out
}

/// Index of the bracket matching the opening one at `at` (`(` or `{`).
fn matching(t: &[char], at: usize, end: usize) -> Option<usize> {
    let (o, c) = (t[at], if t[at] == '(' { ')' } else { '}' });
    let mut depth = 0i32;
    for i in at..end {
        if t[i] == o {
            depth += 1;
        } else if t[i] == c {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

fn skip_ws(t: &[char], mut i: usize, end: usize) -> usize {
    while i < end && t[i].is_whitespace() {
        i += 1;
    }
    i
}

fn word_at(t: &[char], at: usize, w: &str) -> bool {
    let w: Vec<char> = w.chars().collect();
    at + w.len() <= t.len()
        && t[at..at + w.len()] == w[..]
        && (at == 0 || !is_ident(t[at - 1]))
        && (at + w.len() == t.len() || !is_ident(t[at + w.len()]))
}

/// The top-level `&&` operands of a condition.
fn conjuncts(c: &str) -> Vec<String> {
    let ch: Vec<char> = c.chars().collect();
    let mut out = vec![];
    let (mut depth, mut start) = (0i32, 0usize);
    let mut i = 0;
    while i < ch.len() {
        match ch[i] {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '&' if depth == 0 && i + 1 < ch.len() && ch[i + 1] == '&' => {
                out.push(trim(&text(&ch[start..i])));
                start = i + 2;
                i += 1;
            }
            '|' | '?' if depth == 0 => return vec![],
            _ => {}
        }
        i += 1;
    }
    out.push(trim(&text(&ch[start..])));
    out.into_iter().map(|p| strip_parens(&p)).collect()
}

/// `(x)` -> `x` when the parentheses enclose the whole text.
fn strip_parens(p: &str) -> String {
    let ch: Vec<char> = p.chars().collect();
    if ch.first() == Some(&'(') && matching(&ch, 0, ch.len()) == Some(ch.len() - 1) {
        return strip_parens(&trim(&text(&ch[1..ch.len() - 1])));
    }
    p.to_string()
}

/// The condition that exits early when `c` is false: a top-level `!=`/`==` flipped, else `!(c)`.
fn negate(c: &str) -> String {
    let ch: Vec<char> = c.chars().collect();
    let mut depth = 0i32;
    let mut found = None;
    for i in 0..ch.len().saturating_sub(1) {
        match ch[i] {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '!' | '=' if depth == 0 && ch[i + 1] == '=' => {
                let before = if i > 0 { ch[i - 1] } else { ' ' };
                if !matches!(before, '<' | '>' | '=' | '!') && (i + 2 >= ch.len() || ch[i + 2] != '=') {
                    if found.is_some() {
                        return format!("!({c})");
                    }
                    found = Some(i);
                }
            }
            '&' | '|' | '?' | '<' | '>' if depth == 0 => return format!("!({c})"),
            _ => {}
        }
    }
    match found {
        Some(i) => {
            let op = if ch[i] == '!' { "==" } else { "!=" };
            format!("{} {} {}", trim(&text(&ch[..i])), op, trim(&text(&ch[i + 2..])))
        }
        None => format!("!({c})"),
    }
}

/// Declaration lines at the top of the body: (end of the last one, the locals they declare as (type, name)).
fn declarations(t: &[char], from: usize, end: usize) -> (usize, Vec<(String, String)>) {
    let decl = re(r"[ \t]*((?:(?:unsigned|signed|const|volatile|struct|union)\s+)*[A-Za-z_]\w*[\s*]+\**)([A-Za-z_]\w*)\s*(?:\[[^\]]*\]\s*)?(=[^;]*)?;[^\n]*\n");
    let mut at = from;
    // Skip the newline right after the `{`.
    while at < end && t[at] != '\n' && t[at].is_whitespace() {
        at += 1;
    }
    if at < end && t[at] == '\n' {
        at += 1;
    }
    let mut locals = vec![];
    loop {
        let blank = skip_ws(t, at, end);
        if blank > at && t[at..blank].iter().all(|c| c.is_whitespace()) && blank < end && t[blank] == '}' {
            break;
        }
        let Some(m) = decl.match_at(&t[..end], at) else {
            // Blank lines between declarations.
            let line_end = t[at..end].iter().position(|&c| c == '\n').map(|p| at + p + 1);
            match line_end {
                Some(e) if t[at..e].iter().all(|c| c.is_whitespace()) => {
                    at = e;
                    continue;
                }
                _ => break,
            }
        };
        let ty = trim(&text(&t[m[2].unwrap()..m[3].unwrap()]));
        let first = ty.split_whitespace().next().unwrap_or("").to_string();
        if KEYWORDS.contains(&first.as_str()) {
            break;
        }
        let name = text(&t[m[4].unwrap()..m[5].unwrap()]);
        let array = text(&t[m[0].unwrap()..m[1].unwrap()]).contains('[');
        if !array {
            locals.push((ty, name));
        }
        at = m[1].unwrap();
    }
    (at, locals)
}

/// The early-exit tests and the guarded body: `if (A && B) { body }` (or nested `if`s) as the body's only statement.
/// Returns (tests, body start, body end) with the body between its braces.
fn guarded(t: &[char], from: usize, end: usize) -> Option<(Vec<String>, usize, usize)> {
    let close = t[..end].iter().rposition(|&c| c == '}')?;
    let mut tests = vec![];
    let (mut lo, mut hi) = (from, close);
    loop {
        let i = skip_ws(t, lo, hi);
        if !word_at(t, i, "if") {
            break;
        }
        let p = skip_ws(t, i + 2, hi);
        if p >= hi || t[p] != '(' {
            return None;
        }
        let pe = matching(t, p, hi)?;
        let b = skip_ws(t, pe + 1, hi);
        if b >= hi || t[b] != '{' {
            return None;
        }
        let be = matching(t, b, hi)?;
        let after = skip_ws(t, be + 1, hi);
        if after != hi {
            // Something follows the `if` (an `else` or more statements): its tests aren't early exits.
            break;
        }
        let parts = conjuncts(&text(&t[p + 1..pe]));
        if parts.is_empty() || parts.iter().any(|x| x.is_empty()) {
            return None;
        }
        tests.extend(parts);
        lo = b + 1;
        hi = be;
    }
    if tests.len() < 2 {
        return None;
    }
    Some((tests, lo, hi))
}

/// `name` is dead at the start of `t`: its first occurrence is a plain assignment `name = ...`.
fn dead(t: &[char], name: &str) -> bool {
    for i in 0..t.len() {
        if word_at(t, i, name) && !(i > 0 && t[i - 1] == '.') && !(i > 1 && t[i - 2] == '-' && t[i - 1] == '>') {
            let k = skip_ws(t, i + name.len(), t.len());
            return k + 1 < t.len() && t[k] == '=' && t[k + 1] != '=';
        }
    }
    false
}

/// `body` with every whole-word use of `from` (not a member name) replaced by `to`.
fn rename(body: &[char], clean: &[char], from: &str, to: &str) -> Text {
    let mut out = vec![];
    let mut i = 0;
    while i < body.len() {
        if word_at(clean, i, from) && !(i > 0 && clean[i - 1] == '.') && !(i > 1 && clean[i - 2] == '-' && clean[i - 1] == '>') {
            out.extend(to.chars());
            i += from.chars().count();
        } else {
            out.push(body[i]);
            i += 1;
        }
    }
    out
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    if asm.is_empty() {
        return vec![];
    }
    let args = copied_args(&text(asm));
    if args.is_empty() {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let t = &part.clean;
    let s = &part.source;
    let ps = params(t, part.opening);
    let (decl_end, locals) = declarations(t, part.opening + 1, part.end);
    let Some((tests, lo, hi)) = guarded(t, decl_end, part.end) else { return vec![] };
    let close = t[..part.end].iter().rposition(|&c| c == '}').unwrap_or(part.end);
    let body_clean = &t[lo..hi];
    let mut out: Vec<(Text, Text)> = vec![];
    let mut seen: Vec<Text> = vec![source.to_vec()];
    for k in args {
        let Some((ty, param)) = ps.get(k) else { continue };
        if ty.contains('*') || ty.contains("f32") || ty.contains("float") || ty.contains("f64") || ty.contains("double") {
            continue;
        }
        if !body_clean.iter().enumerate().any(|(i, _)| word_at(body_clean, i, param)) {
            continue;
        }
        let copy = format!("{param}_copy");
        if t[part.opening..part.end].iter().enumerate().any(|(i, _)| word_at(&t[part.opening..part.end], i, &copy)) {
            continue;
        }
        let renamed = rename(&s[lo..hi], body_clean, param, &copy);
        let mut exits = String::from("    do {\n");
        for x in &tests {
            exits.push_str(&format!("        if ({}) return;\n", negate(x)));
        }
        exits.push_str("    } while (0);\n");
        let mut tried = 0;
        for (lty, local) in &locals {
            if tried >= LOCALS {
                break;
            }
            if local == param || lty.contains('*') || lty.starts_with("struct") || lty.starts_with("union") || !dead(body_clean, local) {
                continue;
            }
            tried += 1;
            for cmp in ["> 0", "!= 0"] {
                let mut cand: Text = s[..decl_end].to_vec();
                cand.extend(cs(&format!("    {ty} {copy};\n\n    {copy} = {param};\n")));
                cand.extend(cs(&exits));
                cand.extend(cs(&format!("    if ({param} {cmp}) {local} = 1;\n")));
                let inner = text(&renamed);
                cand.extend(cs(inner.trim_start_matches(['\n', '\r'])));
                let tail = text(&cand);
                cand = cs(tail.trim_end());
                cand.push('\n');
                cand.extend_from_slice(&s[close..]);
                if !seen.contains(&cand) {
                    seen.push(cand.clone());
                    out.push((cs(FAMILY), cand));
                }
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "param_copy_live_guard.variants" => {
            let asm = if a.len() > 2 { super::fmt::text(a[2]) } else { vec![] };
            let v = variants(&super::fmt::text(a[0]), &super::fmt::text(a[1]), &asm);
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = r#"s32 setOwnedSlotOffset(s32, f32);
extern f64 D_80025E18;
extern u8 slotFadeEnabled[];
extern s16 D_800AD3C0[];

s32 func_80030AC0(s16 arg0, s32 arg1) {
    f32 temp_fs0;
    s32 temp2;
    if (arg0 != -1 && slotFadeEnabled[arg0] != 0) {
        temp2 = arg1 - (D_800AD3C0[arg0] << 7);
        temp_fs0 = (f32) (((f64) ((f32) ((s16) temp2))) / D_80025E18);
        setOwnedSlotOffset(arg0 * 4, temp_fs0);
    }
}
"#;

    const ASM: &str = "addiu $sp, $sp, -0x20\naddu $s0, $a0, $zero\nsll $a0, $a0, 16\nsra $a0, $a0, 16\n\
addiu $v0, $zero, -0x1\nbeq $a0, $v0, .L1\naddu $v1, $a1, $zero\nlbu $v0, 0($at)\nbeqz $v0, .L1\n\
sll $s0, $s0, 16\nsubu $v0, $v1, $v0\n";

    #[test]
    fn writes_the_three_parts_together() {
        let out = variants(&cs(SRC), &cs("func_80030AC0"), &cs(ASM));
        let texts: Vec<String> = out.iter().map(|(_, t)| text(t)).collect();
        let want = r#"    s32 temp2;
    s32 arg1_copy;

    arg1_copy = arg1;
    do {
        if (arg0 == -1) return;
        if (slotFadeEnabled[arg0] == 0) return;
    } while (0);
    if (arg1 > 0) temp_fs0 = 1;
        temp2 = arg1_copy - (D_800AD3C0[arg0] << 7);
"#;
        assert!(texts.iter().any(|t| t.contains(want)), "{texts:#?}");
        // `temp2` is read nowhere before it is assigned too, so it may carry the guard; the parameter never does.
        assert!(texts.iter().all(|t| !t.contains("arg1 = 1;")));
        assert!(texts.iter().all(|t| t.ends_with("temp_fs0);\n}\n")));
        assert!(out.iter().all(|(f, _)| text(f) == FAMILY));
    }

    #[test]
    fn nested_ifs_are_early_exits_too() {
        let src = SRC.replace("if (arg0 != -1 && slotFadeEnabled[arg0] != 0) {", "if (arg0 != -1) { if (slotFadeEnabled[arg0]) {")
            .replace("    }\n}\n", "    }}\n}\n");
        let out = variants(&cs(&src), &cs("func_80030AC0"), &cs(ASM));
        assert!(out.iter().any(|(_, t)| text(t).contains("        if (arg0 == -1) return;\n        if (!(slotFadeEnabled[arg0])) return;\n")));
    }

    #[test]
    fn needs_the_targets_argument_copy() {
        let asm = "addu $s0, $a0, $zero\nbeq $a0, $v0, .L1\nnop\n";
        assert!(variants(&cs(SRC), &cs("func_80030AC0"), &cs(asm)).is_empty());
        assert!(variants(&cs(SRC), &cs("func_80030AC0"), &[]).is_empty());
    }

    #[test]
    fn declines_an_if_with_an_else() {
        let src = SRC.replace("    }\n}\n", "    } else {\n        temp2 = 0;\n    }\n}\n");
        assert!(variants(&cs(&src), &cs("func_80030AC0"), &cs(ASM)).is_empty());
    }

    #[test]
    fn negates_comparisons() {
        assert_eq!(negate("a != -1"), "a == -1");
        assert_eq!(negate("p[i] == 0"), "p[i] != 0");
        assert_eq!(negate("a < 3"), "!(a < 3)");
        assert_eq!(negate("x"), "!(x)");
    }
}
