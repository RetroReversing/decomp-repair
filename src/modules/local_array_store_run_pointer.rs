//! Rust-only repair: a run of stores to constant elements of one local array (`v[1] = a; v[2] = b; v[0] = c;`, or
//! m2c's `M2C_FIELD(v, f32 *, 4) = a;`), written through one pointer to the array declared in a block around the run:
//! `{ f32 *out = v; out[1] = a; out[2] = b; out[0] = c; }`.
//!
//! Why (SN64 GCC 2.8.1 `-O2 -mfp64`, a 677-instruction N64 camera update: this edit alone took m2c's source from 14196
//! to 13456, and with the rest of a rewrite it reached 7020):
//! the game transformed a vector by a 3x3 matrix with a small inline helper whose output was an `f32 *` to a stack
//! array. The target stores the second and third results through a register holding the array's address
//! (`addiu $v1, $sp, 0x10; swc1 $f1, 4($v1); ... swc1 $f3, 8($v1)`), the first one straight off `$sp` (combine folds
//! the pointer into a store at offset 0 only), and reads the array back from the stack afterwards instead of reusing
//! the stored registers (a store through a pointer is no frame reference cse can match with `v[1]`). Written as the
//! array's own elements every store is `$sp`-relative and the reads are folded away: 41 differing rows in each of the
//! two transforms. A block-scoped pointer local gives exactly the inline helper's code (checked: the same score as the
//! helper, the same instructions in both places).
//!
//! Offered for each local array (`T name[N];` declared in the function) with at least two stores to constant
//! elements in one run at one brace depth: the stores at most `GAP` plain statements apart, no label, `goto`,
//! `return`, declaration or other use of the array between them. One child per run (up to `LIMIT`) and, when there
//! are several, one with every run.
use super::body_line_support::{body, declared, delta, fresh, has_ident, indent, is_ident, Body};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "local_array_store_run_pointer",
    families: &["local_array_store_run_pointer"],
    needs: &["source", "name"],
    order: 101,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "local_array_store_run_pointer";
const LIMIT: usize = 8;
const GAP: usize = 3;
type Text = Vec<char>;

fn element_size(ty: &str) -> Option<usize> {
    match ty {
        "f32" | "s32" | "u32" | "int" | "float" | "unsigned int" | "M2C_UNK" | "M2C_UNK32" => Some(4),
        "s16" | "u16" | "short" | "unsigned short" | "M2C_UNK16" => Some(2),
        "s8" | "u8" | "char" | "unsigned char" | "M2C_UNK8" => Some(1),
        "f64" | "double" | "s64" | "u64" => Some(8),
        _ => None,
    }
}

fn int_literal(t: &str) -> Option<usize> {
    let t = t.trim();
    if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        return usize::from_str_radix(h, 16).ok();
    }
    if t.len() > 1 && t.starts_with('0') {
        return None;
    }
    t.parse().ok()
}

/// The value text after a leading `=` (not `==`) of the rest of a store statement ending in `;`.
fn value_after(rest: &str) -> Option<String> {
    let rest = rest.trim_start();
    let v = rest.strip_prefix('=')?;
    if v.starts_with('=') {
        return None;
    }
    let v = v.trim().strip_suffix(';')?.trim();
    if v.is_empty() || v.contains(';') {
        return None;
    }
    Some(v.to_string())
}

/// A whole-line store to element `k` of array `a` (element type `ty`): `a[k] = E;` or `M2C_FIELD(a, ty *, off) = E;`.
fn element_store(line: &str, a: &str, ty: &str) -> Option<(usize, String)> {
    let t = line.trim();
    if t.contains('{') || t.contains('}') {
        return None;
    }
    if let Some(r) = t.strip_prefix(a) {
        let r = r.trim_start().strip_prefix('[')?;
        let close = r.find(']')?;
        let k = int_literal(&r[..close])?;
        return Some((k, value_after(&r[close + 1..])?));
    }
    let r = t.strip_prefix("M2C_FIELD(")?;
    let close = r.find(')')?;
    let args: Vec<&str> = r[..close].split(',').map(str::trim).collect();
    if args.len() != 3 || args[0] != a {
        return None;
    }
    let pty = args[1].strip_suffix('*')?.trim();
    if pty != ty {
        return None;
    }
    let size = element_size(ty)?;
    let off = int_literal(args[2])?;
    if off % size != 0 {
        return None;
    }
    Some((off / size, value_after(&r[close + 1..])?))
}

/// A statement that may sit between two stores of a run: one plain line, no braces, labels, jumps or declarations.
fn plain_statement(line: &str) -> bool {
    let t = line.trim();
    if t.is_empty() || t.starts_with("//") || t.starts_with("/*") {
        return t.is_empty();
    }
    if !t.ends_with(';') || t.contains('{') || t.contains('}') {
        return false;
    }
    let first: String = t.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
    if matches!(first.as_str(), "goto" | "return" | "break" | "continue" | "case" | "default") {
        return false;
    }
    // a declaration (`f32 x;`, `f32 x = e;`, `T *p = q;`) starts with a type name followed by another word or a `*`
    let rest = t[first.len()..].trim_start();
    let declares = !first.is_empty()
        && (rest.starts_with('*') && !rest.starts_with("*=")
            || rest.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_'));
    !declares
}

/// The local arrays of the body: (name, element type).
fn local_arrays(b: &Body) -> Vec<(String, String)> {
    let mut out = vec![];
    for line in &b.lines[b.first..b.last] {
        let t = line.trim();
        let Some(decl) = t.strip_suffix(';') else { continue };
        if decl.contains('=') || decl.contains('(') || decl.contains(',') || !decl.ends_with(']') {
            continue;
        }
        let Some(open) = decl.find('[') else { continue };
        let head = decl[..open].trim();
        let Some(sp) = head.rfind(|c: char| c == ' ' || c == '*') else { continue };
        let name = head[sp + 1..].trim();
        if !is_ident(name) || head[..sp + 1].contains('*') {
            continue;
        }
        let Some((ty, true)) = declared(&b.lines[b.first..b.last], name) else { continue };
        if element_size(&ty).is_none() || out.iter().any(|(n, _): &(String, String)| n == name) {
            continue;
        }
        out.push((name.to_string(), ty));
    }
    out
}

/// Runs of element stores to `a`: (first line, last line, the store lines with their index and value).
fn runs(b: &Body, a: &str, ty: &str) -> Vec<(usize, usize, Vec<(usize, usize, String)>)> {
    let mut out = vec![];
    let mut cur: Vec<(usize, usize, String)> = vec![];
    let mut gap = 0;
    let flush = |cur: &mut Vec<(usize, usize, String)>, out: &mut Vec<(usize, usize, Vec<(usize, usize, String)>)>| {
        if cur.len() >= 2 {
            out.push((cur[0].0, cur[cur.len() - 1].0, std::mem::take(cur)));
        } else {
            cur.clear();
        }
    };
    for k in b.first..b.last {
        let line = &b.lines[k];
        if let Some((idx, value)) = element_store(line, a, ty) {
            cur.push((k, idx, value));
            gap = 0;
            continue;
        }
        if !cur.is_empty() && plain_statement(line) && delta(line) == 0 && gap < GAP && !has_ident(line, a) {
            if !line.trim().is_empty() {
                gap += 1;
            }
            continue;
        }
        flush(&mut cur, &mut out);
        gap = 0;
    }
    flush(&mut cur, &mut out);
    out
}

fn rewrite(lines: &mut Vec<String>, run: &(usize, usize, Vec<(usize, usize, String)>), ty: &str, a: &str, ptr: &str) {
    let (first, last, stores) = run;
    for (k, idx, value) in stores {
        lines[*k] = format!("{}{ptr}[{idx}] = {value};", indent(&lines[*k]));
    }
    let ind = indent(&lines[*first]);
    lines[*last] = format!("{}\n{ind}}}", lines[*last]);
    lines[*first] = format!("{ind}{{\n{ind}{ty} *{ptr} = {a};\n{}", lines[*first]);
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(b) = body(source, name) else { return vec![] };
    let mut out = vec![];
    for (a, ty) in local_arrays(&b) {
        let found = runs(&b, &a, &ty);
        if found.is_empty() {
            continue;
        }
        let ptr = fresh(&b.lines, "out");
        for run in &found {
            let mut lines = b.lines.clone();
            rewrite(&mut lines, run, &ty, &a, &ptr);
            out.push((cs(FAMILY), cs(&lines.join("\n"))));
            if out.len() >= LIMIT {
                return out;
            }
        }
        if found.len() > 1 {
            let mut lines = b.lines.clone();
            for run in found.iter().rev() {
                rewrite(&mut lines, run, &ty, &a, &ptr);
            }
            out.push((cs(FAMILY), cs(&lines.join("\n"))));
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
        "local_array_store_run_pointer.variants" => {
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

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).iter().map(|(_, t)| s(t)).collect()
    }

    #[test]
    fn writes_a_transform_run_through_one_pointer() {
        let src = "void f(void) {\n    f32 sp10[3];\n    f32 t;\n    M2C_FIELD(sp10, f32 *, 4) = (f32) (a * m[3]);\n    t = a * m[0];\n    M2C_FIELD(sp10, f32 *, 8) = (f32) (a * m[6]);\n    sp10[0] = t;\n    g(sp10);\n}\n";
        assert_eq!(
            run(src),
            vec!["void f(void) {\n    f32 sp10[3];\n    f32 t;\n    {\n    f32 *out = sp10;\n    out[1] = (f32) (a * m[3]);\n    t = a * m[0];\n    out[2] = (f32) (a * m[6]);\n    out[0] = t;\n    }\n    g(sp10);\n}\n".to_string()]
        );
    }

    #[test]
    fn offers_each_run_and_all_of_them() {
        let src = "void f(void) {\n    f32 v[3];\n    v[1] = a;\n    v[2] = b;\n    g(v);\n    v[0] = c;\n    v[1] = d;\n}\n";
        let res = run(src);
        assert_eq!(res.len(), 3);
        assert!(res[0].contains("{\n    f32 *out = v;\n    out[1] = a;\n    out[2] = b;\n    }\n    g(v);\n    v[0] = c;"));
        assert!(res[1].contains("g(v);\n    {\n    f32 *out = v;\n    out[0] = c;\n    out[1] = d;\n    }\n}"));
        assert!(res[2].contains("out[2] = b;\n    }\n    g(v);\n    {\n    f32 *out = v;\n    out[0] = c;"));
    }

    #[test]
    fn leaves_single_stores_globals_and_blocks() {
        assert!(run("void f(void) {\n    f32 v[3];\n    v[1] = a;\n    g(v);\n}\n").is_empty());
        assert!(run("void f(void) {\n    g[1] = a;\n    g[2] = b;\n}\n").is_empty());
        assert!(run("void f(void) {\n    f32 v[3];\n    v[1] = a;\n    if (x) { y = 1; }\n    v[2] = b;\n}\n").is_empty());
        assert!(run("void f(void) {\n    f32 v[3];\n    v[i] = a;\n    v[2] = b;\n}\n").is_empty());
        assert!(run("void f(void) {\n    f32 v[3];\n    M2C_FIELD(v, s32 *, 4) = a;\n    v[2] = b;\n}\n").is_empty());
    }
}
