//! arm_block_support.py: brace and statement helpers for the rewrites that move statements into or out of the arms of an
//! `if`/`else` chain. Indexes are code points. Hub API for the arm rewrites (call_into_each_arm, arm_constants_to_head,
//! local_pointer_web_split, shared_sum_local): `brace_pairs`, `statements`, `arm_chain`, `line_start`, `indentation`,
//! `local_declaration`, `mentions`.
//! `None`/`Err` in the signatures below mean "Python reads the arguments its own way" (negative or out-of-range indexes).
use super::{cs, escape, rx};
use crate::pyre::Regex;
use crate::scan::py_isspace;
use std::collections::HashMap;
use std::sync::OnceLock;

/// `IDENT`
pub const IDENT: &str = r"[A-Za-z_]\w*";
/// `NUMBER`
pub const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*";
/// `KEYWORDS`
pub const KEYWORDS: [&str; 13] = ["if", "while", "for", "switch", "return", "sizeof", "do", "else", "case", "default", "goto", "break", "continue"];

macro_rules! regex {
    ($name:ident, $pat:expr) => {
        fn $name() -> &'static Regex {
            static R: OnceLock<Regex> = OnceLock::new();
            R.get_or_init(|| rx(&[&cs($pat)], 0))
        }
    };
}
regex!(re_else, r"else\b");
regex!(re_while, r"while\b");
regex!(re_do_tail, r"\bdo\s*$");
regex!(re_do, r"do\b");
regex!(re_decl_part, r"(\*+)\s*([A-Za-z_]\w*)\Z|([A-Za-z_]\w*)\Z");

fn rstrip(t: &[char]) -> &[char] {
    let mut e = t.len();
    while e > 0 && py_isspace(t[e - 1]) {
        e -= 1;
    }
    &t[..e]
}
fn lstrip(t: &[char]) -> &[char] {
    let a = t.iter().position(|&c| !py_isspace(c)).unwrap_or(t.len());
    &t[a..]
}
fn strip(t: &[char]) -> &[char] {
    lstrip(rstrip(t))
}
fn ends_with(t: &[char], s: &str) -> bool {
    let p = cs(s);
    t.len() >= p.len() && t[t.len() - p.len()..] == p[..]
}

/// `brace_pairs(clean, lo, hi)`: `{index of '{': index of its '}'}` as `(open, close)` in closing order. Outer `None`:
/// `lo < 0` or `hi` past the end (Python's kernel hands those back); inner `None`: the braces do not pair.
pub fn brace_pairs(clean: &[char], lo: isize, hi: isize) -> Option<Option<Vec<(usize, usize)>>> {
    // Kept in the shared index: ~80 repairs pair the same function's braces.
    crate::index::cached(clean, &format!("arm_block_support.brace_pairs\u{0}{lo}\u{0}{hi}"), || crate::scan::brace_pairs_strict(clean, lo, hi))
}

/// `statements(clean, lo, hi)`: the top-level statements of `clean[lo:hi]` as `(start, end)` spans. `None`: `lo < 0` or `hi`
/// past the end (Python would wrap or raise).
pub fn statements(clean: &[char], lo: isize, hi: isize) -> Option<Vec<(usize, usize)>> {
    // Kept in the shared index: ~80 repairs split the same function into statements.
    crate::index::cached(clean, &format!("arm_block_support.statements\u{0}{lo}\u{0}{hi}"), || statements_uncached(clean, lo, hi))
}

fn statements_uncached(clean: &[char], lo: isize, hi: isize) -> Option<Vec<(usize, usize)>> {
    if lo < 0 || hi > clean.len() as isize {
        return None;
    }
    let (mut at, hi) = (lo as usize, hi as usize);
    let mut spans = vec![];
    let mut depth: i64 = 0;
    let mut begin: Option<usize> = None;
    while at < hi {
        let c = clean[at];
        if begin.is_none() {
            if py_isspace(c) {
                at += 1;
                continue;
            }
            begin = Some(at);
        }
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' => depth -= 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    let b = begin.unwrap();
                    let tail = lstrip(&clean[at + 1..hi]);
                    if re_else().match_at(tail, 0).is_some() || (re_while().match_at(tail, 0).is_some() && re_do_tail().search(&clean[b..at], 0).is_some()) {
                    } else if re_while().match_at(tail, 0).is_some() && re_do().match_at(&clean[b..hi], 0).is_some() {
                    } else {
                        spans.push((b, at + 1));
                        begin = None;
                    }
                }
            }
            ';' if depth == 0 => {
                spans.push((begin.unwrap(), at + 1));
                begin = None;
            }
            _ => {}
        }
        at += 1;
    }
    Some(spans)
}

/// `arm_chain(clean, pairs_by_close, closing)`: the blocks of the `if`/`else` chain whose last `else` block closes at
/// `closing`, first to last, as `(open, close)`; `None` when `closing` does not end one.
pub fn arm_chain(clean: &[char], pairs_by_close: &HashMap<usize, usize>, closing: usize) -> Option<Vec<(usize, usize)>> {
    let mut blocks = vec![];
    let mut current = closing;
    loop {
        let opening = *pairs_by_close.get(&current)?;
        blocks.push((opening, current));
        if opening > clean.len() {
            return None;
        }
        let mut before = rstrip(&clean[..opening]);
        if ends_with(before, "else") {
            before = rstrip(&before[..before.len() - 4]);
            if !ends_with(before, "}") {
                return None;
            }
            current = before.len() - 1;
            continue;
        }
        if !ends_with(before, ")") {
            return None;
        }
        let mut depth: i64 = 0;
        let mut at = before.len();
        while at > 0 {
            at -= 1;
            depth += (before[at] == ')') as i64 - (before[at] == '(') as i64;
            if depth == 0 {
                break;
            }
        }
        let header = rstrip(&clean[..at]);
        let is_if = ends_with(header, "if") && (header.len() == 2 || !crate::unicode::isword(header[header.len() - 3]));
        if !is_if {
            return None;
        }
        let header = rstrip(&header[..header.len() - 2]);
        if ends_with(header, "else") {
            let header = rstrip(&header[..header.len() - 4]);
            if !ends_with(header, "}") {
                return None;
            }
            current = header.len() - 1;
            continue;
        }
        break;
    }
    blocks.reverse();
    if blocks.len() >= 2 { Some(blocks) } else { None }
}

/// `line_start(text, at)`. `None`: negative `at` (Python counts from the end).
pub fn line_start(text: &[char], at: isize) -> Option<usize> {
    if at < 0 {
        return None;
    }
    let end = (at as usize).min(text.len());
    Some(text[..end].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1))
}

/// `indentation(text, at)`: the spaces and tabs a line starts with, up to `at`.
pub fn indentation(text: &[char], at: isize) -> Option<Vec<char>> {
    let start = line_start(text, at)?;
    let end = (at as usize).min(text.len());
    Some(text[start..end].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect())
}

/// `local_declaration(clean, opening, name)`: `(base type, stars)` of the local `name` declared among the statements that
/// open the function body (`T a, *b;`), else `None`.
pub fn local_declaration(clean: &[char], opening: usize, name: &[char]) -> Option<(Vec<char>, Vec<char>)> {
    let id = IDENT;
    let pattern = format!(
        r"\s*(?P<type>(?:(?:unsigned|signed|const|volatile|struct|union)\s+)*{id}(?:\s+{id})*?)\s+(?P<decls>\*{{0,3}}\s*{id}(?:\[[^\]]*\])?(?:\s*,\s*\*{{0,3}}\s*{id}(?:\[[^\]]*\])?)*)\s*;"
    );
    static R: OnceLock<Regex> = OnceLock::new();
    let re = R.get_or_init(|| rx(&[&cs(&pattern)], 0));
    let mut pos = opening + 1;
    loop {
        if pos > clean.len() {
            return None;
        }
        let Some(m) = re.match_at(clean, pos) else {
            // A function-pointer local (`void (*fn)(void);`, m2c's `M2C_UNK (*temp_s0)();`) is a declaration too: step
            // over it, or every local declared after it reads as undeclared and the families asking for its type
            // decline the whole function (published_field_reread never fired on a 679-instruction N64 actor update
            // whose callback local came first). The pointer itself stays unknown (`None`).
            static F: OnceLock<Regex> = OnceLock::new();
            let fp = F.get_or_init(|| {
                rx(&[&cs(&format!(r"\s*(?:(?:unsigned|signed|const|volatile|struct|union)\s+)*{id}(?:\s+{id})*?\s*\**\s*\(\s*\*+\s*({id})\s*\)\s*\([^;{{}}()]*\)\s*;"))], 0)
            });
            let f = fp.match_at(clean, pos)?;
            if &clean[f[2].unwrap()..f[3].unwrap()] == name {
                return None;
            }
            pos = f[1].unwrap();
            continue;
        };
        let (ty, decls) = (&clean[m[2].unwrap()..m[3].unwrap()], &clean[m[4].unwrap()..m[5].unwrap()]);
        for decl in decls.split(|&c| c == ',') {
            let decl = strip(decl);
            if let Some(h) = re_decl_part().match_at(decl, 0) {
                let (stars, g2, g3) = (h[2].map(|s| &decl[s..h[3].unwrap()]), h[4].map(|s| &decl[s..h[5].unwrap()]), h[6].map(|s| &decl[s..h[7].unwrap()]));
                let ident = g2.or(g3).unwrap();
                if ident == name {
                    return Some((strip(ty).to_vec(), stars.map_or(vec![], |s| s.to_vec())));
                }
            }
        }
        pos = m[1].unwrap();
    }
}

/// `mentions(text, name)`: start offsets of `name` as a whole word not preceded by `.`/`>` and not called.
pub fn mentions(text: &[char], name: &[char]) -> Vec<usize> {
    let re = rx(&[&cs(r"(?<![\w.>])"), &escape(name), &cs(r"\b(?!\s*\()")], 0);
    re.find_all(text).iter().map(|m| m[0].unwrap()).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let span = |p: &(usize, usize)| format!("({},{})", p.0, p.1);
    match name {
        "arm_block_support.brace_pairs" => Some(match brace_pairs(&text(a[0]), int(a[1]), int(a[2])) {
            None => "ni".into(),
            Some(None) => "none".into(),
            Some(Some(v)) => list(&v, |p| format!("[{},{}]", p.0, p.1)),
        }),
        "arm_block_support.statements" => Some(statements(&text(a[0]), int(a[1]), int(a[2])).map_or("ni".into(), |v| list(&v, span))),
        "arm_block_support.arm_chain" => {
            let pairs: HashMap<usize, usize> = items(a[1]).iter().map(|p| {
                let kv = items(p);
                (kv[0].parse().unwrap(), kv[1].parse().unwrap())
            }).collect();
            Some(opt(arm_chain(&text(a[0]), &pairs, int(a[2]) as usize), |v| list(&v, span)))
        }
        "arm_block_support.line_start" => Some(line_start(&text(a[0]), int(a[1])).map_or("ni".into(), i)),
        "arm_block_support.indentation" => Some(indentation(&text(a[0]), int(a[1])).map_or("ni".into(), |v| s(&v))),
        "arm_block_support.local_declaration" => Some(opt(local_declaration(&text(a[0]), int(a[1]) as usize, &text(a[2])), |(t, st)| format!("({},{})", s(&t), s(&st)))),
        "arm_block_support.mentions" => Some(list(&mentions(&text(a[0]), &text(a[1])), |v| v.to_string())),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locals_after_a_function_pointer_local_are_found() {
        let src = cs("void f(void) {\n    void (*fn)(void);\n    M2C_UNK (*temp_s0)();\n    s32 *s2;\n    u8 t;\n\n    s2 = 0;\n}\n");
        let opening = src.iter().position(|&c| c == '{').unwrap();
        assert_eq!(local_declaration(&src, opening, &cs("s2")), Some((cs("s32"), cs("*"))));
        assert_eq!(local_declaration(&src, opening, &cs("t")), Some((cs("u8"), vec![])));
        assert_eq!(local_declaration(&src, opening, &cs("fn")), None);
        assert_eq!(local_declaration(&src, opening, &cs("temp_s0")), None);
    }

    #[test]
    fn published_field_reread_sees_past_a_callback_local() {
        let src = cs("void f(s32 x) {\n    void (*fn)(void);\n    s32 *s2;\n\n    s2 = 0;\n    if (x) {\n        s2 = D_8007AFF8->m114;\n        D_8007AFDC = s2;\n        s2[0x18] = 3;\n    }\n    g(*s2);\n}\n");
        let kids = super::super::published_field_reread::variants(&src, &cs("f"));
        assert_eq!(kids.len(), 1, "{kids:?}");
        let text: String = kids[0].1.iter().collect();
        assert!(text.contains("        D_8007AFDC = D_8007AFF8->m114;\n        s2 = D_8007AFF8->m114;\n"), "{text}");
    }
}
