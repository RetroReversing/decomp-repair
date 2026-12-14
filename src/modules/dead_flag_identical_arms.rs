//! Rust-only repair: a flag the callee never reads, kept alive by a guard whose two arms are the same store.
//!
//! A 51-instruction N64 function (SN GCC 2.8.1, `-G0 -mips3 -O2`) tests three globals into a flag (`$v1`), stores 1
//! to a byte global when it is set, and otherwise computes a second flag from two more globals into `$a0` before
//! storing 0; then it calls a function that overwrites `$a0` first thing. On the set path nothing writes `$a0`: the
//! call's argument register holds whatever the earlier call left there. The saved best (420) kept one `flag` for both
//! tests and passed it to the call (`f(flag)`), so the flag sat in `$a0` from the first test on.
//!
//! What the target needs, by the compiler's own passes (GCC 2.8.1 flow.c, global.c, jump.c):
//! - the callee takes nothing (`void f(void)`): with an argument, the set path must define it, and a value live from
//!   the function's entry conflicts with every incoming argument register, so it can never be `$a0`;
//! - the second flag is still computed, so something reads it until register allocation is over: a guard whose arms
//!   are the same store, `if (flag != 0) { G = 0; } else { G = 0; }` (a debug print compiled out of one arm leaves
//!   exactly that). jump2 cross-jumps the equal arms after reload and deletes the branch, so the flag's `$a0`
//!   writes stay with no reader;
//! - the first test gets its own local, so it is allocated apart from the second flag (`$v1`, not `$a0`).
//!
//! Each edit alone is worse (230, 463, 475 from the 420), so the family offers them as one child, plus the child
//! without the separate first local. It fires on a `CALLEE(VAR);` statement whose argument is a local that is tested
//! by `if (VAR != 0) { ... } else { ... }` before it, reassigned in that `else`, and not read after the call, when the
//! source itself declares `CALLEE` (the declaration becomes `(void)`).
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "dead_flag_identical_arms",
    families: &["dead_flag_identical_arms"],
    needs: &["source", "name"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "dead_flag_identical_arms";
const FIRST: &str = "__repair_first";

type Text = Vec<char>;

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Byte offsets of every whole-word occurrence of `word` in `s[from..to]`.
fn word_hits(s: &str, word: &str, from: usize, to: usize) -> Vec<usize> {
    let mut out = vec![];
    if word.is_empty() {
        return out;
    }
    let mut at = from;
    while let Some(i) = s[at..to].find(word).map(|i| i + at) {
        at = i + word.len();
        let before = s[..i].chars().next_back();
        let after = s[i + word.len()..].chars().next();
        if before.map_or(true, |c| !is_ident_char(c)) && after.map_or(true, |c| !is_ident_char(c)) {
            out.push(i);
        }
    }
    out
}

/// The byte offset just past the brace matching the `{` at `open`.
fn block_end(s: &str, open: usize) -> Option<usize> {
    let mut depth = 0i32;
    for (i, c) in s[open..].char_indices() {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(open + i + 1);
                }
            }
            _ => {}
        }
    }
    None
}

fn skip_ws(s: &str, at: usize) -> usize {
    at + s[at..].len() - s[at..].trim_start().len()
}

/// The function `name`'s definition: the byte offsets of its body's `{` and of the `}` closing it.
fn function_body(s: &str, name: &str) -> Option<(usize, usize)> {
    for i in word_hits(s, name, 0, s.len()) {
        let mut j = skip_ws(s, i + name.len());
        if !s[j..].starts_with('(') {
            continue;
        }
        let close = j + s[j..].find(')')?;
        j = skip_ws(s, close + 1);
        if s[j..].starts_with('{') {
            let end = block_end(s, j)?;
            return Some((j, end - 1));
        }
    }
    None
}

/// The guard `if (VAR != 0) {...} else {...}` (or `if (VAR)`) in `s[from..to]`: offsets of the `if`, the else
/// block's `{` and the byte after its `}`.
fn flag_guard(s: &str, var: &str, from: usize, to: usize) -> Option<(usize, usize, usize)> {
    for i in word_hits(s, "if", from, to) {
        let open = skip_ws(s, i + 2);
        if !s[open..].starts_with('(') {
            continue;
        }
        let close = open + s[open..].find(')')?;
        let cond: String = s[open + 1..close].chars().filter(|c| !c.is_whitespace()).collect();
        if cond != var && cond != format!("{var}!=0") {
            continue;
        }
        let then_open = skip_ws(s, close + 1);
        if !s[then_open..].starts_with('{') {
            continue;
        }
        let then_end = block_end(s, then_open)?;
        if !word_hits(s, var, then_open, then_end).is_empty() {
            continue;
        }
        let e = skip_ws(s, then_end);
        if !s[e..].starts_with("else") || s[e + 4..].starts_with(is_ident_char) {
            continue;
        }
        let else_open = skip_ws(s, e + 4);
        if !s[else_open..].starts_with('{') {
            continue;
        }
        let else_end = block_end(s, else_open)?;
        if else_end > to {
            continue;
        }
        return Some((i, else_open, else_end));
    }
    None
}

/// The last statement of the block `s[open..end]` (`{` .. `}`): its start and the byte after its `;`, when it is a
/// plain assignment at the block's own depth.
fn last_store(s: &str, open: usize, end: usize) -> Option<(usize, usize)> {
    let inner = &s[open + 1..end - 1];
    let semi = inner.trim_end().strip_suffix(';').map(|t| t.len())?;
    let stop = open + 1 + semi + 1;
    let start_rel = inner[..semi].rfind([';', '{', '}']).map(|i| i + 1).unwrap_or(0);
    let start = skip_ws(s, open + 1 + start_rel);
    let stmt = &s[start..stop];
    let simple = stmt.contains('=')
        && !stmt.contains("==")
        && !stmt.contains(['{', '}', '?'])
        && !stmt.starts_with("return")
        && !stmt.starts_with("if");
    simple.then_some((start, stop))
}

/// The child for one call `CALLEE(VAR);`, or `None` when the shape is not there.
fn child(s: &str, body: (usize, usize), call: usize, callee: &str, var: &str, split: bool) -> Option<String> {
    let (b_open, b_close) = body;
    let call_end = call + s[call..].find(';')? + 1;
    // VAR is not read after the call.
    if !word_hits(s, var, call_end, b_close).is_empty() {
        return None;
    }
    let (guard, else_open, else_end) = flag_guard(s, var, b_open, call)?;
    // Nothing between the guard and the call mentions VAR.
    if !word_hits(s, var, else_end, call).is_empty() {
        return None;
    }
    let reassigned = word_hits(s, var, else_open, else_end)
        .iter()
        .any(|&i| s[i + var.len()..].trim_start().starts_with('=') && !s[i + var.len()..].trim_start().starts_with("=="));
    if !reassigned {
        return None;
    }
    let (st, st_end) = last_store(s, else_open, else_end)?;
    let store = &s[st..st_end];
    if !word_hits(store, var, 0, store.len()).is_empty() {
        return None;
    }
    // The declaration of VAR (its type, for the first test's own local) and of CALLEE before the function.
    let decl = word_hits(s, var, b_open, guard)
        .into_iter()
        .find(|&i| s[i + var.len()..].trim_start().starts_with(';'))?;
    let line_start = s[..decl].rfind(['\n', '{', ';']).map(|i| i + 1)?;
    let ty = s[line_start..decl].trim();
    if ty.is_empty() || ty.contains(['(', '=', ',', '*']) {
        return None;
    }
    let proto = word_hits(s, callee, 0, b_open).into_iter().rev().find_map(|i| {
        let open = skip_ws(s, i + callee.len());
        if !s[open..].starts_with('(') {
            return None;
        }
        let close = open + s[open..].find(')')?;
        s[close + 1..].trim_start().starts_with(';').then_some((open, close))
    })?;
    let indent: String = s[..st].chars().rev().take_while(|&c| c == ' ' || c == '\t').collect();
    let pad = format!("{indent}    ");
    let guarded = format!("if ({var} != 0) {{\n{pad}{store}\n{indent}}} else {{\n{pad}{store}\n{indent}}}");

    let mut out = String::new();
    out.push_str(&s[..proto.0 + 1]);
    out.push_str("void");
    out.push_str(&s[proto.1..decl]);
    if split {
        out.push_str(&format!("{FIRST};\n{indent_decl}{ty} ", indent_decl = indent_of(s, line_start)));
    }
    // The first test: VAR renamed up to and including the guard's condition.
    let cond_end = guard + s[guard..].find('{')?;
    let mut at = decl;
    if split {
        for i in word_hits(s, var, decl + var.len(), cond_end) {
            out.push_str(&s[at..i]);
            out.push_str(FIRST);
            at = i + var.len();
        }
    }
    out.push_str(&s[at..st]);
    out.push_str(&guarded);
    out.push_str(&s[st_end..call]);
    out.push_str(&format!("{callee}();"));
    out.push_str(&s[call_end..]);
    Some(out)
}

fn indent_of(s: &str, line_start: usize) -> String {
    s[line_start..].chars().take_while(|&c| c == ' ' || c == '\t').collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let s: String = source.iter().collect();
    let name: String = name.iter().collect();
    let Some(body) = function_body(&s, &name) else { return vec![] };
    let mut out: Vec<(Text, Text)> = vec![];
    let mut i = body.0;
    while let Some(p) = s[i..body.1].find('(').map(|p| p + i) {
        i = p + 1;
        let Some(callee) = ({
            let b = &s[..p];
            let t = b.trim_end();
            let start = t.rfind(|c: char| !is_ident_char(c)).map(|k| k + 1).unwrap_or(0);
            let id = &t[start..];
            let stmt_start = s[..start].trim_end().ends_with([';', '{', '}']);
            (!id.is_empty() && !id.starts_with(|c: char| c.is_ascii_digit()) && stmt_start && id != "if"
                && id != "while" && id != "for" && id != "switch" && id != "return" && id != name)
                .then(|| (start, id.to_string()))
        }) else {
            continue;
        };
        let Some(close) = s[p..].find(')').map(|c| c + p) else { continue };
        let var = s[p + 1..close].trim();
        if var.is_empty() || !var.chars().all(is_ident_char) || var.starts_with(|c: char| c.is_ascii_digit()) {
            continue;
        }
        if !s[close + 1..].trim_start().starts_with(';') {
            continue;
        }
        for split in [true, false] {
            if let Some(t) = child(&s, body, callee.0, &callee.1, var, split) {
                if !out.iter().any(|(_, o)| *o == cs(&t)) {
                    out.push((cs(FAMILY), cs(&t)));
                }
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "dead_flag_identical_arms.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        n if n.starts_with("dead_flag_identical_arms.") => Some("ni".into()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // The saved best of the 51-instruction function (SN GCC 2.8.1, 420).
    const SRC: &str = "void func_8002AB14(s32);
void func_8003A1C0(s32);
void func_8003B130(void);
extern s32 D_8007D704;
extern s32 D_80089944;
extern s32 D_8008AB10;
extern s32 D_8008B3BC;
extern volatile s32 D_8008B3DC;
extern s8 D_8008F307;

void func_80043108(void *arg0, s32 arg1) {
    s32 flag;

    *(s32 *)((char *) arg0 + 0x31C) = 0;
    func_8002AB14(3);
    flag = 0;
    if ((D_8007D704 != 0) || (D_8008B3BC != 0) || (D_8008AB10 != 0)) {
        flag = 1;
    }
    if (flag != 0) {
        D_8008F307 = 1;
    } else {
        flag = 0;
        if ((D_80089944 != 0) || (D_8008B3DC == 0xE)) {
            flag = 1;
        }
        D_8008F307 = 0;
    }
    func_8003A1C0(flag);
    func_8003B130();
}
";

    // The source that matched (0).
    const MATCHED: &str = "void func_8002AB14(s32);
void func_8003A1C0(void);
void func_8003B130(void);
extern s32 D_8007D704;
extern s32 D_80089944;
extern s32 D_8008AB10;
extern s32 D_8008B3BC;
extern volatile s32 D_8008B3DC;
extern s8 D_8008F307;

void func_80043108(void *arg0, s32 arg1) {
    s32 __repair_first;
    s32 flag;

    *(s32 *)((char *) arg0 + 0x31C) = 0;
    func_8002AB14(3);
    __repair_first = 0;
    if ((D_8007D704 != 0) || (D_8008B3BC != 0) || (D_8008AB10 != 0)) {
        __repair_first = 1;
    }
    if (__repair_first != 0) {
        D_8008F307 = 1;
    } else {
        flag = 0;
        if ((D_80089944 != 0) || (D_8008B3DC == 0xE)) {
            flag = 1;
        }
        if (flag != 0) {
            D_8008F307 = 0;
        } else {
            D_8008F307 = 0;
        }
    }
    func_8003A1C0();
    func_8003B130();
}
";

    fn texts(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("func_80043108")).into_iter().map(|(f, t)| {
            assert_eq!(f.iter().collect::<String>(), FAMILY);
            t.into_iter().collect()
        }).collect()
    }

    #[test]
    fn void_callee_split_first_test_and_identical_arms() {
        let v = texts(SRC);
        assert_eq!(v.len(), 2);
        assert_eq!(v[0], MATCHED);
        // The second child keeps one flag for both tests.
        assert!(v[1].contains("    flag = 0;\n    if ((D_8007D704"));
        assert!(v[1].contains("        if (flag != 0) {\n            D_8008F307 = 0;\n        } else {\n            D_8008F307 = 0;\n        }"));
        assert!(v[1].contains("void func_8003A1C0(void);") && v[1].contains("    func_8003A1C0();\n"));
    }

    #[test]
    fn nothing_when_the_flag_is_read_later_or_undeclared() {
        let later = SRC.replace("    func_8003B130();\n}", "    func_8003B130();\n    D_8008F307 = flag;\n}");
        assert!(texts(&later).is_empty());
        let no_proto = SRC.replace("void func_8003A1C0(s32);\n", "");
        assert!(texts(&no_proto).is_empty());
        let no_reassign = SRC.replace("        flag = 0;\n        if ((D_80089944 != 0) || (D_8008B3DC == 0xE)) {\n            flag = 1;\n        }\n", "");
        assert!(texts(&no_reassign).is_empty());
        assert!(texts("void func_80043108(void) {\n    g();\n}\n").is_empty());
    }

    #[test]
    fn dispatch_answers_through_text() {
        let a = ["\"x\"", "\"f\""];
        assert!(dispatch("dead_flag_identical_arms.variants", &a).is_some());
        assert_eq!(dispatch("dead_flag_identical_arms.other", &a).as_deref(), Some("ni"));
        assert_eq!(dispatch("other.variants", &a), None);
    }
}
