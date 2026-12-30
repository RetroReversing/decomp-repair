//! store_copy_reread: a local m2c set from a value just before storing that value (`v = a & 0xFF; *p = a;`), written
//! as the read-back of the store the game made (`*p = a; v = *p;`).
//!
//! m2c sees the compiler reuse the stored register and names it as a copy of the source value, with the narrow
//! type's mask. IDO 7.1 builds the two differently: on a C++ N64 game's 71-instruction state setter (`-O2 -mips2
//! -G 0`) the target loads a `u8` parameter from its home slot into `$t6`, stores `$t6` and masks it into `$a1` for the
//! compare and the later call; the copy-first spelling put the load in `$a1` and the mask in `$t6` (four register
//! rows, 20). Storing first and reading the field back gave the target's registers (20 -> 0). Hypothesis: the
//! read-back is a separate value number that IDO's allocator colours after the stored one. Offered for every such
//! adjacent pair, with and without the copy's mask kept.
use super::{cs, RustRepairMeta};

const FAMILY: &str = "store_copy_reread";
const LIMIT: usize = 8;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

fn ident(s: &str) -> bool {
    !s.is_empty()
        && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !s.chars().next().unwrap().is_ascii_digit()
}

/// `v = SRC;` or `v = SRC & MASK;`: (v, SRC).
fn copy(line: &str) -> Option<(&str, &str)> {
    let body = line.trim().strip_suffix(';')?;
    let (lhs, rhs) = body.split_once(" = ")?;
    let lhs = lhs.trim();
    if !ident(lhs) {
        return None;
    }
    let rhs = rhs.trim();
    let src = match rhs.split_once(" & ") {
        Some((a, m)) => {
            let m = m.trim();
            if !(m.starts_with("0x") || m.chars().all(|c| c.is_ascii_digit())) {
                return None;
            }
            a.trim()
        }
        None => rhs,
    };
    let src = src.strip_prefix('(').and_then(|s| s.strip_suffix(')')).unwrap_or(src);
    ident(src).then_some((lhs, src))
}

/// `DEST = SRC;` with DEST a memory access (`*p`, `p->f`, `p[i]`, a cast deref): DEST.
fn store<'a>(line: &'a str, src: &str) -> Option<&'a str> {
    let body = line.trim().strip_suffix(';')?;
    let (lhs, rhs) = body.split_once(" = ")?;
    if rhs.trim() != src {
        return None;
    }
    let lhs = lhs.trim();
    let memory = lhs.starts_with('*') || lhs.contains("->") || lhs.ends_with(']');
    (memory && !lhs.contains(src)).then_some(lhs)
}

/// `(family, child)`: each adjacent `v = a [& M]; DEST = a;` rewritten as `DEST = a; v = DEST;` (and once keeping
/// the mask, `v = DEST & M;`), at most `LIMIT`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let text: String = source.iter().collect();
    let name: String = name.iter().collect();
    let Some(head) = text.find(&format!("{name}(")) else { return vec![] };
    let Some(open) = text[head..].find('{').map(|p| p + head) else { return vec![] };
    let mut starts = vec![];
    let mut at = open;
    while let Some(p) = text[at..].find('\n') {
        starts.push(at + p + 1);
        at += p + 1;
    }
    let mut out = vec![];
    for w in starts.windows(3) {
        let (a, b, c) = (w[0], w[1], w[2]);
        let first = &text[a..b];
        let second = &text[b..c];
        let Some((v, src)) = copy(first) else { continue };
        let Some(dest) = store(second, src) else { continue };
        if dest.contains(v) {
            continue;
        }
        let indent: String = first.chars().take_while(|c| c.is_whitespace()).collect();
        let mask = first.trim().strip_suffix(';').and_then(|b| b.split_once(" & ")).map(|(_, m)| m.trim().to_string());
        // a second read of a volatile is another access to the hardware
        if dest.contains("volatile") {
            continue;
        }
        // without its mask the read-back is the same value only when the mask is a narrow type's own
        let narrow = mask.as_deref().map_or(true, |m| matches!(m.to_ascii_uppercase().as_str(), "0XFF" | "0XFFFF" | "255" | "65535"));
        let mut reads = if narrow { vec![format!("{indent}{v} = {dest};\n")] } else { vec![] };
        if let Some(m) = mask {
            reads.push(format!("{indent}{v} = {dest} & {m};\n"));
        }
        for read in reads {
            let child = format!("{}{}{}{}", &text[..a], second, read, &text[c..]);
            out.push((cs(FAMILY), cs(&child)));
            if out.len() >= LIMIT {
                return out;
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "store_copy_reread.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn reads_the_stored_field_back() {
        let src = "void f(u8 *arg0, u8 arg1) {\n  u8 v;\n  v = arg1 & 0xFF;\n  *arg0 = arg1;\n  if (v == 1) {\n    g();\n    v = *arg0;\n  }\n  h(arg0, v);\n}\n";
        let out = one(src);
        assert_eq!(out.len(), 2);
        assert!(out.contains(
            &"void f(u8 *arg0, u8 arg1) {\n  u8 v;\n  *arg0 = arg1;\n  v = *arg0;\n  if (v == 1) {\n    g();\n    v = *arg0;\n  }\n  h(arg0, v);\n}\n"
                .to_string()
        ));
    }

    #[test]
    fn needs_the_same_value_stored_to_memory() {
        assert!(one("void f(u8 *p, u8 a) {\n  u8 v;\n  v = a;\n  b = a;\n}\n").is_empty());
        assert!(one("void f(u8 *p, u8 a) {\n  u8 v;\n  v = a;\n  *p = c;\n}\n").is_empty());
        assert!(one("void f(u8 *p, u8 a) {\n  u8 v;\n  v = a;\n  p[v] = a;\n}\n").is_empty());
    }
}
