//! offset_pointer_sink: a pointer local set as another pointer plus or minus a constant (`p = q - 0x34;`), sunk past
//! the independent statements after it to just above its first use.
//!
//! The case (SN64 GCC 2.8.1, `-O2`, a 1,060-instruction N64 frame update, 680 -> 470): m2c set `temp_s0 = var_s0_4 -
//! 0x34;` right after the call that consumed `var_s0_4`, above three byte copies between two globals; the target's
//! `addiu $s0, $s0, -0x34` sits among the copies' loads, where the statement sunk to its first use puts it. The copies
//! were written through one-member struct casts (`((struct { u8 r; ... } *)&G)->r`), which `statement_slide` cannot
//! read as records, so it offered no move. This family only reads names: a statement it passes must not mention the
//! pointer or assign its base, and must be a one-line statement at the same depth.
use super::csource::find;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "offset_pointer_sink",
    families: &["offset_pointer_sink"],
    needs: &["source", "name"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "offset_pointer_sink";
const LIMIT: usize = 4;

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn is_ident(t: &str) -> bool {
    !t.is_empty() && !t.chars().next().unwrap().is_ascii_digit() && t.chars().all(is_ident_char)
}

fn is_number(t: &str) -> bool {
    let t = t.trim();
    if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        !h.is_empty() && h.chars().all(|c| c.is_ascii_hexdigit())
    } else {
        !t.is_empty() && t.chars().all(|c| c.is_ascii_digit())
    }
}

fn mentions(text: &str, word: &str) -> bool {
    let b = text.as_bytes();
    let mut at = 0;
    while let Some(i) = text[at..].find(word) {
        let s = at + i;
        let e = s + word.len();
        if (s == 0 || !is_ident_char(b[s - 1] as char)) && (e >= b.len() || !is_ident_char(b[e] as char)) {
            return true;
        }
        at = e;
    }
    false
}

/// Does `line` assign `name` (`name =`, `name +=`, `name++`, `++name`, ...)?
fn assigns(line: &str, name: &str) -> bool {
    let b = line.as_bytes();
    let mut at = 0;
    while let Some(i) = line[at..].find(name) {
        let s = at + i;
        let e = s + name.len();
        at = e;
        if (s > 0 && is_ident_char(b[s - 1] as char)) || (e < b.len() && is_ident_char(b[e] as char)) {
            continue;
        }
        let rest = line[e..].trim_start();
        let pre = line[..s].trim_end();
        if (rest.starts_with('=') && !rest.starts_with("==")) || rest.starts_with("++") || rest.starts_with("--")
            || pre.ends_with("++") || pre.ends_with("--")
            || ["+=", "-=", "*=", "/=", "|=", "&=", "^=", "<<=", ">>="].iter().any(|op| rest.starts_with(op))
        {
            return true;
        }
    }
    false
}

fn balanced(line: &str) -> bool {
    let mut d = 0i32;
    for c in line.chars() {
        match c {
            '{' | '(' => d += 1,
            '}' | ')' => {
                d -= 1;
                if d < 0 {
                    return false;
                }
            }
            _ => {}
        }
    }
    d == 0
}

/// `p = q - K;` / `p = q + K;` / `p = (T) q - K;`: (p, q).
fn offset_set(t: &str) -> Option<(String, String)> {
    let t = t.strip_suffix(';')?.trim();
    let eq = t.find(" = ")?;
    let p = t[..eq].trim();
    if !is_ident(p) {
        return None;
    }
    let mut rhs = t[eq + 3..].trim();
    if rhs.starts_with('(') {
        let close = rhs.find(')')?;
        rhs = rhs[close + 1..].trim();
    }
    let op = rhs.find(" - ").or_else(|| rhs.find(" + "))?;
    let (q, k) = (rhs[..op].trim(), rhs[op + 3..].trim());
    (is_ident(q) && is_number(k) && q != p).then(|| (p.to_string(), q.to_string()))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((s, e)) = find(source, name) else { return vec![] };
    let src: String = source.iter().collect();
    let pre: String = source[..s].iter().collect();
    let text: String = source[s..e.min(source.len())].iter().collect();
    let post: String = source[e.min(source.len())..].iter().collect();
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    for i in 0..lines.len() {
        let line = lines[i];
        let indent = line.len() - line.trim_start().len();
        let Some((p, q)) = offset_set(line.trim()) else { continue };
        // walk the independent statements after it at the same depth
        let mut j = i + 1;
        while j < lines.len() {
            let l = lines[j];
            let t = l.trim();
            let li = l.len() - l.trim_start().len();
            if t.is_empty() || li != indent || !t.ends_with(';') || !balanced(t) || t.starts_with("return")
                || t.starts_with("goto") || t.starts_with("break") || t.starts_with("continue")
                || mentions(t, &p) || assigns(t, &q)
            {
                break;
            }
            j += 1;
        }
        if j == i + 1 || j >= lines.len() || !mentions(lines[j], &p) {
            continue; // nothing to pass, or the run ends before the first use
        }
        let mut child: Vec<&str> = lines.clone();
        let moved = child.remove(i);
        child.insert(j - 1, moved);
        let whole = format!("{pre}{}{post}", child.concat());
        if whole != src {
            out.push((cs(FAMILY), cs(&whole)));
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "offset_pointer_sink.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    const SRC: &str = "void f(void) {\n    u8 *a;\n    u8 *b;\n    a = (u8 *)&G + 4;\n    g(a);\n    b = a - 0x34;\n    ((struct { u8 r; u8 g; } *)&D)->r = ((struct { u8 r; u8 g; } *)&S)->r;\n    ((struct { u8 r; u8 g; } *)&D)->g = ((struct { u8 r; u8 g; } *)&S)->g;\n    *(f32 *)(b + 0x24) += 1.0f;\n}\n";

    #[test]
    fn sinks_the_offset_pointer_to_its_first_use() {
        let k = kids(SRC);
        assert_eq!(k.len(), 1, "{k:?}");
        assert!(k[0].contains("->g;\n    b = a - 0x34;\n    *(f32 *)(b + 0x24) += 1.0f;"), "{}", k[0]);
    }

    #[test]
    fn stops_at_a_statement_that_changes_the_base() {
        let src = SRC.replace("    ((struct { u8 r; u8 g; } *)&D)->r", "    a += 4;\n    ((struct { u8 r; u8 g; } *)&D)->r");
        assert!(kids(&src).is_empty());
    }

    #[test]
    fn already_beside_its_use_is_left_alone() {
        let src = "void f(void) {\n    u8 *b;\n    b = a - 0x34;\n    *b = 1;\n}\n";
        assert!(kids(src).is_empty());
    }
}
