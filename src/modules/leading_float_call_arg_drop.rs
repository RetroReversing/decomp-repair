//! Rust-only repair: drop 1 or 2 spurious leading float (`f32`/`f64`) parameters from a callee's
//! local prototype and every matching call site in the function.
//!
//! On MIPS O32, m2c infers call signatures from registers live before `jal`. When float values
//! happen to remain live in `$fa0`/`$f12` and/or `$fa1`/`$f14` right before a call to an integer
//! or pointer function (such as `debugPrintf(fmt, a, b)`), m2c hallucinates 1 or 2 leading `f32`
//! (or `f64`) parameters in front of the real arguments:
//!   `s32 debugPrintf(f32, f32, s32 *, s32, s32);`
//!   `debugPrintf(D_803481CC, temp_fa1, &D_80326604, temp_a1, D_803265FC);`
//!
//! Under O32, those bogus leading floats shift the real arguments out of `$a0..$a2` (even spilling
//! the 5th argument onto the stack and inflating the frame by +8 bytes). Existing arity-trim
//! families only drop trailing arguments or require `$a0` to be written in the same basic block
//! and `n <= 4`. Dropping the leading scalar float prefix from the prototype and every call site
//! restores the real O32 argument layout (`func_802AFC48` in Aero Fighters Assault: 467 -> 20 on
//! `best.c`, 467 -> 0 on the plain tail).
//!
//! With the target's code at hand, a float the target sets up for the call is left alone: `$f12` written before the `jal`
//! (or in its delay slot) and read by nothing in between is an argument, while a value m2c only found live there was
//! written for an instruction that reads it. Without that, the drop on a real float was a wrong program that scored
//! better (a KMC GCC 2.7.2 bounding box: 3095 -> 2635, a dead end at 590, where the edit needed was another).
use super::aero_text::{match_close, split_top, text, trim_span};
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "leading_float_call_arg_drop",
    families: &["leading_float_call_arg_drop"],
    needs: &["source", "name", "asm"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "leading_float_call_arg_drop";
const LIMIT: usize = 8;

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn is_scalar_float_param(param: &str) -> bool {
    let trimmed = param.trim();
    if trimmed.is_empty() || trimmed.contains('*') || trimmed.contains('[') || trimmed.contains('(') {
        return false;
    }
    let words: Vec<&str> = trimmed
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .filter(|w| !w.is_empty())
        .collect();
    words.iter().any(|w| matches!(*w, "f32" | "float" | "f64" | "double"))
}

fn is_keyword(ident: &str) -> bool {
    matches!(
        ident,
        "if" | "while" | "for" | "switch" | "return" | "sizeof" | "else" | "do" | "typedef" | "struct" | "union" | "enum"
    )
}

/// Whether some call of `callee` in the listing gets a float set up in `$f12` for it alone.
fn float_set_up(asm: &str, callee: &str) -> bool {
    let float = |r: &str| matches!(r.trim(), "$f12" | "$fa0");
    let lines: Vec<(String, Vec<String>)> = asm
        .lines()
        .filter_map(|l| {
            let l = l.rsplit("*/").next().unwrap_or(l).trim();
            let (op, rest) = l.split_once(char::is_whitespace).unwrap_or((l, ""));
            let code = !op.is_empty() && !op.starts_with('.') && !op.contains(':') && !matches!(op, "glabel" | "endlabel");
            code.then(|| (op.to_string(), rest.split(',').map(|r| r.trim().to_string()).collect()))
        })
        .collect();
    // 1: written, unread; 0: neither or read
    let mut held = false;
    let mut step = |held: &mut bool, (op, regs): &(String, Vec<String>)| {
        let to = match op.as_str() {
            "mtc1" | "dmtc1" => 1,
            _ if op.starts_with("swc1") || op.starts_with("sdc1") || op.starts_with("c.") || op == "mfc1" => usize::MAX,
            _ => 0,
        };
        if regs.iter().enumerate().any(|(k, r)| k != to && float(r)) {
            *held = false;
        }
        if regs.get(to).is_some_and(|r| float(r)) {
            *held = true;
        }
    };
    let mut k = 0;
    while k < lines.len() {
        if lines[k].0 == "jal" || lines[k].0 == "jalr" {
            if let Some(slot) = lines.get(k + 1) {
                step(&mut held, slot);
            }
            if held && lines[k].1.first().is_some_and(|r| r == callee) {
                return true;
            }
            held = false;
            k += 1;
        } else {
            step(&mut held, &lines[k]);
        }
        k += 1;
    }
    false
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let fname = text(name, 0, name.len());
    let asm: String = asm.iter().collect();

    // Find local prototypes before the function definition: `... callee(<params>);`
    let proto_re = re(r"(?<![\w.>])([A-Za-z_]\w*)\s*\(([^()]*)\)\s*;");
    let protos = finditer(&proto_re, clean, 0, part.opening);
    if protos.is_empty() {
        return vec![];
    }

    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    let mut seen: Vec<Vec<char>> = vec![];
    let mut seen_callees: Vec<String> = vec![];

    for proto in protos {
        let callee = text(clean, proto[2].unwrap(), proto[3].unwrap());
        if callee == fname || is_keyword(&callee) || seen_callees.contains(&callee) {
            continue;
        }
        let ps = proto[4].unwrap();
        let pe = proto[5].unwrap();
        let (tps, tpe) = trim_span(clean, ps, pe);
        if tps == tpe {
            continue;
        }
        let param_spans = split_top(clean, ps, pe, ",");
        if param_spans.len() < 2 {
            continue;
        }
        let param_strs: Vec<String> = param_spans
            .iter()
            .map(|&(a, b)| text(clean, a, b).trim().to_string())
            .collect();
        let is_variadic = param_strs.last().is_some_and(|p| p == "...");
        let fixed_len = if is_variadic { param_strs.len() - 1 } else { param_strs.len() };

        // Count leading scalar float parameters (up to 2, matching MIPS O32 $fa0/$fa1).
        let mut lead_floats = 0usize;
        for p in param_strs.iter().take(fixed_len.min(2)) {
            if is_scalar_float_param(p) {
                lead_floats += 1;
            } else {
                break;
            }
        }
        // Require at least 1 leading scalar float AND at least 1 remaining non-float fixed param.
        if lead_floats == 0 || lead_floats >= fixed_len {
            continue;
        }
        if is_scalar_float_param(&param_strs[lead_floats]) {
            continue;
        }

        // Locate all call sites of `callee(` inside the function body.
        let call_re = re(&format!(r"(?<![\w.>]){callee}\s*\("));
        let sites = finditer(&call_re, clean, part.opening + 1, part.end);
        if sites.is_empty() {
            continue;
        }

        let mut parsed_sites: Vec<Vec<(usize, usize)>> = vec![];
        let mut all_match = true;
        for site in sites {
            let open = site[1].unwrap() - 1;
            if open > 0 && is_ident(clean[open]) {
                all_match = false;
                break;
            }
            let Some(close) = match_close(clean, open) else {
                all_match = false;
                break;
            };
            let (ta, tb) = trim_span(clean, open + 1, close);
            if ta == tb {
                all_match = false;
                break;
            }
            let args = split_top(clean, open + 1, close, ",");
            let ok_arity = if is_variadic {
                args.len() >= fixed_len
            } else {
                args.len() == fixed_len
            };
            if !ok_arity {
                all_match = false;
                break;
            }
            parsed_sites.push(args);
        }
        if !all_match || parsed_sites.is_empty() {
            continue;
        }
        let real = float_set_up(&asm, &callee);
        seen_callees.push(callee);
        if real {
            continue;
        }

        // Emit dropping all `lead_floats` first, then (if `lead_floats == 2`) dropping just 1.
        let drop_counts: Vec<usize> = if lead_floats == 2 { vec![2, 1] } else { vec![1] };
        for k in drop_counts {
            let mut edits = vec![];
            let p_start = trim_span(clean, param_spans[0].0, param_spans[0].1).0;
            let p_keep = trim_span(clean, param_spans[k].0, param_spans[k].1).0;
            edits.push((p_start, p_keep, vec![]));

            for args in &parsed_sites {
                let a_start = trim_span(clean, args[0].0, args[0].1).0;
                let a_keep = trim_span(clean, args[k].0, args[k].1).0;
                edits.push((a_start, a_keep, vec![]));
            }

            let cand = edit(source, &edits);
            if cand != source && !seen.contains(&cand) {
                seen.push(cand.clone());
                out.push((cs(FAMILY), cand));
                if out.len() >= LIMIT {
                    return out;
                }
            }
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "leading_float_call_arg_drop.variants" => {
            let (source, name, asm) = (text(a[0]), text(a[1]), text(a.get(2).copied().unwrap_or("")));
            let mut v = variants(&source, &name, &asm);
            v.retain(|(_, child)| super::call_slots::keeps(&source, child, &name, &asm));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str, func: &str) -> Vec<String> {
        variants(&cs(src), &cs(func), &[])
            .into_iter()
            .map(|(_, t)| t.iter().collect())
            .collect()
    }

    #[test]
    fn drops_two_leading_f32_args_from_proto_and_call() {
        let src = "\
f64 getTimerSeconds(s32);
s32 debugPrintf(f32, f32, s32 *, s32, s32);
extern s32 D_803265FC;
extern s32 D_80326600;
extern s32 D_80326604;
extern f32 D_803481CC;
void func_802AFC48(s32 arg0)
{
  f32 temp_fa1;
  s32 temp_a1;
  temp_fa1 = (f32) getTimerSeconds(0);
  temp_a1 = D_80326600 + 1;
  debugPrintf(D_803481CC, temp_fa1, &D_80326604, temp_a1, D_803265FC);
}
";
        let out = run(src, "func_802AFC48");
        assert_eq!(out.len(), 2, "{out:?}");
        assert!(out[0].contains("s32 debugPrintf(s32 *, s32, s32);"), "{}", out[0]);
        assert!(out[0].contains("debugPrintf(&D_80326604, temp_a1, D_803265FC);"), "{}", out[0]);
        assert!(out[1].contains("s32 debugPrintf(f32, s32 *, s32, s32);"), "{}", out[1]);
        assert!(out[1].contains("debugPrintf(temp_fa1, &D_80326604, temp_a1, D_803265FC);"), "{}", out[1]);
    }

    #[test]
    fn drops_single_leading_f64_with_named_params_and_multiple_calls() {
        let src = "\
void log_msg(f64 bogus, char *fmt, s32 v);
void f(f64 x, char *s)
{
  log_msg(x, s, 1);
  log_msg(x, s, 2);
}
";
        let out = run(src, "f");
        assert_eq!(out.len(), 1, "{out:?}");
        assert!(out[0].contains("void log_msg(char *fmt, s32 v);"), "{}", out[0]);
        assert!(out[0].contains("log_msg(s, 1);"), "{}", out[0]);
        assert!(out[0].contains("log_msg(s, 2);"), "{}", out[0]);
    }

    #[test]
    fn handles_variadic_prototype_with_leading_float() {
        let src = "\
void vprint(f32 junk, char *fmt, ...);
void f(f32 x, char *fmt, s32 a)
{
  vprint(x, fmt, a);
}
";
        let out = run(src, "f");
        assert_eq!(out.len(), 1, "{out:?}");
        assert!(out[0].contains("void vprint(char *fmt, ...);"), "{}", out[0]);
        assert!(out[0].contains("vprint(fmt, a);"), "{}", out[0]);
    }

    #[test]
    fn skips_float_pointer_and_all_float_prototypes() {
        let src = "\
void copy_vec(f32 *dst, s32 n);
void set_pair(f32 a, f32 b);
void f(f32 *p, f32 a, f32 b)
{
  copy_vec(p, 3);
  set_pair(a, b);
}
";
        assert!(run(src, "f").is_empty());
    }

    #[test]
    fn a_float_the_target_sets_up_stays() {
        let src = "void g(f32, s16, s32 *);\nvoid f(f32 *p, s16 n, s32 *q)\n{\n  g(*p, n, q);\n}\n";
        let kids = |asm: &str| variants(&cs(src), &cs("f"), &cs(asm)).len();
        let set_up = "/* 0 80000000 C48C0000 */  lwc1       $fa0, 0x0($a0)\n/* 4 */  jal        g\n/* 8 */   addu       $a1, $a2, $zero\n";
        assert_eq!(kids(set_up), 0);
        assert_eq!(kids("  jal g\n   mtc1 $zero, $f12\n"), 0);
        // read by an instruction of the function's own, or set up for another call
        assert_eq!(kids("  lwc1 $f12, 0($a0)\n  add.s $f0, $f12, $f0\n  jal g\n   nop\n"), 1);
        assert_eq!(kids("  lwc1 $f12, 0($a0)\n  jal h\n   nop\n  jal g\n   nop\n"), 1);
        assert_eq!(kids(""), 1);
    }
}
