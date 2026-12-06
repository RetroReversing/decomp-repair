//! discarded_indirect_result_void: an indirect call (through a field or a cast function pointer) whose result is
//! never used, its function-pointer type written as returning `void`.
//!
//! m2c types every call through memory as returning a word (`M2C_FIELD(vt, M2C_UNK (**)(void *, s32), 0x74)(...)`).
//! IDO 7.1 then treats `$v0` as defined by the call, and a pointer reloaded after the call (a C++ vtable read again
//! through the object) lands in `$a2` instead of the `$v0` the game's code uses. Declared `void`, the call leaves
//! `$v0` free and the allocation is the game's: two vtable-dispatch functions of an N64 game (IDO 7.1 -O2) went from
//! 15 to exact with this one change. `discarded_result_void` does the same for named callees only.
use super::csource::{blank, find};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

const FAMILY: &str = "discarded_indirect_result_void";
const WORDS: [&str; 5] = ["M2C_UNK32", "M2C_UNK", "s32", "u32", "int"];
const MAX_SITES: usize = 8;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 175,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn skip_space(t: &[char], mut at: usize, end: usize) -> usize {
    while at < end && t[at].is_whitespace() {
        at += 1;
    }
    at
}

/// The start of a return-type word in `callee[from..to]` written `WORD (*...*)(`, the first one (the outermost type).
fn return_word(t: &[char], from: usize, to: usize) -> Option<(usize, usize)> {
    let mut at = from;
    while at < to {
        if (at == from || !is_word(t[at - 1])) && is_word(t[at]) {
            let mut end = at;
            while end < to && is_word(t[end]) {
                end += 1;
            }
            let word: String = t[at..end].iter().collect();
            if WORDS.contains(&word.as_str()) {
                // `WORD ( *+ ) (`
                let mut k = skip_space(t, end, to);
                if k < to && t[k] == '(' {
                    k = skip_space(t, k + 1, to);
                    let stars = k;
                    while k < to && t[k] == '*' {
                        k += 1;
                    }
                    if k > stars {
                        k = skip_space(t, k, to);
                        if k < to && t[k] == ')' {
                            k = skip_space(t, k + 1, to);
                            if k < to && t[k] == '(' {
                                return Some((at, end));
                            }
                        }
                    }
                }
            }
            at = end;
        } else {
            at += 1;
        }
    }
    None
}

/// Return-type words of bare indirect-call statements in the body `t[open..close]`.
fn sites(t: &[char], open: usize, close: usize) -> Vec<(usize, usize)> {
    let mut found = vec![];
    let mut at = open + 1;
    while at < close {
        // a statement starts after `{`, `}` or `;`
        let start = skip_space(t, at, close);
        // the statement runs to the next `;` at depth 0, or stops at a brace (a block, not a call)
        let mut depth = 0i32;
        let mut end = start;
        let mut assigns = false;
        let mut block = false;
        while end < close {
            let c = t[end];
            if c == '(' || c == '[' {
                depth += 1;
            } else if c == ')' || c == ']' {
                depth -= 1;
            } else if depth == 0 && (c == '{' || c == '}') {
                block = true;
                break;
            } else if depth == 0 && c == ';' {
                break;
            } else if depth == 0 && c == '=' {
                assigns = true;
            }
            end += 1;
        }
        let callee_first = start < end
            && (t[start] == '(' || (start + 9 < end && t[start..start + 9].iter().collect::<String>() == "M2C_FIELD"));
        if !block && !assigns && end < close && callee_first {
            // a bare call: the statement ends with `)` closing its argument list
            let mut last = end;
            while last > start && t[last - 1].is_whitespace() {
                last -= 1;
            }
            if last > start && t[last - 1] == ')' {
                let mut d = 0i32;
                let mut k = last - 1;
                let mut args = None;
                loop {
                    if t[k] == ')' {
                        d += 1;
                    } else if t[k] == '(' {
                        d -= 1;
                        if d == 0 {
                            args = Some(k);
                            break;
                        }
                    }
                    if k == start {
                        break;
                    }
                    k -= 1;
                }
                if let Some(args) = args {
                    if args > start {
                        if let Some(site) = return_word(t, start, args) {
                            found.push(site);
                        }
                    }
                }
            }
        }
        at = end + 1;
    }
    found
}

/// `variants(source, name)`: [(family, child)]: each site alone, then all of them together.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some((from, to)) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let to = to.min(clean.len());
    let Some(open) = (from..to).find(|&i| clean[i] == '{') else { return vec![] };
    let Some(close) = (open..to).rev().find(|&i| clean[i] == '}') else { return vec![] };
    let mut found = sites(&clean, open, close);
    found.truncate(MAX_SITES);
    let mut groups: Vec<Vec<usize>> = (0..found.len()).map(|i| vec![i]).collect();
    if found.len() > 1 {
        groups.push((0..found.len()).collect());
    }
    let mut out = vec![];
    for group in groups {
        let mut text = source.to_vec();
        for &i in group.iter().rev() {
            let (s, e) = found[i];
            text.splice(s..e, cs("void"));
        }
        out.push((cs(FAMILY), text));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "discarded_indirect_result_void.variants" if a.len() == 2 => {
            Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    const VTABLE: &str = "void *f(u8 *o, s32 a) {
    void *vt;
    if (o != NULL) {
        vt = M2C_FIELD(o, M2C_UNK **, 0x1A0);
        M2C_FIELD(vt, M2C_UNK (**)(void *, s32, M2C_UNK), 0x74)(M2C_FIELD(vt, s16 *, 0x70) + o, a, 0);
        (*(s32 (**)(void *))((s8 *)vt + 0xAC))(o);
    }
    return o;
}
";

    #[test]
    fn discarded_field_call_returns_void() {
        let out = run(VTABLE);
        assert_eq!(out.len(), 3);
        assert!(out[0].contains("M2C_FIELD(vt, void (**)(void *, s32, M2C_UNK), 0x74)("));
        assert!(out[0].contains("(*(s32 (**)(void *))"));
        assert!(out[1].contains("(*(void (**)(void *))((s8 *)vt + 0xAC))(o);"));
        assert!(out[2].contains("void (**)(void *, s32, M2C_UNK)") && out[2].contains("(*(void (**)(void *))"));
        // the field reads are untouched
        assert!(out[2].contains("M2C_FIELD(o, M2C_UNK **, 0x1A0)"));
    }

    #[test]
    fn used_result_is_left_alone() {
        let src = "s32 f(u8 *vt) {
    s32 r;
    r = M2C_FIELD(vt, M2C_UNK (**)(void), 0x74)();
    if (M2C_FIELD(vt, s32 (**)(void), 0x78)() != 0) { r++; }
    return M2C_FIELD(vt, M2C_UNK (**)(void), 0x7C)();
}
";
        assert!(run(src).is_empty());
    }

    #[test]
    fn void_already_is_left_alone() {
        let src = "void f(u8 *vt) {
    M2C_FIELD(vt, void (**)(void), 0x74)();
}
";
        assert!(run(src).is_empty());
    }
}
