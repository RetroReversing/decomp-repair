//! block_initializer_run_inline: a braced block that only declares initialised locals and then reads each of them
//! once, in its last statement, `{ u32 w = E1; u32 h = E2; p->w1 = w | h; }`, written as that statement with the
//! values in place: `p->w1 = (u32) (E1) | (u32) (E2);`. A search's way of splitting a long packed word into named
//! parts; GCC 2.7.2 gives each named part its own pseudo and register, where the one expression (the way the gbi
//! macros write such words) evaluates them in the target's registers. `initializer_single_use_inline` covers one local
//! read by the next statement; this is the run of several read together. Found on a 552-instruction sprite builder's
//! `gDPSetTileSize` word (SN GCC 2.7.2 `-O1`: 50 to 0, after `narrow_scale_shift_pair`).

use super::pattern_repairs::{finditer, group, re, span};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "block_initializer_run_inline",
    families: &["block_initializer_run_inline"],
    needs: &["source", "name"],
    order: 158,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "block_initializer_run_inline";
const LIMIT: usize = 6;
const SCALAR: &str = r"(?:unsigned\s+(?:char|short|int)|signed\s+(?:char|short|int)|[su](?:8|16|32)|char|short|int)";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// Split `text` at top-level `;` (outside brackets); the pieces keep no `;`.
fn statements(text: &str) -> Option<Vec<String>> {
    let (mut depth, mut cur, mut out) = (0i32, String::new(), vec![]);
    for c in text.chars() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '{' | '}' => return None,
            _ => {}
        }
        if c == ';' && depth == 0 {
            out.push(cur.trim().to_string());
            cur.clear();
        } else {
            cur.push(c);
        }
    }
    if !cur.trim().is_empty() {
        return None;
    }
    Some(out)
}

fn count_word(text: &str, word: &str) -> usize {
    let t = cs(text);
    finditer(&re(&format!(r"\b{word}\b")), &t, 0, t.len()).len()
}

fn pure(expr: &str) -> bool {
    !(expr.contains("++") || expr.contains("--"))
        && finditer(&re(r"[A-Za-z_]\w*\s*\("), &cs(expr), 0, expr.len()).is_empty()
}

pub fn variants(source: &[char], _name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    // A block with no nested braces.
    let block = re(r"\{([^{}]*)\}");
    let decl = re(&format!(r"^({SCALAR})\s+([A-Za-z_]\w*)\s*=\s*(.+)$"));
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    for m in finditer(&block, source, 0, source.len()) {
        let inner = st(group(source, &m, 1));
        let Some(stmts) = statements(&inner) else { continue };
        if stmts.len() < 3 {
            continue;
        }
        let (decls, last) = stmts.split_at(stmts.len() - 1);
        let mut last = last[0].clone();
        let mut ok = true;
        let mut parsed: Vec<(String, String, String)> = vec![];
        for d in decls {
            let dc = cs(d);
            let Some(dm) = finditer(&decl, &dc, 0, dc.len()).into_iter().next() else {
                ok = false;
                break;
            };
            parsed.push((st(group(&dc, &dm, 1)), st(group(&dc, &dm, 2)), st(group(&dc, &dm, 3))));
        }
        if !ok || parsed.len() < 2 {
            continue;
        }
        // Each local read exactly once, by the last statement, and by no later initialiser; values pure.
        for (i, (_, n, e)) in parsed.iter().enumerate() {
            if !pure(e) || count_word(&last, n) != 1 || parsed[i + 1..].iter().any(|(_, _, e2)| count_word(e2, n) > 0) {
                ok = false;
                break;
            }
        }
        if !ok || last.starts_with("return") {
            continue;
        }
        for (t, n, e) in &parsed {
            let lc = cs(&last);
            let w = finditer(&re(&format!(r"\b{n}\b")), &lc, 0, lc.len()).remove(0);
            let (a, b) = span(&w, 0);
            last = format!("{}(({t}) ({e})){}", st(&lc[..a]), st(&lc[b..]));
        }
        let (a, b) = span(&m, 0);
        let mut text = source.to_vec();
        text.splice(a..b, format!("{last};").chars());
        out.push((cs(FAMILY), text));
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "block_initializer_run_inline.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_a_run_of_block_locals_into_their_one_reader() {
        let src = cs("void f(s16 w, s16 h, s32 *p) {\n    { u32 a = ((w << 2) - 4) << 12;\n      u32 b = (h << 2) - 4;\n      p[1] = a | b; }\n}\n");
        let res = variants(&src, &cs("f"));
        assert_eq!(res.len(), 1);
        let t: String = res[0].1.iter().collect();
        assert!(t.contains("p[1] = ((u32) (((w << 2) - 4) << 12)) | ((u32) ((h << 2) - 4));"), "{t}");
    }

    #[test]
    fn leaves_a_block_whose_local_is_read_twice() {
        let src = cs("void f(s16 w, s32 *p) {\n    { u32 a = w << 2;\n      u32 b = a + 1;\n      p[1] = a | b; }\n}\n");
        assert!(variants(&src, &cs("f")).is_empty());
    }
}
