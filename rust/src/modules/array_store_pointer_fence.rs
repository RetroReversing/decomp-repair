//! Rust-only repair: a store to an array element written through a block-scoped pointer to the array, plain and
//! inside a `do { } while (0)` fence: `a[2] = E;` as `do { T *p = a; p[2] = E; } while (0);`.
//!
//! The pointer is a new pseudo set just before the store; inside a fence its set and the store sit between the
//! loop notes the first scheduler does not cross, so the address build no longer moves up among the statements
//! before it, and cse's equivalence for the array base ends at the fence. In a 2,500-instruction N64 particle and
//! display-list builder (SN GCC 2.8.1 `-O2`) `translation[2] = -15000.0f;` written
//! `do { f32 *t = translation; t[2] = (-15000.0f); } while (0);` took 265 off (the plain block was the step before).
//! (The scheduler barrier is inferred from the dumps' order, not checked in the compiler source.)
use super::body_line_support::{body, declared, fresh, indent, is_ident, Body};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "array_store_pointer_fence",
    families: &["array_store_pointer_fence"],
    needs: &["source", "name"],
    order: 94,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "array_store_pointer_fence";
const LIMIT: usize = 48;
type Text = Vec<char>;

/// `a[k] = E;` as a whole line: the array, the index text and the value text.
fn element_store(line: &str) -> Option<(String, String, String)> {
    let t = line.trim();
    let body = t.strip_suffix(';')?;
    if body.contains('{') || body.contains('}') || body.contains(';') {
        return None;
    }
    let open = body.find('[')?;
    let a = body[..open].trim();
    if !is_ident(a) {
        return None;
    }
    let close = body[open..].find(']')? + open;
    let index = body[open + 1..close].trim();
    let rest = body[close + 1..].trim_start();
    let value = rest.strip_prefix('=')?;
    if value.starts_with('=') || index.is_empty() || index.contains('[') {
        return None;
    }
    Some((a.to_string(), index.to_string(), value.trim().to_string()))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(b) = body(source, name) else { return vec![] };
    let mut out = vec![];
    for k in b.first..b.last {
        let Some((a, index, value)) = element_store(&b.lines[k]) else { continue };
        let Some((ty, true)) = declared(&b.lines, &a) else { continue };
        let ptr = fresh(&b.lines, "t");
        let ind = indent(&b.lines[k]);
        let star = if ty.ends_with('*') { "*" } else { " *" };
        for fence in [true, false] {
            let inner = format!("{ty}{star}{ptr} = {a}; {ptr}[{index}] = {value};");
            let line = if fence { format!("{ind}do {{ {inner} }} while (0);") } else { format!("{ind}{{ {inner} }}") };
            let mut lines = b.lines.clone();
            lines[k] = line;
            out.push((cs(FAMILY), Body::join(&lines)));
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
        "array_store_pointer_fence.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(t: &[char]) -> String {
        t.iter().collect()
    }

    #[test]
    fn writes_the_store_through_a_fenced_pointer() {
        let src = "void f(void) {\n    f32 tr[3];\n    g(tr);\n    tr[2] = (-15000.0f);\n    g(tr);\n}\n";
        let res: Vec<String> = variants(&cs(src), &cs("f")).iter().map(|(_, t)| s(t)).collect();
        assert_eq!(
            res,
            vec![
                "void f(void) {\n    f32 tr[3];\n    g(tr);\n    do { f32 *t = tr; t[2] = (-15000.0f); } while (0);\n    g(tr);\n}\n".to_string(),
                "void f(void) {\n    f32 tr[3];\n    g(tr);\n    { f32 *t = tr; t[2] = (-15000.0f); }\n    g(tr);\n}\n".to_string(),
            ]
        );
    }

    #[test]
    fn leaves_pointers_and_compares() {
        let src = "void f(f32 *p) {\n    f32 tr[3];\n    p[2] = 1.0f;\n    tr[1] == 2;\n}\n";
        assert!(variants(&cs(src), &cs("f")).is_empty());
    }
}
