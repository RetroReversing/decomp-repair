//! Rust-only repair: a temporary that only carries a value into a word local and the `return`, folded into the local.
//!
//! m2c writes `temp = EXPR; ... local = (s32) temp; return temp;` when the target keeps the loaded value in a register
//! and stores it into a stack local as well. A 20-instruction N64 lookup (IDO 5.3 `-O1 -mips1 -G 0`) had it as
//! `register s16 temp_t0` in an `s16` function, 27 after every search (the frame `-0x10` against the target's `-8`,
//! `lh $a2` against `lh $t0`). The source was `local = EXPR; other = 1; return local;` in an `int` function: at -O1 IDO
//! keeps only `register` locals out of the frame, and the `register` temporary costs a frame slot and a register of its
//! own (hypothesis: ugen reserves a home for every declared local), while a value stored into a word local and returned
//! straight after is forwarded from the register that holds it (`move $v0, $t0`). Returned from an `s16` function, the
//! same local is reloaded as a halfword (`lh $v0, 2($sp)`) to narrow it: 220. So two edits are needed together, each no
//! better alone (fold only: 220; widen only: 27), and both make 0:
//! - **the temporary folded into the local**: `local = (T) EXPR;` where the temporary was set (the cast keeps the
//!   temporary's narrowing; it is left out when EXPR already reads a `T`), the copy dropped, `return local;`;
//! - **the return type widened to the local's** when the target never narrows `$v0` (`return_type_widen::narrowed`) and
//!   the header does not declare the narrow prototype.
//!
//! Only straight-line code between the temporary's set and the `return` qualifies (no braces, jumps or labels), the
//! local must not be named there or have its address taken, and the temporary must have no other reference, so the
//! child computes the same value. Children: the fold (`register_temp_return_sink`), the fold with the return type
//! widened (`register_temp_return_sink_widen`), and the same with the locals nothing names dropped
//! (`register_temp_return_sink_prune`, a saved best kept an unused `s32 sp0;` that shifted the frame: 24 -> 0).
use super::integer_repair_support::{address_taken, edit, view};
use super::pattern_repairs::{finditer, group, re, re_m, span, Edit};
use super::return_type_widen::narrowed;
use super::{cs, escape, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "register_temp_return_sink",
    families: &["register_temp_return_sink", "register_temp_return_sink_widen", "register_temp_return_sink_prune"],
    needs: &["source", "name", "asm", "header"],
    order: 120,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const INT: &str = r"(?:s8|u8|s16|u16|s32|u32|char|short|int|(?:unsigned|signed)(?:\s+(?:char|short|int))?)";
const NARROW: [&str; 8] = ["s8", "u8", "s16", "u16", "char", "short", "unsigned char", "unsigned short"];
const WIDE: [&str; 5] = ["s32", "u32", "int", "unsigned", "unsigned int"];
const LIMIT: usize = 3;

fn words(t: &[char]) -> String {
    t.iter().collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Every reference to `name` in `body` (not a member, not a call), as (start, end).
fn references(body: &[char], name: &[char]) -> Vec<(usize, usize)> {
    let n: String = escape(name).iter().collect();
    finditer(&re(&format!(r"(?<![\w.])(?<!->){n}\b(?!\s*\()")), body, 0, body.len()).iter().map(|m| span(m, 0)).collect()
}

/// The statement around `at` in `body`: from just after the previous `;`, `{` or `}` to just after the next `;`.
fn statement(body: &[char], at: usize) -> (usize, usize) {
    let start = body[..at].iter().rposition(|&c| c == ';' || c == '{' || c == '}').map_or(0, |p| p + 1);
    let end = body[at..].iter().position(|&c| c == ';').map_or(body.len(), |p| at + p + 1);
    (start, end)
}

/// Whether the text between two statements is straight-line code.
fn straight(between: &[char]) -> bool {
    !between.iter().any(|&c| c == '{' || c == '}' || c == ':' || c == '?')
        && re(r"\b(?:goto|return|break|continue|case|default|if|else|while|for|do|switch)\b").search(between, 0).is_none()
}

pub fn variants(source: &[char], name: &[char], asm: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let body: Text = part.clean[part.opening..part.end.min(part.clean.len())].to_vec();
    let at = part.opening;
    let nm: String = escape(name).iter().collect();
    let head = re_m(&format!(r"^[ \t]*(?:(?:static|inline)[ \t]+)*((?:unsigned[ \t]+|signed[ \t]+)?[A-Za-z_]\w*)[ \t]+{nm}\s*\("));
    let before = &part.clean[..at + 1];
    let ret_type: Option<((usize, usize), String)> = finditer(&head, before, 0, before.len())
        .last()
        .map(|m| (span(m, 1), words(group(before, m, 1))));
    let decl = re_m(&format!(r"^[ \t]*(?:register\s+)?({INT})\s+([A-Za-z_]\w*)\s*;[ \t]*\n"));
    let decls: Vec<(String, (usize, usize), (usize, usize), Text)> = finditer(&decl, &body, 0, body.len())
        .iter()
        .map(|m| {
            let (s, e) = span(m, 0);
            (words(group(&body, m, 1)), (s, e), span(m, 2), group(&body, m, 2).to_vec())
        })
        .collect();
    let mut out: Vec<(Text, Text)> = vec![];
    for (temp_type, temp_decl, temp_name_span, temp) in &decls {
        let refs = references(&body, temp);
        // The declaration, the set, the copy and the return, in that order.
        if refs.len() != 4 || refs[0] != *temp_name_span {
            continue;
        }
        let (set_s, set_e) = statement(&body, refs[1].0);
        let set_text: String = body[set_s..set_e].iter().collect();
        let Some(set) = re(&format!(r"^\s*{}\s*=(?!=)\s*(.+?)\s*;$", escape(temp).iter().collect::<String>())).match_at(&cs(&set_text), 0) else { continue };
        let set_chars = cs(&set_text);
        let expr: Text = group(&set_chars, &set, 1).to_vec();
        let (copy_s, copy_e) = statement(&body, refs[2].0);
        let copy_text = cs(&body[copy_s..copy_e].iter().collect::<String>());
        let Some(copy) = re(&format!(r"^\s*([A-Za-z_]\w*)\s*=\s*(?:\(\s*{INT}\s*\)\s*)?{}\s*;$", escape(temp).iter().collect::<String>())).match_at(&copy_text, 0) else { continue };
        let local: Text = group(&copy_text, &copy, 1).to_vec();
        if local == *temp {
            continue;
        }
        let (ret_s, ret_e) = statement(&body, refs[3].0);
        let ret_text = cs(&body[ret_s..ret_e].iter().collect::<String>());
        if re(&format!(r"^\s*return\s*(?:\(\s*{INT}\s*\)\s*)?{}\s*;$", escape(temp).iter().collect::<String>())).match_at(&ret_text, 0).is_none() {
            continue;
        }
        if !straight(&body[set_e..ret_s]) || expr.iter().any(|&c| c == ';') {
            continue;
        }
        let Some((local_type, _, _, _)) = decls.iter().find(|d| d.3 == local) else { continue };
        if !WIDE.contains(&local_type.as_str()) && local_type != temp_type {
            continue;
        }
        if address_taken(&body, &local) {
            continue;
        }
        // The local may not be named between the set and the return, apart from the copy itself.
        if references(&body, &local).iter().any(|&(s, _)| (s > set_s && s < copy_s) || (s >= copy_e && s < ret_e)) {
            continue;
        }
        let typed = format!(r"^(?:\(\s*\(\s*{t}\s*\*\s*\)|\*\s*\(\s*{t}\s*\*\s*\)|\(\s*{t}\s*\))", t = escape(&cs(temp_type)).iter().collect::<String>());
        let value: String = if re(&typed).match_at(&expr, 0).is_some() || temp_type == local_type {
            expr.iter().collect()
        } else {
            format!("({temp_type}) ({})", expr.iter().collect::<String>())
        };
        let (rs, re_) = refs[3];
        let set_name_s = refs[1].0;
        let mut edits: Vec<Edit> = vec![
            (at + temp_decl.0, at + temp_decl.1, vec![]),
            (at + set_name_s, at + set_e, cs(&format!("{} = {value};", local.iter().collect::<String>()))),
            (at + copy_s, at + copy_e, vec![]),
            (at + rs, at + re_, local.clone()),
        ];
        let fold = edit(source, &edits);
        out.push((cs("register_temp_return_sink"), fold));
        let Some(((ts, te), kind)) = &ret_type else { continue };
        if !NARROW.contains(&kind.as_str()) || asm.is_empty() || narrowed(asm) {
            continue;
        }
        let proto = format!(r"^[ \t]*(?:extern[ \t]+)?{}[ \t]+{nm}\s*\(", escape(&cs(kind)).iter().collect::<String>());
        if re_m(&proto).search(header, 0).is_some() {
            continue;
        }
        edits.push((*ts, *te, cs(local_type)));
        out.push((cs("register_temp_return_sink_widen"), edit(source, &edits)));
        let unused: Vec<Edit> = decls
            .iter()
            .filter(|d| d.3 != *temp && references(&body, &d.3).len() == 1)
            .map(|d| (at + d.1 .0, at + d.1 .1, vec![]))
            .collect();
        if !unused.is_empty() {
            edits.extend(unused);
            out.push((cs("register_temp_return_sink_prune"), edit(source, &edits)));
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    out.retain(|(_, t)| t != source);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "register_temp_return_sink.variants" => {
            let arg = |i: usize| text(a.get(i).copied().unwrap_or(""));
            let v = variants(&arg(0), &arg(1), &arg(2), &arg(3));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BEST: &str = "extern u8 D_800D2CD0[];

s16 func_80077D38(s32 *arg0, u8 arg1) {
    register s16 temp_t0;
    s32 sp0;
    s32 sp4;
    s32 sp2;

    if (*arg0 == 0) {
        return 0;
    }
    sp4 = 0;
    sp2 = 0;
    temp_t0 = ((s16 *)arg0)[D_800D2CD0[arg1] + 2];
    sp4 = 1;
    sp2 = (s32) temp_t0;
    return temp_t0;
}
";
    const ASM: &str = "lw $t6, 0x0($a0)\nlh $t0, 0x4($t9)\naddiu $t1, $zero, 0x1\nsw $t1, 0x4($sp)\nsw $t0, 0x0($sp)\nor $v0, $t0, $zero\njr $ra\n";

    fn run(source: &str, asm: &str, header: &str) -> Vec<(String, String)> {
        variants(&cs(source), &cs("func_80077D38"), &cs(asm), &cs(header))
            .into_iter()
            .map(|(f, t)| (f.iter().collect(), t.iter().collect()))
            .collect()
    }

    #[test]
    fn folds_the_temporary_widens_and_prunes() {
        let children = run(BEST, ASM, "");
        let families: Vec<&str> = children.iter().map(|(f, _)| f.as_str()).collect();
        assert_eq!(families, ["register_temp_return_sink", "register_temp_return_sink_widen", "register_temp_return_sink_prune"]);
        let pruned = &children[2].1;
        let expected = "extern u8 D_800D2CD0[];

s32 func_80077D38(s32 *arg0, u8 arg1) {
    s32 sp4;
    s32 sp2;

    if (*arg0 == 0) {
        return 0;
    }
    sp4 = 0;
    sp2 = 0;
    sp2 = ((s16 *)arg0)[D_800D2CD0[arg1] + 2];
    sp4 = 1;
    return sp2;
}
";
        assert_eq!(pruned, expected);
        assert!(children[0].1.starts_with("extern u8 D_800D2CD0[];\n\ns16 func_80077D38"));
        assert!(children[1].1.contains("s32 sp0;"));
        assert!(children[1].1.starts_with("extern u8 D_800D2CD0[];\n\ns32 func_80077D38"));
    }

    #[test]
    fn casts_a_value_of_another_type_and_respects_the_target() {
        let source = BEST.replace("((s16 *)arg0)[D_800D2CD0[arg1] + 2]", "arg0[1] + 3");
        let children = run(&source, ASM, "");
        assert!(children[0].1.contains("sp2 = (s16) (arg0[1] + 3);"));
        // The target narrows `$v0`: the fold only.
        let narrowing = ASM.replace("or $v0, $t0, $zero", "andi $v0, $t0, 0xffff");
        assert_eq!(run(BEST, &narrowing, "").len(), 1);
        // The header declares the narrow prototype: the fold only.
        assert_eq!(run(BEST, ASM, "s16 func_80077D38(s32 *arg0, u8 arg1);").len(), 1);
    }

    #[test]
    fn declines_when_the_local_or_the_temporary_is_used_elsewhere() {
        for (from, to) in [
            ("    sp4 = 1;\n", "    sp4 = sp2;\n"),
            ("    sp4 = 1;\n", "    if (sp4) { sp4 = 1; }\n"),
            ("    sp4 = 1;\n", "    sp4 = temp_t0;\n"),
            ("    sp4 = 0;\n", "    sp4 = 0; use(&sp2);\n"),
            ("    sp4 = 1;\n", "    goto out;\n"),
        ] {
            let source = BEST.replace(from, to);
            assert!(run(&source, ASM, "").is_empty(), "{from} => {to}");
        }
    }
}
