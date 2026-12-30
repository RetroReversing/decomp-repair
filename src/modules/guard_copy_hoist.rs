//! guard_copy_hoist.py: a pure copy that opens an `if` arm, moved above the `if` so it is live across the guard.
use super::csource::{blank, find, sl};
use super::reassigned_local_inline::pmatch;
use super::wave3_m_util::{finditer, grp, span, strip};
use super::{cs, escape, rx};

const FAMILY: &str = "guard_copy_hoist";
const LIMIT: usize = 8;
const IDENT: &str = r"[A-Za-z_]\w*";
/// `reassigned_local_inline.TYPES` (a set in Python; only membership and an alternation are used).
const TYPES: [&str; 19] = ["u8", "s8", "u16", "s16", "u32", "s32", "u64", "s64", "char", "short", "int", "long", "unsigned", "signed", "f32", "f64", "float", "double", "void"];

type Text = Vec<char>;

fn re(p: &str) -> crate::pyre::Regex { rx(&[&cs(p)], 0) }
fn st(t: &[char]) -> String { t.iter().collect() }

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let clean = blank(source);
    let Some((start, end)) = find(source, name) else { return vec![] };
    if re(r"\b(?:volatile|asm|__asm__)\b").search(sl(&clean, start, end), 0).is_some() {
        return vec![];
    }
    let Some(o) = clean[start.min(clean.len())..end.min(clean.len())].iter().position(|&c| c == '{') else { return vec![] };
    let opening = start + o;
    let types = TYPES.join("|");
    let mut known: Vec<String> = vec![];
    for m in re(&format!(r"\b{IDENT}\b")).find_all(sl(&clean, start, opening)) {
        known.push(st(&sl(&clean, start, opening)[m[0].unwrap()..m[1].unwrap()]));
    }
    let decls = sl(&clean, opening, end);
    for m in re(&format!(r"\b(?:{types})\s+\**\s*({IDENT})\s*[;=,\[]")).find_all(decls) {
        known.push(st(grp(decls, &m, 1).unwrap()));
    }
    let is_type = |n: &str| TYPES.contains(&n);
    let mut result: Vec<Text> = vec![];
    let region = sl(&clean, opening, end);
    let ifs = re(r"(?<![\w.])if\s*\(");
    let arm_re = re(&format!(r"\s*\{{\s*({IDENT})\s*=(?!=)\s*([^;{{}}=]+);"));
    let ident = re(IDENT);
    let bad_value = re(r"\w\s*\(|\[|->|&|\+\+|--|[^=!<>]=[^=]|(?<![\w)])\*");
    let else_re = re(r"\s*else\b");
    let assign = re(r"\s*=(?!=)");
    let tail = re(r"[ \t]*\n?[ \t]*");
    for hit in ifs.find_all(region) {
        let at = opening + hit[0].unwrap();
        let close = pmatch(&clean, opening + hit[1].unwrap() - 1);
        if close < 0 { continue; }
        let close = close as usize;
        let after_close = sl(&clean, close + 1, end);
        let Some(arm) = arm_re.match_at(after_close, 0) else { continue };
        let var = st(grp(after_close, &arm, 1).unwrap());
        let value = st(strip(grp(after_close, &arm, 2).unwrap()));
        let vchars = cs(&value);
        let mut names: Vec<String> = vec![];
        for m in ident.find_all(&vchars) {
            let n = st(&vchars[m[0].unwrap()..m[1].unwrap()]);
            if !is_type(&n) && !names.contains(&n) { names.push(n); }
        }
        if !known.contains(&var) || is_type(&var) || names.contains(&var) || !names.iter().all(|n| known.contains(n)) { continue; }
        if bad_value.search(&vchars, 0).is_some() { continue; }
        let guard = &clean[at..close + 1];
        if re(&format!(r"(?<![\w.>]){}\b", st(&escape(&cs(&var))))).search(guard, 0).is_some() { continue; }
        let alt = if names.is_empty() { "$^".to_string() } else { names.iter().map(|n| st(&escape(&cs(n)))).collect::<Vec<_>>().join("|") };
        if re(&format!(r"(?<![\w.>])(?:{alt})\s*(?:[-+*/&|^]|<<|>>)?=(?!=)|\+\+|--")).search(guard, 0).is_some() { continue; }
        let Some(b) = clean[close..].iter().position(|&c| c == '{') else { continue };
        let brace = close + b;
        let arm_end = pmatch(&clean, brace);
        if arm_end < 0 { continue; }
        let arm_end = arm_end as usize;
        if else_re.match_at(sl(&clean, arm_end + 1, end), 0).is_some() { continue; }
        // Hoisted, the copy also happens on the path that skipped the arm: nothing may read the local there before
        // setting it again. The next mention has to assign it, as a statement of the same block (a write under
        // another test, or past a `}`, is not on every path), and no loop or `goto` back may reach an earlier read.
        let after_re = re(&format!(r"(?<![\w.>]){}\b", st(&escape(&cs(&var)))));
        if let Some(a) = after_re.search(&clean[..end.min(clean.len())], arm_end + 1) {
            if assign.match_at(&clean[a[1].unwrap()..], 0).is_none() { continue; }
            let passed = &clean[arm_end + 1..a[0].unwrap()];
            // (leaving blocks is fine: what comes after them runs on every path; entering one is not)
            let (mut depth, mut lowest) = (0i64, 0i64);
            for &c in passed {
                depth += (c == '{') as i64 - (c == '}') as i64;
                lowest = lowest.min(depth);
            }
            let statement = matches!(passed.iter().rev().find(|c| !c.is_whitespace()), None | Some(';' | '{' | '}' | ':'));
            let jumps = re(r"\b(?:goto|break|continue)\b").search(passed, 0).is_some();
            if depth != lowest || !statement || jumps { continue; }
        }
        let again = super::pure_value_chain_inline::repeated(&clean, opening, end.min(clean.len()));
        let carried = after_re.find_all(sl(&clean, opening, at)).iter().any(|m| {
            let w = opening + m[0].unwrap();
            assign.match_at(&clean[opening + m[1].unwrap()..], 0).is_none() && again.iter().any(|&(a, b)| a < w && at < b)
        });
        if carried { continue; }
        let copy_start = close + 1 + arm[2].unwrap();
        let copy_end = close + 1 + arm[1].unwrap();
        let r = tail.match_at(&source[copy_end..], 0).unwrap();
        let rest = r[1].unwrap();
        let mut text: Text = source[..at].to_vec();
        text.extend_from_slice(&source[copy_start..copy_end]);
        text.push(' ');
        text.extend_from_slice(&source[at..copy_start]);
        text.extend_from_slice(&source[copy_end + rest..]);
        let _ = span;
        if text != source && !result.contains(&text) { result.push(text); }
    }
    result.truncate(LIMIT);
    result.into_iter().map(|t| (cs(FAMILY), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "guard_copy_hoist.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(tail: &str) -> usize {
        let src = format!("void f(s32 a, s32 b) {{\n    s32 v;\n    v = 0;\n    if (a) {{\n        if (b) {{\n            v = 1;\n        }}\n{tail}");
        variants(&cs(&src), &cs("f")).len()
    }

    #[test]
    fn hoists_only_a_copy_the_skipped_path_never_reads() {
        assert_eq!(kids("        v = 2;\n        g(v);\n    }\n}\n"), 1);
        assert_eq!(kids("    } else {\n        v = 1;\n    }\n    g(v);\n}\n"), 0);
        assert_eq!(kids("        if (a > 1) {\n            v = 2;\n        }\n        g(v);\n    }\n}\n"), 0);
    }
}
