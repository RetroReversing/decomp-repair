//! A relational test between a plain local and an element read written with its sides the other way round:
//! `if (best < table[i][j])` as `if (table[i][j] > best)`, and back. One child per `if`.
//!
//! Why (measured; the mechanism is a hypothesis read from GCC 2.7.2's expand and sched.c, not traced line by line):
//! the comparison's operands are expanded in source order, so the side written first puts its insns (the element's
//! address and load, or the local's sign extension) first in the block. sched.c breaks equal priorities by that
//! original order (`rank_for_schedule` falls back to `INSN_LUID`), so an element load the target issues before an
//! index shift that cse shared with a later use (`lh $a1, ($s1)` then `sll $s5, $s2, 1`) only comes out that way with
//! the element on the left. The byte-only `byte_compare_local_swap` covers `(u8) *(p + i)` reads; this covers any
//! indexed, member or dereferenced read of any width against a declared local.
//!
//! Case: a 584-instruction KMC GCC 2.7.2 -O2 -g N64 results screen (four columns of per-round scores and their
//! totals). Its running maximum was `if (best < gMenuChoices[i][j]) best = gMenuChoices[i][j];`; flipped, the
//! score went 930 -> 770, and with `scalar_global_array_view` (`gNumPlayers[0]`) 770 -> 0. The other order of the two
//! steps stops at 160 without this family.
use super::csource::{blank, find};
use super::pattern_repairs::{finditer, re_m};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "local_compare_element_swap",
    families: &["local_compare_element_swap"],
    needs: &["source", "name"],
    order: 180,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "local_compare_element_swap";
const MAX_CHILDREN: usize = 8;

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn is_ident_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_'
}

/// Index just past the bracket group that opens at `at` (`(`/`[`), or None when it never closes.
fn close_group(text: &[char], at: usize) -> Option<usize> {
    let mut depth = 0i64;
    let mut i = at;
    while i < text.len() {
        match text[i] {
            '(' | '[' => depth += 1,
            ')' | ']' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i + 1);
                }
                if depth < 0 {
                    return None;
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// The trimmed bounds of `text[s..e]`.
fn trim(text: &[char], mut s: usize, mut e: usize) -> (usize, usize) {
    while s < e && text[s].is_whitespace() {
        s += 1;
    }
    while e > s && text[e - 1].is_whitespace() {
        e -= 1;
    }
    (s, e)
}

/// `text[s..e]` is one identifier.
fn plain_ident(text: &[char], s: usize, e: usize) -> bool {
    s < e && is_ident_start(text[s]) && text[s..e].iter().all(|&c| is_ident(c))
}

/// `text[s..e]` is an element read: an identifier (or `*ident`) followed by at least one `[...]`, `->member` or
/// `.member` step, every bracket balanced, and nothing else at the top level.
fn element_read(text: &[char], s: usize, e: usize) -> bool {
    let mut i = s;
    let mut deref = false;
    if i < e && text[i] == '*' {
        deref = true;
        i += 1;
        while i < e && text[i].is_whitespace() {
            i += 1;
        }
    }
    if i >= e || !is_ident_start(text[i]) {
        return false;
    }
    while i < e && is_ident(text[i]) {
        i += 1;
    }
    let mut steps = 0;
    while i < e {
        match text[i] {
            '[' => match close_group(text, i) {
                Some(next) if next <= e => {
                    i = next;
                    steps += 1;
                }
                _ => return false,
            },
            '-' if i + 1 < e && text[i + 1] == '>' => {
                i += 2;
                let start = i;
                while i < e && is_ident(text[i]) {
                    i += 1;
                }
                if start == i {
                    return false;
                }
                steps += 1;
            }
            '.' => {
                i += 1;
                let start = i;
                while i < e && is_ident(text[i]) {
                    i += 1;
                }
                if start == i {
                    return false;
                }
                steps += 1;
            }
            c if c.is_whitespace() => i += 1,
            _ => return false,
        }
    }
    steps > 0 || deref
}

/// The one top-level relational operator of `text[s..e]` (start, length), when there is exactly one and no other
/// top-level operator that binds more loosely (`&&`, `||`, `?`, `==`, `!=`, `,`, `=`).
fn single_relation(text: &[char], s: usize, e: usize) -> Option<(usize, usize)> {
    let mut depth = 0i64;
    let mut found: Option<(usize, usize)> = None;
    let mut i = s;
    while i < e {
        let c = text[i];
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            _ if depth == 0 => {
                let next = if i + 1 < e { text[i + 1] } else { '\0' };
                match c {
                    '<' | '>' => {
                        if next == c {
                            return None; // a shift
                        }
                        let prev = if i > s { text[i - 1] } else { '\0' };
                        if c == '>' && prev == '-' {
                            i += 1; // `->`
                            continue;
                        }
                        if found.is_some() {
                            return None;
                        }
                        let len = if next == '=' { 2 } else { 1 };
                        found = Some((i, len));
                        i += len;
                        continue;
                    }
                    '&' | '|' if next == c => return None,
                    '?' | ',' => return None,
                    '=' | '!' => return None,
                    _ => {}
                }
            }
            _ => {}
        }
        i += 1;
    }
    found
}

fn flip(op: &[char]) -> &'static str {
    match op {
        ['<'] => ">",
        ['>'] => "<",
        ['<', '='] => ">=",
        _ => "<=",
    }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((fs, fe)) = find(source, name) else {
        return vec![];
    };
    let masked = blank(source);
    let Some(open) = (fs..fe).find(|&k| masked[k] == '{') else {
        return vec![];
    };
    // The function's own scalar locals (one per declaration line).
    let decl_rx = re_m(
        r"^[ \t]*(?:(?:unsigned|signed|register)\s+)*(?:u8|s8|u16|s16|u32|s32|f32|f64|int|short|char|long|float|double)\s+([A-Za-z_][A-Za-z0-9_]*)\s*;",
    );
    let mut locals: Vec<Vec<char>> = Vec::new();
    for m in finditer(&decl_rx, &masked, open + 1, fe) {
        let (gs, ge) = (m[2].unwrap(), m[3].unwrap());
        locals.push(masked[gs..ge].to_vec());
    }
    if locals.is_empty() {
        return vec![];
    }
    let kw = cs("if");
    let mut out = Vec::new();
    let mut i = open + 1;
    while i + 2 < fe && out.len() < MAX_CHILDREN {
        let at_kw = masked[i..i + 2] == kw[..]
            && (i == 0 || !is_ident(masked[i - 1]))
            && !is_ident(masked[i + 2]);
        if !at_kw {
            i += 1;
            continue;
        }
        let mut p = i + 2;
        while p < fe && masked[p].is_whitespace() {
            p += 1;
        }
        if p >= fe || masked[p] != '(' {
            i += 2;
            continue;
        }
        let Some(close) = close_group(&masked, p) else { break };
        let (cs_, ce) = trim(&masked, p + 1, close - 1);
        i = p + 1;
        let Some((op_at, op_len)) = single_relation(&masked, cs_, ce) else { continue };
        let (ls, le) = trim(&masked, cs_, op_at);
        let (rs, re_) = trim(&masked, op_at + op_len, ce);
        let is_local = |s: usize, e: usize| plain_ident(&masked, s, e) && locals.iter().any(|l| l[..] == masked[s..e]);
        let swap = (is_local(ls, le) && element_read(&masked, rs, re_))
            || (element_read(&masked, ls, le) && is_local(rs, re_));
        if !swap {
            continue;
        }
        let op = &masked[op_at..op_at + op_len];
        let mut next: Vec<char> = source[..ls].to_vec();
        next.extend_from_slice(&source[rs..re_]);
        next.push(' ');
        next.extend(flip(op).chars());
        next.push(' ');
        next.extend_from_slice(&source[ls..le]);
        next.extend_from_slice(&source[re_..]);
        out.push((cs(FAMILY), next));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "local_compare_element_swap.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn running_maximum_against_a_table_element_is_flipped() {
        let src = "extern s16 gMenuChoices[][4];\nvoid f(void) {\n    u32 i;\n    u32 j;\n    s16 best;\n\n    best = 0;\n\
    for (i = 0; i < 4; i++) {\n        for (j = 0; j < 4; j++) {\n            if (best < gMenuChoices[i][j]) {\n                best = gMenuChoices[i][j];\n            }\n        }\n    }\n}\n";
        let out = texts(src);
        assert_eq!(out.len(), 1, "{out:?}");
        assert!(out[0].contains("if (gMenuChoices[i][j] > best) {"), "{}", out[0]);
        assert!(out[0].contains("best = gMenuChoices[i][j];"));
    }

    #[test]
    fn element_first_goes_back_and_members_and_derefs_count() {
        let src = "struct S { s32 n; };\nvoid f(struct S *p, s32 *q) {\n    s32 lim;\n    s32 k;\n\n    lim = 3;\n\
    if (p->n >= lim) {\n        k = 1;\n    }\n    if (lim <= *q) {\n        k = 2;\n    }\n}\n";
        let out = texts(src);
        assert_eq!(out.len(), 2, "{out:?}");
        assert!(out[0].contains("if (lim <= p->n) {"), "{}", out[0]);
        assert!(out[1].contains("if (*q >= lim) {"), "{}", out[1]);
    }

    #[test]
    fn leaves_globals_shifts_compounds_and_plain_locals_alone() {
        let src = "extern s32 gBest;\nextern s32 gTab[];\nvoid f(s32 i) {\n    s32 a;\n    s32 b;\n\n\
    if (gBest < gTab[i]) { a = 1; }\n    if (a < b) { a = 2; }\n    if (a < gTab[i] && b) { a = 3; }\n    if ((a << 2) < gTab[i]) { a = 4; }\n    if (a == gTab[i]) { a = 5; }\n}\n";
        let out = texts(src);
        assert!(out.is_empty(), "{out:?}");
    }
}
