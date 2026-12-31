//! A local m2c passed as a callee's last argument only because the register still held something: the target writes that
//! argument register before none of its calls to the callee, so the argument and its prototype parameter go. The global
//! form is `stray_global_call_argument`; this one needs the target, since a local is otherwise a likely argument.

use super::pattern_repairs::{finditer, group, re};
use super::stray_global_call_argument::{drop_trailing, Stray};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "stray_local_call_argument";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "stray_local_call_argument",
    families: &["stray_local_call_argument"],
    needs: &["source", "name", "header", "asm"],
    order: 175,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const STORES: [&str; 9] = ["sw", "sb", "sh", "sd", "swc1", "sdc1", "swl", "swr", "sc"];

fn transfers(op: &str) -> bool {
    op == "label" || (op.starts_with('b') && op != "break") || matches!(op, "j" | "jr" | "jal" | "jalr")
}

/// Whether the target calls `callee` and no instruction of any such call's block, its delay slot included, writes
/// `register`.
fn never_loaded(asm: &[char], callee: &str, register: &str) -> bool {
    let line = re(r"(?m)^[ \t]*(?:/\*.*?\*/)?[ \t]*(?:([.\w]+):|([a-z][\w.]*)[ \t]*([^\n]*))");
    let code: Vec<(String, String)> = finditer(&line, asm, 0, asm.len())
        .iter()
        .filter_map(|m| {
            if m[2].is_some() {
                return Some(("label".to_string(), String::new()));
            }
            let op: String = group(asm, m, 2).iter().collect();
            let args: String = group(asm, m, 3).iter().collect();
            (!matches!(op.as_str(), "glabel" | "endlabel" | "nonmatching" | "enddlabel")).then(|| (op, args.trim().to_string()))
        })
        .collect();
    let writes = |at: usize| {
        let (op, args) = &code[at];
        !STORES.contains(&op.as_str()) && !transfers(op) && args.split(',').next().map(str::trim) == Some(register)
    };
    let calls: Vec<usize> = (0..code.len()).filter(|&at| code[at].0 == "jal" && code[at].1 == callee).collect();
    !calls.is_empty()
        && calls.iter().all(|&at| {
            let loaded_before = (0..at).rev().take_while(|&i| !transfers(&code[i].0)).any(writes);
            !loaded_before && !(at + 1 < code.len() && writes(at + 1))
        })
}

fn stray(asm: &[char], facts: &Stray) -> bool {
    // Word arguments only, so argument N is register $aN.
    let floating = re(r"\b(?:f32|f64|float|double|s64|u64)\b");
    let register = facts.count - 1;
    (2..=4).contains(&facts.count)
        && facts.local
        && !facts.parameter_names.contains(facts.value)
        // `var_a1` as the second argument is already in its register: the target has no write to show.
        && !facts.value.ends_with(&format!("_a{register}"))
        && floating.search(facts.parameters, 0).is_none()
        && never_loaded(asm, facts.callee, &format!("$a{register}"))
}

/// `variants(source, name, header, asm)`.
pub fn variants(source: &[char], name: &[char], header: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    drop_trailing(source, name, header, FAMILY, |facts| stray(asm, facts)).into_iter().map(|(f, t)| (cs(&f), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stray_local_call_argument.variants" => {
            let (source, name, asm) = (text(a[0]), text(a[1]), text(a[3]));
            let mut found = variants(&source, &name, &text(a[2]), &asm);
            found.retain(|(_, child)| super::call_slots::keeps(&source, child, &name, &asm));
            Some(list(&found, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "M2C_UNK g(void *, s32);\n\nvoid f(void *arg0) {\n    s32 var_a2;\n\n    var_a2 = 1;\n    if (var_a2 != 0) {\n        g(arg0, var_a2);\n    }\n}\n";

    #[test]
    fn drops_a_local_the_target_never_loads_into_the_register() {
        let asm = cs("glabel f\n/* 0 */  bnez       $v0, .L1\n/* 4 */   nop\n/* 8 */  jal        g\n/* C */   nop\n");
        let found = variants(&cs(SOURCE), &cs("f"), &cs(""), &asm);
        let text: String = found[0].1.iter().collect();
        assert!(text.contains("g(void *);") && text.contains("g(arg0);"), "{text}");
    }

    #[test]
    fn keeps_an_argument_the_target_loads() {
        let asm = cs("glabel f\n/* 8 */  jal        g\n/* C */   move      $a1, $s0\n");
        assert!(variants(&cs(SOURCE), &cs("f"), &cs(""), &asm).is_empty());
    }
}
