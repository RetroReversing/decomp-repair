"""Integration tests for Rust-only repair modules discovered via `registry`."""
import pathlib

import pytest

from decomprepair import _rust_core, registry

SRC = pathlib.Path(registry.__file__).parent

RUST_ONLY_MODULES = (
    "literal_local_before_call",
    "byte_mask_bitfield",
    "countdown_loop_count_up",
    "ram_address_symbol_inline",
    "branch_value_loop_test",
    "kmc_expr_shape_repairs",
    "goto_constant_arm_unmerge",
    "address_store_value_read",
    "arm_moved_param_argument",
    "arm_untouched_param_argument",
    "staged_countdown_in_place",
    "index_store_offset_order",
    "indexed_member_store_swap",
    "arm_frame_stack_object",
    "base_offset_member_index",
    "constant_store_local",
    "constant_operand_local",
    "shared_store_early_return",
    "indirect_call_passthrough",
    "arm_call_veneer_indirect",
    "luvdis_label_symbol",
    "else_single_arm_swap",
    "constant_condition_local",
    "compound_compare_constant_local",
    "induction_step_fences",
    "stepped_giv_unreduce",
    "parallel_loop_role_share",
    "global_store_pointer_fence",
    "statement_into_next_block",
    "reused_temp_own_local",
    "scoped_pointer_capture",
    "array_store_pointer_fence",
    "goto_shared_macro_inline",
    "flag_toggle_polarity",
    "scalar_global_low_view",
    "unk_symbol_byte_offset",
    "cross_jump_tail_copy",
    "arm_scratch_repairs",
    "narrow_compare_zero_term",
    "swap_temp_batch",
    "statement_shape_repairs",
    "guard_tail_repairs",
    "track_copy_repairs",
    "chain_tail_repairs",
    "branch_shape_repairs",
    "jump_table_missing_cases",
    "constant_assignment_run_reverse",
    "loop_statement_bound_fence",
    "loop_head_invariant_copy",
    "unsigned_conversion_width",
    "add_assign_operand_order",
    "add_base_after_offset_const",
    "adjacent_byte_load_swap",
    "adjacent_word_load_swap",
    "big_endian_narrow_read_type",
    "bool_neg_mask_fill_loop",
    "callee_prototype_evidence",
    "cursor_fn_table_dispatch",
    "cursor_load_before_advance",
    "cursor_unwrap_load_before_advance",
    "reuse_staged_paired_result",
    "snapshot_copy_chain",
    "store_group_constant_fence",
    "store_target_order",
    "constant_local_weight_scope",
    "staged_swap32_expression",
    "table_scan_indexed_for",
    "byte_local_compare_widen",
    "dead_backedge_label",
    "latch_chain_repairs",
    "join_spelling_repairs",
    "shift_pair_statements",
    "goto_shared_call_inline",
    "and_or_arm_labels",
    "comma_flag_plain",
    "pointer_update_load_first",
    "stored_field_call_argument",
    "repeated_mask_local",
    "live_range_split_steering",
    "global_update_weight_split",
    "store_run_fence_base",
    "dead_float_extend_keep",
    "else_head_goto_copy",
    "dead_pointer_arm_temp",
    "scaled_argument_local_split",
    "arm_goto_tail_outline",
    "goto_exit_tail_copy",
    "goto_exit_tail_flip_copy",
    "relational_operand_mirror",
    "return_arm_into_prior_arm",
    "m2c_field_offset_pointer_fold",
    "join_command_into_arms",
    "clamp_copy_locals",
    "loop_bound_inner_own",
    "label_if_goto_copy",
    "return_chain_repairs",
    "dead_local_reuse",
    "leaf_block_staging",
    "join_call_into_arms",
    "preheader_local_inline",
    "shared_index_row_split",
    "call_argument_scratch_local",
    "call_chain_ternary_argument",
    "call_result_local_product",
    "stage_negation_stack_store",
    "stage_signed_shift_count",
    "array_scan_cursor_reuse",
    "div_mod_quotient_reuse",
    "extern_char_array_to_ptr_array",
    "extern_ptr_to_array",
    "float_compare_operand_flip",
    "float_cursor_vtable_dispatch",
    "clamp_signed_bitmask_to_if",
    "float_four_term_dot_tree_balance",
    "loop_head_volatile_ptr_reload",
    "param_ptr_dual_base_local",
    "linear_3d_index_term_order",
    "refcount_predec_and_guard",
    "reverse_const_fill_to_forward_for",
    "u16_high_byte_shift7_to_ge_8000",
    "float_mul_operand_swap",
    "linked_list_unlink_advance_order",
    "param_void_ptr_alias_local",
    "stack_array_to_scalar_addr",
    "ptr_int_addu_cast_swap",
    "typed_global_array_promote",
    "signed_pow2_mod_collapse",
    "const_init_sink_to_branch",
    "gfx_struct_store_ascending_order",
    "negated_bitop_split_inplace",
    "return_zero_to_zero_local",
    "void_call_sink_past_const_stores",
    "call_hoist_before_base_ptr",
    "call_arg_neg1_to_u8_ff",
    "ptr_stride_scale_halve",
    "do_loop_init_bitmask_inline",
    "bogus_base_ptr_deref_strip",
    "signed_pow2_div_shift_assign_collapse",
    "m2c_field_stride_halve",
    "packed_s16_param_widen_to_s32",
    "u32_to_f32_sqrtf_collapse",
    "call_drop_trailing_mult_hi_arg",
    "void_ptr_ptr_step_quarter",
    "sink_loop_top_shift_to_bottom",
    "unmangle_sentinel_search_loop",
    "raw_addr_deref_to_extern_symbol",
    "u16_bitmask_local_widen_to_s32",
    "strip_param_in_alias",
    "do_loop_tail_ptr_add_to_for_top",
    "u32_callee_ret_to_s32_for_div",
    "double_cursor_postinc_restore",
    "nested_eq_zero_flag_to_or_return_one",
    "bitwise_and_cmp_to_logical_and",
    "stack_local_size_adjust",
    "cpp_ctor_malloc_this_collapse",
    "narrow_return_deref_type",
    "switch_case_break_to_return",
    "m2c_field_scaled_add_to_array_index",
    "sp_offset_scalar_to_array",
    "float_sub_local_hoist",
    "float_to_u32_collapse",
    "for_increment_ptr_before_index",
    "for_loop_cursor_param_copy",
    "gfx_packet_postinc_cursor",
    "cursor_advanced_base_store",
    "nested_else_disjunction",
    "trailing_call_into_arms",
    "m2c_gbi_chain_cmd",
    "dead_index_walk_local",
    "loop_chain_cursor_split",
    "stored_field_reread",
    "volatile_publish_cursor_record",
    "global_fntable_float_cursor_dispatch",
    "hoist_field_load_before_ptr_offset",
    "hoist_loop_base_ptr_offset",
    "hoist_rmw_load_before_zero_stores",
    "hold_global_addr_across_calls",
    "indirect_list_unlink_order",
    "inline_global_loop_bound",
    "inplace_scratch_param_alias",
    "linked_list_early_return",
    "linked_list_node_match_walk",
    "local_pair_struct_stack",
    "lwc1_cvt_int_table_load",
    "null_guard_loop_scope",
    "gbi_command_swap",
    "empty_arm_dead_store",
    "loop_pointer_index_split",
    "or_exit_split",
    "restart_flag_label_sink",
    "byte_spill_declaration_order",
    "shared_arm_duplicate",
    "copy_chain_fence",
    "declaration_front",
    "member_test_local",
    "call_result_reuse",
    "pair_const_float_field_swap",
    "pointer_stride_descale",
    "polling_global_volatile_do_while",
    "ptr_preinc_before_call_to_index",
    "redundant_cvt_s_w_drop",
    "s16_param_widen_to_s32_for_call",
    "s16_store_sign_extend",
    "signed_byte_const_to_u8",
    "signed_zero_compare_flip",
    "u8_to_s8_u16_return",
    "vec3_const_y_store_order",
    "vec3_normalize_recip_scale",
    "void_alloc_return_restore",
    "void_callee_return_capture",
    "while_countdown_loop_order",
    "volatile_busy_wait_or_loop",
    "chain_prefix_run_into_arms",
    "arm_tail_into_else_if",
    "later_tail_goto_earlier_copy",
    "compound_test_arm_swap",
    "constant_init_past_exit_arm",
    "else_arm_out_of_line",
    "pointer_site_local_split",
    "init_pair_role_swap",
    "reread_into_dead_local",
    "value_arm_tail_copies",
    "constant_test_loop_fence",
    "global_cursor_array_index",
    "function_local_block_decl",
    "negation_store_through_alias",
    "sibling_block_local_split",
    "clamp_local_ternary_inline",
)


@pytest.mark.skipif(not _rust_core.available(), reason="Rust core cdylib not built")
def test_rust_only_modules_are_registered_without_python_twins():
    for name in RUST_ONLY_MODULES:
        assert not (SRC / f"{name}.py").exists(), f"{name} should be Rust-only"
        repair = registry.get(name)
        assert repair is not None, f"{name} missing from registry"
        assert repair.rust_only is True
        assert registry.problems(repair) == []


@pytest.mark.skipif(not _rust_core.available(), reason="Rust core cdylib not built")
def test_pointer_stride_descale_runs_via_registry():
    src = (
        "s32 func_test(void *arg0, f32 **arg1) {\n"
        "    M2C_FIELD(arg0, f32 *, 0x5C) = (f32) **arg1;\n"
        "    *arg1 += 4;\n"
        "    return 0;\n"
        "}\n"
    )
    out = registry.run("pointer_stride_descale", source=src, name="func_test")
    assert any(fam == "pointer_stride_descale" and "*arg1 += 1;" in text for fam, text in out)


@pytest.mark.skipif(not _rust_core.available(), reason="Rust core cdylib not built")
def test_cursor_load_before_advance_runs_via_registry():
    src = (
        "s32 func_test(const void *arg0, s32 **arg1) {\n"
        "    s32 *temp_v0;\n"
        "    temp_v0 = *arg1;\n"
        "    *arg1 = (s8 *) temp_v0 + 4;\n"
        "    if (M2C_FIELD(arg0, const s32 *, 0x20) != 0) {\n"
        "        *arg1 = (*temp_v0 * 4) + M2C_FIELD(arg0, const s32 *, 0x10);\n"
        "    }\n"
        "    return 0;\n"
        "}\n"
    )
    out = registry.run("cursor_load_before_advance", source=src, name="func_test")
    assert any("__cursor_val = *temp_v0;" in text and "const " not in text for _, text in out)


@pytest.mark.skipif(not _rust_core.available(), reason="Rust core cdylib not built")
def test_array_scan_cursor_reuse_runs_via_registry():
    source = """
int pick(void) {
    int values[3];
    int i;
    int minimum;
    int selected;
    fill(values);
    minimum = 100;
    selected = 0;
    for (i = 0; i < 3; i++) {
        if (values[i] < minimum) {
            minimum = values[i];
            selected = i;
        }
    }
    do { ball->speed = 4.0f; } while (0);
    return selected;
}
"""
    header = "typedef volatile int vint;\ntypedef struct { float speed; } Ball;\nextern Ball *ball;"
    asm = "lw $a0, %lo(ball)($v0)\nlwc1 $f0, 4($at)\nswc1 $f0, 8($a0)\n"
    out = registry.run("array_scan_cursor_reuse", source=source, name="pick", header=header, asm=asm)
    [(family, child)] = out
    assert family == "array_scan_cursor_reuse"
    assert "for (i = 0, cursor = values; i < 3; i++, cursor++)" in child
    assert "cursor = (int *)ball; ((Ball *)cursor)->speed = 4.0f;" in child


@pytest.mark.skipif(not _rust_core.available(), reason="Rust core cdylib not built")
def test_linked_list_early_return_runs_via_registry():
    src = (
        "void *func_test(void *arg0, s32 arg1) {\n"
        "    void *var_a0 = arg0;\n"
        "    void *var_v0 = NULL;\n"
        "    if (var_a0 != NULL) {\n"
        "loop_1:\n"
        "        if (arg1 != M2C_FIELD(var_a0, s32 *, 4)) {\n"
        "            var_a0 = M2C_FIELD(var_a0, void **, 0);\n"
        "            var_v0 = NULL;\n"
        "            if (var_a0 != NULL) {\n"
        "                goto loop_1;\n"
        "            }\n"
        "        } else {\n"
        "            var_v0 = var_a0;\n"
        "        }\n"
        "    }\n"
        "    return var_v0;\n"
        "}\n"
    )
    out = registry.run("linked_list_early_return", source=src, name="func_test")
    assert any(fam == "linked_list_early_return" and "while (var_a0 != NULL)" in text for fam, text in out)


@pytest.mark.skipif(not _rust_core.available(), reason="Rust core cdylib not built")
def test_float_to_u32_collapse_runs_via_registry():
    src = (
        "void func_test(void *arg0) {\n"
        "    f32 temp_fv1;\n"
        "    u16 var_a1;\n"
        "    temp_fv1 = M2C_FIELD(arg0, f32 *, 0x120);\n"
        "    if (temp_fv1 >= 2.1474836e9f) {\n"
        "        var_a1 = (s32) (temp_fv1 - 2.1474836e9f) | 0x80000000;\n"
        "        func_80021BEC(arg0, var_a1 & 0xFFFF);\n"
        "    } else {\n"
        "        var_a1 = (s32) temp_fv1;\n"
        "        func_80021BEC(arg0, var_a1 & 0xFFFF);\n"
        "    }\n"
        "}\n"
    )
    out = registry.run("float_to_u32_collapse", source=src, name="func_test")
    assert any("(u32)temp_fv1 & 0xFFFF" in text for _, text in out)


@pytest.mark.skipif(not _rust_core.available(), reason="Rust core cdylib not built")
def test_other_rust_only_families_run_via_registry():
    # lwc1_cvt_int_table_load
    src_cvt = "f32 func_test(s32 idx) {\n    return *(f32 *)(D_8005B8F0 + idx);\n}\n"
    out_cvt = registry.run("lwc1_cvt_int_table_load", source=src_cvt, name="func_test", asm="cvt.s.w $f0, $f0")
    assert any("(f32)*(s32 *)" in text for _, text in out_cvt)

    # big_endian_narrow_read_type
    src_be = "void func_test(s32 a) {\n    u8 x = *(s32 *)(D_80085590 + a);\n}\n"
    out_be = registry.run("big_endian_narrow_read_type", source=src_be, name="func_test")
    assert any("*(u8 *)" in text for _, text in out_be)

    # float_compare_operand_flip
    src_fc = (
        "s32 func_test(void *a, void *b) {\n"
        "    if (!(M2C_FIELD(a, f32 *, 0x14) < M2C_FIELD(b, f32 *, 0x14))) return 0;\n"
        "    return 1;\n"
        "}\n"
    )
    out_fc = registry.run("float_compare_operand_flip", source=src_fc, name="func_test")
    assert any("M2C_FIELD(a, f32 *, 0x14) > M2C_FIELD(b, f32 *, 0x14)" in text for _, text in out_fc)

    # callee_prototype_evidence
    src_cp = "void vec3f_xy_dist(void *, void *);\nvoid func_test(void) {\n    f32 unset_f0;\n    vec3f_xy_dist(a, b);\n}\n"
    out_cp = registry.run("callee_prototype_evidence", source=src_cp, name="func_test", asm="")
    assert any("f32 vec3f_xy_dist" in text and "unset_f0 = vec3f_xy_dist" in text for _, text in out_cp)

    # void_call_unset_v0_capture
    src_vu = "void func_80026690();\ns32 f(void) {\n    s32 unset_v0;\n    s32 *var_s0;\n    func_80026690(x);\n    var_s0 = unset_v0;\n    return 0;\n}\n"
    out_vu = registry.run("void_call_unset_v0_capture", source=src_vu, name="f")
    assert any("s32 *func_80026690()" in text and "var_s0 = func_80026690(x);" in text for _, text in out_vu)

    # cast_scalar_global_array_decl
    src_cs = "extern s32 D_80085658;\ns32 f(s32 i) { return ((s16 *)D_80085658)[i]; }\n"
    out_cs = registry.run("cast_scalar_global_array_decl", source=src_cs, name="f")
    assert any("extern s16 D_80085658[];" in text and "D_80085658[i]" in text for _, text in out_cs)

    # float_cast_int_deref_to_float_deref
    src_fi = "void f(void *arg0) { if (((f32)*(s32 *)((s8 *)arg0 + 0xF8)) < 1.0f) {} }\n"
    out_fi = registry.run("float_cast_int_deref_to_float_deref", source=src_fi, name="f")
    assert any("(*(volatile f32 *)((s8 *)arg0 + 0xF8))" in text for _, text in out_fi)

    # volatile_global_loop_inc
    src_vg = "extern s32 D_800606E4;\nvoid f(void) { while (1) { D_800606E4 += 1; } }\n"
    out_vg = registry.run("volatile_global_loop_inc", source=src_vg, name="f")
    assert any("extern volatile s32 D_800606E4;" in text for _, text in out_vg)

    # m2c_field_ptr_add_byte_type
    src_mp = "void f(void *p) { g(M2C_FIELD(p, M2C_UNK **, 4) + 0x14); }\n"
    out_mp = registry.run("m2c_field_ptr_add_byte_type", source=src_mp, name="f")
    assert any("M2C_FIELD(p, s8 **, 4) + 0x14" in text for _, text in out_mp)

    # or_chain_temp_swap
    src_oc = "void f(void) {\n    temp = ((v | 1) << 0x10) | v;\n    D_8005E92C = temp | 1;\n}\n"
    out_oc = registry.run("or_chain_temp_swap", source=src_oc, name="f")
    assert any("temp = ((v | 1) << 0x10) | 1;" in text for _, text in out_oc)

    # wide_const_to_u8_field_store
    src_wc = "void f(void *s0) { M2C_FIELD(s0, u8 *, 0x10C) = 0x808080; }\n"
    out_wc = registry.run("wide_const_to_u8_field_store", source=src_wc, name="f")
    assert any("M2C_FIELD(s0, s32 *, 0x10C) = 0x80808080;" in text for _, text in out_wc)

    # void_call_following_temp_v0_store
    src_vf = "void func_8002050C();\nvoid f(void) {\n    func_8002050C(5);\n    M2C_FIELD(buf, s16 *, 0x18) = (s16) temp_v0_2;\n}\n"
    out_vf = registry.run("void_call_following_temp_v0_store", source=src_vf, name="f")
    assert any("s32 func_8002050C();" in text and "M2C_FIELD(buf, s16 *, 0x18) = func_8002050C(5);" in text for _, text in out_vf)

    # ptr_add_int_cast_commute
    src_pa = "void f(void *var_s0, s32 n) { char *p = (char *)((n * 0x18) + var_s0); }\n"
    out_pa = registry.run("ptr_add_int_cast_commute", source=src_pa, name="f")
    assert any("((n * 0x18) + (s32)var_s0)" in text for _, text in out_pa)

    # loop_dec_after_tail_call
    src_ld = "void f(void) {\n    var_s0 = n - 1;\n    do {\n        a();\n        var_s0 -= 1;\n        b();\n    } while (var_s0 != -1);\n}\n"
    out_ld = registry.run("loop_dec_after_tail_call", source=src_ld, name="f")
    assert any("var_s0 = n;\n    var_s0--;" in text and "b();\n        var_s0 -= 1;" in text for _, text in out_ld)

    # hoist_indirect_callee_local
    src_hi = "s32 f(void *arg0, s32 idx) {\n    return (*(Fn1140 **)((u8 *)arg0 + 0x14))[idx](arg0);\n}\n"
    out_hi = registry.run("hoist_indirect_callee_local", source=src_hi, name="f")
    assert any("Fn1140 __fn =" in text and "return __fn(arg0);" in text for _, text in out_hi)

    # held_global_ptr_missing_deref
    src_hg = "void f(void) { s32 *held_D_8011F7DC = &D_8011F7DC; s32 a = (s32)held_D_8011F7DC; D_8011F7DC = a | 0x20; }\n"
    out_hg = registry.run("held_global_ptr_missing_deref", source=src_hg, name="f")
    assert any("s32 a = *held_D_8011F7DC;" in text and "*held_D_8011F7DC = a | 0x20;" in text for _, text in out_hg)

    # void_alloc_unset_v0_s16_store
    src_va = "void func_80026690(s32);\nvoid f(void *v) {\n    s32 unset_v0;\n    func_80026690(0xC);\n    M2C_FIELD(v, s32 *, 0x94) = (s32) unset_v0;\n    *(s32 *)unset_v0 = 1;\n}\n"
    out_va = registry.run("void_alloc_unset_v0_s16_store", source=src_va, name="f")
    assert any("void *func_80026690(s32);" in text and "*(s16 *)unset_v0 = 1;" in text for _, text in out_va)

    # same_offset_word_then_byte_store
    src_so = "void f(void *p, s32 arg4) {\n    M2C_FIELD(p, s32 *, 0x10C) = arg4;\n    M2C_FIELD(p, s32 *, 0x10C) = 0x80;\n}\n"
    out_so = registry.run("same_offset_word_then_byte_store", source=src_so, name="f")
    assert any("M2C_FIELD(p, s32 *, 0x10C) = arg4;" in text and "M2C_FIELD(p, u8 *, 0x10C) = 0x80;" in text for _, text in out_so)

    # void_alloc_return_unset_v0
    src_vr = "void func_80026690(s32);\ns32 f(s16 arg0) {\n    s32 unset_v0;\n    func_80026690(0x10);\n    if (unset_v0 != 0) {\n        return unset_v0;\n    }\n    return 0;\n}\n"
    out_vr = registry.run("void_alloc_return_unset_v0", source=src_vr, name="f")
    assert any("s32 func_80026690(s32);" in text and "unset_v0 = func_80026690(0x10);" in text for _, text in out_vr)

    # chained_float_field_store
    src_cf = "void f(void *p) {\n    f32 temp_fv0;\n    temp_fv0 = (f32) g(1, 2) / 100.0f;\n    M2C_FIELD(p, f32 *, 0xE4) = temp_fv0;\n    M2C_FIELD(p, f32 *, 0xE0) = temp_fv0;\n}\n"
    out_cf = registry.run("chained_float_field_store", source=src_cf, name="f")
    assert any("M2C_FIELD(p, f32 *, 0xE0) = M2C_FIELD(p, f32 *, 0xE4) = (f32) g(1, 2) / 100.0f;" in text for _, text in out_cf)

    # alloc_store_then_reload_local
    src_as = "void f(void *p) {\n    void *extra;\n    extra = func_80026690(0x10);\n    M2C_FIELD(p, void **, 0x94) = extra;\n}\n"
    out_as = registry.run("alloc_store_then_reload_local", source=src_as, name="f")
    assert any("M2C_FIELD(p, void **, 0x94) = func_80026690(0x10);" in text and "extra = M2C_FIELD(p, void **, 0x94);" in text for _, text in out_as)

    # same_offset_u8_wide_const_store
    src_su = "void f(void *p) {\n    (*(u8 *)((s8 *)p + 0x150)) = 0x205080;\n    (*(u8 *)((s8 *)p + 0x150)) = 0xFF;\n}\n"
    out_su = registry.run("same_offset_u8_wide_const_store", source=src_su, name="f")
    assert any("(*(s32 *)((s8 *)p + 0x150)) = 0x205080;" in text and "(*(u8 *)((s8 *)p + 0x150)) = 0xFF;" in text for _, text in out_su)

    # float_cmp_flag_pair_to_bitwise
    src_fc = "s32 f(f32 a, f32 b) {\n    var_v0 = 1;\n    if (!(a < 0.0f)) {\n        var_v0 = 0;\n    }\n    var_v1 = 1;\n    if (!(b < 0.0f)) {\n        var_v1 = 0;\n    }\n    if (!(var_v0 & var_v1)) {\n        return 1;\n    }\n    return 0;\n}\n"
    out_fc = registry.run("float_cmp_flag_pair_to_bitwise", source=src_fc, name="f")
    assert any("if (!(((a < 0.0f) & (b < 0.0f))))" in text for _, text in out_fc)

    # hex_float_bits_to_f32_literal
    src_hf = "void f(void *p) {\n    M2C_FIELD(p, f32 *, 0x11C) = 0xC28C0000;\n}\n"
    out_hf = registry.run("hex_float_bits_to_f32_literal", source=src_hf, name="f")
    assert any("M2C_FIELD(p, f32 *, 0x11C) = -70.0f;" in text for _, text in out_hf)

    # consecutive_f32_field_copies_to_s32
    src_cf = (
        "void f(void *arg0) {\n"
        "    M2C_FIELD(arg0, f32 *, 0x80) = (f32) M2C_FIELD(arg0, f32 *, 0x68);\n"
        "    M2C_FIELD(arg0, f32 *, 0x84) = (f32) M2C_FIELD(arg0, f32 *, 0x6C);\n"
        "    M2C_FIELD(arg0, f32 *, 0x88) = (f32) M2C_FIELD(arg0, f32 *, 0x70);\n"
        "    M2C_FIELD(arg0, f32 *, 0x8C) = (f32) M2C_FIELD(arg0, f32 *, 0x74);\n"
        "}\n"
    )
    out_cf = registry.run("consecutive_f32_field_copies_to_s32", source=src_cf, name="f")
    assert any("M2C_FIELD(arg0, s32 *, 0x80) = M2C_FIELD(arg0, s32 *, 0x68);" in text for _, text in out_cf)

    # unk_array_f32_literal_to_f32
    src_ua = "void f(void) {\n    M2C_UNK sp10[8];\n    sp10[1] = 0;\n    sp10[4] = 1.0f;\n}\n"
    out_ua = registry.run("unk_array_f32_literal_to_f32", source=src_ua, name="f")
    assert any("f32 sp10[8];" in text for _, text in out_ua)

    # extern_unk_addr_plus_offset_to_s8
    src_eu = "extern M2C_UNK func_80120F8C;\nvoid f(void) { g((s32) (&func_80120F8C + 0xC8)); }\n"
    out_eu = registry.run("extern_unk_addr_plus_offset_to_s8", source=src_eu, name="f")
    assert any("((s8 *)&func_80120F8C + 0xC8)" in text for _, text in out_eu)

    # m2c_field_addr_to_extern
    src_mf = "extern M2C_UNK func_80127AEC;\nvoid f(void) { M2C_FIELD(&func_80127AEC, u16 *, 0x302) = 0; }\n"
    out_mf = registry.run("m2c_field_addr_to_extern", source=src_mf, name="f")
    assert any("extern u16 D_80127DEE;" in text and "D_80127DEE = 0;" in text for _, text in out_mf)


@pytest.mark.skipif(not _rust_core.available(), reason="Rust core cdylib not built")
def test_arm_tail_families_run_via_registry():
    prefix = (
        "void f(void) {\n    if (a != 0) {\n        x = 1;\n    } else {\n        x = 2;\n    }\n"
        "    y = 1;\n    g(0);\n    h(2);\n}\n"
    )
    out = registry.run("chain_prefix_run_into_arms", source=prefix, name="f")
    assert any("        x = 1;\n        y = 1;\n        g(0);\n    } else {" in text for _, text in out)

    fold = (
        "void f(void) {\n    if (a != 0) {\n        g();\n        { h(1); return; }\n    }\n"
        "    if (b == 0) {\n        k();\n        return;\n    }\n    { h(1); return; }\n}\n"
    )
    out = registry.run("arm_tail_into_else_if", source=fold, name="f")
    assert any("    } else if (b == 0) {" in text and "g();\n    }" in text for _, text in out)

    goto = (
        "void f(void) {\n    if (a == 1) {\n        { if (load_game_from_pak() != 0) {\n            d = v;\n            return;\n        }\n"
        "        d = 0;\n        return; }\n    }\n    if (b == 2) {\n        w = 3;\n        if (load_game_from_pak() != 0) {\n"
        "            d = v;\n            return;\n        }\n        d = 0;\n        return;\n    }\n}\n"
    )
    out = registry.run("later_tail_goto_earlier_copy", source=goto, name="f")
    assert any("goto shared_tail_1;" in text and "shared_tail_1: {" in text for _, text in out)

    swap = (
        "void f(void) {\n    if (q) {\n        z = 0;\n    } else if ((s != 1) || (d != 0)) {\n        a = 1;\n        b = 2;\n"
        "        c = 3;\n    } else {\n        t = 2;\n        return;\n    }\n}\n"
    )
    out = registry.run("compound_test_arm_swap", source=swap, name="f")
    assert any("else if ((s == 1) && (d == 0)) {\n        t = 2;" in text for _, text in out)
