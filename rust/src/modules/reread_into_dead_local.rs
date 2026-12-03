//! Rust-only repair: a global compared and then stored again, inside a block that ends in `return;`, read once into an
//! existing local of the global's type that the rest of the block never mentions.
//!
//! ```text
//! if (G == X) {                    if ((v = G) == X) {
//!     ...                    ->        ...
//!     S = G;                           S = v;
//! }                                }
//! ...                              ...
//! return;                          return;
//! ```
//!
//! The program is the same (the global is not written between the two reads, and the function returns before the
//! local is read again), but the read now lands in the local's long-lived pseudo register instead of a short temporary.
//! GCC's CSE keeps the longest-lived register of an equivalence class as its canonical copy, so a short temporary for
//! `G` lets a constant register that is equal to `X` on this path stand in for `G` in the store and the compare. In a
//! 5,800-instruction N64 menu handler (SN GCC 2.8.1) reading the inserted-high-score flag into the handler's pad-flag
//! local took the judge from 3100 to 3060: the game's `lw $a1` and `sw $a1` came back.
//!
//! The global is a plain identifier declared `extern TYPE G;` at file scope; the local is declared at the top of the
//! function as `TYPE v;` with the same type text, and its name does not appear anywhere in the enclosing block. The
//! store `= G;` must be inside the `if` body, and the body must not assign `G`. Each (site, local) gives one child.
use super::arm_flow_kit::matching;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::Edit;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "reread_into_dead_local",
    families: &["reread_into_dead_local"],
    needs: &["source", "name"],
    order: 98,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "reread_into_dead_local";
const LIMIT: usize = 24;

fn is_id(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn ident(s: &str) -> bool {
    let mut it = s.chars();
    matches!(it.next(), Some(c) if c.is_alphabetic() || c == '_') && it.all(is_id)
}

/// Every whole-word occurrence of `word` in `text[lo..hi]`.
fn word_hits(text: &[char], lo: usize, hi: usize, word: &[char]) -> Vec<usize> {
    let mut out = vec![];
    let n = word.len();
    let mut i = lo;
    while i + n <= hi {
        if text[i..i + n] == *word
            && (i == 0 || !is_id(text[i - 1]))
            && (i + n >= text.len() || !is_id(text[i + n]))
        {
            out.push(i);
            i += n;
        } else {
            i += 1;
        }
    }
    out
}

/// `TYPE name;` declarations (plain words only) between `lo` and `hi`, split on `;` at depth zero.
fn plain_decls(text: &[char], lo: usize, hi: usize) -> Vec<(String, String)> {
    let s: String = text[lo..hi].iter().collect();
    let mut out = vec![];
    for stmt in s.split(';') {
        let t = stmt.trim();
        let t = t.rsplit(['{', '}']).next().unwrap_or("").trim();
        if t.contains(|c: char| "=*[](),".contains(c)) {
            continue;
        }
        let words: Vec<&str> = t.split_whitespace().collect();
        if words.len() < 2 || !words.iter().all(|w| ident(w)) {
            continue;
        }
        if words.iter().any(|w| matches!(*w, "return" | "goto" | "case" | "static" | "else" | "do" | "struct" | "union")) {
            continue;
        }
        let ty = if words[0] == "extern" { words[1..words.len() - 1].join(" ") } else { words[..words.len() - 1].join(" ") };
        if ty.is_empty() {
            continue;
        }
        out.push((ty, words[words.len() - 1].to_string()));
    }
    out
}

/// The type text of `extern TYPE g;` at file scope (before `lo`), when declared exactly once.
fn extern_type(text: &[char], lo: usize, g: &str) -> Option<String> {
    let s: String = text[..lo].iter().collect();
    let mut hits = vec![];
    for line in s.lines() {
        let t = line.trim();
        if !t.starts_with("extern ") {
            continue;
        }
        let Some(body) = t.strip_suffix(';') else { continue };
        let words: Vec<&str> = body.split_whitespace().collect();
        if words.len() >= 3 && words[words.len() - 1] == g && words.iter().all(|w| ident(w)) {
            hits.push(words[1..words.len() - 1].join(" "));
        }
    }
    if hits.len() == 1 { hits.pop() } else { None }
}

const WORD: &[&str] = &["s32", "u32", "int", "unsigned int", "signed int", "unsigned", "long", "unsigned long"];

/// Two type texts for the same 32-bit integer: the reread keeps every value either way.
fn same_word(a: &str, b: &str) -> bool {
    a == b || (WORD.contains(&a) && WORD.contains(&b))
}

/// The innermost `{` that encloses `at` (between `lo` and `at`).
fn enclosing_open(clean: &[char], lo: usize, at: usize) -> Option<usize> {
    let mut depth = 0i32;
    let mut i = at;
    while i > lo {
        i -= 1;
        match clean[i] {
            '}' => depth += 1,
            '{' => {
                if depth == 0 {
                    return Some(i);
                }
                depth -= 1;
            }
            _ => {}
        }
    }
    None
}

fn skip_ws(clean: &[char], mut i: usize, hi: usize) -> usize {
    while i < hi && clean[i].is_whitespace() {
        i += 1;
    }
    i
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let open = part.opening;
    let Some(close) = matching(clean, open) else { return vec![] };
    // locals: the declarations before the first statement that is not one
    let locals = plain_decls(clean, open + 1, close);
    let mut out = vec![];
    let key: Vec<char> = cs("if (");
    let mut i = open + 1;
    while i + key.len() < close && out.len() < LIMIT {
        if clean[i..i + key.len()] != *key || (i > 0 && is_id(clean[i - 1])) {
            i += 1;
            continue;
        }
        let site = i;
        i += 1;
        // `if (G == ` with G an identifier
        let g0 = site + key.len();
        let mut g1 = g0;
        while g1 < close && is_id(clean[g1]) {
            g1 += 1;
        }
        if g1 == g0 {
            continue;
        }
        let g: String = clean[g0..g1].iter().collect();
        if !ident(&g) || clean.get(g1..g1 + 4) != Some(&cs(" == ")[..]) {
            continue;
        }
        let paren = site + key.len() - 1;
        let Some(pclose) = matching(clean, paren) else { continue };
        let b = skip_ws(clean, pclose + 1, close);
        if b >= close || clean[b] != '{' {
            continue;
        }
        let Some(bend) = matching(clean, b) else { continue };
        let gw = cs(&g);
        // the body stores `= G;` and never assigns G
        let mut store = None;
        let mut bad = false;
        for h in word_hits(clean, b, bend, &gw) {
            let before: String = clean[b..h].iter().collect();
            let bt = before.trim_end();
            let after = skip_ws(clean, h + gw.len(), bend);
            if bt.ends_with('=') && !bt.ends_with("==") && !bt.ends_with("!=") && after < bend && clean[after] == ';' {
                if store.is_none() {
                    store = Some(h);
                }
            } else {
                let a2 = skip_ws(clean, h + gw.len(), bend);
                if a2 < bend && (clean[a2] == '=' && clean.get(a2 + 1) != Some(&'=')) {
                    bad = true;
                }
                if a2 + 1 < bend && ((clean[a2] == '+' && clean[a2 + 1] == '+') || (clean[a2] == '-' && clean[a2 + 1] == '-')) {
                    bad = true;
                }
            }
        }
        let Some(store) = store else { continue };
        if bad {
            continue;
        }
        // the enclosing block ends in `return;`
        let Some(eo) = enclosing_open(clean, open, site) else { continue };
        if eo == open {
            continue;
        }
        let Some(ec) = matching(clean, eo) else { continue };
        let tail: String = clean[eo + 1..ec].iter().collect();
        if !tail.trim_end().ends_with("return;") || ["goto", "break", "continue"].iter().any(|w| !word_hits(clean, eo, ec, &cs(w)).is_empty()) {
            continue;
        }
        let Some(ty) = extern_type(clean, open, &g) else { continue };
        // longest-lived first: the locals the function names most often
        let mut ranked: Vec<(usize, &String)> = locals
            .iter()
            .filter(|(lty, lname)| *lname != g && same_word(lty, &ty))
            .map(|(_, lname)| (word_hits(clean, open, close, &cs(lname)).len(), lname))
            .collect();
        ranked.sort_by(|a, b| b.0.cmp(&a.0));
        for (_, lname) in ranked {
            if !word_hits(clean, eo, ec, &cs(lname)).is_empty() {
                continue;
            }
            let edits: Vec<Edit> = vec![
                (g0, g1, cs(&format!("({} = {})", lname, g))),
                (store, store + gw.len(), cs(lname)),
            ];
            let child = edit(source, &edits);
            if child != source {
                out.push((cs(FAMILY), child));
                if out.len() >= LIMIT {
                    break;
                }
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "reread_into_dead_local.variants" => {
            let v = variants(&super::fmt::text(a[0]), &super::fmt::text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn the_reread_lands_in_the_local() {
        let out = texts("extern s32 gFlag;\nextern s32 sSel;\nvoid f(void) {\n    s32 pad;\n    pad = 0;\n    if (h == 1) {\n        if (gFlag == h) {\n            sSel = gFlag;\n        }\n        g(0);\n        return;\n    }\n    use(pad);\n}\n");
        assert_eq!(out.len(), 1);
        assert_eq!(
            out[0],
            "extern s32 gFlag;\nextern s32 sSel;\nvoid f(void) {\n    s32 pad;\n    pad = 0;\n    if (h == 1) {\n        if ((pad = gFlag) == h) {\n            sSel = pad;\n        }\n        g(0);\n        return;\n    }\n    use(pad);\n}\n"
        );
    }

    #[test]
    fn other_shapes_stay() {
        // no return at the end of the block
        assert!(texts("extern s32 g;\nvoid f(void) {\n    s32 v;\n    if (k) {\n        if (g == 1) {\n            s = g;\n        }\n    }\n    use(v);\n}\n").is_empty());
        // the local is read in the block
        assert!(texts("extern s32 g;\nvoid f(void) {\n    s32 v;\n    if (k) {\n        if (g == 1) {\n            s = g;\n        }\n        use(v);\n        return;\n    }\n}\n").is_empty());
        // a narrower type
        assert!(texts("extern u8 g;\nvoid f(void) {\n    s32 v;\n    if (k) {\n        if (g == 1) {\n            s = g;\n        }\n        return;\n    }\n}\n").is_empty());
        // the body writes the global
        assert!(texts("extern s32 g;\nvoid f(void) {\n    s32 v;\n    if (k) {\n        if (g == 1) {\n            g = 2;\n            s = g;\n        }\n        return;\n    }\n}\n").is_empty());
    }
}
