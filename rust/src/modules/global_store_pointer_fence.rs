//! Rust-only repair: a store to a scalar global through a pointer local whose address is taken in a
//! `do { } while (0)` fence before the statement that precedes the store.
//!
//! `t = sMenuScreen; D = 1;` gives `lui sMenuScreen; lw; lui D; li; sw D` after the first scheduler, which keeps each
//! `lui` beside its use; the second scheduler, where every insn of the block has priority 1, keeps that order. The
//! target had `lui D` first. Written
//! `{ s32 *p_; do { p_ = &D; } while (0); t = sMenuScreen; *p_ = 1; }` the address is set behind the fence's loop
//! notes, which the first scheduler does not cross, so `lui D` leads; combine folds the `addiu` into the store's
//! `%lo`, and the pointer costs no instruction. A 5,800-instruction N64 menu handler (SN GCC 2.8.1 `-O2 -mfp64`):
//! 20 -> 0. (The loop-note barrier is inferred from the dumps' order, not checked in the compiler source.)
//!
//! One child per `G = E;` line whose global `G` is declared `extern T G;` (a scalar) and whose previous line in the
//! same block is a simple statement reading another global (`t = (s32) G2;`).
use super::integer_repair_support::{edit, view};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "global_store_pointer_fence",
    families: &["global_store_pointer_fence"],
    needs: &["source", "name"],
    order: 94,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "global_store_pointer_fence";
const LIMIT: usize = 32;
type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn ident(t: &str) -> bool {
    !t.is_empty()
        && t.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !t.chars().next().unwrap().is_ascii_digit()
}

/// The type of `extern T name;` in the source, a scalar declaration only.
fn extern_type(source: &str, name: &str) -> Option<String> {
    for line in source.lines() {
        let l = line.trim();
        let Some(rest) = l.strip_prefix("extern ") else { continue };
        let Some(decl) = rest.strip_suffix(';') else { continue };
        let decl = decl.trim();
        if let Some(ty) = decl.strip_suffix(name) {
            let ty = ty.trim_end();
            if ty.len() < decl.len() - name.len() && !ty.is_empty() && ty.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == ' ') {
                return Some(ty.to_string());
            }
        }
    }
    None
}

fn simple_statement(l: &str) -> bool {
    let l = l.trim();
    l.ends_with(';')
        && !l.contains('{')
        && !l.contains('}')
        && !l.starts_with("return")
        && !l.starts_with("goto")
        && !l.starts_with("break")
        && !l.starts_with("continue")
        && !l.starts_with("case")
        && l.contains('=')
}

/// The previous statement reads another global (`t = (s32) G2;`): its `lui` is the one the store's competes with.
fn reads_global(source: &str, prev: &str) -> bool {
    let Some((_, rhs)) = prev.split_once('=') else { return false };
    let mut r = rhs.trim().trim_end_matches(';').trim();
    if r.starts_with('(') {
        if let Some(k) = r.find(')') {
            r = r[k + 1..].trim();
        }
    }
    ident(r) && extern_type(source, r).is_some()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let t = &part.clean;
    let whole = s(source);
    let local = (0..)
        .map(|n| if n == 0 { "pg_".to_string() } else { format!("pg{n}_") })
        .find(|w| !whole.contains(w.as_str()))
        .unwrap();
    let (top, end) = (part.opening + 1, part.end.saturating_sub(1));
    // Line starts inside the body.
    let mut lines: Vec<(usize, usize)> = vec![];
    let mut start = top;
    for k in top..end {
        if t[k] == '\n' {
            lines.push((start, k));
            start = k + 1;
        }
    }
    let mut out = vec![];
    for w in 1..lines.len() {
        let (a, b) = lines[w];
        let line = s(&t[a..b]);
        let body = line.trim();
        let Some((lhs, rhs)) = body.split_once('=') else { continue };
        let g = lhs.trim();
        if rhs.starts_with('=') || !body.ends_with(';') || body.contains('{') || body.contains('}') || !ident(g) {
            continue;
        }
        let Some(ty) = extern_type(&whole, g) else { continue };
        let (pa, pb) = lines[w - 1];
        let prev = s(&t[pa..pb]);
        if !simple_statement(&prev) || !reads_global(&whole, &prev) {
            continue;
        }
        let indent: String = prev.chars().take_while(|c| c.is_whitespace()).collect();
        if !line.starts_with(&indent) || line[indent.len()..].starts_with(char::is_whitespace) {
            continue;
        }
        let value = rhs.trim().trim_end_matches(';').trim();
        let head = format!("{indent}{{ {ty} *{local}; do {{ {local} = &{g}; }} while (0);\n");
        let store = format!("{indent}*{local} = {value}; }}");
        let child = edit(source, &[(pa, pa, cs(&head)), (a, b, cs(&store))]);
        out.push((cs(FAMILY), child));
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "global_store_pointer_fence.variants" => {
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
    fn takes_the_address_in_a_fence_before_the_previous_statement() {
        let src = "extern s32 D;\nextern s32 M;\nvoid f(void) {\n    s32 t;\n    t = M;\n    D = 1;\n    g(t);\n}\n";
        let res = variants(&cs(src), &cs("f"));
        assert_eq!(res.len(), 1, "{res:?}");
        assert_eq!(
            s(&res[0].1),
            "extern s32 D;\nextern s32 M;\nvoid f(void) {\n    s32 t;\n    { s32 *pg_; do { pg_ = &D; } while (0);\n    t = M;\n    *pg_ = 1; }\n    g(t);\n}\n"
        );
    }

    #[test]
    fn leaves_locals_and_block_starts() {
        let src = "extern s32 M;\nvoid f(void) {\n    s32 t;\n    if (x) {\n        D = 1;\n    }\n    t = M;\n    u = 1;\n    t = 2;\n    D = 1;\n}\n";
        assert!(variants(&cs(src), &cs("f")).is_empty());
    }
}
