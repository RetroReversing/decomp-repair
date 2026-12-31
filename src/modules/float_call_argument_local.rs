//! A call m2c wrote with no argument, to a callee it declared with an empty list (`f32 acosF();` ... `theta = acosF();`),
//! where the target computes a float into `$f12` (`$fa0`) right before the `jal` and nothing between reads it as the
//! call's own: the call given the f32 local the C last named before it, and the declaration the f32 parameter, in one
//! child (`theta = acosF(dot);`, `f32 acosF(f32);`).
//!
//! Why (KMC GCC 2.7.2 `-G0 -mips3 -mgp32 -mfp32 -O2`, a 105-instruction N64 quaternion slerp, saved best 20): the target
//! sums a dot product straight into `$f12` (`add.s $f12, $f2, $f0`), tests it, negates it in one arm and reads it once
//! more before `jal acosF`; ours summed it in `$f2`. GCC's global allocator prefers `$f12` for a pseudo copied into the
//! call's argument register, and m2c's call has no argument, so every spelling of the sum kept `$f2` (20, 65). The
//! argument alone scored 200 (the empty declaration promotes it to a double, `cvt.d.s` into `$f12/$f13`); with the
//! prototype too it was exact (0). `call_site_prototype` writes the prototype once the call passes an f32 local, but
//! the first step is worse, so the search never took it: the two edits are one child here.
//!
//! The rewrite reads the target's code (which call has `$f12` set since the call before it), so it is a module: a
//! rule's sites cannot share the callee between the declaration and the call, nor read the jal's setup. Missing
//! integer arguments are `missing_call_argument_local`'s; a pool literal in `$f12` is another request.
//!
//! Children: for each callee declared `T F();` in the file and called exactly once, with no argument, in the function,
//! when some `jal` of the target has `$f12` written since the previous call (its delay slot included): up to `LIMIT`
//! f32 locals or parameters, most recently named before the call's statement first.

use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re, re_m};
use super::target_call_arity_repairs::instructions;
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "float_call_argument_local",
    families: &["float_call_argument_local"],
    needs: &["source", "name", "asm"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

const FAMILY: &str = "float_call_argument_local";
const LIMIT: usize = 3;
const IDENT: &str = r"[A-Za-z_]\w*";
/// What writes a float register as its first operand: arithmetic, moves, conversions and loads.
const FLOAT_WRITES: [&str; 9] = ["add.s", "sub.s", "mul.s", "div.s", "neg.s", "mov.s", "abs.s", "sqrt.s", "lwc1"];

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn writes_f12(op: &str, args: &[char]) -> bool {
    let first: String = st(args).split(',').next().unwrap_or("").trim().to_string();
    (first == "$fa0" || first == "$f12") && (FLOAT_WRITES.contains(&op) || op.starts_with("cvt.s."))
}

/// Whether some `jal` of the target has `$f12` written since the previous call, its delay slot included.
pub fn target_sets_f12(asm: &[char]) -> bool {
    let mut written = false;
    let mut slot = false;
    for (op, args) in instructions(asm) {
        if slot {
            if written || writes_f12(&op, &args) {
                return true;
            }
            slot = false;
            continue;
        }
        if op == "jal" || op == "jalr" {
            slot = true;
            continue;
        }
        if writes_f12(&op, &args) {
            written = true;
        }
    }
    false
}

/// The statement's start: just past the last `;`, `{` or `}` before `at`.
fn statement_start(clean: &[char], low: usize, at: usize) -> usize {
    (low..at).rev().find(|&i| matches!(clean[i], ';' | '{' | '}')).map_or(low, |i| i + 1)
}

/// `unguarded`, without the children that pass a call an argument the target never sets (`call_slots::gains_fit`).
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let mut out = unguarded(source, name, asm);
    out.retain(|(_, child)| super::call_slots::gains_fit(source, child, name, asm));
    out
}

fn unguarded(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    if !target_sets_f12(asm) {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (opening, end) = (part.opening, part.end.min(clean.len()));
    // the definition's own line: its parameters are the f32 parameters
    let head = clean[..opening].iter().rposition(|&c| c == ';' || c == '}').map_or(0, |p| p + 1);
    let declaration = re_m(&format!(r"^[ \t]*(?:extern[ \t]+)?(?:f32|float|f64|double|s32|u32|int|void|s16|u16|s8|u8)[ \t\*]+({IDENT})[ \t]*\([ \t]*\)[ \t]*;"));
    let mut floats: Vec<(Text, usize)> = vec![];
    for hit in finditer(&re(&format!(r"\b(?:f32|float)\s+({IDENT})\s*(?=[,)])")), clean, head, opening) {
        floats.push((clean[hit[2].unwrap()..hit[3].unwrap()].to_vec(), opening));
    }
    for hit in finditer(&re(&format!(r"[;{{}}]\s*(?:f32|float)\s+({IDENT})\s*(?=[;=])")), clean, opening, end) {
        floats.push((clean[hit[2].unwrap()..hit[3].unwrap()].to_vec(), hit[3].unwrap()));
    }
    let mut out = vec![];
    for decl in finditer(&declaration, clean, 0, head) {
        let callee = clean[decl[2].unwrap()..decl[3].unwrap()].to_vec();
        let callee_re = re(&format!(r"(?<![\w.>]){}\s*\(", st(&escape(&callee))));
        // called once in the whole file after its declaration, here, with no argument
        let calls = finditer(&callee_re, clean, decl[1].unwrap(), clean.len());
        if calls.len() != 1 {
            continue;
        }
        let call = calls[0][1].unwrap(); // just past `(`
        let Some(close) = (call..end).find(|&i| !clean[i].is_whitespace()) else { continue };
        if call <= opening || call >= end || clean[close] != ')' {
            continue;
        }
        let stmt = statement_start(clean, opening + 1, calls[0][0].unwrap());
        let mut ranked: Vec<(usize, Text)> = vec![];
        for (local, declared) in &floats {
            let mention = re(&format!(r"(?<![\w.>]){}\b", st(&escape(local))));
            let last = finditer(&mention, clean, *declared, stmt).last().map(|m| m[0].unwrap());
            let last = if *declared == opening { last.or(Some(opening)) } else { last };
            if let Some(at) = last {
                if !ranked.iter().any(|(_, n)| n == local) {
                    ranked.push((at, local.clone()));
                }
            }
        }
        ranked.sort_by(|a, b| b.0.cmp(&a.0));
        // the declaration's `()`: the parameter goes between them
        let paren = (decl[2].unwrap()..decl[1].unwrap()).find(|&i| clean[i] == '(').unwrap() + 1;
        for (_, local) in ranked.into_iter().take(LIMIT) {
            let changes = vec![(paren, paren, cs("f32")), (call, call, local)];
            out.push((cs(FAMILY), edit(source, &changes)));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_call_argument_local.variants" => {
            let asm = if a.len() > 2 { text(a[2]) } else { vec![] };
            let v = variants(&text(a[0]), &text(a[1]), &asm);
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        n if n.starts_with("float_call_argument_local.") => Some("ni".into()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "f32 acosF();\n\nvoid f(f32 *a, f32 *b, f32 t) {\n    f32 dot;\n    f32 theta;\n\n    dot = a[0] * b[0] + a[1] * b[1];\n    if (dot < 0.0f) {\n        dot = -dot;\n    }\n    if ((1.0f - dot) > 0.000005f) {\n        theta = acosF();\n        a[0] = theta * t;\n    }\n}\n";
    const ASM: &str = "glabel f\n    /* 0 800C78FC 46001300 */  add.s      $fa0, $fv1, $fv0\n    /* 4 */  c.lt.s     $fa0, $fv0\n    /* 8 */  neg.s      $fa0, $fa0\n    /* C */  jal        func_800C7CB8\n    /* 10 */  nop\n    /* 14 */  jr         $ra\n";

    #[test]
    fn passes_the_last_named_float_and_writes_the_prototype() {
        let out: Vec<String> = variants(&cs(SOURCE), &cs("f"), &cs(ASM)).into_iter().map(|(_, t)| st(&t)).collect();
        assert!(out[0].contains("f32 acosF(f32);") && out[0].contains("theta = acosF(dot);"), "{out:#?}");
        assert!(out.iter().any(|t| t.contains("theta = acosF(t);")), "{out:#?}");
        assert!(out.iter().all(|t| !t.contains("acosF(theta)")), "{out:#?}");
    }

    #[test]
    fn nothing_without_f12_set_before_a_call() {
        let asm = "glabel f\n    /* 0 */  add.s      $fv1, $fv1, $fv0\n    /* 4 */  jal        func_800C7CB8\n    /* 8 */  nop\n";
        assert!(variants(&cs(SOURCE), &cs("f"), &cs(asm)).is_empty());
        // set in the delay slot counts
        let slot = "glabel f\n    /* 4 */  jal        func_800C7CB8\n    /* 8 */   mov.s     $fa0, $fs0\n";
        assert!(!variants(&cs(SOURCE), &cs("f"), &cs(slot)).is_empty());
    }

    #[test]
    fn leaves_a_callee_called_twice_or_with_arguments() {
        let twice = SOURCE.replace("a[0] = theta * t;", "a[0] = theta * acosF();");
        assert!(variants(&cs(&twice), &cs("f"), &cs(ASM)).is_empty());
        let given = SOURCE.replace("acosF();\n        a[0]", "acosF(dot);\n        a[0]");
        assert!(variants(&cs(&given), &cs("f"), &cs(ASM)).is_empty());
    }
}
