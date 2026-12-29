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
    /// 65536, the Python default `max_bytes=65536` for `natural_pointer_spill.variants`
    MaxBytes64k,
    BigEndian,
    Null,
}

/// One step in a router block: either a `[(family, source)]` call or an `Option<source>` rewrite tagged with its family.
enum Step {
    Vec(&'static str, &'static [A]),
    Opt(&'static str, &'static str, &'static [A]),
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

/// KMC GCC post-prefix block 1 (lines 578–595 of app/diff_gated_repairs.py): between `target_memory_schedule_diff_repairs`
/// and `target_inline_storage_diff_repairs`. Families that require `read_data` (`unsigned_float_bias`, `masked_slot_dispatch`,
/// `switch_pointer_calls`) or `resolve` (`measured_teardown_pointer_order`, `measured_loop_count_pointer`,
/// `measured_child_slot_update`, `measured_call_slot_setup`, `measured_indexed_setup`, `measured_flag_count_loop`) return `[]`
/// immediately when those callbacks are absent, so they are omitted here.
const KMC_EARLY_TAIL: &[(&str, &[A])] = &[
    ("direct_relocated_call_base.variants", &[Source, Name, Header, Rows]),
    ("measured_loop_key_copy.variants", &[Source, Name, Header, Rows, Flags]),
    ("measured_coordinate_staging.variants", &[Source, Name, Header, Rows]),
    ("measured_field_base_lifetimes.variants", &[Source, Name, Header, Rows]),
    ("fixed_blend_staging.variants", &[Source, Name, Rows, Header]),
    ("measured_storage_shapes.variants", &[Source, Name, Header, Rows, AsmOr, BigEndian]),
    ("short_leaf_drafts.variants", &[Source, Name, AsmOr, Header]),
];

/// KMC GCC post-prefix block 2 (lines 599–723 of app/diff_gated_repairs.py): between `stack_padding_repairs.layout_candidates`
/// and `passthrough_argument_repairs.shifted_call_variants`. Families that return `[]`/`None` immediately when `resolve` is
/// absent (`measured_list_key_search`, `measured_byte_loop_key`, `measured_byte_signature`, `measured_conditional_call_stage`,
/// `measured_slot_flip_copy`, `measured_conditional_flag_owner`, `measured_zero_record_pairs`, `measured_saved_global`,
/// `measured_callback_loop`, `relocated_byte_table`, `relocated_global_update.*`, `relocated_pointer_reloads`,
/// `ordered_halfword_updates`) are omitted here.
const KMC_MID_TAIL: &[Step] = &[
    Step::Opt("uncached_read_repairs.rewrite", "measured_uncached_word_read", &[Source, Name, AsmOr, Null]),
    Step::Vec("measured_control_flow.variants", &[Source, Name, Rows]),
    Step::Vec("measured_cursor_loop_tail.variants", &[Source, Name, Rows]),
    Step::Vec("measured_cursor_publish.variants", &[Source, Name, Rows]),
    Step::Vec("shared_return_repairs.result_copy_variants", &[Source, Name, Rows]),
    Step::Vec("guard_reset_scheduling.variants", &[Source, Name, Header, Rows]),
    Step::Vec("global_pointer_local_repairs.scoped_field_reads", &[Source, Name, Rows]),
    Step::Vec("measured_global_rebase.variants", &[Source, Name, Header, Rows, Null]),
    Step::Vec("measured_two_list_allocation.variants", &[Source, Name, Header, Rows]),
    Step::Vec("measured_strided_halfword_copy.variants", &[Source, Name, Header, Rows]),
    Step::Vec("measured_saved_pointer_copy.variants", &[Source, Name, Header, Rows]),
    Step::Vec("measured_forward_entry_pointer.variants", &[Source, Name, Header, Rows, AsmOr]),
    Step::Vec("measured_frameless_padding.variants", &[Source, Name, Header, Rows]),
    Step::Vec("frame_gap_scaffold.from_rows", &[Source, Name, Rows]),
    Step::Vec("private_record_padding.variants", &[Source, Name, Rows, Header]),
    Step::Vec("measured_packed_quad.variants", &[Source, Name, Header, Rows, Flags, BigEndian]),
    Step::Vec("measured_indexed_allocations.variants", &[Source, Name, Header, Rows]),
    Step::Vec("measured_guarded_zero.variants", &[Source, Name, Header, Rows]),
    Step::Vec("measured_record_pointer_update.variants", &[Source, Name, Header, Rows]),
    Step::Vec("measured_record_ramp.variants", &[Source, Name, Header, Rows]),
    Step::Vec("measured_region_search.variants", &[Source, Name, Header, Rows]),
    Step::Vec("measured_loop_delta_snapshot.variants", &[Source, Name, Header, Rows]),
    Step::Vec("measured_magnitude_conversion.variants", &[Source, Name, Header, Rows]),
    Step::Vec("measured_command_word_schedule.variants", &[Source, Name, Header, Rows]),
    Step::Vec("measured_parameter_clock_load.variants", &[Source, Name, Header, Rows]),
    Step::Vec("measured_byte_search_loop.variants", &[Source, Name, Header, Rows]),
    Step::Vec("measured_indexed_mode_tail.variants", &[Source, Name, Header, Rows]),
    Step::Vec("measured_byte_fallback_return.variants", &[Source, Name, Header, Rows]),
    Step::Vec("measured_lookup_owner.variants", &[Source, Name, Header, Rows]),
    Step::Vec("measured_branch_byte_stores.variants", &[Source, Name, Header, Rows]),
    Step::Vec("measured_branch_byte_tail.variants", &[Source, Name, Header, Rows]),
    Step::Vec("stack_vector_call_reload.variants", &[Source, Name, AsmOr]),
    Step::Vec("measured_word_byte_packing.variants", &[Source, Name, Header, Rows]),
    Step::Vec("measured_wide_division_stride.variants", &[Source, Name, Header, Rows]),
    Step::Vec("measured_packing_stage.variants", &[Source, Name, Header, Rows]),
    Step::Vec("measured_loop_search_target.variants", &[Source, Name, Header, Rows]),
    Step::Vec("measured_memory_order.variants", &[Source, Name, Rows, Null, Header]),
    Step::Vec("measured_memory_order.staged_field_masks", &[Source, Name, Rows, Header]),
    Step::Vec("search_exit_loop_repairs.sentinel_byte_guard_variants", &[Source, Name, Rows]),
    Step::Vec("loop_counter_roles_repairs.guarded_reuse_variants", &[Source, Name, Rows]),
    Step::Vec("measured_float_grid_stores.variants", &[Source, Name, Rows]),
    Step::Vec("measured_staged_float_order.variants", &[Source, Name, Rows, Header]),
    Step::Vec("natural_pointer_spill.variants", &[Source, Name, Rows, Header, MaxBytes64k]),
    Step::Vec("native_float_spill.variants", &[Source, Name, Rows, Header, MaxBytes]),
    Step::Vec("native_float_spill.setup_copy_variants", &[Source, Name, Rows, Header, MaxBytes]),
    Step::Vec("native_setup_call_zeros.variants", &[Source, Name, Rows, Header, MaxBytes]),
    Step::Vec("shared_reset_rebalance.variants", &[Source, Name, Rows, Header]),
    Step::Vec("measured_forwarded_pointer.variants", &[Source, Name, Header, AsmOr]),
    Step::Vec("float_intermediate_repairs.repeated_products", &[Source, Name, Rows]),
    Step::Vec("measured_expression_repairs.variants", &[Source, Name, Header, Rows]),
    Step::Vec("stack_byte_init_repairs.variants", &[Source, Name, Header, Rows]),
    Step::Vec("measured_temporary_repairs.variants", &[Source, Name, Rows]),
    Step::Opt("measured_mmio_polling.rewrite", "measured_mmio_polling", &[Source, Name, AsmOr, Header]),
    Step::Opt("likely_branch_cursor.rewrite", "likely_branch_cursor", &[Source, Name, AsmOr, Header]),
    Step::Opt("stack_fill_drafts.rewrite", "descending_stack_fill", &[Source, Name, AsmOr, Header]),
    Step::Opt("stack_fill_drafts.rewrite_ascending", "ascending_stack_fill", &[Source, Name, AsmOr, Header]),
    Step::Opt("stack_header_buffer.rewrite", "stack_header_buffer", &[Source, Name, AsmOr, Header]),
    Step::Opt("stack_read_retry.rewrite", "stack_read_retry", &[Source, Name, AsmOr, Header]),
    Step::Opt("stack_read_retry.rewrite_inline", "stack_read_inline_compare", &[Source, Name, AsmOr, Header]),
    Step::Opt("float_matrix_identity.rewrite", "float_matrix_identity", &[Source, Name, AsmOr, Header]),
    Step::Opt("packed_matrix_conversion.rewrite", "packed_matrix_conversion", &[Source, Name, AsmOr, Header]),
    Step::Opt("byte_cursor_postincrements.rewrite", "byte_cursor_postincrements", &[Source, Name, AsmOr, Header]),
    Step::Opt("aligned_allocator_request.rewrite", "aligned_allocator_request", &[Source, Name, AsmOr, Header]),
    Step::Opt("indexed_field_cursor.rewrite", "indexed_field_cursor", &[Source, Name, AsmOr, Header]),
    Step::Opt("split_dispatch_zero_case.rewrite", "split_dispatch_zero_case", &[Source, Name, AsmOr, Header]),
    Step::Opt("field_snapshot_copies.rewrite", "field_snapshot_copies", &[Source, Name, AsmOr, Header]),
    Step::Opt("aligned_stack_read.rewrite", "aligned_stack_read", &[Source, Name, AsmOr]),
    Step::Opt("guard_inversion_repairs.rewrite_byte_toggle", "byte_flag_branch_orientation", &[Source, Name, AsmOr, Header]),
    Step::Opt("kmc_cast_repairs.rewrite_float_table", "direct_float_table_load", &[Source, Name, AsmOr, Header]),
    Step::Opt("direct_mapped_address.rewrite", "direct_mapped_address", &[Source, Name, AsmOr, Header]),
    Step::Opt("global_pointer_local_repairs.rewrite_list_transfer", "list_node_transfer", &[Source, Name, AsmOr, Header]),
    Step::Opt("global_pointer_local_repairs.rewrite_linked_insert", "linked_insert", &[Source, Name, AsmOr, Header]),
    Step::Opt("shared_return_repairs.rewrite_global_guard", "guarded_global_return", &[Source, Name, AsmOr]),
    Step::Opt("passthrough_argument_repairs.missing_entry_argument", "entry_wrapper_argument", &[Source, Name, AsmOr, Header]),
];

/// KMC GCC post-prefix block 3, part A (lines 728–738): before the `big_endian`-gated `signed_byte_base_variants`.
/// `target_string_repairs.verified_variants` returns `[]` without `read_data`, so it is omitted here.
const KMC_LATE_TAIL_A: &[Step] = &[
    Step::Vec("measured_callback_repairs.variants", &[Source, Name, Rows]),
    Step::Opt("measured_address_repairs.rewrite_byte_offsets", "byte_scaled_global_offset", &[Source, Name, AsmOr, Header]),
    Step::Vec("measured_address_repairs.variants", &[Source, Name, Header, Rows, Null]),
    Step::Vec("measured_pointer_displacement.variants", &[Source, Name, Header, Rows]),
    Step::Vec("measured_pointer_scale.variants", &[Source, Name, Header, Rows]),
    Step::Vec("measured_immediate_repairs.variants", &[Source, Name, Rows]),
    Step::Vec("measured_case_float_sign.variants", &[Source, Name, Rows]),
    Step::Vec("measured_narrow_use.variants", &[Source, Name, Rows]),
    Step::Vec("symbol_width_repairs.signed_halfword_load_variants", &[Source, Name, Rows]),
];

/// KMC GCC post-prefix block 3, part B (lines 741–745): after `signed_byte_base_variants`, before the three
/// `target_*_diff_repairs` sub-routers.
const KMC_LATE_TAIL_B: &[(&str, &[A])] = &[
    ("measured_narrow_use.boolean_byte_carriers", &[Source, Name, Rows]),
    ("measured_narrow_use.byte_backedge_variants", &[Source, Name, Rows]),
    ("measured_narrow_use.shared_halfword_index_variants", &[Source, Name, Rows]),
    ("kmc_cast_repairs.variants", &[Source, Name, Header, Rows, Flags]),
    ("measured_null_iteration_store.variants", &[Source, Name, Rows]),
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
    pub big_endian: bool,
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
        A::MaxBytes64k => Value::Int(65536),
        A::BigEndian => Value::Bool(given.big_endian),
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

fn call_opt(name: &str, family: &str, kinds: &[A], given: &Inputs, rows: &Value) -> Result<Option<(String, String)>, Ni> {
    let args: Vec<String> = kinds.iter().map(|kind| argument(*kind, given, rows).to_wire()).collect();
    let answer = registry::call(name, &args).map_err(|_| Ni)?;
    match answer {
        Value::Null => Ok(None),
        Value::Str(source) => Ok(Some((family.to_string(), source))),
        _ => Err(Ni),
    }
}

fn run_steps(steps: &[Step], given: &Inputs, rows: &Value, out: &mut Vec<(String, String)>) -> Result<(), Ni> {
    for step in steps {
        match step {
            Step::Vec(name, kinds) => out.extend(call(name, kinds, given, rows)?),
            Step::Opt(name, family, kinds) => {
                if let Some(pair) = call_opt(name, family, kinds, given, rows)? {
                    out.push(pair);
                }
            }
        }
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
    if given.toolchain.starts_with("gcc-2.7.2-kmc") {
        kmc_full(given, &rows, &mut out)?;
        return Ok(out);
    }
    Err(Ni)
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
    // The type and storage proof reads the actual header. Keep this measured child to the
    // profile that supplied it, with no command-line macros or implicit extra includes.
    if given.toolchain == "ido-5.3"
        && given.flags.iter().map(String::as_str).eq(["-O2", "-mips1", "-G", "0", "-non_shared", "-Xcpluscomm", "-Wab,-r4300_mul"])
        && floating_only(rows)?
        && rows.iter().filter(|row| row[0] == "r" && row[1].starts_with("mul.d ")).count() == 2
    {
        let tail = target[target.len().saturating_sub(14)..].iter().map(|(_, op)| op.as_str()).collect::<Vec<_>>().join("\n");
        if let Some(child) = super::tail_return_inline::scoped_double_product(given.source, given.name, given.header, &tail) {
            out.push(("scoped_double_product_return".into(), child));
        }
    }
    Ok(())
}

/// EGCS (gcc-egcs), when only float registers differ.
const EGCS: &[(&str, &[A])] = &[("observed_arithmetic_repairs.squared_terms", &[Source, Name, Header])];

/// `allocation_search.floating_only(rows, 'mips')`: every changed row is a replaced or inserted line (`r`, `i`) whose two
/// sides differ and read the same once each float register (`$f12`, `$fv0`, `$fa1`, ...) is spelled `$f`. `Ni` for
/// rows with other than ASCII text, where Python's `\d` and `\b` read more than this does.
pub(crate) fn floating_only(rows: &[search_rows::Row]) -> Result<bool, Ni> {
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

/// The four library-only blocks of KMC GCC's `diff_gated_repairs.proposals` when no callbacks (`resolve`, `read_data`,
/// `symbols`) are given, in one pass (rows normalised once):
/// - `[0]`: `measured_prefix` (the three generic families + the ~150-family KMC prefix block)
/// - `[1]`: early KMC tail (lines 578–595, between `target_memory_schedule_diff_repairs` and `target_inline_storage_diff_repairs`)
/// - `[2]`: mid KMC tail (lines 599–723, between `stack_padding_repairs` and `passthrough_argument_repairs.shifted_call_variants`)
/// - `[3]`: late KMC tail (lines 728–750, including `target_guard_width_diff_repairs`, `target_edge_diff_repairs`, and
///   `target_schedule_diff_repairs`).
pub fn kmc_library_blocks(given: &Inputs) -> Result<[Vec<(String, String)>; 4], Ni> {
    if given.arch != "mips" || !given.toolchain.starts_with("gcc-2.7.2-kmc") || given.rows.is_empty() {
        return Ok([vec![], vec![], vec![], vec![]]);
    }
    let Some(rows) = measured_rows(given) else { return Ok([vec![], vec![], vec![], vec![]]) };
    let value = rows_value(&rows);
    let mut prefix = vec![];
    run(GENERIC, given, &value, &mut prefix)?;
    if given.toolchain == "gcc-2.7.2-kmc" {
        run(KMC, given, &value, &mut prefix)?;
    }
    let mut early = vec![];
    run(KMC_EARLY_TAIL, given, &value, &mut early)?;
    let mut mid = vec![];
    run_steps(KMC_MID_TAIL, given, &value, &mut mid)?;
    let mut late = vec![];
    run_steps(KMC_LATE_TAIL_A, given, &value, &mut late)?;
    if given.big_endian {
        late.extend(call("symbol_width_repairs.signed_byte_base_variants", &[Source, Name, Rows, Header], given, &value)?);
    }
    run(KMC_LATE_TAIL_B, given, &value, &mut late)?;
    let (target, candidate) = (instructions(&rows, 1), instructions(&rows, 2));
    let asm_str = given.asm.unwrap_or("");
    for (family, text) in super::target_guard_width_diff_repairs::proposals(
        given.source, given.name, given.header, &rows, &target, &candidate, asm_str,
    ).ok_or(Ni)? {
        late.push((family, text.into_iter().collect()));
    }
    for (family, text) in super::target_edge_diff_repairs::proposals(
        given.source, given.name, given.header, &rows, &target, &candidate, asm_str, given.big_endian, given.flags,
    ).ok_or(Ni)? {
        late.push((family, text.into_iter().collect()));
    }
    for (family, text) in super::target_schedule_diff_repairs::proposals(
        given.source, given.name, given.header, &rows, &target, &candidate, given.flags,
    ).ok_or(Ni)? {
        late.push((family, text.into_iter().collect()));
    }
    Ok([prefix, early, mid, late])
}

fn released_reload(code: &[(bool, String)]) -> std::collections::BTreeSet<isize> {
    use super::target_schedule_diff_repairs::fm;
    let pat = r"([ls][wd]c1)\s+\$[a-z0-9]+,\s*((?:-(?:0x[0-9a-f]+|[1-9][0-9]*|0)|(?:0x[0-9a-f]+|[1-9][0-9]*|0))?\(\$[a-z0-9]+\))";
    let mut out = std::collections::BTreeSet::new();
    for w in code.windows(2) {
        let ((store_diff, store), (load_diff, load)) = (&w[0], &w[1]);
        if !(*store_diff || *load_diff) {
            continue;
        }
        let (Some(s), Some(l)) = (fm(pat, store), fm(pat, load)) else { continue };
        let sop = s.g(1);
        let lop = l.g(1);
        let saddr = s.g(2);
        let laddr = l.g(2);
        if sop.starts_with('s') && format!("l{}", &sop[1..]) == lop && saddr == laddr && !laddr.contains("($sp)") {
            out.insert(if sop == "swc1" { 4 } else { 8 });
        }
    }
    out
}

fn entry_read(code: &[(bool, String)]) -> bool {
    use super::target_schedule_diff_repairs::{branch_like, fm, starts};
    let pat = r"lw\s+\$[a-z0-9]+,\s*(?:0x0|0)?\((?!\$sp\b)\$[a-z0-9]+\)";
    for (index, (changed, text)) in code.iter().enumerate() {
        if fm(pat, text).is_none() {
            continue;
        }
        for (next_changed, address) in &code[(index + 1).min(code.len())..(index + 4).min(code.len())] {
            if (*changed || *next_changed) && address.starts_with("lui ") {
                return true;
            }
            if branch_like(address) || starts(r"j\w*\s", address) {
                break;
            }
        }
    }
    false
}

fn delay_values(code: &[(bool, String)]) -> Option<std::collections::BTreeSet<i128>> {
    use super::target_schedule_diff_repairs::{branch_like, fm, int};
    let move_pat = r"move\s+(?!\$zero\b)\$[a-z0-9]+,\s*\$zero";
    let imm_pat = r"(?:addiu|ori)\s+(?!\$zero\b)\$[a-z0-9]+,\s*\$zero,\s*(0x[0-9a-f]+|[1-9][0-9]*|0)";
    let mut out = std::collections::BTreeSet::new();
    for w in code.windows(2) {
        let ((branch_diff, branch), (init_diff, init)) = (&w[0], &w[1]);
        if !(*branch_diff || *init_diff) || !branch_like(branch) {
            continue;
        }
        if fm(move_pat, init).is_some() {
            out.insert(0);
        } else if let Some(hit) = fm(imm_pat, init) {
            out.insert(int(&hit.g(1))?);
        }
    }
    Some(out)
}

fn has_double_conversion(code: &[(bool, String)]) -> bool {
    use super::target_schedule_diff_repairs::{fm, starts};
    let lui_pat = r"lui\s+\$[a-z0-9]+,\s*(?:0x8000|32768)";
    for (i, (_, compare)) in code.iter().enumerate() {
        if !starts(r"c\.(?:le|lt)\.d\s", compare) {
            continue;
        }
        let window = &code[i.saturating_sub(6)..(i + 24).min(code.len())];
        if window.iter().any(|(c, _)| *c)
            && window.iter().any(|(_, op)| starts(r"trunc\.w\.d\s", op))
            && window.iter().any(|(_, op)| fm(lui_pat, op).is_some())
            && window.iter().any(|(_, op)| op.starts_with("or "))
        {
            return true;
        }
    }
    false
}

fn division_pairs(code: &[(bool, String)]) -> Option<Vec<(i128, i128)>> {
    use super::target_schedule_diff_repairs::{branch_like, fm, int};
    use std::collections::BTreeMap;
    let imm_pat = r"(?:0x[0-9a-f]+|[1-9][0-9]*|0)";
    let mfhi_pat = r"mfhi\s+(\$[a-z0-9]+)";
    let srl_pat = &format!(r"srl\s+\$[a-z0-9]+,\s*(\$[a-z0-9]+),\s*({imm_pat})");
    let mut constants: BTreeMap<String, (i128, bool)> = BTreeMap::new();
    let mut divisors: Vec<(i128, bool)> = vec![];
    for (index, &(mut changed, ref line)) in code.iter().enumerate() {
        let (opcode, text) = line.split_once(' ').unwrap_or((line.as_str(), ""));
        let args: Vec<&str> = text.split(',').map(str::trim).collect();
        let rd = args[0];
        let mut val: Option<i128> = None;
        if branch_like(line) || matches!(opcode, "b" | "bc1f" | "bc1t" | "j" | "jr" | "jal" | "jalr") {
            constants.clear();
        }
        if matches!(opcode, "li" | "lui") && args.len() == 2 && fm(imm_pat, args[1]).is_some() {
            let v = int(args[1])?;
            val = Some(if opcode == "lui" { v << 16 } else { v });
        } else if matches!(opcode, "ori" | "addiu") && args.len() == 3 && fm(imm_pat, args[2]).is_some() {
            let base = constants
                .get(args[1])
                .copied()
                .or_else(|| (args[1] == "$zero").then_some((0, false)));
            if let Some((bval, bchg)) = base {
                let mut imm = int(args[2])?;
                if opcode == "addiu" && imm >= 0x8000 {
                    imm -= 0x10000;
                }
                val = Some(if opcode == "ori" { bval | imm } else { (bval + imm) & 0xffffffff });
                changed |= bchg;
            }
        } else if opcode == "divu" && (args.len() == 2 || args.len() == 3) {
            let last = *args.last().unwrap();
            let constant = constants
                .get(last)
                .copied()
                .or_else(|| fm(imm_pat, last).and_then(|_| int(last).map(|v| (v, false))));
            if let Some((cval, cchg)) = constant {
                if 1 < cval && cval <= 65535 {
                    divisors.push((cval, changed || cchg));
                }
            }
        } else if opcode == "multu" && args.len() == 2 {
            let operands: Vec<(i128, bool)> = args.iter().filter_map(|r| constants.get(*r).copied()).collect();
            let following = &code[(index + 1).min(code.len())..(index + 3).min(code.len())];
            if operands.len() == 1 && following.len() == 2 {
                let (magic, magic_changed) = operands[0];
                if let (Some(mfhi), Some(shift)) = (fm(mfhi_pat, &following[0].1), fm(srl_pat, &following[1].1)) {
                    let sh = int(&shift.g(2))?;
                    if mfhi.g(1) == shift.g(1) && magic > 0 && 0 < sh && sh < 32 {
                        let numerator = 1i128 << (32 + sh);
                        let divisor = (numerator + magic - 1) / magic;
                        if 1 < divisor && divisor <= 65535 && (numerator + divisor - 1) / divisor == magic {
                            divisors.push((divisor, changed || magic_changed || following[0].0 || following[1].0));
                        }
                    }
                }
            }
        }
        if let Some(v) = val {
            constants.insert(rd.to_string(), (v, changed));
        } else if !matches!(opcode, "divu" | "multu" | "mult" | "sw" | "sh" | "sb" | "swc1" | "sdc1") {
            constants.remove(rd);
        }
    }
    let mut out = vec![];
    let mut seen = std::collections::BTreeSet::new();
    let cap = divisors.len().min(16);
    for i in 0..cap {
        let (first, a) = divisors[i];
        for &(second, b) in &divisors[i + 1..(i + 17).min(divisors.len())] {
            if (a || b) && seen.insert((first, second)) {
                out.push((first, second));
            }
        }
    }
    Some(out)
}

fn register_only(rows: &[search_rows::Row]) -> bool {
    use super::helpers::rx;
    let re = rx(&[&super::cs(r"\$[A-Za-z0-9]+\b")], 0);
    let sub = |s: &str| -> String {
        let t: Vec<char> = s.chars().collect();
        let mut out = String::new();
        let mut last = 0;
        for m in re.find_all(&t) {
            out.extend(&t[last..m[0].unwrap()]);
            out.push_str("$reg");
            last = m[1].unwrap();
        }
        out.extend(&t[last..]);
        out
    };
    let changed: Vec<&search_rows::Row> = rows.iter().filter(|r| r[0] != " ").collect();
    !changed.is_empty() && changed.iter().all(|r| r[0] == "r" && sub(&r[1]) == sub(&r[2]))
}

fn push_chars(out: &mut Vec<(String, String)>, items: Vec<(String, Vec<char>)>) {
    for (family, text) in items {
        out.push((family, text.into_iter().collect()));
    }
}

/// Complete KMC GCC path after `measured_prefix_rows`, matching `app/diff_gated_repairs.py` in exact order.
fn kmc_full(given: &Inputs, rows: &[search_rows::Row], out: &mut Vec<(String, String)>) -> Result<(), Ni> {
    use super::cs;
    use super::target_schedule_diff_repairs::{branch_like, starts};
    let value = rows_value(rows);
    let (target, candidate) = (instructions(rows, 1), instructions(rows, 2));
    let asm_str = given.asm.unwrap_or("");
    let chars: Vec<[Vec<char>; 3]> = rows.iter().map(|r| [cs(&r[0]), cs(&r[1]), cs(&r[2])]).collect();
    let frame = super::mips_stack::repair_layout(&chars, true).ok_or(Ni)?;

    // 1. target_memory_schedule_diff_repairs
    push_chars(out, super::target_memory_schedule_diff_repairs::proposals(
        given.source, given.name, given.header, given.toolchain, rows, &target, &candidate, asm_str, given.big_endian, given.flags,
    ).ok_or(Ni)?);
    // 2. KMC_EARLY_TAIL
    run(KMC_EARLY_TAIL, given, &value, out)?;
    // 3. target_inline_storage_diff_repairs
    push_chars(out, super::target_inline_storage_diff_repairs::proposals(
        given.source, given.name, given.header, rows, &target, &candidate, asm_str,
    ).ok_or(Ni)?);
    // 4. stack_padding_repairs.layout_candidates
    push_chars(out, super::stack_padding_repairs::layout_candidates(
        given.source, given.name, given.header, given.arch, rows, given.flags, asm_str, frame.as_ref(),
    ).ok_or(Ni)?);
    // 5. KMC_MID_TAIL
    run_steps(KMC_MID_TAIL, given, &value, out)?;
    // 6. passthrough_argument_repairs.shifted_call_variants
    push_chars(out, super::passthrough_argument_repairs::shifted_call_variants(
        given.source, given.name, given.header, asm_str, rows,
    ).map_err(|_| Ni)?);
    // 7. loop_storage_shapes.measured_copy_setup
    let (src_c, nm_c, hdr_c, asm_c) = (cs(given.source), cs(given.name), cs(given.header), cs(asm_str));
    if let Some(cand) = super::loop_storage_shapes::measured_copy_setup(&src_c, &nm_c, &asm_c, &hdr_c).ok_or(Ni)? {
        out.push(("measured_copy_loop_setup".to_string(), cand.into_iter().collect()));
    }
    // 8. KMC_LATE_TAIL_A + big_endian + KMC_LATE_TAIL_B + guard_width + edge + schedule
    run_steps(KMC_LATE_TAIL_A, given, &value, out)?;
    if given.big_endian {
        out.extend(call("symbol_width_repairs.signed_byte_base_variants", &[Source, Name, Rows, Header], given, &value)?);
    }
    run(KMC_LATE_TAIL_B, given, &value, out)?;
    push_chars(out, super::target_guard_width_diff_repairs::proposals(
        given.source, given.name, given.header, rows, &target, &candidate, asm_str,
    ).ok_or(Ni)?);
    push_chars(out, super::target_edge_diff_repairs::proposals(
        given.source, given.name, given.header, rows, &target, &candidate, asm_str, given.big_endian, given.flags,
    ).ok_or(Ni)?);
    push_chars(out, super::target_schedule_diff_repairs::proposals(
        given.source, given.name, given.header, rows, &target, &candidate, given.flags,
    ).ok_or(Ni)?);
    // 9. target_conversion_diff_repairs
    push_chars(out, super::target_conversion_diff_repairs::proposals(
        given.source, given.name, given.header, given.toolchain, rows, &target, &candidate, asm_str,
    ).ok_or(Ni)?);
    // 10. target_memory_diff_repairs
    push_chars(out, super::target_memory_diff_repairs::proposals(
        given.source, given.name, given.header, rows, asm_str, &target, &candidate, given.toolchain, given.big_endian,
    ).ok_or(Ni)?);
    // 11. operand_and_edge_search
    push_chars(out, super::operand_and_edge_search::proposals(
        given.source, given.name, given.header, asm_str, &target, &candidate, given.flags,
    ).ok_or(Ni)?);
    // 12. measured_mips_repairs
    push_chars(out, super::measured_mips_repairs::proposals(
        given.source, given.name, given.header, rows, asm_str, &target, &candidate, frame.as_ref(),
    ).ok_or(Ni)?);
    // 13. Final storage / flow / arithmetic tail
    let widths: Vec<isize> = released_reload(&target).difference(&released_reload(&candidate)).copied().collect();
    if widths.len() == 1 {
        push_chars(out, super::observed_storage_repairs::staged_reload(&src_c, &nm_c, &hdr_c, widths[0]));
    }
    if let Some(f) = &frame {
        if f.layout.frame_delta == Some(0) && !f.layout.saved_deltas.iter().any(|&d| d != 0) {
            let local_deltas: Vec<i64> = f.layout.local_deltas.iter().map(|&d| i64::try_from(d).map_err(|_| Ni)).collect::<Result<_, _>>()?;
            push_chars(out, super::observed_storage_repairs::redistribute(&src_c, &nm_c, &hdr_c, &local_deltas).ok_or(Ni)?);
        }
    }
    if entry_read(&target) && !entry_read(&candidate) {
        push_chars(out, super::observed_flow_repairs::first_read(&src_c, &nm_c, &hdr_c));
    }
    if !asm_str.is_empty() && target.iter().any(|(c, t)| *c && branch_like(t)) {
        let sentinels = super::loop_sentinel_repairs::target_sentinels(&asm_c);
        if !sentinels.is_empty() {
            let vals: std::collections::BTreeSet<i128> = sentinels.into_iter().map(|v| i128::try_from(v).map_err(|_| Ni)).collect::<Result<_, _>>()?;
            push_chars(out, super::observed_flow_repairs::sentinel_loop(&src_c, &nm_c, &hdr_c, &vals).ok_or(Ni)?);
        }
    }
    let dvals: std::collections::BTreeSet<i128> = delay_values(&target).ok_or(Ni)?.difference(&delay_values(&candidate).ok_or(Ni)?).copied().collect();
    if !dvals.is_empty() {
        push_chars(out, super::observed_flow_repairs::guarded_initializer(&src_c, &nm_c, &hdr_c, &dvals).ok_or(Ni)?);
    }
    if has_double_conversion(&target) && !has_double_conversion(&candidate) {
        push_chars(out, super::observed_arithmetic_repairs::double_unsigned(&src_c, &nm_c, &hdr_c));
    }
    if target.iter().any(|(c, t)| *c && starts(r"(?:divu|multu|mfhi|srl)\s", t)) {
        let pairs = division_pairs(&target).ok_or(Ni)?;
        if !pairs.is_empty() {
            push_chars(out, super::observed_arithmetic_repairs::separated_divisions(&src_c, &nm_c, &hdr_c, &pairs).ok_or(Ni)?);
        }
    }
    if register_only(rows) && target.iter().any(|(c, t)| *c && starts(r"(?:subu?|sltu?)\s", t)) {
        push_chars(out, super::observed_arithmetic_repairs::in_place_minmax(&src_c, &nm_c, &hdr_c));
    }
    Ok(())
}

/// Whether `proposals` answers for this toolchain whatever the rows (all gated MIPS toolchains are now covered in Rust).
pub fn covers(arch: &str, toolchain: &str) -> bool {
    arch != "mips" || !GATED.iter().any(|prefix| toolchain.starts_with(prefix)) || toolchain.starts_with("ido-7.1")
        || toolchain.starts_with("gcc-egcs") || toolchain.starts_with("ido-5.3") || toolchain.starts_with("gcc-2.7.2-kmc")
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::cs;
    use super::fmt::{b, items, list, s, text, tuple};
    let function = name.strip_prefix("diff_gated_repairs.")?;
    if function == "covers" {
        let (arch, toolchain): (String, String) = (text(a.first()?).iter().collect(), text(a.get(1)?).iter().collect());
        return Some(b(covers(&arch, &toolchain)));
    }
    // (source, name, header, arch, toolchain, rows, asm, flags, max_bytes?, big_endian?)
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
    let big_endian = a.get(9).is_some_and(|x| matches!(*x, "1" | "true" | "b:1"));
    let (source, nm, header, arch, toolchain) = (string(a[0]), string(a[1]), string(a[2]), string(a[3]), string(a[4]));
    let asm = (a[6] != "none").then(|| string(a[6]));
    let given = Inputs { source: &source, name: &nm, header: &header, arch: &arch, toolchain: &toolchain, rows: &rows,
                         asm: asm.as_deref(), flags: &flags, max_bytes, big_endian };
    if function == "kmc_library_blocks" {
        return Some(match kmc_library_blocks(&given) {
            Ok(blocks) => list(&blocks, |pairs| list(pairs, |(family, source)| tuple(&[s(&cs(family)), s(&cs(source))]))),
            Err(Ni) => "ni".into(),
        });
    }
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
        Inputs { source: SOURCE, name: "f", header: "", arch: "mips", toolchain, rows, asm: Some(""), flags: &[],
                 max_bytes: MAX_SOURCE_BYTES, big_endian: false }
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
    fn all_gated_toolchains_are_covered() {
        let grown = [row("i", "addiu $sp, $sp, -32", "addiu $sp, $sp, -24")];
        for toolchain in ["gcc-2.7.2-kmc", "ido-7.1", "gcc-egcs-1.1.2", "ido-5.3"] {
            assert!(proposals(&inputs(toolchain, &grown)).is_ok(), "{toolchain}");
            assert!(measured_prefix(&inputs(toolchain, &grown)).is_ok(), "{toolchain}");
            assert!(covers("mips", toolchain), "{toolchain}");
        }
        assert!(covers("mips", "gcc-2.8.1") && covers("arm", "gcc-2.7.2-kmc"));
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

    #[test]
    fn kmc_library_blocks_runs_all_four_blocks_and_dispatches() {
        let grown = [row("i", "addiu $sp, $sp, -32", "addiu $sp, $sp, -24")];
        let g = inputs("gcc-2.7.2-kmc", &grown);
        let rv = rows_value(&grown);
        for (name, kinds) in KMC_EARLY_TAIL {
            assert!(call(name, kinds, &g, &rv).is_ok(), "KMC_EARLY_TAIL failed: {name}");
        }
        for step in KMC_MID_TAIL {
            match step {
                Step::Vec(name, kinds) => assert!(call(name, kinds, &g, &rv).is_ok(), "KMC_MID_TAIL Vec failed: {name}"),
                Step::Opt(name, fam, kinds) => assert!(call_opt(name, fam, kinds, &g, &rv).is_ok(), "KMC_MID_TAIL Opt failed: {name}"),
            }
        }
        for step in KMC_LATE_TAIL_A {
            match step {
                Step::Vec(name, kinds) => assert!(call(name, kinds, &g, &rv).is_ok(), "KMC_LATE_TAIL_A Vec failed: {name}"),
                Step::Opt(name, fam, kinds) => assert!(call_opt(name, fam, kinds, &g, &rv).is_ok(), "KMC_LATE_TAIL_A Opt failed: {name}"),
            }
        }
        for (name, kinds) in KMC_LATE_TAIL_B {
            assert!(call(name, kinds, &g, &rv).is_ok(), "KMC_LATE_TAIL_B failed: {name}");
        }
        let blocks = kmc_library_blocks(&g).unwrap();
        assert_eq!(blocks.len(), 4);
        assert_eq!(blocks[0], measured_prefix(&inputs("gcc-2.7.2-kmc", &grown)).unwrap());
        let be = kmc_library_blocks(&Inputs { big_endian: true, ..inputs("gcc-2.7.2-kmc", &grown) }).unwrap();
        assert_eq!(be.len(), 4);
        // Non-KMC toolchains and equal rows return four empty blocks.
        assert_eq!(kmc_library_blocks(&inputs("ido-7.1", &grown)), Ok([vec![], vec![], vec![], vec![]]));
        let same = [row(" ", "addiu $sp, $sp, -32", "addiu $sp, $sp, -32")];
        assert_eq!(kmc_library_blocks(&inputs("gcc-2.7.2-kmc", &same)), Ok([vec![], vec![], vec![], vec![]]));
        // Wire dispatch returns a 4-element list.
        let wire = |v: Value| v.to_wire();
        let rows = Value::List(vec![Value::Tuple(vec![Value::str("i"), Value::str("addiu $sp, $sp, -32"), Value::str("addiu $sp, $sp, -24")])]);
        let args = vec![wire(Value::str(SOURCE)), wire(Value::str("f")), wire(Value::str("")), wire(Value::str("mips")),
                        wire(Value::str("gcc-2.7.2-kmc")), wire(rows), wire(Value::str("")), wire(Value::List(vec![])),
                        wire(Value::Int(MAX_SOURCE_BYTES)), wire(Value::Bool(true))];
        let answer = registry::call("diff_gated_repairs.kmc_library_blocks", &args).unwrap();
        assert_eq!(answer.items().unwrap().len(), 4);
    }
}
