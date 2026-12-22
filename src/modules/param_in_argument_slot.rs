//! Rust-only repair: the caller's own parameter in an argument slot the target never writes.
//!
//! An argument register no instruction since entry has written still holds the parameter it came in, so the source
//! passed it on. `untouched_slot_passthrough` only fills a gap between written arguments; it neither replaces a literal
//! already written in the slot (`f(0, 0, 0)` where the target leaves `$a0` alone, 120 -> 0 on a 34-instruction N64
//! function) nor appends the parameter to a call the prototype cut short (`f(o->id)` for `f(o->id, arg1)`, 200 -> 0).
use super::integer_repair_support::{calls, edit, split_args, view};
use super::passthrough_argument_repairs::entry_arguments_reach_site;
use super::pattern_repairs::{re, re_m, Edit};
use super::untouched_argument_parameter::{param_name, params};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "param_in_argument_slot",
    families: &["param_in_argument_slot"],
    needs: &["source", "name", "asm"],
    order: 172,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "param_in_argument_slot";
const LIMIT: usize = 8;

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let mut out: Vec<(Text, Text)> = vec![];
    let Some(part) = view(source, name) else { return out };
    let clean: String = part.clean.iter().collect();
    let called: String = name.iter().collect();
    let head: String = part.clean[..part.opening].iter().collect();
    let Some(open) = re(&format!(r"\b{called}\s*\(([^()]*)\)\s*\Z")).search(&cs(head.trim_end()), 0) else { return out };
    let list = cs(head.trim_end())[open[2].unwrap()..open[3].unwrap()].to_vec();
    let own: Vec<Text> = params(&list).iter().filter_map(|p| param_name(p)).collect();
    let mut callees: Vec<String> = vec![];
    for m in re_m(r"\b([A-Za-z_]\w*)\s*\(").find_all(&cs(&clean)[part.opening..]) {
        let word: String = cs(&clean)[part.opening + m[2].unwrap()..part.opening + m[3].unwrap()].iter().collect();
        if !["if", "while", "for", "switch", "return", "sizeof"].contains(&word.as_str()) && word != called && !callees.contains(&word) {
            callees.push(word);
        }
    }
    for callee in callees {
        let word = cs(&callee);
        let sites = calls(&part, &word);
        for (index, &(from, to)) in sites.iter().enumerate() {
            let inside = &part.clean[from..to];
            let spans = if inside.iter().all(|c| c.is_whitespace()) { vec![] } else { split_args(inside) };
            let reaches = |slot: usize| entry_arguments_reach_site(asm, &word, &[slot], &[], Some(index)) == Ok(true);
            // a literal standing in the parameter's own slot
            for (slot, &(a, b)) in spans.iter().enumerate().take(own.len().min(4)) {
                let text: String = inside[a..b].iter().collect::<String>().trim().to_string();
                if text != "0" || !reaches(slot) {
                    continue;
                }
                let lead = inside[a..b].iter().take_while(|c| c.is_whitespace()).count();
                let mut passed = cs("(s32) ");
                passed.extend(own[slot].clone());
                out.push((cs(FAMILY), edit(source, &[(from + a + lead, from + b, passed)])));
            }
            // the parameter after the last argument, with a one-short prototype widened
            let slot = spans.len();
            if sites.len() == 1 && slot < own.len().min(4) && reaches(slot) && !inside.iter().collect::<String>().contains(&own[slot].iter().collect::<String>()) {
                let mut passed = cs(if spans.is_empty() { "" } else { ", " });
                passed.extend(own[slot].clone());
                let mut edits: Vec<Edit> = vec![(to, to, passed)];
                let prototype = re_m(&format!(r"^[^\n;{{}}#=]*\b{callee}\s*\(([^()]*)\)\s*;")).search(&part.clean[..part.opening], 0);
                if let Some(d) = prototype {
                    let formals = &part.clean[d[2].unwrap()..d[3].unwrap()];
                    let empty = formals.iter().all(|c| c.is_whitespace());
                    if !empty {
                        if params(formals).len() != spans.len() {
                            continue;
                        }
                        let added = if own[slot].is_empty() { "" } else { ", s32" };
                        edits.insert(0, (d[3].unwrap(), d[3].unwrap(), cs(added)));
                    }
                }
                out.push((cs(FAMILY), edit(source, &edits)));
            }
            if out.len() >= LIMIT {
                out.truncate(LIMIT);
                return out;
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "param_in_argument_slot.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_literal_in_an_untouched_slot_is_the_parameter() {
        let asm = cs("/* 000000 80000000 00000000 */ move $a1, $zero\n/* 000004 80000004 00000000 */ jal g\n/* 000008 80000008 00000000 */ nop\n/* 00000C 8000000C 00000000 */ jr $ra\n/* 000010 80000010 00000000 */ nop\n");
        let out = variants(&cs("void g(s32, s32);\nvoid f(void *arg0) {\n    g(0, 0);\n}\n"), &cs("f"), &asm);
        assert!(out.iter().any(|(_, t)| t.iter().collect::<String>().contains("g((s32) arg0, 0);")), "{}", out.len());
    }
}
