//! Rust-only repair: an integer temporary of an `if` arm written as the pointer local the arm resets on its way out.
//!
//! `p = buf; if (c) { ...; n = E; f(n); g(n); p = buf; } use(p);` keeps `p` and `n` in two pseudos, but `p`'s value is
//! dead inside the arm (the arm sets it again before any read), so a source that held the size in the same variable
//! (`p = (u8 *) (E); f((s32) p); ...; p = buf;`) gives the allocator one web per value of one variable, and global.c
//! colours it with the pointer's register: the target's `addiu $s0, $sp, 0x12c0` in the branch's delay slot, the size
//! in `$s0` through the arm, and the pointer set again after it. A 1006-instruction asset loader (SN64 GCC 2.8.1 `-O2`)
//! went 3395 -> 2945 with this alone (2900 with the size's one-use temporary folded in). Faithful: the pointer's value
//! is dead from the arm's head to its reset, and the integer's own value is dead after the arm (its next mention after
//! the arm, if any, assigns it).
use super::csource::{blank, find};
use super::integer_repair_support::edit;
use super::pattern_repairs::{finditer, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "dead_pointer_arm_temp",
    families: &["dead_pointer_arm_temp"],
    needs: &["source", "name"],
    order: 60,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "dead_pointer_arm_temp";
const LIMIT: usize = 24;

type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn close_of(clean: &[char], open: usize) -> Option<usize> {
    let mut depth = 0i64;
    for (i, &ch) in clean.iter().enumerate().skip(open) {
        if ch == '{' {
            depth += 1;
        } else if ch == '}' {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

/// Positions of `name` as a whole word in `clean[lo..hi]`, skipping member names (`.x`, `->x`).
fn occurrences(clean: &[char], name: &str, lo: usize, hi: usize) -> Vec<usize> {
    finditer(&re(&format!(r"(?<![\w.>]){name}\b")), clean, lo, hi).iter().map(|m| m[0].unwrap()).collect()
}

/// Whether the mention of a variable at `at` (its name `len` long) is a plain assignment to it.
fn assigns(clean: &[char], at: usize, len: usize) -> bool {
    re(r"\s*=(?!=)").match_at(clean, at + len).is_some()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    // the function's own text (a saved best may hold `#define` lines, which `view` declines)
    let Some((fstart, fend)) = find(source, name) else { return vec![] };
    let clean = &blank(source);
    let Some(open0) = re(&format!(r"\b{}\s*\([^{{}};]*\)\s*\{{", s(name))).search(&clean[..fend], fstart).map(|m| m[1].unwrap() - 1) else { return vec![] };
    let (lo, hi) = (open0 + 1, fend.saturating_sub(1).min(clean.len()));
    let body = s(&clean[lo..hi]);
    // pointer locals (`T *p;`) and integer locals (`s32 n;`) declared at the function's top level
    let ptr_decl = re(r"(?m)^\s*((?:const\s+)?(?:unsigned\s+|signed\s+)?(?:[us](?:8|16|32)|char|short|int|void|f32|[A-Z]\w*)\s*\*+)\s*(\w+)\s*;");
    let int_decl = re(r"(?m)^\s*(?:[us]32|int|unsigned\s+int|unsigned|long)\s+(\w+)\s*;");
    let bc = cs(&body);
    let pointers: Vec<(String, String)> =
        finditer(&ptr_decl, &bc, 0, bc.len()).iter().map(|m| (s(&bc[m[2].unwrap()..m[3].unwrap()]).replace(' ', ""), s(&bc[m[4].unwrap()..m[5].unwrap()]))).collect();
    let ints: Vec<String> = finditer(&int_decl, &bc, 0, bc.len()).iter().map(|m| s(&bc[m[2].unwrap()..m[3].unwrap()])).collect();
    let mut out: Vec<(Text, Text)> = vec![];
    let if_re = re(r"\bif\s*\(");
    for m in finditer(&if_re, clean, lo, hi) {
        if out.len() >= LIMIT {
            break;
        }
        // the arm's `{` after the condition
        let mut depth = 0i64;
        let mut k = m[1].unwrap() - 1;
        while k < hi {
            match clean[k] {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                _ => {}
            }
            k += 1;
        }
        let Some(brace) = re(r"\s*\{").match_at(clean, k + 1) else { continue };
        let open = brace[1].unwrap() - 1;
        let Some(close) = close_of(clean, open) else { continue };
        if close >= hi {
            continue;
        }
        // the arm's last statement resets a pointer to the value it had before the `if`
        let arm = s(&clean[open + 1..close]);
        let trimmed = arm.trim_end();
        let Some(semi) = trimmed.rfind(';').filter(|&i| i + 1 == trimmed.len()) else { continue };
        let start = trimmed[..semi].rfind(|c| c == ';' || c == '{' || c == '}').map(|i| i + 1).unwrap_or(0);
        let last = trimmed[start..semi].trim();
        let Some((lhs, rhs)) = last.split_once('=') else { continue };
        let (lhs, rhs) = (lhs.trim(), rhs.trim());
        let Some((ptype, pname)) = pointers.iter().find(|(_, n)| n == lhs) else { continue };
        if rhs.is_empty() || rhs.starts_with('=') {
            continue;
        }
        let reset_at = open + 1 + start;
        let p_in_arm = occurrences(clean, pname, open + 1, close);
        if p_in_arm.len() != 1 {
            continue;
        }
        let before = s(&clean[lo..m[0].unwrap()]);
        if !before.replace(char::is_whitespace, "").contains(&format!("{pname}={};", rhs.replace(char::is_whitespace, ""))) {
            continue;
        }
        for t in &ints {
            let inside = occurrences(clean, t, open + 1, reset_at);
            if inside.len() < 2 || !assigns(clean, inside[0], t.len()) {
                continue;
            }
            if occurrences(clean, t, reset_at, close).len() > 0 {
                continue;
            }
            // dead after the arm: its next mention (if any) assigns it
            if let Some(&next) = occurrences(clean, t, close, hi).first() {
                if !assigns(clean, next, t.len()) {
                    continue;
                }
            }
            let mut edits: Vec<(usize, usize, Text)> = vec![];
            let mut ok = true;
            for (i, &at) in inside.iter().enumerate() {
                if assigns(clean, at, t.len()) {
                    if i > 0 && occurrences(clean, t, at + t.len(), clean[at..].iter().position(|&c| c == ';').map(|e| at + e).unwrap_or(at)).len() > 0 {
                        ok = false;
                        break;
                    }
                    let eq = at + t.len() + clean[at + t.len()..].iter().position(|&c| c == '=').unwrap();
                    let Some(end) = clean[eq..].iter().position(|&c| c == ';').map(|e| eq + e) else { ok = false; break };
                    let value = s(&source[eq + 1..end]);
                    edits.push((at, end, cs(&format!("{pname} = ({ptype}) ({})", value.trim()))));
                } else {
                    edits.push((at, at + t.len(), cs(&format!("(s32) {pname}"))));
                }
            }
            // compound assignments (`n += 1`) are not plain uses
            if !ok || inside.iter().any(|&at| re(r"\s*(?:[-+*/&|^]|<<|>>)=|\s*\+\+|\s*--").match_at(clean, at + t.len()).is_some()) {
                continue;
            }
            out.push((cs(FAMILY), edit(source, &edits)));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "dead_pointer_arm_temp.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "s32 f(u8 *a) {\n    u8 buf[8];\n    u8 *p;\n    s32 n;\n    p = buf;\n    if (a[0] == 0) {\n        n = a[1] * 16;\n        g(n);\n        h(a, n);\n        p = buf;\n    }\n    k(p);\n    return 0;\n}\n";

    #[test]
    fn holds_the_temporary_in_the_reset_pointer() {
        let res = variants(&cs(SRC), &cs("f"));
        assert_eq!(res.len(), 1);
        let t = s(&res[0].1);
        assert!(t.contains("p = (u8*) (a[1] * 16);\n        g((s32) p);\n        h(a, (s32) p);\n        p = buf;"), "{t}");
    }

    #[test]
    fn leaves_a_temporary_read_after_the_arm() {
        let src = SRC.replace("k(p);", "k(p, n);");
        assert!(variants(&cs(&src), &cs("f")).is_empty());
    }
}
