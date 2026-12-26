//! body_as_inline_helper: the whole function as a `static inline` helper of the same parameters that the function calls.
//!
//! ```text
//! void f(R *r, f32 a, f32 b) { BODY }    ->    static inline void __body(R *r, f32 a, f32 b) { BODY }
//!                                              void f(R *r, f32 a, f32 b) { __body(r, a, b); }
//! ```
//!
//! For a function that differs in its prologue only: a parameter kept across calls is copied (`mtc1 $a2, $f22`) on the
//! other side of a constant set there. GCC 2.7.2's scheduler skips the parameter copies that open the first block, but
//! only up to the first note, and a parameter read once leaves one where combine merged its copy into the read. The
//! copies after it are scheduled like any statement and end up last. An inlined body has its copies after the notes.
//! The target tells: a constant (`mtc1 $zero, $fN`, `lui`) set in the first instructions after a parameter's copy, with
//! no branch or call in between. Case: KMC GCC 2.7.2 -O2, 172 instructions: 265 -> 0, thirty other spellings no better.
use super::c_tree::{each_expr, read, E};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "body_as_inline_helper";
const HELPER: &str = "__inline_body";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header", "asm"],
    order: 230,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

/// A parameter copied into a kept register, then a constant set, in the first block of the target.
fn copied_before_constant(asm: &str) -> bool {
    let mut copied = false;
    let mut seen = 0;
    for line in asm.lines() {
        // `/* offset address word */  op  operands`
        let code = line.rsplit("*/").next().unwrap_or("").trim();
        let mut parts = code.split_whitespace();
        let Some(op) = parts.next() else { continue };
        if op.ends_with(':') || op.starts_with('.') || op.starts_with("glabel") || op.starts_with('#') {
            continue;
        }
        let rest: String = parts.collect();
        let operands: Vec<&str> = rest.split(',').collect();
        seen += 1;
        if op.starts_with('b') || op.starts_with('j') || seen > 40 {
            return false;
        }
        let argument = |r: &str| matches!(r, "$a0" | "$a1" | "$a2" | "$a3" | "$4" | "$5" | "$6" | "$7");
        let kept = |r: &str| r.starts_with("$s") && r != "$sp" || r.starts_with("$fs") || r.starts_with("$f2") || r.starts_with("$f3");
        match (op, &operands[..]) {
            ("mtc1", [from, to]) if argument(from) && kept(to) => copied = true,
            ("move", [to, from]) if argument(from) && kept(to) => copied = true,
            ("addu" | "or" | "daddu", [to, from, "$zero"]) if argument(from) && kept(to) => copied = true,
            ("mtc1", [from, _]) if copied && !argument(from) => return true,
            ("lui" | "li", _) if copied => return true,
            _ => {}
        }
    }
    false
}

pub fn variants(source: &[char], name: &[char], header: &[char], asm: &str) -> Vec<(Text, Text)> {
    if !copied_before_constant(asm) {
        return vec![];
    }
    let name: String = name.iter().collect();
    let has = |w: &str| source.windows(w.len()).any(|x| x.iter().copied().eq(w.chars()));
    let Some((_, func)) = read(source, header, &name) else { return vec![] };
    // read once, a parameter leaves the note that stops the scheduler
    let mut once = false;
    for p in func.params.iter().rev().skip(1) {
        let mut reads = 0;
        each_expr(&func.body, &mut |e| reads += usize::from(matches!(e, E::Id(n) if *n == p.name)));
        once |= reads == 1;
    }
    if !once || func.params.len() < 2 || func.storage.contains("static") || has(HELPER) {
        return vec![];
    }
    let text: String = source[func.start..func.end].iter().collect();
    let Some(open) = text.find('{') else { return vec![] };
    let signature = &text[..open];
    let Some(at) = signature.find(&name) else { return vec![] };
    // an old-style definition declares its parameters behind the list
    if !signature.trim_end().ends_with(')') {
        return vec![];
    }
    let helper = format!("{}{HELPER}{}", &signature[..at], &signature[at + name.len()..]);
    let names: Vec<&str> = func.params.iter().map(|p| p.name.as_str()).collect();
    let answer = if func.ret.base == "void" && func.ret.ptr == 0 { "" } else { "return " };
    let new = format!("static inline {}{}\n\n{}{{\n    {answer}{HELPER}({});\n}}", helper, &text[open..], signature, names.join(", "));
    let mut out = source.to_vec();
    out.splice(func.start..func.end, new.chars());
    vec![(cs(FAMILY), out)]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "body_as_inline_helper.variants" {
        return None;
    }
    if a.len() < 4 {
        return Some("ni".into());
    }
    let asm: String = text(a[3]).into_iter().collect();
    let v = variants(&text(a[0]), &text(a[1]), &text(a[2]), &asm);
    Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ASM: &str = "addiu $sp, $sp, -0x40\nsdc1 $f22, 0x38($sp)\nmtc1 $a2, $f22\nmtc1 $zero, $f6\nsw $ra, 0x30($sp)\njal g\n";
    const SOURCE: &str = "s32 g(f32);\ns32 f(f32 *r, f32 a, f32 b) {\n    r[0] = a;\n    r[1] = 0.0f;\n    g(b);\n    return g(b * r[0]);\n}\n";

    #[test]
    fn the_body_goes_into_a_helper() {
        let out = variants(&cs(SOURCE), &cs("f"), &[], ASM);
        let text: String = out[0].1.iter().collect();
        assert!(text.contains("static inline s32 __inline_body(f32 *r, f32 a, f32 b) {\n    r[0] = a;"), "{text}");
        assert!(text.ends_with("}\n\ns32 f(f32 *r, f32 a, f32 b) {\n    return __inline_body(r, a, b);\n}\n"), "{text}");
        let out = variants(&cs(&SOURCE.replace("s32 f(", "void f(").replace("return g", "g")), &cs("f"), &[], ASM);
        let text: String = out[0].1.iter().collect();
        assert!(text.ends_with("{\n    __inline_body(r, a, b);\n}\n"), "{text}");
    }

    #[test]
    fn only_with_a_copy_before_a_constant_and_a_parameter_read_once() {
        assert!(variants(&cs(SOURCE), &cs("f"), &[], &ASM.replace("mtc1 $a2, $f22\nmtc1 $zero, $f6", "mtc1 $zero, $f6\nmtc1 $a2, $f22")).is_empty());
        assert!(variants(&cs(&SOURCE.replace("r[0] = a;", "r[0] = a * a;")), &cs("f"), &[], ASM).is_empty());
    }
}
