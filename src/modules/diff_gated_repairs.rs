//! `diff_gated_repairs.proposals`: decompdecomp's router (app/diff_gated_repairs.py) from a measured MIPS difference to
//! the repair families worth compiling, as the Deep Permuter's saved-draft and draft-restart passes call it (no jump tables,
//! no symbol resolver, no game data: those passes pass none). It moves here family by family so the gateway's Rust search can
//! run those passes in its seed phase; the part not moved yet answers `ni`, and the caller keeps its Python router for it.
//!
//! What is here: the rows' normalisation (`permuter_focus.normalized`, automatic names only), the three measured families
//! every gated toolchain runs, the KMC GCC block and the whole IDO 7.1 path (its three measured families and the frame-word
//! candidates of a frame the target made bigger), the EGCS path (the prefix, then squared terms when only float
//! registers differ) and the IDO 5.3 path (the prefix, then `ido53_diff_witnesses`' three readers and their repairs). Each call is bound positionally to the Python signature it replaces, its
//! defaults filled in, exactly as `_rust_core.wrap_variants` sent it (decompdecomp's tests/test_diff_gated_rust.py compares
//! the answers with the Python router's). A family that hands back (`ni`) makes the whole answer `ni`: a partial list would
//! drop candidates the Python router makes.
use crate::registry;
use crate::search_rows;
use crate::value::Value;

/// How one argument of a family's call is made from the router's inputs.
#[derive(Clone, Copy, Debug)]
enum A {
    Source,
    Name,
    Header,
    Toolchain,
    Rows,
    /// `asm` as given (None stays `none`)
    Asm,
    /// `asm or ''`
    AsmOr,
    Arch,
    Flags,
    /// compiler.MAX_SOURCE_BYTES, decompdecomp's limit on a candidate's size
    MaxBytes,
    Null,
}

/// The gated toolchains (`proposals` makes nothing measured for another).
const GATED: [&str; 4] = ["gcc-2.7.2-kmc", "gcc-egcs", "ido-5.3", "ido-7.1"];

/// decompdecomp's compiler.MAX_SOURCE_BYTES, the default of the `max_bytes` input.
pub const MAX_SOURCE_BYTES: i64 = 256 * 1024;

/// Every gated toolchain, first.
use A::*;

const GENERIC: &[(&str, &[A])] = &[
    ("measured_adjacent_field_stores.variants", &[Source, Name, Header, Rows]),
    ("measured_lifetime_shapes.variants", &[Source, Name, Header, Toolchain, Rows]),
    ("measured_scalar_updates.variants", &[Source, Name, Header, Toolchain, Rows, Asm]),
];
/// KMC GCC (gcc-2.7.2-kmc) only.
const KMC: &[(&str, &[A])] = &[
    ("symbol_width_repairs.measured_halfword_update_variants", &[Source, Name, Header, AsmOr, Rows]),
    ("guard_inversion_repairs.measured_null_return_variants", &[Source, Name, Rows]),
    ("target_call_arity_repairs.measured_variants", &[Source, Name, Asm, Rows, Header]),
    ("float_bit_argument_repairs.target_variants", &[Source, Name, Header, Arch, Flags, Rows]),
    ("boolean_guard_operands.variants", &[Source, Name, Rows, Header]),
    ("balanced_projection_scale.variants", &[Source, Name, Rows, Header]),
    ("balanced_predicate_projection.variants", &[Source, Name, Rows, Header]),
    ("epsilon_predicate_order.staged_variants", &[Source, Name, Rows, Header]),
    ("conditional_field_subtract.variants", &[Source, Name, Rows, Header]),
    ("sampled_phase_axis_stage.variants", &[Source, Name, Rows, Header]),
    ("sampled_phase_axis_stage.staged_variants", &[Source, Name, Rows, Header]),
    ("shared_projection_lifetime.variants", &[Source, Name, Rows, Header]),
    ("allocation_repairs.measured_slot_orders", &[Source, Name, Rows, Header]),
    ("allocation_repairs.measured_array_orders", &[Source, Name, Rows, Header]),
    ("guard_load_order.variants", &[Source, Name, Rows, Header]),
    ("branch_tail_distribution.measured_state_store_arms", &[Source, Name, Rows, Header]),
    ("global_pointer_local_repairs.measured_table_compare_pointer", &[Source, Name, Rows, Header]),
    ("local_inline_repairs.measured_record_copy_inline", &[Source, Name, Rows, Header]),
    ("clamp_saved_argument_lifetime.variants", &[Source, Name, Rows, Header]),
    ("balanced_clamp_argument_stage.variants", &[Source, Name, Rows, Header]),
    ("balanced_clamp_predicates.variants", &[Source, Name, Rows, Header, MaxBytes]),
    ("balanced_sign_field_clamp.variants", &[Source, Name, Rows, Header, MaxBytes]),
    ("balanced_clamp_predicates.split_register_variants", &[Source, Name, Rows, Header]),
    ("trig_axis_reuse.variants", &[Source, Name, Rows, Header]),
    ("projection_gain.variants", &[Source, Name, Rows, Header]),
    ("quadratic_sign_holder.variants", &[Source, Name, Rows, Header]),
    ("quadratic_sign_holder.arm_variants", &[Source, Name, Rows, Header]),
    ("smoothing_call_before_read.variants", &[Source, Name, Rows, Header]),
    ("conditional_smoothing_gain.variants", &[Source, Name, Rows, Header]),
    ("scaled_blend_input.variants", &[Source, Name, Rows, Header]),
    ("projection_argument_before_store.variants", &[Source, Name, Rows, Header]),
    ("balanced_signed_selector_increment.variants", &[Source, Name, Rows, Header]),
    ("balanced_selector_zero.variants", &[Source, Name, Rows, Header, MaxBytes]),
    ("phase_projection_holders.variants", &[Source, Name, Rows, Header, MaxBytes]),
    ("scoped_phase_initializer.variants", &[Source, Name, Rows, Header, MaxBytes]),
    ("scoped_phase_initializer.shared_zero_variants", &[Source, Name, Rows, Header]),
    ("balanced_inline_writeback.variants", &[Source, Name, Rows, Header, MaxBytes]),
    ("balanced_reset_copy.variants", &[Source, Name, Rows, Header, MaxBytes]),
    ("balanced_float_predicate_return.variants", &[Source, Name, Rows, Header]),
    ("clamped_field_reload.variants", &[Source, Name, Rows, Header]),
    ("saved_range_probe.variants", &[Source, Name, Rows, Header]),
    ("float_clamp_scale_stage.variants", &[Source, Name, Rows, Header]),
    ("wide_update_before_flags.variants", &[Source, Name, Rows, Header]),
    ("field_copy_before_clear.variants", &[Source, Name, Rows, Header]),
    ("clamp_return_local.variants", &[Source, Name, Rows, Header]),
    ("float_delta_load_order.variants", &[Source, Name, Rows, Header]),
    ("vector_output_capture.ordered_snapshot_variants", &[Source, Name, Rows]),
    ("stored_float_zero_repairs.stack_word_variants", &[Source, Name, Rows, Header, MaxBytes]),
    ("stored_float_zero_repairs.distinct_tail_variants", &[Source, Name, Rows, Header, MaxBytes]),
    ("counted_switch_advance.variants", &[Source, Name, Rows, Header]),
    ("oscillator_phase_hold.variants", &[Source, Name, Rows, Header]),
    ("oscillator_phase_hold.product_variants", &[Source, Name, Rows, Header]),
    ("halfword_before_float_store.variants", &[Source, Name, Rows, Header]),
    ("rejected_branch_default.variants", &[Source, Name, Rows, Header]),
    ("measured_kmc_stack_pointer.variants", &[Source, Name, Rows]),
    ("measured_cursor_schedule.variants", &[Source, Name, Header, Rows, AsmOr]),
    // measured_thread_addresses.variants: answers [] without a resolver (`if not resolve`), and these passes give none
    ("measured_kmc_addresses.variants", &[Source, Name, Header, Rows, Flags]),
    ("measured_kmc_byte_stride.variants", &[Source, Name, Header, Rows]),
    ("measured_kmc_branch_pointer.variants", &[Source, Name, Header, Rows]),
    ("measured_kmc_byte_and_message.variants", &[Source, Name, Header, Rows]),
    ("measured_kmc_byte_global_pointer.variants", &[Source, Name, Header, Rows]),
    ("measured_kmc_byte_index_local.variants", &[Source, Name, Header, Rows]),
    ("measured_kmc_byte_operations.variants", &[Source, Name, Header, Rows, Null]),
    ("measured_kmc_call_counter.variants", &[Source, Name, Header, Rows]),
    ("measured_kmc_call_setup.variants", &[Source, Name, Header, Rows]),
    ("measured_kmc_call_stores.variants", &[Source, Name, Header, Rows, Null]),
    ("measured_carried_loop_test.variants", &[Source, Name, Header, Rows]),
    ("measured_byte_clamp.variants", &[Source, Name, Header, Rows]),
    ("measured_varbyte_lookup.variants", &[Source, Name, Header, Rows, AsmOr]),
    ("measured_indexed_clear.variants", &[Source, Name, Header, Rows]),
    ("measured_global_offset_reuse.variants", &[Source, Name, Header, Rows, AsmOr]),
    ("measured_list_selection.variants", &[Source, Name, Header, Rows]),
    ("measured_signed_offset_helper.variants", &[Source, Name, Header, Rows]),
    ("measured_indirect_command_records.variants", &[Source, Name, Header, Rows]),
    ("measured_event_frame_capture.variants", &[Source, Name, Header, Rows]),
    ("measured_command_record_cursor.variants", &[Source, Name, Header, Rows]),
    ("measured_ring_global_capture.variants", &[Source, Name, Header, Rows]),
    ("measured_nibble_tables.variants", &[Source, Name, Header, Rows]),
    ("measured_indexed_record_layout.variants", &[Source, Name, Header, Rows]),
    ("measured_record_byte_offset.variants", &[Source, Name, Header, Rows]),
    ("measured_list_head_insert.variants", &[Source, Name, Header, Rows]),
    ("measured_be16_cursor.variants", &[Source, Name, Header, Rows]),
    ("measured_forwarded_counter.variants", &[Source, Name, Header, Rows, AsmOr]),
    ("measured_flag_reload.variants", &[Source, Name, Header, Rows]),
    ("measured_guarded_byte.variants", &[Source, Name, Header, Rows]),
    ("measured_guarded_flag_value.variants", &[Source, Name, Header, Rows]),
    ("measured_byte_global_branch.variants", &[Source, Name, Header, Rows]),
    ("measured_byte_clear_base.variants", &[Source, Name, Header, Rows]),
    ("measured_float_argument_pair.variants", &[Source, Name, Header, Rows]),
    ("measured_guarded_index.variants", &[Source, Name, Header, Rows]),
    ("measured_reset_loops.variants", &[Source, Name, Header, Rows]),
    ("measured_interpolation_calls.variants", &[Source, Name, Header, Rows]),
    ("measured_matrix_products.variants", &[Source, Name, Header, Rows]),
    ("measured_after_call_reload.variants", &[Source, Name, Header, AsmOr, Null]),
    ("measured_indirect_self_call.variants", &[Source, Name, Header, Rows, AsmOr, Null]),
    ("measured_kmc_command.variants", &[Source, Name, Header, Rows]),
    ("measured_kmc_carriers.variants", &[Source, Name, Header, Rows]),
    ("measured_kmc_cursor_switch.variants", &[Source, Name, Header, Rows]),
    ("measured_kmc_field_pointer.variants", &[Source, Name, Header, Rows]),
    ("measured_masked_halfword_read.variants", &[Source, Name, Header, Rows]),
    ("measured_branch_halfword_store.variants", &[Source, Name, Header, Rows]),
    ("measured_kmc_event_field_order.variants", &[Source, Name, Header, Rows]),
    ("measured_kmc_event_timestamp.variants", &[Source, Name, Header, Rows]),
    ("measured_kmc_halfword_flag_table.variants", &[Source, Name, Header, Rows]),
    ("measured_kmc_halfword_count_loop.variants", &[Source, Name, Header, Rows]),
    ("measured_kmc_indexed_byte_table.variants", &[Source, Name, Header, Rows]),
    ("measured_kmc_inferred_table_widths.variants", &[Source, Name, Header, Rows]),
    ("measured_kmc_indirect_byte_table.variants", &[Source, Name, Header, Rows]),
    ("measured_kmc_invariant_row.variants", &[Source, Name, Header, Rows]),
    ("measured_kmc_list_count.variants", &[Source, Name, Header, Rows]),
    ("measured_square_loads.variants", &[Source, Name, Header, Rows]),
    ("measured_kmc_list_append.variants", &[Source, Name, Header, Rows]),
    ("measured_kmc_null_table_loop.variants", &[Source, Name, Header, Rows]),
    ("measured_kmc_byte_cursor_return.variants", &[Source, Name, Header, Rows]),
    ("measured_kmc_varbyte_accumulator.variants", &[Source, Name, Header, Rows]),
    ("measured_kmc_varbyte_initialization.variants", &[Source, Name, Header, Rows]),
    ("measured_kmc_boolean_loop_flag.variants", &[Source, Name, Header, Rows]),
    ("measured_kmc_masked_rank_counter.variants", &[Source, Name, Header, Rows]),
    ("measured_kmc_unsigned_indexed_byte.variants", &[Source, Name, Header, Rows, Asm]),
    ("measured_kmc_event_record.variants", &[Source, Name, Header, Rows]),
    ("measured_kmc_flag_update.variants", &[Source, Name, Header, Rows]),
    ("measured_kmc_global_stores.variants", &[Source, Name, Header, Rows, Null]),
    ("measured_kmc_flow.variants", &[Source, Name, Header, Rows]),
    ("measured_kmc_input.variants", &[Source, Name, Header, Rows, Null]),
    ("measured_halfword_switch.variants", &[Source, Name, Header, Rows]),
    ("measured_halfword_index.variants", &[Source, Name, Header, Rows, Asm]),
    ("measured_halfword_stores.variants", &[Source, Name, Rows, Null]),
    ("measured_kmc_repeated_reads.variants", &[Source, Name, Header, Rows, Null]),
    ("measured_kmc_record_reads.variants", &[Source, Name, Header, Rows, Null]),
    ("measured_kmc_relocated_pool.variants", &[Source, Name, Header, Rows, Null]),
    ("measured_kmc_relocated_fields.variants", &[Source, Name, Header, Rows, Null]),
    ("measured_kmc_split_table_index.variants", &[Source, Name, Header, Rows]),
    ("measured_kmc_stack_and_call.variants", &[Source, Name, Header, Rows, Null]),
    ("measured_kmc_scalar_shapes.variants", &[Source, Name, Header, Rows, Null, Flags]),
    ("measured_kmc_second_call_argument.variants", &[Source, Name, Header, Rows]),
    ("measured_kmc_lifetimes.variants", &[Source, Name, Header, Rows]),
    ("measured_kmc_message_thread.variants", &[Source, Name, Header, Rows]),
    ("measured_kmc_packed_bits.variants", &[Source, Name, Header, Rows]),
    ("measured_kmc_pointer_table_guard.variants", &[Source, Name, Header, Rows]),
    ("measured_kmc_two_byte_reader.variants", &[Source, Name, Header, Rows]),
    ("measured_kmc_variable_byte_cursor.variants", &[Source, Name, Header, Rows]),
    ("measured_kmc_byte_or.variants", &[Source, Name, Header, Rows]),
    ("measured_kmc_vector_square.variants", &[Source, Name, Header, Rows]),
    ("measured_kmc_wrappers.variants", &[Source, Name, Header, Rows]),
    ("measured_stack_records.variants", &[Source, Name, Header, Rows]),
];
/// IDO 7.1's measured families, before its frame-word candidates.
const IDO71: &[(&str, &[A])] = &[
    ("measured_ido_byte_cursor.variants", &[Source, Name, Header, Rows]),
    ("measured_ido_index_update.variants", &[Source, Name, Header, Rows]),
    ("measured_ido_callback_offset.variants", &[Source, Name, Header, Rows]),
];

/// The router's inputs, as the passes give them.
pub struct Inputs<'a> {
    pub source: &'a str,
    pub name: &'a str,
    pub header: &'a str,
    pub arch: &'a str,
    pub toolchain: &'a str,
    pub rows: &'a [search_rows::Row],
    pub asm: Option<&'a str>,
    pub flags: &'a [String],
    pub max_bytes: i64,
}

/// The library has no answer for these inputs yet (the caller runs its own router).
#[derive(Debug, PartialEq)]
pub struct Ni;

fn rows_value(rows: &[search_rows::Row]) -> Value {
    Value::List(rows.iter().map(|row| Value::Tuple(row.iter().map(|cell| Value::str(cell.as_str())).collect())).collect())
}

fn argument(kind: A, given: &Inputs, rows: &Value) -> Value {
    match kind {
        A::Source => Value::str(given.source),
        A::Name => Value::str(given.name),
        A::Header => Value::str(given.header),
        A::Toolchain => Value::str(given.toolchain),
        A::Arch => Value::str(given.arch),
        A::Rows => rows.clone(),
        A::Asm => given.asm.map_or(Value::Null, Value::str),
        A::AsmOr => Value::str(given.asm.unwrap_or("")),
        A::Flags => Value::strs(given.flags),
        A::MaxBytes => Value::Int(given.max_bytes),
        A::Null => Value::Null,
    }
}

/// One family's `[(family, source)]`, or `Ni` when it hands back or answers something else.
fn call(name: &str, kinds: &[A], given: &Inputs, rows: &Value) -> Result<Vec<(String, String)>, Ni> {
    let args: Vec<String> = kinds.iter().map(|kind| argument(*kind, given, rows).to_wire()).collect();
    let answer = registry::call(name, &args).map_err(|_| Ni)?;
    let mut out = vec![];
    for item in answer.items().ok_or(Ni)? {
        match item.items() {
            Some([Value::Str(family), Value::Str(source)]) => out.push((family.clone(), source.clone())),
            _ => return Err(Ni),
        }
    }
    Ok(out)
}

fn run(table: &[(&str, &[A])], given: &Inputs, rows: &Value, out: &mut Vec<(String, String)>) -> Result<(), Ni> {
    for (name, kinds) in table {
        out.extend(call(name, kinds, given, rows)?);
    }
    Ok(())
}

/// `stack_padding_repairs.frame_word_candidates`: the frame's growth, from the processor's stack-layout reading
/// (`mips_stack.repair_layout`), names how many unused words a frame the target made bigger reserves.
fn frame_word_candidates(given: &Inputs, rows: &[search_rows::Row]) -> Result<Vec<(String, String)>, Ni> {
    if given.arch != "mips" {
        return Ok(vec![]); // only MIPS has a stack-layout reader
    }
    let chars: Vec<[Vec<char>; 3]> = rows.iter().map(|r| [r[0].chars().collect(), r[1].chars().collect(), r[2].chars().collect()]).collect();
    let delta = match super::mips_stack::repair_layout(&chars, true).ok_or(Ni)? {
        Some(repair) => repair.layout.frame_delta.unwrap_or(0),
        None => 0,
    };
    if delta <= 0 {
        return Ok(vec![]);
    }
    let source: Vec<char> = given.source.chars().collect();
    let name: Vec<char> = given.name.chars().collect();
    let delta = isize::try_from(delta).map_err(|_| Ni)?;
    Ok(super::frame_padding_repairs::positioned_variants(&source, &name, delta)
        .into_iter()
        .map(|(family, text)| (family.iter().collect(), text.iter().collect()))
        .collect())
}

/// The measured part of `proposals` both toolchain paths share: the rows normalised and filtered, `None` when no row differs
/// (the Python router then answers its jump-table list, empty in these passes).
fn measured_rows(given: &Inputs) -> Option<Vec<search_rows::Row>> {
    let rows = search_rows::normalized(given.rows);
    rows.iter().any(|row| row[0] != " ").then_some(rows)
}

/// `proposals(source, name, header, arch, toolchain, rows, asm, flags=flags)` with no jump tables, resolver or game data.
pub fn proposals(given: &Inputs) -> Result<Vec<(String, String)>, Ni> {
    if given.arch != "mips" || !GATED.iter().any(|prefix| given.toolchain.starts_with(prefix)) || given.rows.is_empty() {
        return Ok(vec![]);
    }
    let Some(rows) = measured_rows(given) else { return Ok(vec![]) };
    let mut out = measured_prefix_rows(given, &rows)?;
    if given.toolchain.starts_with("ido-7.1") {
        run(IDO71, given, &rows_value(&rows), &mut out)?;
        out.extend(frame_word_candidates(given, &rows)?);
        return Ok(out);
    }
    if given.toolchain.starts_with("gcc-egcs") {
        // EGCS stops after the prefix: only a difference in nothing but float register numbers stages squared terms
        if floating_only(&rows)? {
            run(EGCS, given, &rows_value(&rows), &mut out)?;
        }
        return Ok(out);
    }
    if given.toolchain.starts_with("ido-5.3") {
        ido53(given, &rows, &mut out)?;
        return Ok(out);
    }
    Err(Ni) // the target/candidate half of the router is still the app's (KMC GCC)
}

/// The router's `_instructions(rows, side)`: each side's non-empty lines, with whether the row differs.
fn instructions(rows: &[search_rows::Row], side: usize) -> Vec<(bool, String)> {
    rows.iter().filter(|row| !row[side].is_empty()).map(|row| (row[0] != " ", row[side].clone())).collect()
}

/// One source repair asked with its witness (`module.repair(source, name, header, witness)`), its candidates kept.
fn witnessed(name: &str, given: &Inputs, witness: Value, out: &mut Vec<(String, String)>) -> Result<(), Ni> {
    let args: Vec<String> = [Value::str(given.source), Value::str(given.name), Value::str(given.header), witness].iter().map(Value::to_wire).collect();
    let answer = registry::call(name, &args).map_err(|_| Ni)?;
    for item in answer.items().ok_or(Ni)? {
        match item.items() {
            Some([Value::Str(family), Value::Str(source)]) => out.push((family.clone(), source.clone())),
            _ => return Err(Ni),
        }
    }
    Ok(())
}

fn int(n: i128) -> Result<Value, Ni> {
    i64::try_from(n).map(Value::Int).map_err(|_| Ni)
}

/// IDO 5.3 after the prefix: the IDO 5.3 branches of the memory-schedule, conversion and memory sub-routers, in that order.
fn ido53(given: &Inputs, rows: &[search_rows::Row], out: &mut Vec<(String, String)>) -> Result<(), Ni> {
    use super::ido53_diff_witnesses as w;
    let (target, candidate) = (instructions(rows, 1), instructions(rows, 2));
    let chains = w::zero_chain(&target, &candidate).ok_or(Ni)?;
    if !chains.is_empty() {
        let items = chains.iter().map(|(a, b, c)| Ok(Value::Tuple(vec![int(*a)?, int(*b)?, int(*c)?]))).collect::<Result<_, Ni>>()?;
        witnessed("target_memory_schedule_repairs.zero_chain", given, Value::List(items), out)?;
    }
    let callees = w::ido_reload(&target, &candidate);
    if !callees.is_empty() {
        witnessed("target_conversion_order_repairs.ido_store", given, Value::strs(&callees.into_iter().collect::<Vec<_>>()), out)?;
    }
    let offsets = w::timer_fields(&target, &candidate).ok_or(Ni)?;
    if !offsets.is_empty() {
        let items = offsets.iter().map(|n| int(*n)).collect::<Result<_, Ni>>()?;
        witnessed("target_memory_repairs.direct_timer", given, Value::List(items), out)?;
    }
    Ok(())
}

/// EGCS (gcc-egcs), when only float registers differ.
const EGCS: &[(&str, &[A])] = &[("observed_arithmetic_repairs.squared_terms", &[Source, Name, Header])];

/// `allocation_search.floating_only(rows, 'mips')`: every changed row is a replaced or inserted line (`r`, `i`) whose two
/// sides differ and read the same once each float register (`$f12`, `$fv0`, `$fa1`, ...) is spelled `$f`. `Ni` for
/// rows with other than ASCII text, where Python's `\d` and `\b` read more than this does.
fn floating_only(rows: &[search_rows::Row]) -> Result<bool, Ni> {
    if rows.iter().any(|row| row.iter().any(|cell| !cell.is_ascii())) {
        return Err(Ni);
    }
    let changed: Vec<&search_rows::Row> = rows.iter().filter(|row| row[0] != " ").collect();
    Ok(!changed.is_empty()
        && changed.iter().all(|row| (row[0] == "r" || row[0] == "i") && row[1] != row[2]
            && float_registers_spelled_f(&row[1]) == float_registers_spelled_f(&row[2])))
}

/// `re.sub(r'\$(?:f\d+|f[astv]\d+)\b', '$f', text)` for ASCII text.
fn float_registers_spelled_f(text: &str) -> String {
    let bytes = text.as_bytes();
    let word = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    let (mut out, mut i) = (String::with_capacity(text.len()), 0);
    while i < bytes.len() {
        if bytes[i] == b'$' && bytes.get(i + 1) == Some(&b'f') {
            let mut j = i + 2;
            if matches!(bytes.get(j), Some(b'a' | b's' | b't' | b'v')) {
                j += 1;
            }
            let digits = j;
            while bytes.get(j).is_some_and(u8::is_ascii_digit) {
                j += 1;
            }
            // shorter digit runs end between two digits, never at a boundary, so only the longest can match
            if j > digits && !bytes.get(j).copied().is_some_and(word) {
                out.push_str("$f");
                i = j;
                continue;
            }
        }
        out.push(bytes[i] as char);
        i += 1;
    }
    out
}

fn measured_prefix_rows(given: &Inputs, rows: &[search_rows::Row]) -> Result<Vec<(String, String)>, Ni> {
    let value = rows_value(rows);
    let mut out = vec![];
    run(GENERIC, given, &value, &mut out)?;
    if given.toolchain == "gcc-2.7.2-kmc" {
        run(KMC, given, &value, &mut out)?;
    }
    Ok(out)
}

/// The families `proposals` runs before it reads the target's and the candidate's instructions (the three measured families
/// and the KMC block), in its order: what the Python router's `measured_prefix` answers, for the toolchains whose rest is not
/// here yet.
pub fn measured_prefix(given: &Inputs) -> Result<Vec<(String, String)>, Ni> {
    if given.arch != "mips" || !GATED.iter().any(|prefix| given.toolchain.starts_with(prefix)) || given.rows.is_empty() {
        return Ok(vec![]);
    }
    match measured_rows(given) {
        Some(rows) => measured_prefix_rows(given, &rows),
        None => Ok(vec![]),
    }
}

/// Whether `proposals` answers for this toolchain whatever the rows (the rest of the router is not here yet).
pub fn covers(arch: &str, toolchain: &str) -> bool {
    arch != "mips" || !GATED.iter().any(|prefix| toolchain.starts_with(prefix)) || toolchain.starts_with("ido-7.1")
        || toolchain.starts_with("gcc-egcs") || toolchain.starts_with("ido-5.3")
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::cs;
    use super::fmt::{b, items, list, s, text, tuple};
    let function = name.strip_prefix("diff_gated_repairs.")?;
    if function == "covers" {
        let (arch, toolchain): (String, String) = (text(a.first()?).iter().collect(), text(a.get(1)?).iter().collect());
        return Some(b(covers(&arch, &toolchain)));
    }
    // (source, name, header, arch, toolchain, rows, asm, flags, max_bytes?)
    if a.len() < 8 || a[..6].iter().any(|x| *x == "none") {
        return Some("ni".into());
    }
    let string = |x: &str| -> String { text(x).iter().collect() };
    let mut rows = vec![];
    for row in items(a[5]) {
        let cells = items(row);
        if cells.len() != 3 || cells.iter().any(|cell| *cell == "none" || cell.starts_with('[')) {
            return Some("ni".into()); // the Python keeps only 3-text rows; anything else is its own reading
        }
        rows.push([string(cells[0]), string(cells[1]), string(cells[2])]);
    }
    let flags: Vec<String> = if a[7] == "none" { vec![] } else { items(a[7]).into_iter().map(string).collect() };
    let max_bytes = a.get(8).filter(|x| **x != "none").and_then(|x| x.parse().ok()).unwrap_or(MAX_SOURCE_BYTES);
    let (source, nm, header, arch, toolchain) = (string(a[0]), string(a[1]), string(a[2]), string(a[3]), string(a[4]));
    let asm = (a[6] != "none").then(|| string(a[6]));
    let given = Inputs { source: &source, name: &nm, header: &header, arch: &arch, toolchain: &toolchain, rows: &rows,
                         asm: asm.as_deref(), flags: &flags, max_bytes };
    let answer = match function {
        "proposals" => proposals(&given),
        "measured_prefix" => measured_prefix(&given),
        _ => return None,
    };
    Some(match answer {
        Ok(pairs) => list(&pairs, |(family, source)| tuple(&[s(&cs(family)), s(&cs(source))])),
        Err(Ni) => "ni".into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "int f(int a) {\n    int b;\n    int c;\n    b = a + 1;\n    c = g(b);\n    return c;\n}\n";

    fn row(marker: &str, target: &str, candidate: &str) -> search_rows::Row {
        [marker.to_string(), target.to_string(), candidate.to_string()]
    }

    fn inputs<'a>(toolchain: &'a str, rows: &'a [search_rows::Row]) -> Inputs<'a> {
        Inputs { source: SOURCE, name: "f", header: "", arch: "mips", toolchain, rows, asm: Some(""), flags: &[], max_bytes: MAX_SOURCE_BYTES }
    }

    #[test]
    fn other_processors_ungated_toolchains_and_equal_rows_make_nothing() {
        let grown = [row("i", "addiu $sp, $sp, -32", "addiu $sp, $sp, -24")];
        assert_eq!(proposals(&Inputs { arch: "arm", ..inputs("ido-7.1", &grown) }), Ok(vec![]));
        assert_eq!(proposals(&inputs("gcc-2.8.1", &grown)), Ok(vec![]));
        assert_eq!(proposals(&inputs("ido-7.1", &[])), Ok(vec![]));
        // a %lo of an automatic name the linker proves equal to the number is no difference
        let same = [row("i", "addiu $a0, $a0, %lo(D_80001234)", "addiu $a0, $a0, 0x1234")];
        assert_eq!(proposals(&inputs("ido-7.1", &same)), Ok(vec![]));
    }

    #[test]
    fn the_paths_not_moved_yet_hand_back() {
        let grown = [row("i", "addiu $sp, $sp, -32", "addiu $sp, $sp, -24")];
        for toolchain in ["gcc-2.7.2-kmc"] {
            assert_eq!(proposals(&inputs(toolchain, &grown)), Err(Ni), "{toolchain}");
            assert!(measured_prefix(&inputs(toolchain, &grown)).is_ok(), "{toolchain}");
            assert!(!covers("mips", toolchain));
        }
        assert!(covers("mips", "ido-7.1") && covers("mips", "gcc-egcs-1.1.2") && covers("mips", "ido-5.3")
            && covers("mips", "gcc-2.8.1")
            && covers("arm", "gcc-2.7.2-kmc"));
    }

    #[test]
    fn egcs_stages_squared_terms_only_when_float_registers_alone_differ() {
        let source = "float f(float *p) {\n    float x;\n    float y;\n    x = p[0];\n    y = p[1];\n    return x * x + y * y;\n}\n";
        let float_only = [row("r", "mul.s $f0, $f12, $f12", "mul.s $f2, $f12, $f12"), row("r", "add.s $fv0, $f0, $f4", "add.s $fv0, $f2, $f4")];
        let given = Inputs { source, ..inputs("gcc-egcs-1.1.2", &float_only) };
        let answer = proposals(&given).unwrap();
        let squares = super::super::observed_arithmetic_repairs::squared_terms(&source.chars().collect::<Vec<_>>(), &['f'], &[]);
        assert!(!squares.is_empty());
        assert!(answer.ends_with(&squares.iter().map(|(f, s)| (f.clone(), s.iter().collect())).collect::<Vec<(String, String)>>()));
        let other = [row("r", "mul.s $f0, $f12, $f12", "add.s $f0, $f12, $f12")];
        assert_eq!(proposals(&Inputs { source, ..inputs("gcc-egcs-1.1.2", &other) }), measured_prefix(&Inputs { source, ..inputs("gcc-egcs-1.1.2", &other) }));
        assert_eq!(float_registers_spelled_f("lwc1 $f12x, $fa1 $ft10 $f"), "lwc1 $f12x, $f $f $f");
        assert_eq!(floating_only(&[row("d", "mov.s $f0, $f2", "")]), Ok(false));
    }

    #[test]
    fn ido_7_1_reserves_the_words_a_bigger_target_frame_holds() {
        let grown = [row(" ", "addiu $sp, $sp, -32", "addiu $sp, $sp, -32"), row("i", "addiu $sp, $sp, -40", "addiu $sp, $sp, -32")];
        let answer = proposals(&inputs("ido-7.1", &grown)).unwrap();
        let expected = super::super::frame_padding_repairs::positioned_variants(&SOURCE.chars().collect::<Vec<_>>(), &['f'], 8);
        assert!(!expected.is_empty());
        assert!(answer.ends_with(&expected.iter().map(|(f, s)| (f.iter().collect(), s.iter().collect())).collect::<Vec<(String, String)>>()));
    }

    #[test]
    fn dispatch_answers_in_the_wire_format_and_hands_back_odd_rows() {
        let wire = |v: Value| v.to_wire();
        let rows = Value::List(vec![Value::Tuple(vec![Value::str("i"), Value::str("addiu $sp, $sp, -40"), Value::str("addiu $sp, $sp, -32")])]);
        let args = [wire(Value::str(SOURCE)), wire(Value::str("f")), wire(Value::str("")), wire(Value::str("mips")), wire(Value::str("ido-7.1")),
                    wire(rows), wire(Value::str("")), wire(Value::List(vec![]))];
        let answer = registry::call("diff_gated_repairs.proposals", &args.to_vec()).unwrap();
        assert!(!answer.items().unwrap().is_empty());
        let mut odd = args.to_vec();
        odd[5] = wire(Value::List(vec![Value::List(vec![Value::str("i")])]));
        assert!(registry::call("diff_gated_repairs.proposals", &odd).is_err());
        let covers = registry::call("diff_gated_repairs.covers", &[wire(Value::str("mips")), wire(Value::str("ido-7.1"))]).unwrap();
        assert_eq!(covers.as_bool(), Some(true));
    }
}
