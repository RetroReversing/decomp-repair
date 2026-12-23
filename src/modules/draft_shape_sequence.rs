//! The draft-shape repairs, one after another in a fixed order, as one child: loops and switches first, then byte sums
//! and reads, then locals (webs joined, nested ones hoisted, unread ones dropped), operand order, and the frame last.
//! Each is a faithful rewrite, so a worse score on the way is only register rotation; a search that keeps the best
//! child of each step never takes them together. Case: a 1780-instruction N64 function (ido-5.3 -O1), where this order
//! reaches 0 from 17538 and a greedy search of the same repairs stops at 6539.
//!
//! Operand order is mirrored only here, after every draft-shape step: mirrored first, it turns round the loop guards
//! the loop rules read. The child is offered only when at least four steps apply: fewer are what a search composes
//! by itself.
//!
//! Why not a JSON rule: a rule's sites all read the same source, and these steps read each other's output (the loops'
//! bounds, the slot names); the frame is laid out from what is left.
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "draft_shape_sequence",
    families: &["draft_shape_sequence"],
    needs: &["source", "name", "asm", "header"],
    order: 99,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "draft_shape_sequence";
const LEAST: usize = 4;

const RULES: &[&str] = &[
    "m2c_frame_word_buffer_byte_fills",
    "m2c_pointer_constant_sum_bytes",
    "m2c_error_exit_goto_loops_for",
    "guarded_do_step_copy_for",
    "nested_ne_four_case_switch",
    "record_reads_above_flag_stores",
    "goto_message_loop_switch",
    "stored_shift_byte_compared",
    "stored_byte_copy_byte_read",
    "tested_element_address_subscript",
    "tested_call_argument_frame_local",
    "frame_slot_web_local_joined",
    "nested_frame_local_hoist",
    "shift_add_product_times_six",
    "byte_row_product_subscript_base_first",
    "switch_cast_subject_unsigned_view",
    "remainder_test_implicit_nonzero",
    "stored_read_reread_at_tests",
    "m2c_unread_scalars_drop_all",
];

pub fn variants(source: &[char], name: &[char], asm: &[char], header: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let text = |chars: &[char]| chars.iter().collect::<String>();
    let loaded = crate::rule_files::load();
    let (function, asm_text, header_text) = (text(name), text(asm), text(header));
    let mut current = text(source);
    let mut steps = 0;
    for id in RULES {
        let Some(rule) = loaded.get(id) else { continue };
        if let Some((_, child)) = rule.apply(&current, &function, &asm_text, &header_text).into_iter().next() {
            current = child;
            steps += 1;
        }
    }
    if steps < LEAST {
        return vec![];
    }
    let mut current = cs(&current);
    if let Some((_, child)) = super::relational_operand_mirror::variants(&current, name).into_iter().next() {
        current = child;
    }
    if let Some((_, child)) = super::ido_sp_frame_gaps::variants(&current, name, header, asm).into_iter().next() {
        current = child;
    }
    vec![(cs(FAMILY), current)]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "draft_shape_sequence.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_step_is_a_shipped_rule() {
        let loaded = crate::rule_files::load();
        let missing: Vec<&&str> = RULES.iter().filter(|id| loaded.get(id).is_none()).collect();
        assert!(missing.is_empty(), "{missing:?}");
    }

    #[test]
    fn a_function_without_the_shapes_gives_nothing() {
        assert!(variants(&cs("void f(void) {\n    g();\n}\n"), &cs("f"), &cs(""), &cs("")).is_empty());
    }
}
