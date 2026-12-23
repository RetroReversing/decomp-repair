//! The JSON rules are repairs like any other: `registry::declared()` lists them (`rule:<id>`), and `registry::run` applies one.
use decomprepair_core::registry::{self, Context};

#[test]
fn the_shipped_rules_are_declared_beside_the_modules() {
    let all = registry::declared();
    let rules: Vec<&str> = all.iter().filter(|r| r.rule).map(|r| r.module.as_str()).collect();
    assert!(rules.contains(&"rule:abs_idiom"), "{rules:?}");
    assert!(rules.contains(&"rule:struct_field_copy_fold"), "{rules:?}");
    assert!(rules.contains(&"rule:float_inplace_stage"), "{rules:?}");
    assert!(rules.contains(&"rule:switch_arm_return_break"), "{rules:?}");
    assert!(rules.contains(&"rule:unfolded_symbol_sum_cast"), "{rules:?}");
    assert!(all.iter().filter(|r| !r.rule).count() >= 1487, "every module repair is still listed");
    let abs = registry::get("rule:abs_idiom").unwrap();
    assert_eq!(abs.families, ["abs_idiom", "abs_idiom_one"]);
    assert!(registry::problems(&abs).is_empty(), "{:?}", registry::problems(&abs));
}

// the same function and listing tests/rule_files.rs applies the rule to: two `x = -x` guards, a MIPS `negu` in the target
const ASM: &str = "glabel f\n/* 0 80001000 04420001 */  bltzl      $v0, .L80001008\n/* 4 80001004 00021023 */  negu       $v0, $v0\n.L80001008:\n/* 8 80001008 03E00008 */  jr         $ra\nendlabel f\n";
const TWO: &str = "void f(void *arg0) {\n    s32 var_v0;\n    s32 var_v0_2;\n    s32 temp_ft1;\n\n    var_v0 = (s32) (M2C_FIELD(arg0, f32 *, 4) - M2C_FIELD(arg0, f32 *, 8));\n    if (var_v0 < 0) {\n        var_v0 = -var_v0;\n    }\n    temp_ft1 = (s32) M2C_FIELD(arg0, f32 *, 0xC);\n    var_v0_2 = temp_ft1;\n    if (temp_ft1 < 0) {\n        var_v0_2 = -var_v0_2;\n    }\n}\n";

#[test]
fn a_rule_runs_through_the_registry_as_a_module_does() {
    use decomprepair_core::value::Value;
    let ctx = Context::new(TWO, "f").with("asm", Value::str(ASM));
    let out = registry::run("rule:abs_idiom", &ctx).expect("the rule runs");
    assert_eq!(out.len(), 3, "the whole-function child and one per site: {out:?}");
    assert!(out.iter().all(|(family, text)| family.starts_with("abs_idiom") && text.contains("abs(")), "{out:?}");
    // the gate: without a `negu` (or its `subu ... $zero` spelling) in the target nothing is proposed
    let shut = Context::new(TWO, "f").with("asm", Value::str(ASM.replace("negu", "addu")));
    assert!(registry::run("rule:abs_idiom", &shut).expect("the rule runs").is_empty());
    assert!(registry::run("rule:no_such_rule", &ctx).is_err());
}

// an arm that leaves the function where the target leaves the switch: `case 2: v = 2; return;` before another label
const ARMS: &str = "void g(s32 a, s32 *p) {\n    s32 v = 0;\n    switch (a) {\n        case 1:\n            v = 1;\n            return;\n        case 2:\n            if (p == 0) {\n                return;\n            }\n            v = 2;\n            return;\n        default:\n            v = 3;\n            break;\n    }\n    p[0] = v;\n}\n";

#[test]
fn a_switch_arm_return_becomes_a_break() {
    let out = registry::run("rule:switch_arm_return_break", &Context::new(ARMS, "g")).expect("the rule runs");
    let families: Vec<&str> = out.iter().map(|(family, _)| family.as_str()).collect();
    assert_eq!(families, ["switch_arm_return_break", "switch_arm_return_break_one", "switch_arm_return_break_one"]);
    let whole = ARMS.replace("v = 1;\n            return;", "v = 1;\n            break;").replace("v = 2;\n            return;", "v = 2;\n            break;");
    assert_eq!(out[0].1, whole, "both arms, and the guard's own return stays");
    // a return that no label follows (a guard, the function's end) is left alone, and so is a value's return
    let plain = "s32 g(s32 a) {\n    if (a) {\n        return 1;\n    }\n    switch (a) {\n        case 1:\n            return 2;\n        default:\n            return 3;\n    }\n}\n";
    assert!(registry::run("rule:switch_arm_return_break", &Context::new(plain, "g")).expect("the rule runs").is_empty());
}

// m2c's hoisted %hi as a pointer literal in one arm and the symbol's address in the other, read once (SN GCC 2.7.2)
const HI_ARM: &str = "extern f32 level;\nvoid h(void) {\n    switch (state) {\n    case 2: {\n        f32 *p;\n        vol += step;\n        if (vol >= 0x7FFF) {\n            vol = 0x7FFF;\n            state = 1;\n            p = (f32 *)0x80020000;\n        } else {\n            p = &level;\n        }\n        set(seq, (s32)(vol * *p));\n        }\n        break;\n    }\n}\n";
const HI_ASM: &str = "glabel h\n/* 0 80001000 3C028002 */  lui        $v0, %hi(D_800233FC)\n/* 4 80001004 3C028002 */  lui        $v0, (0x80020000 >> 16)\n/* 8 80001008 C4400000 */  lwc1       $f0, %lo(D_800233FC)($v0)\nendlabel h\n";

#[test]
fn a_hi_literal_pointer_arm_reads_the_symbol() {
    use decomprepair_core::value::Value;
    let ctx = Context::new(HI_ARM, "h").with("asm", Value::str(HI_ASM));
    let out = registry::run("rule:hi_literal_pointer_arm", &ctx).expect("the rule runs");
    assert_eq!(out.len(), 1, "{out:?}");
    let want = HI_ARM
        .replace("        f32 *p;\n", "")
        .replace("            p = (f32 *)0x80020000;\n        } else {\n            p = &level;\n        }", "        }")
        .replace("vol * *p", "vol * level");
    assert_eq!(out[0].1, want);
    // the other order: the symbol's arm first, the literal's arm (with the other statements) second
    let swapped = HI_ARM.replace(
        "        if (vol >= 0x7FFF) {\n            vol = 0x7FFF;\n            state = 1;\n            p = (f32 *)0x80020000;\n        } else {\n            p = &level;\n        }",
        "        if (vol < 0x7FFF) {\n            p = &level;\n        } else {\n            vol = 0x7FFF;\n            p = (f32 *)0x80020000;\n        }",
    );
    let out = registry::run("rule:hi_literal_pointer_arm", &Context::new(&swapped, "h").with("asm", Value::str(HI_ASM))).expect("the rule runs");
    assert_eq!(out.len(), 1, "{out:?}");
    assert!(out[0].1.contains("        if (vol < 0x7FFF) {\n        } else {\n            vol = 0x7FFF;\n        }\n        set(seq, (s32)(vol * level));"), "{}", out[0].1);
    // no `lui` of the literal in the target, another read of the pointer, or a literal with a low half: nothing
    let plain = HI_ASM.replace("(0x80020000 >> 16)", "%hi(D_800233FC)");
    assert!(registry::run("rule:hi_literal_pointer_arm", &Context::new(HI_ARM, "h").with("asm", Value::str(plain))).unwrap().is_empty());
    let twice = HI_ARM.replace("vol * *p));", "vol * *p));\n        use(p);");
    assert!(registry::run("rule:hi_literal_pointer_arm", &Context::new(&twice, "h").with("asm", Value::str(HI_ASM))).unwrap().is_empty());
    let low = HI_ARM.replace("0x80020000", "0x80023400");
    assert!(registry::run("rule:hi_literal_pointer_arm", &Context::new(&low, "h").with("asm", Value::str(HI_ASM.replace("0x80020000", "0x80023400")))).unwrap().is_empty());
}

#[test]
fn a_constant_factor_is_set_before_the_variable_operand() {
    use decomprepair_core::value::Value;
    let src = "void f(f32 dist, f32 range) {\n    f32 ratio;\n    f32 wide;\n\n    if (dist > 0.0f) {\n        ratio = (range - dist) / range;\n    } else {\n        ratio = 1.0f;\n    }\n    use(ratio);\n    wide = 0.5f * ratio;\n    send(wide);\n}\n";
    let ctx = Context::new(src, "f").with("asm", Value::str("mul.s $f0, $f0, $f2\n"));
    let out = registry::run("rule:constant_factor_before_variable_operand", &ctx).expect("the rule runs");
    assert_eq!(out.len(), 1, "{out:?}");
    let want = src.replace("    if (dist", "    wide = 0.5f;\n    if (dist").replace("wide = 0.5f * ratio;", "wide *= ratio;");
    assert_eq!(out[0].1, want);
    // the product's variable read between the two places: setting it early would change that read
    let read = src.replace("use(ratio);", "use(wide);");
    let ctx = Context::new(&read, "f").with("asm", Value::str("mul.s $f0, $f0, $f2\n"));
    assert!(registry::run("rule:constant_factor_before_variable_operand", &ctx).unwrap().is_empty());
}

#[test]
fn a_suffixed_float_local_staged_into_its_base() {
    use decomprepair_core::value::Value;
    let src = "void g(s32 flags, f32 ratio) {\n    f32 var_ft0;\n    f32 var_ft0_2;\n\n    var_ft0_2 = 0.5f;\n    if (flags & 1) {\n        var_ft0_2 = -0.5f;\n    }\n    use(flags);\n    var_ft0 = ratio * var_ft0_2;\n    send(var_ft0);\n}\n";
    let ctx = Context::new(src, "g").with("asm", Value::str("mul.s $f0, $f0, $f2\n"));
    let out = registry::run("rule:m2c_suffix_stage_into_product", &ctx).expect("the rule runs");
    assert_eq!(out.len(), 1, "{out:?}");
    assert!(!out[0].1.contains("var_ft0_2"), "{}", out[0].1);
    assert!(out[0].1.contains("var_ft0 = ratio * var_ft0;"), "{}", out[0].1);
    // the base read between the two places holds another value: no merge
    let read = src.replace("use(flags);", "use(var_ft0);");
    let ctx = Context::new(&read, "g").with("asm", Value::str("mul.s $f0, $f0, $f2\n"));
    assert!(registry::run("rule:m2c_suffix_stage_into_product", &ctx).unwrap().is_empty());
}

#[test]
fn a_goto_into_a_flag_tail_gets_the_constant_the_target_loads() {
    use decomprepair_core::value::Value;
    let src = "void f(Rec *a, s32 *p) {\n    if (a->x < 5) {\n        a->x = 5;\n        goto block_4;\n    }\n    if (a->x > 9) {\n        a->x = 9;\nblock_4:\n        *p |= 2;\n        a->y = 0;\n    }\n}\n";
    let asm = "\tstr r2, [r4, #0x5C]\n\tldr r0, [r5, #0x00]\n\tmovs r1, #0x04\n\tb _1\n\tstr r0, [r4, #0x5C]\n\tldr r0, [r5, #0x00]\n\tmovs r1, #0x02\n_1:\n\torrs r0, r1\n\tstr r0, [r5, #0x00]\n";
    let run = |src: &str, asm: &str| registry::run("rule:thumb_goto_or_tail_arm_constant", &Context::new(src, "f").with("asm", Value::str(asm))).expect("the rule runs");
    let out = run(src, asm);
    assert_eq!(out.len(), 1, "{out:?}");
    let want = src
        .replace("        goto block_4;\n    }\n    if", "        *p |= 0x04;\n        a->y = 0;\n    } else if")
        .replace("block_4:\n", "");
    assert_eq!(out[0].1, want);
    // the second arm's constant is not the target's, or the second test has an `else`
    assert!(run(&src.replace("|= 2", "|= 8"), asm).is_empty());
    assert!(run(&src.replace("a->y = 0;\n    }", "a->y = 0;\n    } else {\n        g();\n    }"), asm).is_empty());
}

#[test]
fn two_spellings_of_a_range_pick_share_a_helper() {
    use decomprepair_core::value::Value;
    let arm = |lo: &str, body: &str| format!("        {lo} = M2C_FIELD(p, u8 *, 2);\n        if ((v >= (s32) {lo}) && (v <= (s32) M2C_FIELD(p, u8 *, 3))) {{\n{body}        }}\n");
    let src = format!(
        "s32 f(u8 *p, s32 v, s32 key) {{\n    s32 r;\n    u8 lo;\n    u8 lo2;\n\n    r = -1;\n    if (*p) {{\n{}    }} else {{\n{}    }}\n    return r;\n}}\n",
        arm("lo", "            r = M2C_FIELD(p, u8 *, 4);\n            r = r - lo;\n"),
        arm("lo2", "            r = key - lo2;\n")
    );
    let run = |src: &str| registry::run("rule:range_test_pick_inline_helper", &Context::new(src, "f").with("asm", Value::str("bx lr\n"))).expect("the rule runs");
    let out = run(&src);
    assert_eq!(out.len(), 1, "{out:?}");
    assert!(out[0].1.starts_with("static inline void repair_pick_in_range("), "{}", out[0].1);
    assert!(out[0].1.contains("do { repair_pick_in_range(&r, v, M2C_FIELD(p, u8 *, 4), M2C_FIELD(p, u8 *, 2), M2C_FIELD(p, u8 *, 3)); } while (0);"), "{}", out[0].1);
    assert!(out[0].1.contains("repair_pick_in_range(&r, v, key, M2C_FIELD(p, u8 *, 2), M2C_FIELD(p, u8 *, 3));") && !out[0].1.contains("u8 lo"), "{}", out[0].1);
    // one arm alone is no pair
    assert!(run(&src.replace("r = key - lo2;", "r = key;")).is_empty());
}

#[test]
fn a_table_parameter_is_walked_in_place() {
    use decomprepair_core::value::Value;
    let src = "s32 f(s32 arg0, s32 arg1_in, s32 arg2) {\n    s32 arg1;\n    s32 t;\n    s32 x;\n    u8 *var_r4;\n    s32 u;\n    u32 w;\n\n    t = arg2;\n    arg1 = arg1_in;\n    arg1_in = 0;\n    u = (s32) (t << 5) >> 0x10;\n    t = u;\n    w = arg1 & 0xFF00;\n    x = (s32) ((arg2 + w) << 8);\n    arg1 = -1;\n    var_r4 = arg0 + M2C_FIELD(arg0, s16 *, 2);\n    while (*var_r4 != t) var_r4 += x;\n    return arg1;\n}\n";
    let run = |src: &str| registry::run("rule:thumb_parameter_walked_in_place", &Context::new(src, "f").with("asm", Value::str("bx lr\n"))).expect("the rule runs");
    let out = run(src);
    assert_eq!(out.len(), 1, "{out:?}");
    assert_eq!(out[0].1, "s32 f(u8 *arg0, s32 arg1_in, s32 arg2) {\n    s32 arg1;\n    s32 t;\n    s32 x;\n\n    t = (s32) (arg2 << 5) >> 0x10;\n    x = (s32) ((arg2 + (arg1_in & 0xFF00)) << 8);\n    arg1 = -1;\n    arg0 += M2C_FIELD(arg0, s16 *, 2);\n    while (*arg0 != t) arg0 += x;\n    return arg1;\n}\n");
    // a pointer already, or a walk of another type
    assert!(run(&src.replace("(s32 arg0", "(u8 *arg0")).is_empty());
    assert!(run(&src.replace("u8 *var_r4", "s16 *var_r4")).is_empty());
}

#[test]
fn a_stale_first_argument_and_a_float_filler_go_together() {
    use decomprepair_core::value::Value;
    let src = "s32 cb(void *, void *, void *, u8);\nextern s8 D_1[];\nextern u8 D_2;\n\nvoid f(void *arg0_in, f32 unused_parameter, void *arg1) {\n    s8 *__base_D_1;\n    void * arg0;\n    void *arg0_2 = arg0_in;\n    arg0 = arg0_in;\n    if (((Rec_a *) arg1)->m1 == 3) {\n        __base_D_1 = D_1;\n        cb(arg0_in, arg1, arg0, *(s32 *)(__base_D_1 + D_2));\n    }\n    ((Rec_b *) arg0_2)->m20 = 0;\n}\n";
    let asm = "\tpush {r4, lr}\n\tadds r4, r0, #0x0\n\tadds r3, r1, #0x0\n\tldrb r2, [r0, #0x00]\n\tadds r0, r3, #0x0\n\tadds r1, r4, #0x0\n\tbl cb\n";
    let run = |asm: &str| registry::run("rule:thumb_stale_first_argument_float_filler", &Context::new(src, "f").with("asm", Value::str(asm))).expect("the rule runs");
    let out = run(asm);
    assert_eq!(out.len(), 1, "{out:?}");
    assert_eq!(out[0].1, "s32 cb(void *, void *, u8);\nextern u8 D_1[];\nextern u8 D_2;\n\nvoid f(void *arg0, void *arg1) {\n    if (((Rec_a *) arg1)->m1 == 3) {\n        cb(arg1, arg0, D_1[D_2]);\n    }\n    ((Rec_b *) arg0)->m20 = 0;\n}\n");
    // the target passes the parameters the other way round
    assert!(run(&asm.replace("adds r0, r3", "adds r0, r4").replace("adds r1, r4", "adds r1, r3")).is_empty());
}

#[test]
fn a_copied_index_is_shifted_and_the_dead_arm_reads_the_scratch() {
    use decomprepair_core::value::Value;
    let src = "void f(Rec *o, u16 *handle, u8 idx) {\n    u32 p;\n    u32 base;\n    u32 n;\n    u8 i;\n\n    n = idx;\n    i = n;\n    p = (u32)handle;\n    base = D_1;\n    if (p != 0) { p = *(u16 *)p; if (p & 0x10000) p = 0; p += base; }\n    n <<= 2;\n    o->m0 = n + i + p;\n}\n";
    let run = |src: &str| registry::run("rule:thumb_index_copy_shift_dead_arm_scratch", &Context::new(src, "f").with("asm", Value::str("lsls r2, r5, #2\n"))).expect("the rule runs");
    let out = run(src);
    assert_eq!(out.len(), 1, "{out:?}");
    assert_eq!(out[0].1, src.replace("p = 0;", "base = n;").replace("n <<= 2;", "n = i << 2;"));
    // a word index, whose copy narrows it; or a pointer read from a word, whose bit 16 can be set
    assert!(run(&src.replace("u8 idx", "s32 idx")).is_empty());
    assert!(run(&src.replace("*(u16 *)p", "*(u32 *)p")).is_empty());
}

#[test]
fn a_void_thumb_function_returns_its_last_calls() {
    use decomprepair_core::value::Value;
    let src = "void f(s32 a) {\n    s32 t;\n\n    t = a;\n    if (t < 4) {\n        sub_1(a);\n        return;\n    }\n    sub_2(a);\n}\n";
    let asm = "\tbl sub_1\n\tb _1\n\tbl sub_2\n_1:\n\tpop {r1}\n\tbx r1\n";
    let run = |asm: &str| registry::run("rule:thumb_void_returns_last_calls", &Context::new(src, "f").with("asm", Value::str(asm))).expect("the rule runs");
    let out = run(asm);
    assert_eq!(out.len(), 1, "{out:?}");
    assert!(out[0].1.starts_with("s32 f(s32 a) {\n    s32 t;\n"), "{}", out[0].1);
    assert!(out[0].1.contains("    s32 call_result;\n"), "{}", out[0].1);
    assert!(out[0].1.ends_with("        call_result = sub_1(a);\n    } else {\n        call_result = sub_2(a);\n    }\n    return call_result;\n}\n"), "{}", out[0].1);
    // r0 is not live at the end
    assert!(run(&asm.replace("r1}", "r0}").replace("bx r1", "bx r0")).is_empty());
}

#[test]
fn a_calls_handle_is_resolved_by_a_helper_that_takes_its_address() {
    use decomprepair_core::value::Value;
    let src = "extern u32 D_1;\nu16 *spawn(s32, s32);\n\nvoid f(s32 a) {\n    u32 q;\n    u32 base;\n\n    q = (u32)spawn(1, (a >> 8) + 2);\n    base = D_1;\n    if (q) q = base + *(u16 *)q;\n    *(u8 *)(q + 0x28) = 1;\n}\n";
    let asm = "\tbl spawn\n\tldr r1, _1 @ =0x03000000\n\tldr r1, [r1, #0x00]\n\tcmp r0, #0x00\n\tbeq _2\n\tldrh r0, [r0, #0x00]\n\tadds r0, r0, r1\n";
    let run = |src: &str, asm: &str| registry::run("rule:thumb_call_handle_resolve_helper", &Context::new(src, "f").with("asm", Value::str(asm))).expect("the rule runs");
    let out = run(src, asm);
    assert_eq!(out.len(), 1, "{out:?}");
    assert!(out[0].1.contains("static inline u32 __repair_resolve_handle(u16 **slot, u32 *anchor) {"), "{}", out[0].1);
    assert!(out[0].1.contains("        u16 *__repair_handle = (u16 *)spawn(1, (a >> 8) + 2);\n        q = __repair_resolve_handle(&__repair_handle, (u32 *)&D_1);\n"), "{}", out[0].1);
    assert!(!out[0].1.contains("    u32 base;\n\n"), "{}", out[0].1);
    let braces = src.replace("if (q) q = base + *(u16 *)q;", "if (q != 0) {\n        q = *(u16 *)q + base;\n    }");
    assert_eq!(run(&braces, asm).len(), 1);
    // the base read again, a target that copies the result away first, or a pointer (whose sum would be scaled)
    assert!(run(&src.replace("= 1;\n}", "= base;\n}"), asm).is_empty());
    assert!(run(src, &asm.replace("bl spawn\n", "bl spawn\n\tadds r2, r0, #0x0\n")).is_empty());
    assert!(run(&src.replace("u32 q;", "u16 *q;"), asm).is_empty());
}
