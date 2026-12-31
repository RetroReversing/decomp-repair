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

#[test]
fn a_resolved_pointers_guarded_member_is_read_by_an_inline_getter() {
    use decomprepair_core::value::Value;
    let src = "s32 f(void) {\n    Obj *o = resolve_entry(&D_1, &D_2);\n    return o ? o->m20 : 0;\n}\n";
    let asm = "\tadds r0, r1, #0x0\n\tcmp r0, #0x00\n\tbne _1\n\tmovs r0, #0x00\n\tb _2\n";
    let run = |src: &str, asm: &str| registry::run("rule:thumb_guarded_member_inline_getter", &Context::new(src, "f").with("asm", Value::str(asm))).expect("the rule runs");
    let out = run(src, asm);
    assert_eq!(out.len(), 1, "{out:?}");
    assert_eq!(out[0].1, "s32 f(void) {\n    return ({ __inline__ __typeof__(((Obj *)0)->m20) get_(void *p_) { Obj * o_ = p_; if (o_ == 0) return 0; return o_->m20; } get_(resolve_entry(&D_1, &D_2)); });\n}\n");
    let early = "s32 f(void) {\n    Obj *o;\n\n    o = resolve_entry(&D_1, &D_2);\n    if (o == NULL) {\n        return 0;\n    }\n    return o->m20;\n}\n";
    assert!(run(early, asm)[0].1.contains("get_(void *p_) { __typeof__(o) o_ = p_;"));
    // the read in line, or another value for a null pointer
    assert!(run(src, &asm.replace("bne", "beq")).is_empty());
    assert!(run(&src.replace(": 0;", ": 1;"), asm).is_empty());
}

#[test]
fn a_typed_resolve_keeps_handle_and_object_in_one_pointer() {
    use decomprepair_core::value::Value;
    let src = "extern u16 *D_1;\nextern u8 *D_2;\nvoid f(Obj *self) {\n    u16 *h = D_1;\n    u8 *base = D_2;\n    Obj *other = (Obj *)h;\n    u32 dy, dx;\n\n    if (h != 0)\n        other = (Obj *)(base + *h);\n    g(self, other);\n}\n";
    let run = |src: &str| registry::run("rule:thumb_typed_resolve_one_pointer", &Context::new(src, "f").with("asm", Value::str("\tldrh r4, [r4, #0x00]\n"))).expect("the rule runs");
    let out = run(src);
    assert_eq!(out.len(), 1, "{out:?}");
    assert!(out[0].1.contains("    Obj *other = (Obj *)*slot_;\n    u32 base_;\n    u32 dy, dx;\n    do { base_ = *anchor_; } while (0);\n    if (other != 0) {\n        other = (Obj *)(u32)*(u16 *)other;\n        if ((u32)other & 0x10000) base_ = 0;\n        other = (Obj *)((u32)other + base_);\n    }\n    g(self, other);\n"), "{}", out[0].1);
    // the base read again, a halfword base (whose sum is scaled), or an object made from something else
    assert!(run(&src.replace("g(self, other)", "g(base, other)")).is_empty());
    assert!(run(&src.replace("u8 *base", "u16 *base")).is_empty());
    assert!(run(&src.replace("(Obj *)h;", "(Obj *)self;")).is_empty());
}

#[test]
fn a_free_slot_search_returns_from_an_inline_function() {
    use decomprepair_core::value::Value;
    let src = "void f(void) {\n    u8 *r;\n    u8 *p;\n    s32 n;\n    s32 i;\n    void *t;\n\n    t = g();\n    n = (*(u8 *)((s8 *)t + 2));\n    if (n == 0) {\n        r = NULL;\n    } else {\n        p = t + 0xC;\n        i = 0;\n        for (;;) {\n            if (*p == 0) {\n                r = p;\n            } else {\n                i += 1;\n                p += 5;\n                if ((u32) i >= (u32) n) {\n                    r = NULL;\n                } else {\n                    continue;\n                }\n            }\n            break;\n        }\n    }\n    h(r);\n}\n";
    let run = |src: &str| registry::run("rule:thumb_free_slot_search_inline", &Context::new(src, "f").with("asm", Value::str("\tldrb r3, [r0, #0x02]\n"))).expect("the rule runs");
    let out = run(src);
    assert_eq!(out.len(), 1, "{out:?}");
    assert!(out[0].1.contains("    r = ({ __inline__ u8 *find_(__typeof__(t) t_) {\n") && out[0].1.contains("n_ = (*(u8 *)((s8 *)t_ + 2));\n") && out[0].1.contains("p_ = (u8 *)(t_ + 0xC);\n"), "{}", out[0].1);
    assert!(out[0].1.contains("} find_(t); });\n    h(r);\n") && !out[0].1.contains("s32 n;"), "{}", out[0].1);
    // with it, the draft's second name for the first parameter goes and its literal addresses are named
    let named = src.replace("f(void) {", "f(void *arg0) {\n    void *arg0_2 = arg0;").replace("g();", "g(0x03004B20, arg0_2);").replace("h(r);", "h(r, *(u16 *)0x03003DF4);");
    let out = run(&named);
    assert!(out[0].1.contains("    extern u8 D_03004B20[];\n") && out[0].1.contains("    extern u16 D_03003DF4;\n") && out[0].1.contains("g((s32)D_03004B20, arg0);"), "{}", out[0].1);
    assert!(out[0].1.contains("h(r, D_03003DF4);") && !out[0].1.contains("arg0_2"), "{}", out[0].1);
    // written in between, the second name stays without its declaration: that child doesn't compile
    assert!(run(&named.replace("    t = g(", "    arg0 = 0;\n    t = g("))[0].1.contains("g((s32)D_03004B20, arg0_2);"));
    // the counter read afterwards, a word count, or a walk that isn't of bytes
    assert!(run(&src.replace("h(r)", "h(i)")).is_empty());
    assert!(run(&src.replace("(*(u8 *)((s8 *)t + 2))", "(*(s32 *)((s8 *)t + 2))")).is_empty());
    assert!(run(&src.replace("u8 *p;", "u16 *p;")).is_empty());
}

#[test]
fn two_halfword_globals_are_shifted_then_subtracted() {
    use decomprepair_core::value::Value;
    let src = "void f(void) {\n    u16 a;\n    u16 c;\n    u16 d;\n    u16 v;\n\n    if (*(u8 *)0x03000B50 == 3) {\n        a = *(u16 *)0x03000B54;\n        c = *(u16 *)0x03000B52 - ((u16) *(u16 *)0x03000B52 >> 7);\n        *(u16 *)0x03000B52 = c;\n        d = a - (a >> 7);\n        *(u16 *)0x03000B54 = d;\n        M2C_FIELD(M2C_FIELD((void *)0x03003E30, M2C_UNK **, 0xC), u16 *, 0x1C) = c;\n        M2C_FIELD(M2C_FIELD((void *)0x03003E30, M2C_UNK **, 0x18), u16 *, 0x1C) = d;\n    }\n    if (2 & t) {\n        v = *(u16 *)0x03000B54;\n    } else {\n        v = *(u16 *)0x03000B54 + t;\n    }\n    M2C_FIELD(M2C_FIELD((void *)0x03003E30, M2C_UNK **, 0x18), u16 *, 0x1C) = v;\n}\n";
    let run = |src: &str| registry::run("rule:thumb_halfword_pair_shift_subtract", &Context::new(src, "f").with("asm", Value::str("\tlsrs r0, r0, #7\n"))).expect("the rule runs");
    let out = run(src);
    assert_eq!(out.len(), 1, "{out:?}");
    assert!(!out[0].1.contains("0x0300"), "{}", out[0].1);
    assert!(out[0].1.contains("            u32 low_ = D_03000B52 >> 7;\n            u32 high_ = D_03000B54 >> 7;\n            D_03000B52 -= low_;\n            D_03000B54 -= high_;\n        }\n        M2C_FIELD(M2C_FIELD(D_03003E30, M2C_UNK **, 0xC), u16 *, 0x1C) = D_03000B52;\n"), "{}", out[0].1);
    assert!(out[0].1.contains("= D_03000B54;\n    } else {\n        M2C_FIELD(M2C_FIELD(D_03003E30, M2C_UNK **, 0x18), u16 *, 0x1C) = D_03000B54 + t;\n    }\n}\n"), "{}", out[0].1);
    // the same with the globals named already
    let named = src.replace("*(u16 *)0x0", "D_0").replace("(void *)0x0", "D_0");
    let out = run(&named);
    assert!(out[0].1.contains("u32 low_ = D_03000B52 >> 7;") && out[0].1.contains("        M2C_FIELD(M2C_FIELD(D_03003E30, M2C_UNK **, 0x18), u16 *, 0x1C) = D_03000B54;\n    } else {"), "{}", out[0].1);
    // the arms alone are no reason, a copy read later, and one global twice
    assert!(run(&src.replace("d = a - (a >> 7);", "d = a - 7;")).is_empty());
    assert!(run(&src.replace("    if (2 & t)", "    if (c & t)")).is_empty());
    assert!(run(&src.replace("0x03000B54", "0x03000B52")).is_empty());
}

#[test]
fn a_tested_global_is_the_next_calls_argument() {
    use decomprepair_core::value::Value;
    let src = "void f(void) {\n    a = key(*(u16 *)0x03003E64);\n    if ((*(u16 *)0x03003DF4 != 0) && (put(key(), 1) != 0)) {\n        b = 1;\n    }\n}\n";
    let asm = "\tldrh r0, [r1, #0x00]\n\tcmp r0, #0x00\n\tbeq _1\n\tbl key\n";
    let run = |src: &str, asm: &str| registry::run("rule:thumb_tested_global_call_argument", &Context::new(src, "f").with("asm", Value::str(asm))).expect("the rule runs");
    let out = run(src, asm);
    assert_eq!(out.len(), 1, "{out:?}");
    assert_eq!(out[0].1, src.replace("key()", "key(*(u16 *)0x03003DF4)"));
    // r0 set again before the call, or a callee that never takes an argument
    assert!(run(src, &asm.replace("\tbl key", "\tmovs r0, #0x01\n\tbl key")).is_empty());
    assert!(run(&src.replace("key(*(u16 *)0x03003E64)", "0"), asm).is_empty());
}

#[test]
fn a_member_argument_is_loaded_before_the_address() {
    use decomprepair_core::value::Value;
    let src = "void f(void *arg0) {\n    void *t;\n\n    t = find((s32)D_1, (*(s32 **)((s8 *)arg0 + 0x18)));\n    use(t);\n}\n";
    let asm = "\tldr r1, [r4, #0x18]\n\tldr r0, _1 @ =0x03004B20\n\tbl find\n";
    let run = |src: &str, asm: &str| registry::run("rule:thumb_member_argument_before_address", &Context::new(src, "f").with("asm", Value::str(asm))).expect("the rule runs");
    let out = run(src, asm);
    assert_eq!(out.len(), 1, "{out:?}");
    assert!(out[0].1.contains("t_arg = (*(s32 **)((s8 *)arg0 + 0x18));\n        t = find((s32)D_1, t_arg);\n    }\n"), "{}", out[0].1);
    assert_eq!(run("void f(Rec *o) {\n    Rec *t = find(&D_1, o->m18);\n}\n", asm).len(), 1);
    assert!(run(src, "\tldr r0, _1 @ =0x03004B20\n\tldr r1, [r4, #0x18]\n\tbl find\n").is_empty());
}

#[test]
fn a_pivot_tree_with_the_code_after_it_copied_is_a_switch() {
    let src = "void f(void) {\n    if (0x6C == v) {\n        g(0x20);\n        p->a = 1;\n    } else {\n        if (v <= 0x6CU) {\n            if (v != 0x6B) {\n                goto block_8;\n            }\n            g(0x1F);\n        } else if (v == 0x6D) {\n            g(0x20);\n        } else {\nblock_8:\n            g(0x1F);\n        }\n        p->a = 1;\n    }\n}\n";
    let run = |src: &str| registry::run("rule:pivot_tree_goto_default_shared_tail_switch", &Context::new(src, "f")).expect("the rule runs");
    let out = run(src);
    assert_eq!(out.len(), 1, "{out:?}");
    assert_eq!(out[0].1, "void f(void) {\n    switch (v) {\n    case 0x6B:\n        g(0x1F);\n        break;\n    case 0x6C:\n        g(0x20);\n        break;\n    case 0x6D:\n        g(0x20);\n        break;\n    default:\n        g(0x1F);\n        break;\n    }\n    p->a = 1;\n}\n");
    // another end in the pivot's arm, a pivot that is not between the others, an arm that leaves a loop
    assert!(run(&src.replacen("p->a = 1;", "p->a = 2;", 1)).is_empty());
    assert!(run(&src.replace("0x6D", "0x60")).is_empty());
    assert!(run(&src.replace("            g(0x20);", "            break;")).is_empty());
}

#[test]
fn a_member_callback_gets_the_name_it_was_read_through() {
    let src = "void f(void *a) {\n    void *q;\n    void *m;\n    void *p = a;\n    m = a;\n    a = 0;\n    q = m;\n    g();\n    ((void (*)()) ((*(s32 **)((s8 *)p + 0x20))))(q);\n}\n";
    let run = |src: &str| registry::run("rule:member_callback_argument_parameter_alias", &Context::new(src, "f")).expect("the rule runs");
    let out = run(src);
    assert_eq!(out.len(), 1, "{out:?}");
    assert_eq!(out[0].1, src.replace("(q);", "(p);"));
    assert_eq!(run(&src.replace("    m = a;\n    a = 0;\n    q = m;", "    q = a;")).len(), 1);
    // either name set again, or the parameter written between the copies
    assert!(run(&src.replace("g();", "q = g();")).is_empty());
    assert!(run(&src.replace("    m = a;\n    a = 0;", "    a = 0;\n    m = a;")).is_empty());
}

#[test]
fn a_resolved_handles_local_holds_the_slots_address_and_the_member() {
    let src = "void f(Obj *a) {\n    Obj *o;\n    u8 *h; u32 base; u16 **s; u32 *b;\n    b = &D_1;\n    do { s = &D_2; } while (0);\n    base = *b;\n    h = (u16 *)*(u32 *)s;\n    if (h) h = (u16 *)(*(u16 *)h + (u32)base);\n    o = (Obj *)h;\n    if (a->m < o->m)\n        g();\n}\n";
    let run = |src: &str| registry::run("rule:thumb_handle_resolve_slot_address_in_handle", &Context::new(src, "f")).expect("the rule runs");
    let out = run(src);
    assert_eq!(out.len(), 1, "{out:?}");
    assert!(out[0].1.contains("    u32 h; u32 base; u16 **s; u32 *b;\n    do { s = &D_2; } while (0);\n    h = (u32)s;\n    b = &D_1;\n    h = *(u32 *)h;\n    base = *b;\n    if (h) {\n        h = *(u16 *)h;\n        if (h & 0x10000) h = 0;\n        h += base;\n    }\n    o = (Obj *)h;\n    h = a->m;\n    if (h < o->m)\n"), "{}", out[0].1);
    // the handle is read again
    assert!(run(&src.replace("g();", "g(h);")).is_empty());
}

#[test]
fn a_flag_pair_is_split_around_a_null_store() {
    let src = "void f(void *p) {\n    (((Rec_f_p *) p)->m20) = NULL;\n    (((Rec_f_p *) p)->m0) = (u8) (4 | (((Rec_f_p *) p)->m0) | 8);\n}\n";
    let out = registry::run("rule:or_pair_split_around_member_store", &Context::new(src, "f")).expect("the rule runs");
    assert_eq!(out.len(), 1, "{out:?}");
    assert!(out[0].1.contains("m0) | 4;\n    (((Rec_f_p *) p)->m20) = NULL;\n"), "{}", out[0].1);
}

/// The children of `rule` on `src` (its function `f`) with the target's listing `asm`.
fn thumb_children(rule: &str, src: &str, asm: &str) -> Vec<String> {
    use decomprepair_core::value::Value;
    let ctx = Context::new(src, "f").with("asm", Value::str(asm));
    registry::run(rule, &ctx).expect("the rule runs").into_iter().map(|(_, text)| text).collect()
}

#[test]
fn a_constant_set_again_to_its_multiple_is_multiplied() {
    let src = "extern u16 K;\nvoid f(void) {\n    s32 x = 0x100;\n\n    if (K & 1)\n        x = 0x400;\n    g(x);\n}\n";
    let run = |src: &str| thumb_children("rule:thumb_constant_reassigned_by_multiple", src, "\tlsls r3, r3, #0x02\n");
    assert_eq!(run(src), [src.replace("x = 0x400", "x *= 4")]);
    // not a multiple, smaller, set in between or by the test, or behind a label
    assert!(run(&src.replace("0x400", "0x401")).is_empty());
    assert!(run(&src.replace("0x400", "0x80")).is_empty());
    assert!(run(&src.replace("    if (K", "    x += h();\n    if (K")).is_empty());
    assert!(run(&src.replace("K & 1", "x = K")).is_empty());
    assert!(run(&src.replace("    if (K", "again:\n    if (K")).is_empty());
}

#[test]
fn a_table_read_at_a_globals_index_holds_the_table_in_a_fenced_local() {
    let asm = "\tldr r1, _1 @ =0x08001000\n\tldr r2, _2 @ =0x03001000\n\tldrb r2, [r2, #0x00]\n\tadds r1, r2, r1\n\tldrb r1, [r1, #0x00]\n";
    let run = |src: &str, asm: &str| thumb_children("rule:thumb_table_base_fenced_index_read", src, asm);
    let src = "extern u8 T[];\nextern u16 I;\nvoid f(void) {\n    if (g() < *(T + I)) h();\n}\n";
    let read = "({ u8 *base_; u16 at_; u8 read_; do { do { do { base_ = T; } while (0); } while (0); } while (0); at_ = I; read_ = base_[at_]; read_; })";
    assert_eq!(run(src, asm), [src.replace("*(T + I)", read)]);
    assert_eq!(run(&src.replace("*(T + I)", "T[I]"), asm), [src.replace("*(T + I)", read)]);
    // the target indexes from the other register; a table that is a pointer
    assert!(run(src, &asm.replace("adds r1, r2, r1", "adds r2, r1, r2")).is_empty());
    assert!(run(&src.replace("u8 T[]", "u8 *T"), asm).is_empty());
}

#[test]
fn a_member_read_as_an_index_and_again_shares_a_local() {
    let src = "typedef struct { u8 obj; } Node;\nvoid f(Node *n, u8 *h) {\n    Obj *o = &P->list[n->obj];\n    if (g(o)) {\n        h[2] = n->obj;\n    }\n}\n";
    let run = |src: &str| thumb_children("rule:thumb_member_index_and_reread_one_local", src, "\tldrb r1, [r4, #0x00]\n");
    let out = run(src);
    assert_eq!(out.len(), 1, "{out:?}");
    assert!(out[0].contains("u32 obj_value;") && out[0].contains("list[obj_value = n->obj];"), "{}", out[0]);
    assert!(out[0].contains("        obj_value = n->obj;\n        h[2] = obj_value;\n"), "{}", out[0]);
    assert!(run(&src.replace("u8 obj;", "s32 obj;")).is_empty());
    assert!(run(&src.replace("= n->obj;", "= m->obj;")).is_empty());
}

#[test]
fn a_resolved_members_address_is_reread_deep() {
    let src = "typedef struct { u8 pad[4]; u16 *link; } Obj;\nstatic inline u16 *res(u16 **s, u32 *a) { u16 *e; u32 b; e = *s; b = *a; if (e) e = (u16 *)(*e + b); return e; }\nvoid f(Obj *o) {\n    u16 *h = res(&o->link, &B);\n    g(o, 1);\n    if (o->link) { k(h); }\n}\n";
    let run = |src: &str| thumb_children("rule:thumb_resolve_slot_local_deep_reread", src, "\tldrh r6, [r6, #0x00]\n");
    let out = run(src);
    assert_eq!(out.len(), 1, "{out:?}");
    assert!(out[0].contains("if (e) { e = (u16 *)(u32)*e; if ((u32)e & 0x10000) b = 0; e = (u16 *)((u32)e + b); } return e;"), "{}", out[0]);
    assert!(out[0].contains("u16 **link_slot = &o->link; u16 *link_seen;"), "{}", out[0]);
    assert!(out[0].contains("res(link_slot, &B);\n    do { g(o, 1); } while (0);\n    do { do { do { do { do { link_seen = *link_slot; }"), "{}", out[0]);
    // the object is another one by then
    assert!(run(&src.replace("    g(o, 1);", "    o = o->next;\n    g(o, 1);")).is_empty());
}

#[test]
fn a_random_value_in_a_range_takes_its_span_before_the_call() {
    let asm = "\tldrh r5, [r0, #0x00]\n\tldrh r6, [r0, #0x02]\n\tcmp r5, r6\n\tbcs _1\n\tsubs r4, r6, r5\n\tbl rnd\n\tadds r1, r4, #0x0\n\tbl mod\n";
    let src = "void f(void *p) {\n    u16 a;\n    u16 b;\n    s32 r;\n    s32 q;\n    a = R->m0;\n    b = R->m2;\n    if ((u32) a < (u32) b) {\n        r = mod(rnd(p), b - a) + a;\n    } else if ((u32) b < (u32) a) {\n        q = a - b;\n        r = mod(rnd(), q) + b;\n    } else {\n        r = a;\n    }\n    b = 1;\n    g(r, q, b);\n}\n";
    let run = |src: &str| thumb_children("rule:thumb_random_in_range_span_before_call", src, asm);
    let out = run(src);
    assert_eq!(out.len(), 1, "{out:?}");
    assert!(out[0].contains("        u32 low_ = (u16) (R->m0);\n        u32 high_ = (u16) (R->m2);\n        if (low_ < high_) {\n            u32 span_ = high_ - low_;\n            r = mod(rnd(), span_) + low_;\n"), "{}", out[0]);
    assert!(out[0].contains("            q = span_;\n            r = mod(rnd(), span_) + high_;\n"), "{}", out[0]);
    assert_eq!(run(&src.replace("        q = a - b;\n        r = mod(rnd(), q) + b;", "        r = mod(rnd(), a - b);\n        r += b;")).len(), 1);
    // a value read after the block, and an arm that adds the other bound
    assert!(run(&src.replace("    b = 1;\n", "")).is_empty());
    assert!(run(&src.replace("q) + b", "q) + a")).is_empty());
}

#[test]
fn a_loop_limit_is_loaded_into_a_local_the_body_sets_first() {
    let src = "extern u8 N;\nvoid f(void) {\n    s8 i;\n    u32 k;\n    for (i = 0; i < N; i++) {\n        { u8 *s = &T[i]; k = B; g(s, k); }\n        h(i);\n    }\n    for (k = 0; k <= 2; k++) g(0, k);\n}\n";
    let run = |src: &str| thumb_children("rule:thumb_loop_limit_in_reused_local", src, "\tldrb r4, [r5, #0x00]\n");
    let out = run(src);
    assert_eq!(out.len(), 1, "{out:?}");
    assert!(out[0].contains("    i = 0;\n    if (i < N) for (;;) {\n"), "{}", out[0]);
    assert!(out[0].contains("        i++;\n        i_wide = i;\n        k = N;\n        if ((u16) k & 0x10000) k = 0;\n        if (i_wide >= (s32) k) break;\n    }\n"), "{}", out[0]);
    // the local is read after the loop, carried between passes, or set in one arm only; a `continue` would skip the step
    assert!(run(&src.replace("k = 0; k <= 2", "; k <= 2")).is_empty());
    assert!(run(&src.replace("k = B; g(s, k);", "g(s, k); k = B;")).is_empty());
    assert!(run(&src.replace("        { u8 *s", "        if (i) { u8 *s")).is_empty());
    assert!(run(&src.replace("h(i);", "if (h(i)) continue;")).is_empty());
}

#[test]
fn a_byte_command_is_volatile_and_its_mask_waits_for_the_pointer() {
    let asm = "\tldrb r0, [r0, #0x00]\n\tadds r6, r0, #0x0\n";
    let src = "void f(void) {\n    s32 c;\n    c = *(u8 *)0x03000000;\n    if (ok(c)) g(c);\n}\n";
    let run = |src: &str| thumb_children("rule:thumb_byte_command_volatile_helper_cast", src, asm);
    assert_eq!(run(src), [src.replace("*(u8 *)", "*(volatile u8 *)").replace("ok(c)", "ok((u8)c)")]);
    assert!(run(&src.replace("s32 c;", "u8 c;")).is_empty());
    let src = "void f(void) {\n    s32 m;\n    m = 0xEF;\n    { u8 *p = h(1) + 12; *p = m & *p; }\n    g(m);\n}\n";
    let run = |src: &str| thumb_children("rule:thumb_mask_constant_after_helper_call", src, asm);
    let out = run(src);
    assert_eq!(out.len(), 1, "{out:?}");
    assert!(out[0].contains("{ u8 *p = h(1) + 12; m = 0xEF; *p = m & *p; }"), "{}", out[0]);
    assert!(run(&src.replace("h(1)", "h(m)")).is_empty());
}

#[test]
fn flag_bits_around_a_zero_store_go_through_the_dead_pointer() {
    let asm = "\tmovs r1, #0x00\n\tmovs r0, #0x04\n\tldrb r2, [r5, #0x00]\n\torrs r0, r2\n\tstr r1, [r5, #0x20]\n\tmovs r1, #0x08\n\torrs r0, r1\n\tstrb r0, [r5, #0x00]\n";
    let src = "void f(Obj *o) {\n    u16 *e = o->h;\n    g(e);\n    e = 0;\n    o->a = 1;\n    o->n = (s32)e;\n    o->b = 1;\n}\n";
    let run = |src: &str, asm: &str| thumb_children("rule:thumb_flag_bits_set_through_dead_pointer", src, asm);
    let out = run(src, asm);
    assert_eq!(out.len(), 1, "{out:?}");
    assert!(out[0].contains("    none_ = 0;\n    e = (u16 *)(u32)*((u8 *)o + 0x00);\n    bits_ = 0x04;\n    bits_ |= (u32)e;\n    o->n = none_;\n    *((u8 *)o + 0x00) = bits_ | 0x08;\n"), "{}", out[0]);
    assert!(run(&src.replace("o->b = 1;", "o->b = 1;\n    g(e);"), asm).is_empty(), "the pointer is still read");
    assert!(run(src, &asm.replace("strb", "strh")).is_empty());
}

const RESOLVE: &str = "void f(Obj *o, u32 base) {\n    s32 n;\n    Obj *self = o;\n    Obj *p = o->link;\n    if (p) {\n        p = (Obj *)(u32)*(u16 *)p;\n        p = (Obj *)((u32)p + base);\n    }\n    n = 1;\n    g(p, self, n);\n}\n";

#[test]
fn a_resolved_handle_gets_a_dead_test_or_identical_arms() {
    let asm = "\tldrh r5, [r5, #0x00]\n\tadds r5, r5, r0\n";
    let run = |rule: &str, src: &str| thumb_children(&format!("rule:{rule}"), src, asm);
    let tested = |cleared: &str| RESOLVE.replace("*(u16 *)p;\n", &format!("*(u16 *)p;\n        if ((u16)(u32)p & 0x10000) {cleared} = 0;\n"));
    assert_eq!(run("thumb_dead_bit16_test_other_local", RESOLVE), [tested("base")]);
    assert_eq!(run("thumb_dead_bit16_test_other_local", &tested("p")), [tested("base")]);
    assert_eq!(run("thumb_dead_bit16_test_other_local", &tested("base")), [tested("p")]);
    assert_eq!(run("thumb_dead_bit16_test_parameter_copy", RESOLVE), [tested("self")]);
    assert_eq!(run("thumb_dead_bit16_test_parameter_copy", &tested("p")), [tested("self")]);
    assert_eq!(run("thumb_reloc_add_in_identical_arms", RESOLVE), [RESOLVE.replace("        p = (Obj *)((u32)p + base);", "        if (o) p = (Obj *)((u32)p + base);\n        else p = (Obj *)((u32)p + base);")]);
    for rule in ["thumb_dead_bit16_test_other_local", "thumb_dead_bit16_test_parameter_copy", "thumb_reloc_add_in_identical_arms"] {
        // a word may have bit 16 set, and a braceless `if` holds only the load
        assert!(run(rule, &RESOLVE.replace("*(u16 *)p", "*(u32 *)p")).is_empty(), "{rule}");
        assert!(run(rule, &RESOLVE.replace("if (p) {\n", "if (p)\n").replace("    }\n    n = 1", "    n = 1")).is_empty(), "{rule}");
    }
}

#[test]
fn a_resolved_handle_is_tested_dead_before_its_null_retest() {
    let run = |src: &str| thumb_children("rule:thumb_resolve_dead_test_before_null_retest", src, "\tldrh r5, [r5, #0x00]\n");
    let src = RESOLVE.replace("    n = 1;\n", "    if (p && p->kind == 4)\n        n = 1;\n");
    assert_eq!(run(&src), [src.replace("    if (p && ", "    if ((u16)(u32)p & 0x10000) p = 0;\n    if (p && ")]);
    assert!(run(&src.replace("p && p->kind", "o && o->kind")).is_empty());
}

#[test]
fn a_dead_zero_stands_between_a_load_and_its_copy() {
    let run = |src: &str| thumb_children("rule:thumb_dead_zero_between_load_and_copy", src, "\tldr r0, [r0, #0x00]\n");
    let src = "void f(Obj *o) {\n    s32 n;\n    u16 *t;\n    Obj *q;\n    t = o->link;\n    q = (Obj *)t;\n    n = 1;\n    g(t, q, n);\n}\n";
    assert_eq!(run(src), [src.replace("    q = (Obj", "    n = 0;\n    q = (Obj")]);
    // the only integer still holds a value that is read
    assert!(run(&src.replace("    n = 1;\n", "").replace("    t = o", "    n = 1;\n    t = o")).is_empty());
}

#[test]
fn a_cached_member_is_read_again_by_each_mask_test() {
    let run = |src: &str| thumb_children("rule:thumb_cached_member_mask_tests_reread", src, "\tands r0, r1\n");
    let src = "typedef struct { u32 fl; s32 a; u16 h; } Obj;\nvoid f(Obj *p) {\n    s32 t;\n\n    p->a = 2;\n    t = p->fl;\n    if (t & 0x404)\n        p->a = 0;\n    else if (t & 0x202)\n        p->a = 1;\n}\n";
    assert_eq!(run(src), [src.replace("    s32 t;\n", "").replace("    t = p->fl;\n", "").replace("(t &", "(p->fl &")]);
    // a use that sees the local's own type, a narrower local or member, a store to the member, and a guarded load
    for (from, to) in [("(t & 0x202)", "(t < 0)"), ("s32 t;", "u8 t;"), ("t = p->fl", "t = p->h"), ("p->a = 0;", "p->fl = 0;"), ("p->a = 2;", "if (p->a)")] {
        assert!(run(&src.replace(from, to)).is_empty(), "{from}");
    }
}

const RESOLVER: &str = "extern u32 B;\nextern u16 *A;\nstatic inline u16 *res(u16 **slot, u32 *bank) {\n    u16 *e;\n    u32 base;\n    e = *slot;\n    do { base = *bank; } while (0);\n    if (e != NULL) {\n        e = (u16 *)(u32)*e;\n        e = (u16 *)((u32)e + base);\n    }\n    return e;\n}\n";

#[test]
fn a_resolver_call_is_opened_on_its_result() {
    let run = |src: &str| thumb_children("rule:thumb_resolve_helper_opened_in_result", src, "\tldrh r6, [r6, #0x00]\n");
    let src = format!("{RESOLVER}void f(Obj *o) {{\n    Obj *p;\n    p = (Obj *)res(&o->link, &B);\n    g(p);\n}}\n");
    let out = run(&src);
    assert_eq!(out.len(), 1, "{out:?}");
    assert!(out[0].contains("        u16 **slot_ = &o->link;\n        u32 *bank_ = &B;\n        u32 base_;\n        p = (Obj *)*slot_;\n"), "{}", out[0]);
    assert!(out[0].contains("            p = (Obj *)((u32)p + base_);\n        }\n    }\n    g(p);"), "{}", out[0]);
    // a helper that does something else
    assert!(run(&src.replace("    return e;", "    n++;\n    return e;")).is_empty());
    assert!(run(&src.replace("(u32)*e;", "(u32)e[1];")).is_empty());
}

#[test]
fn the_last_of_two_resolves_loads_the_base_over_its_pointer() {
    let run = |src: &str| thumb_children("rule:thumb_resolve_pair_last_base_in_bank_pointer", src, "\tldrh r6, [r6, #0x00]\n");
    let src = format!("{RESOLVER}void f(Obj *o) {{\n    u16 *p;\n    u16 *q;\n    s32 n;\n    n = 0;\n    p = res(&o->link, &B);\n    n = h(p);\n    if (n) {{\n        o->a = 1;\n    }} else {{\n        q = res(&A, &B);\n        g(q);\n    }}\n}}\n");
    let out = run(&src);
    assert_eq!(out.len(), 1, "{out:?}");
    assert!(out[0].contains("    u32 *bank_;\n") && out[0].contains("        bank_ = &B;\n") && out[0].contains("            bank_ = (u32 *)*bank_;\n"), "{}", out[0]);
    // another base, a loop or a label between them, and a first call that may not run
    for (from, to) in [("q = res(&A, &B)", "q = res(&A, &C)"), ("if (n) {\n        o->a = 1;\n    } else {", "for (;;) {"), ("n = h(p);", "n = h(p);\nout:"), ("n = 0;\n", "if (o)\n")] {
        assert!(run(&src.replacen(from, to, 1)).is_empty(), "{from}");
    }
}

#[test]
fn a_record_that_fits_a_register_gets_a_longer_last_array() {
    let run = |src: &str| thumb_children("rule:thumb_record_trailing_one_array_widened", src, "\tstrb r0, [r1, #0x00]\n");
    let src = "typedef struct {\n    u8 a;\n    u8 b;\n    u8 c;\n    u8 data[1];\n} Rec;\n\nvoid f(Rec *p, s32 i) {\n    p->a = 2;\n    p->data[i] = p->data[i + 1];\n}\n";
    assert_eq!(run(src), [src.replace("data[1];\n}", "data[64];\n}")]);
    // another size, the record named elsewhere, and a pointer that leaves the function or steps by the record's size
    for (from, to) in [("    u8 c;\n", ""), ("} Rec;\n", "} Rec;\nextern Rec all[4];\n"), ("p->a = 2;", "g(p);"), ("p->a = 2;", "p++;"), ("p->a = 2;", "i = sizeof(*p);")] {
        assert!(run(&src.replace(from, to)).is_empty(), "{to}");
    }
}

#[test]
fn a_resolver_takes_the_slot_and_the_bank() {
    let run = |src: &str| thumb_children("rule:thumb_handle_resolver_takes_slot_and_bank", src, "\tldrh r1, [r1, #0x00]\n");
    let src = "extern u32 B;\nstatic inline Obj *res(u16 *h)\n{\n    u32 base = B;\n    Obj *o = (Obj *)h;\n    if (o != NULL)\n        o = (Obj *)(*h + base);\n    return o;\n}\nvoid f(Obj *p) {\n    Obj *q = res(p->link);\n    g(q);\n}\n";
    let out = run(src);
    assert_eq!(out.len(), 1, "{out:?}");
    assert!(out[0].contains("*res(u16 **slot, u32 *bank)\n{\n    u16 *h = *slot;\n    u32 base;\n    do { base = *bank; } while (0);\n    if (h != 0)\n        h = (u16 *)(*h + base);\n    return (Obj *)h;\n}\n"), "{}", out[0]);
    assert!(out[0].contains("Obj *q = res(&p->link, (u32 *)&B);"), "{}", out[0]);
    // a second call, or an argument that has no address
    assert!(run(&src.replace("g(q);", "g(res(p->next));")).is_empty());
    assert!(run(&src.replace("res(p->link)", "res(h(p))")).is_empty());
}

#[test]
fn two_clamp_scratch_locals_are_one() {
    let run = |src: &str| thumb_children("rule:thumb_clamp_scratch_locals_joined", src, "\tlsrs r0, r1, #5\n");
    let src = "void f(Obj *p) {\n    s32 i;\n    u32 end; s32 t; s32 u;\n    t = p->y >> 5; t--; i = t > 0 ? (s16)t : 0;\n    u = p->y + 0xF0; end = (u >> 5) + 1 < p->w ? (s16)((u >> 5) + 1) : p->w;\n    for (; i <= end; i++) {\n        g(i);\n    }\n}\n";
    assert_eq!(run(src), [src.replace(" s32 u;", "").replace("    u = ", "    t = ").replace("(u >> 5)", "(t >> 5)")]);
    // the first value is still read, either address is taken, or the second set may not run
    for (from, to) in [("g(i);", "g(t);"), ("g(i);", "g(u);"), ("t--;", "h(&t);"), ("    u = p", "    if (i)\n    u = p"), ("+ 0xF0;", "+ t;")] {
        assert!(run(&src.replace(from, to)).is_empty(), "{to}");
    }
}


#[test]
fn a_resolve_macro_reads_the_handle_through_a_slot_local() {
    let run = |src: &str| thumb_children("rule:thumb_global_handle_read_through_slot_local", src, "\tldrh r3, [r3, #0x00]\n");
    let src = "extern u32 B;\n#define RES(o, slot) { u32 base; o = (Obj *)*(slot); base = B; if (o) o = (Obj *)(*(u16 *)o + base); }\nvoid f(void) {\n    Obj *p;\n    RES(p, &G)\n    g(p);\n}\n";
    assert_eq!(run(src), [src.replace("u32 base; o = (Obj *)*(slot); base = B;", "u16 **handle_slot = (slot); u32 base = B; o = (Obj *)*handle_slot;")]);
    assert!(run(&src.replace("base = B;", "base = h();")).is_empty());
}


#[test]
fn a_guarded_negate_is_one_ternary_store() {
    use decomprepair_core::value::Value;
    let asm = Value::str("\tneg.s $f0, $f2\n");
    let run = |src: &str| registry::run("rule:float_store_guarded_negate_ternary", &Context::new(src, "f").with("asm", asm.clone())).expect("the rule runs");
    let src = "void f(float a) {\n    float side;\n    side = a;\n    G.push = V;\n    if (!(side >= 0.0f)) {\n        G.push = -V;\n    }\n}\n";
    assert_eq!(run(src)[0].1, src.replace("G.push = V;\n    if (!(side >= 0.0f)) {\n        G.push = -V;\n    }", "G.push = (side >= 0.0f) ? V : -V;"));
    let inline = run(&src.replace("!(side >= 0.0f)", "!((a * b) + c >= 0.0f)"));
    assert!(inline[0].1.contains("f32 __push_side;") && inline[0].1.contains("G.push = (__push_side >= 0.0f) ? V : -V;"), "{inline:?}");
    assert!(run(&src.replace("G.push = -V;", "G.push = -W;")).is_empty());
}

#[test]
fn a_pair_of_scaled_stores_goes_through_block_locals() {
    use decomprepair_core::value::Value;
    let asm = Value::str("\tmul.s $f0, $f0, $f2\n");
    let run = |src: &str| registry::run("rule:arm_paired_float_store_locals", &Context::new(src, "f").with("asm", asm.clone())).expect("the rule runs");
    let src = "void f(float *v, int c) {\n    if (c) {\n        G = len(v) * 0.5f;\n        H = (v[0] + v[1]) * 0.5f;\n    }\n}\n";
    let out = run(src);
    assert!(out[0].1.contains("f32 __value_G = len(v) * 0.5f;\n        f32 __value_H = (v[0] + v[1]) * 0.5f;\n\n        G = __value_G;\n        H = __value_H;"), "{out:?}");
    // the second value reads the first global, or another statement follows the pair
    assert!(run(&src.replace("(v[0] + v[1])", "(G + v[1])")).is_empty());
    assert!(run(&src.replace("0.5f;\n    }", "0.5f;\n        g();\n    }")).is_empty());
}

#[test]
fn a_member_pointer_stored_and_read_through_is_held() {
    let src = "typedef struct { s32 k; s32 s; } Body;\ntypedef struct { Body *body; } Obj;\nvoid f(Obj *a) {\n    s32 x;\n\n    G.body = a->body;\n    G.kind = a->body->k;\n    G.state = a->body->s;\n}\n";
    let out = registry::run("rule:stored_member_pointer_shared_local", &Context::new(src, "f")).expect("the rule runs");
    assert!(out[0].1.contains("Body *__held_a_body;") && out[0].1.contains("__held_a_body = a->body;\n    G.body = __held_a_body;\n    G.kind = __held_a_body->k;\n    G.state = __held_a_body->s;"), "{out:?}");
    let one = src.replace("    G.state = a->body->s;\n", "").replace("    G.kind = a->body->k;\n", "");
    assert!(registry::run("rule:stored_member_pointer_shared_local", &Context::new(one.as_str(), "f")).expect("the rule runs").is_empty());
}

const ONE_BIT: &str = "typedef struct { u8 pad[0x28]; u8 kind : 3; u8 dirX : 1; u8 spare : 1; u8 dirY : 1; u16 speed; } Obj;\n";

#[test]
fn a_one_bit_field_store_works_on_its_byte() {
    let run = |rule: &str, src: &str| registry::run(&format!("rule:{rule}"), &Context::new(src, "f")).expect("the rule runs");
    let set = "{ s32 bit_value = 0x20; s32 bit_mask = -0x21; bit_value |= bit_mask & ((u8 *)o)[0x28]; ((u8 *)o)[0x28] = bit_value; }";
    let body = format!("{ONE_BIT}void f(Obj *o) {{\n    o->dirY = 1;\n    o->speed = 1;\n}}\n");
    assert_eq!(run("thumb_bit_field_set_value_first", &body)[0].1, body.replace("o->dirY = 1;", set));
    // a helper that names its 1
    let helper = format!("{ONE_BIT}static __inline__ void turn(Obj *o) {{\n    u16 up = 1;\n    o->speed = 0;\n    o->dirY = up + 0;\n}}\nvoid f(Obj *a) {{\n    turn(a);\n}}\n");
    assert_eq!(run("thumb_bit_field_set_value_first", &helper)[0].1, helper.replace("o->dirY = up + 0;", set));
    assert!(run("thumb_bit_field_set_value_first", &helper.replace("o->speed = 0;", "up = o->speed;")).is_empty());
    let clear = body.replace("o->dirY = 1;", "o->dirY = 0;");
    assert_eq!(run("thumb_bit_field_clear_mask_first", &clear)[0].1, clear.replace("o->dirY = 0;", "{ s32 bit_mask = -0x21; bit_mask &= ((u8 *)o)[0x28]; ((u8 *)o)[0x28] = bit_mask; }"));
    // a wider field, a plain member, a record nobody declares
    for (from, to) in [("u8 dirY : 1", "u8 dirY : 2"), ("u8 dirY : 1", "u8 dirY"), ("(Obj *o)", "(Other *o)")] {
        assert!(run("thumb_bit_field_set_value_first", &body.replace(from, to)).is_empty(), "{to}");
    }
}

#[test]
fn a_one_bit_field_is_flipped_and_compared_through_locals() {
    let run = |rule: &str, src: &str| registry::run(&format!("rule:{rule}"), &Context::new(src, "f")).expect("the rule runs");
    let src = format!("{ONE_BIT}void f(Obj *o, u32 dir) {{\n    dir = o->dirX;\n    if (dir != o->speed) {{\n        o->dirX = !dir;\n    }}\n}}\n");
    let flipped = "{ u8 bit_one = 1; o->dirX = dir ^ bit_one; }";
    assert_eq!(run("arm_bit_field_flip_through_byte_one", &src)[0].1, src.replace("o->dirX = !dir;", flipped));
    let xor = src.replace("!dir;", "dir ^ 1;").replace("dir = o->dirX;", "dir = o->speed;");
    assert_eq!(run("arm_bit_field_flip_through_byte_one", &xor)[0].1, xor.replace("o->dirX = dir ^ 1;", flipped));
    // `!dir` is `dir ^ 1` only for the bit itself
    assert!(run("arm_bit_field_flip_through_byte_one", &src.replace("dir = o->dirX;", "dir = o->speed;")).is_empty());
    let test = format!("{ONE_BIT}void f(Obj *o, Obj *p) {{\n    if (o->dirX == (p->speed & 1)) {{\n        p->speed = 0;\n    }}\n}}\n");
    let out = run("arm_bit_field_compare_through_local", &test);
    assert!(out[0].1.contains("{\n    u32 bit_dirX;\n") && out[0].1.contains("    if ((bit_dirX = o->dirX, bit_dirX == (p->speed & 1))) {"), "{out:?}");
    assert!(run("arm_bit_field_compare_through_local", &test.replace("o->dirX ==", "o->speed ==")).is_empty());
    assert!(run("arm_bit_field_compare_through_local", &test.replace("p->speed & 1", "next(p) & 1")).is_empty());
}

#[test]
fn two_rom_constants_are_read_second_first_in_both_arms() {
    let run = |src: &str| registry::run("rule:arm_constant_pair_second_read_first", &Context::new(src, "f")).expect("the rule runs");
    let src = "extern const u16 D_08000010;\nextern const u16 D_08000012;\nextern const u16 D_08000014;\nvoid f(Obj *o) {\n    if (o->a) {\n        u16 step = D_08000010;\n        s32 top = D_08000014;\n        g(step, top);\n    } else {\n        u16 step = D_08000012;\n        s32 top = D_08000014;\n        g(step, top);\n        slow(o, D_08000012, D_08000014);\n    }\n}\n";
    let out = run(src);
    assert!(out[0].1.contains("u16 step = D_08000010;\n        s32 top = D_08000014;"), "{out:?}");
    assert!(out[0].1.contains("s32 top = D_08000014;\n        u16 step = D_08000012;"), "{out:?}");
    assert!(out[0].1.contains("{ s32 second_first = D_08000014; slow(o, D_08000012, second_first); }"), "{out:?}");
    // one half alone, or a global the program can change
    assert!(run(&src.replace("slow(o, D_08000012, D_08000014);", "")).is_empty());
    assert!(run(&src.replace("extern const u16 D_08000014", "extern volatile u16 D_08000014")).is_empty());
}

#[test]
fn a_dead_factor_is_scaled_in_place() {
    use decomprepair_core::value::Value;
    let asm = Value::str("\tmuls r0, r1\n");
    let run = |src: &str| registry::run("rule:thumb_dead_factor_scaled_in_place", &Context::new(src, "f").with("asm", asm.clone())).expect("the rule runs");
    let src = "typedef struct { s32 rate; f32 gain; } Mix;\ns32 f(Mix *mix, u32 longest) {\n    u32 bytes;\n    bytes = divide(longest * mix->rate, 1000);\n    return bytes;\n}\n";
    assert_eq!(run(src)[0].1, src.replace("bytes = divide(longest * mix->rate, 1000);", "{ longest *= mix->rate; bytes = divide(longest, 1000); }"));
    // read again, in the same call too; a float factor; a signed local
    for (from, to) in [("return bytes;", "return bytes + longest;"), ("1000);", "longest);"), ("mix->rate", "mix->gain"), ("u32 longest", "s32 longest"), ("mix->rate", "longest"), ("    bytes = div", "    g(&longest);\n    bytes = div")] {
        assert!(run(&src.replace(from, to)).is_empty(), "{to}");
    }
}

#[test]
fn a_trailing_pointer_arrays_index_goes_before_its_place() {
    let run = |src: &str| registry::run("rule:thumb_trailing_array_index_before_member_offset", &Context::new(src, "f")).expect("the rule runs");
    let src = "typedef struct { s32 *bank; s32 pad[2]; Slot *objs[1]; } Group;\nvoid f(Group *g, s32 i) {\n    g->objs[i]->on = 1;\n    top->groups[top->cur]->objs[i]->on = 1;\n}\n";
    let out = run(src);
    assert!(out[0].1.contains("    ((__typeof__(g))((__typeof__(g->objs[0]) *)g + i))->objs[0]->on = 1;"), "{out:?}");
    assert!(out[0].1.contains("(__typeof__(top->groups[top->cur]->objs[0]) *)top->groups[top->cur] + i))->objs[0]->on"), "{out:?}");
    // a pointer to the elements, in this record or another; an array that is not at the end
    assert!(run(&src.replace("*objs[1];", "**objs;")).is_empty());
    assert!(run(&format!("typedef struct {{ Slot **objs; }} Other;\n{src}")).is_empty());
    assert!(run(&src.replace("*objs[1];", "*objs[1]; s32 more;")).is_empty());
}

#[test]
fn a_pass_over_flag_records_reads_its_countdown_back() {
    let run = |src: &str| registry::run("rule:thumb_flag_record_countdown_rereads", &Context::new(src, "f")).expect("the rule runs");
    let src = "typedef struct { u8 a : 1; u8 on : 1; u8 timer : 6; } __attribute__((packed)) Flag;\nvoid f(Flag *r, s32 n) {\n    s32 t;\n    for (; n > 0; n--) {\n        if (r->on && !(K & n)) {\n            r->a = 1;\n            r->on = 0;\n        }\n        t = r->timer;\n        if (t > 0) {\n            r->timer = t - 1;\n            if (r->timer == 0) {\n                r->a = 0;\n            }\n        }\n        r++;\n    }\n}\n";
    let out = run(src);
    assert!(out[0].1.contains("if ((s32)(((u8 *)r)[0x0] << 30) < 0 && !(K & n)) {\n            r->a = 1;\n            do { r->on = 0; } while (0);"), "{out:?}");
    assert!(out[0].1.contains("r->timer = t - 1;\n            t = r->timer;\n            if (t == 0) {"), "{out:?}");
    // the local read afterwards, a wider flag, and a packed record with a plain member before the flags
    for (from, to) in [("        r++;", "        r += t;"), ("u8 on : 1", "u8 on : 2"), ("{ u8 a : 1;", "{ u8 k; u8 a : 1;")] {
        assert!(run(&src.replace(from, to)).is_empty(), "{to}");
    }
}

#[test]
fn a_records_address_call_is_followed_by_an_empty_loop() {
    let run = |src: &str| registry::run("rule:thumb_record_address_call_empty_loop", &Context::new(src, "f")).expect("the rule runs");
    let src = "void f(void) {\n    Rec *d;\n    d = &REC;\n    setup(d);\n    REC.mode = 1;\n    d->on = 1;\n}\n";
    let out = run(src);
    assert_eq!(out[0].1, src.replace("setup(d);", "setup(d);\n    do { } while (0);"));
    assert!(run(&out[0].1).is_empty());
    assert!(run(&src.replace("REC.mode", "d->mode")).is_empty());
}


#[test]
fn a_loop_entered_in_its_middle_is_endless_with_the_exit_between_its_halves() {
    let run = |src: &str| registry::run("rule:goto_entered_do_while_endless_middle_exit", &Context::new(src, "f")).expect("the rule runs").into_iter().map(|(_, text)| text).collect::<Vec<_>>();
    let src = "void f(s32 n) {\n    s32 i = 0;\n    goto start;\n    do {\n        a();\n        if (k(n)) {\n            break;\n        }\n    start:\n        c(i);\n        i++;\n    } while (i != 10);\n    d(i);\n}\n";
    let want = "void f(s32 n) {\n    s32 i = 0;\n    for (;;) {\n        c(i);\n        i++;\n        if (i == 10) {\n            break;\n        }\n        a();\n        if (k(n)) {\n            break;\n        }\n    }\n    d(i);\n}\n";
    assert_eq!(run(src), [want]);
    assert_eq!(run(&src.replace("i != 10", "i != 10 && k(i)")), [want.replace("i == 10", "!(i != 10 && k(i))")]);
    // a `continue` in either half, a declaration at the loop's head, a second jump to the label
    for (from, to) in [("        a();", "        if (k(1)) continue;"), ("        i++;", "        if (k(2)) continue;\n        i++;"), ("        a();", "        s32 q = a();"), ("    goto start;", "    if (n) goto start;\n    goto start;"), ("        i++;", "        if (k(3)) goto start;\n        i++;")] {
        assert!(run(&src.replacen(from, to, 1)).is_empty(), "{to}");
    }
}

#[test]
fn a_local_step_read_once_after_a_block_is_written_in_the_index() {
    let run = |src: &str| thumb_children("rule:thumb_local_step_into_index_after_block", src, "\tldr r0, [r0]\n");
    let src = "void f(u8 k, s32 state) {\n    u32 *rows[4];\n    int n;\n    g(rows);\nagain:\n    n = k - 1;\n    if (state == 1) {\n    next:\n        if (h()) {\n            goto next;\n        }\n    }\n    use(rows[n], 3);\n    k = h();\n}\n";
    let want = src.replace("    int n;\n", "").replace("    n = k - 1;\n", "").replace("rows[n]", "rows[k - 1]");
    assert_eq!(run(src), [want]);
    // a loop after the statement that sets the source behind the read
    let looped = src.replace("if (state == 1) {", "while (state) {").replace("    }\n    use(rows[n], 3);\n    k = h();\n", "        use(rows[n], 3);\n        k = h();\n    }\n");
    assert!(run(&looped).is_empty());
    assert_eq!(run(&looped.replace("        k = h();\n", "")).len(), 1);
    // a jump into the stretch from outside, the source set in it, a sum that wraps as u8 or u32, a second read, part of a sum
    for (from, to) in [("    g(rows);", "    if (state) goto next;"), ("goto next;", "k = 2;"), ("int n;", "u8 n;"), ("u8 k", "u32 k"), ("    k = h();", "    k = n;"), ("rows[n]", "rows[n * 2]")] {
        assert!(run(&src.replacen(from, to, 1)).is_empty(), "{to}");
    }
}

#[test]
fn a_calls_shifted_halves_are_named_first_from_m2cs_spelling_too() {
    let run = |src: &str| thumb_children("rule:thumb_shifted_pair_call_arguments_halfword_locals", src, "\tldr r0, [r0]\n");
    let half = |at: &str| format!("(u32) (M2C_FIELD(p, s32 *, {at}) << 8) >> 0x10");
    let src = format!("void f(void *p) {{\n    *(s32 *)0x03000010 = spawn(3, (u16) (({}) + 0x50), {}, {});\n}}\n", half("4"), half("8"), half("0xC"));
    let out = run(&src);
    assert_eq!(out.len(), 1);
    assert!(out[0].contains("__got = spawn(3, (u16) ((__half_a) + 0x50), __half_b, __half_c); *(s32 *)0x03000010 = __got;"), "{}", out[0]);
    assert!(run(&src.replace("spawn(3, (u16)", "spawn(3, (s8)")).is_empty());
}

// an array's address tested around a test of one element, where the target adds the index in the delay slot of that branch
const ELEMENT_TEST: &str = "typedef struct { f32 x; f32 y; } Row;\ntypedef struct { s32 pad; Row *rows; } Grid;\ns32 h(Grid *grid, s32 k) {\n    if (grid->rows != NULL) {\n        if (grid->rows[k].y < 0.0f) {\n            return 1;\n        }\n    }\n    return 0;\n}\n";
const ELEMENT_ASM: &str = "glabel h\n/* 0 80001000 8C830004 */  lw         $v1, 0x4($a0)\n/* 4 80001004 10600004 */  beqz       $v1, .L80001018\n/* 8 80001008 00622021 */  addu       $a0, $v1, $v0\n.L80001018:\n/* C 8000100C 03E00008 */  jr         $ra\nendlabel h\n";

#[test]
fn an_elements_address_is_taken_before_the_test_of_its_array() {
    use decomprepair_core::value::Value;
    let run = |c: &str, asm: &str| registry::run("rule:element_address_before_base_test", &Context::new(c, "h").with("asm", Value::str(asm))).expect("the rule runs");
    let words = |t: &str| t.split_whitespace().collect::<Vec<_>>().join(" ");
    let out = run(ELEMENT_TEST, ELEMENT_ASM);
    assert_eq!(out.len(), 1, "{out:?}");
    assert!(words(&out[0].1).contains("__row_rows = &grid->rows[k]; if (grid->rows != NULL) { if (__row_rows->y < 0.0f) {"), "{out:?}");
    // the array in a pointer local
    let local = ELEMENT_TEST.replace("    if (grid->rows != NULL) {", "    Row *rows;\n\n    rows = grid->rows;\n    if (rows != NULL) {").replace("grid->rows[k]", "rows[k]");
    let out = run(&local, ELEMENT_ASM);
    assert_eq!(out.len(), 1, "{out:?}");
    assert!(words(&out[0].1).contains("__row_rows = &rows[k]; if (rows != NULL) { if (__row_rows->y < 0.0f) {"), "{out:?}");
    // the index is added after the branch: nothing
    assert!(run(ELEMENT_TEST, &ELEMENT_ASM.replace("addu       $a0, $v1, $v0", "nop")).is_empty());
}

#[test]
fn a_sign_mask_clamp_takes_a_narrow_local_only_of_its_sources_type() {
    let run = |src: &str| registry::run("rule:clamp_signed_bitmask_to_if", &Context::new(src, "h")).expect("the rule runs");
    let body = |ty: &str, from: &str| format!("s32 h({from} x) {{\n    {ty} t;\n    t = x & ((s32) ~x >> 0x1F);\n    return t;\n}}\n");
    for (to, from) in [("s32", "s32"), ("s32", "s16"), ("int", "u32"), ("s16", "s16"), ("s8", "s8")] {
        let out = run(&body(to, from));
        assert_eq!(out.len(), 1, "{to} from {from}: {out:?}");
        assert!(out[0].1.contains("t = x; if (t < 0) { t = 0; }"), "{out:?}");
    }
    // cut or never below zero: no child
    for (to, from) in [("s16", "s32"), ("s8", "s16"), ("u16", "u16"), ("u32", "s32"), ("s16", "u16"), ("Id", "Id")] {
        assert!(run(&body(to, from)).is_empty(), "{to} from {from}");
    }
    // one statement becomes two, so it has to stand in a block; and a member is not the local of its name
    let ok = body("s32", "s32");
    for head in ["if (x) t = x", "if (x) {} else t = x", "p->t = x"] {
        assert!(run(&ok.replace("t = x", head)).is_empty(), "{head}");
    }
}

#[test]
fn an_or_into_a_words_inner_bits_is_a_bit_field() {
    let run = |src: &str| registry::run("rule:masked_or_shifted_word_field_as_bitfield", &Context::new(src, "h")).expect("the rule runs");
    let body = |decl: &str, line: &str| format!("extern {decl} flags;\nvoid h(s32 n, void *p) {{\n    {line}\n}}\n");
    let line = "flags = (flags & ~0x7E) | ((((1 << (n + 3)) | (flags >> 1)) & 0x3F) << 1);";
    let out = run(&body("u32", line));
    assert_eq!(out.len(), 1, "{out:?}");
    let text = &out[0].1;
    assert!(text.contains("} *)&flags)->bits |= (1 << (n + 3));"), "{text}");
    assert!(text.contains("unsigned int pad0 : 25;\n    unsigned int bits : 6;\n    unsigned int pad1 : 1;\n#elif"), "{text}");
    let member = "M2C_FIELD(p, u32 *, 4) = (u32) ((M2C_FIELD(p, u32 *, 4) & ~0x7E) | (((n | ((u32) M2C_FIELD(p, u32 *, 4) >> 1)) & 0x3F) * 2));";
    let out = run(&body("u32", member));
    assert!(out.len() == 1 && out[0].1.contains("*)&M2C_FIELD(p, u32 *, 4))->bits |= n;"), "{out:?}");
    // a narrower word, a mask of another place, a mask with a hole, another word read, a call, an unbraced `if`
    assert!(run(&body("u16", line)).is_empty());
    for wrong in [line.replace("0x7E", "0xFC"), line.replace("0x3F", "0x2F").replace("0x7E", "0x5E"), line.replace("(flags >> 1)", "(other >> 1)"),
                  line.replace("(1 << (n + 3))", "(next(n))"), format!("if (n) {line}"), member.replace("u32 *, 4) >> 1", "u32 *, 8) >> 1")] {
        assert!(run(&body("u32", &wrong)).is_empty(), "{wrong}");
    }
}

#[test]
fn neighbouring_list_entries_are_addressed_through_their_own_pointers() {
    let run = |src: &str| registry::run("rule:staged_index_element_addresses", &Context::new(src, "h")).expect("the rule runs");
    let ok = "typedef struct { s16 *list; s16 *cells; } Grid;\nvoid h(Grid *g, s32 i) {\n    s16 *p;\n    s16 *end;\n    p = &g->list[g->cells[i]];\n    end = &g->list[g->cells[i + 1]];\n    use(p, end);\n}\n";
    let out = run(ok);
    assert_eq!(out.len(), 1, "{out:?}");
    assert!(out[0].1.contains("p = &g->cells[i];\n    end = &g->cells[i + 1];\n    p = &g->list[*p];\n    end = &g->list[*end];"), "{out:?}");
    // another width of index, a global pointer, an unbraced `if` over the first statement, another entry's index
    for (from, to) in [("s16 *cells", "s32 *cells"), ("    s16 *p;\n", ""), ("    p = &", "    if (i)\n    p = &"), ("cells[i + 1]", "cells[j + 1]")] {
        assert!(run(&ok.replace(from, to)).is_empty(), "{from} -> {to}");
    }
}

#[test]
fn the_constants_both_arms_pass_last_are_set_in_locals() {
    let run = |src: &str| registry::run("rule:arm_call_trailing_constants_in_locals", &Context::new(src, "h")).expect("the rule runs");
    let ok = "void h(s32 x) {\n    if (x == 1) {\n        x = 2;\n        f(x, 0x20AF20FF, 0xFF);\n    } else {\n        x = 3;\n        f(x, 0xAF2020FF, 0xFF);\n    }\n}\n";
    let out = run(ok);
    assert_eq!(out.len(), 1, "{out:?}");
    assert!(out[0].1.contains("unsigned int f_arg_a, f_arg_b;"), "{out:?}");
    assert!(out[0].1.contains("f_arg_a = 0xAF2020FF;\n        f_arg_b = 0xFF;\n        f(x, f_arg_a, f_arg_b);"), "{out:?}");
    // a float, a negative or a 64-bit literal, another callee, an unbraced `if` over the call, a `return (a, b, c)`
    for (from, to) in [("0x20AF20FF, 0xFF", "0x20AF20FF, 1.5f"), ("0x20AF20FF, 0xFF", "0x20AF20FF, -1"), ("0x20AF20FF", "0x20AF20FFLL"),
                       ("f(x, 0xAF", "k(x, 0xAF"), ("        f(x, 0x20", "        if (x)\n        f(x, 0x20"), ("f(x, 0x", "return (x, 0x")] {
        assert!(run(&ok.replace(from, to)).is_empty(), "{from} -> {to}");
    }
}

#[test]
fn a_member_sum_two_products_share_is_named_before_them() {
    use decomprepair_core::value::Value;
    let target = "lwc1 $f4, 0x0($a0)\nlwc1 $f6, 0x4($a0)\nadd.s $f8, $f4, $f6\nmul.s $f0, $f0, $f8\ndiv.s $f0, $f0, $f2\nmul.s $f10, $f10, $f8\n";
    let with = |src: &str, asm: &str| registry::run("rule:shared_member_sum_factor_local", &Context::new(src, "h").with("asm", Value::str(asm))).expect("the rule runs");
    let run = |src: &str| with(src, target);
    let ok = "typedef struct { f32 m; f32 n; f32 c; } Rec;\nextern Rec *D_rec;\nvoid h(f32 u, f32 v) {\n    f32 a;\n    f32 b;\n    a = (u * u) * (D_rec->m + D_rec->n) / D_rec->c;\n    b = (v * v) * (D_rec->m + D_rec->n) / D_rec->c;\n    use(a, b);\n}\n";
    let out = run(ok);
    assert_eq!(out.len(), 1, "{out:?}");
    assert!(out[0].1.contains("sum_D_rec_m_n = D_rec->m + D_rec->n;\n    a = (u * u) * sum_D_rec_m_n / D_rec->c;\n    b = (v * v) * sum_D_rec_m_n / D_rec->c;"), "{out:?}");
    assert!(out[0].1.contains("f32 sum_D_rec_m_n;"), "{out:?}");
    // a result stored outside a local, integer members, a call or a step between the
    // two sums, an unbraced `if` over the first statement, another sum
    for (from, to) in [("    f32 a;\n", ""), ("f32 m; f32 n;", "s32 m; s32 n;"), ("(v * v)", "(get(v))"), ("(v * v)", "(*w++)"),
                       ("    a = (", "    if (u)\n    a = ("), ("(v * v) * (D_rec->m + D_rec->n)", "(v * v) * (D_rec->m + D_rec->c)")] {
        assert!(run(&ok.replace(from, to)).is_empty(), "{from} -> {to}");
    }
    // no listing, the sum made twice (as a volatile member's is), or its register set again before the second product
    for asm in ["", "add.s $f8, $f4, $f6\nmul.s $f0, $f0, $f8\nadd.s $f8, $f4, $f6\nmul.s $f10, $f10, $f8\n",
                "add.s $f8, $f4, $f6\nmul.s $f0, $f0, $f8\nlwc1 $f8, 0x0($a0)\nmul.s $f10, $f10, $f8\n"] {
        assert!(with(ok, asm).is_empty(), "{asm}");
    }
}

#[test]
fn a_quotient_is_divided_after_the_arms_only_when_it_is_a_float() {
    use decomprepair_core::value::Value;
    let run = |rule: &str, src: &str| registry::run(rule, &Context::new(src, "h").with("asm", Value::str("div.s $f0, $f2, $f4\n"))).expect("the rule runs");
    let one = "void h(s32 c, f32 a, f32 b, f32 d) {\n    f32 k;\n    if (c) {\n        k = (a + b) / d;\n    } else {\n        k = (a - b) / d;\n    }\n    use(k);\n}\n";
    let two = "void h(s32 c, f32 a, f32 b, f32 d) {\n    f32 k;\n    f32 j;\n    if (c) {\n        k = (a + b) / d;\n        use(k);\n        put(k);\n    } else {\n        j = (a - b) / d;\n        use(j);\n        put(j);\n    }\n}\n";
    for (rule, src) in [("rule:arms_common_divisor_after_join", one), ("rule:arm_quotients_equal_tails_joined", two)] {
        assert_eq!(run(rule, src).len(), 1, "{rule}");
        // an integer would be cut off before the division
        assert!(run(rule, &src.replace("f32 k;", "s32 k;")).is_empty(), "{rule}");
    }
    assert!(run("rule:arm_quotients_equal_tails_joined", &two.replace("f32 j;", "s32 j;")).is_empty());
}

#[test]
fn a_function_pointer_that_is_its_own_argument_keeps_it() {
    use decomprepair_core::value::Value;
    let src = "extern s32 (*D_hook)(s32);\nvoid h(void) {\n    D_hook((s32) D_hook);\n}\n";
    let run = |asm: &str| registry::run("rule:m2c_fnptr_stale_cast_arg_void", &Context::new(src, "h").with("asm", Value::str(asm))).expect("the rule runs");
    assert_eq!(run("lw $v0, %lo(D_hook)($v0)\njalr $v0\nnop\n").len(), 1);
    assert!(run("lui $a0, %hi(D_hook)\nlw $a0, %lo(D_hook)($a0)\nsw $v0, 0x0($sp)\njalr $a0\nnop\n").is_empty());
}

#[test]
fn an_argument_set_before_a_branch_is_not_dropped_from_a_pointer_call() {
    use decomprepair_core::value::Value;
    let src = "extern s32 (*D_hook)(s32);\nvoid h(s32 c) {\n    if (c) {\n        D_hook(c);\n    }\n}\n";
    let run = |asm: &str| registry::run("rule:fn_ptr_call_unset_arguments_dropped", &Context::new(src, "h").with("asm", Value::str(asm))).expect("the rule runs");
    assert_eq!(run("jal g\nnop\n.L1:\nlw $v0, %lo(D_hook)($v0)\nbeqz $v0, .L2\nnop\njalr $v0\nnop\n").len(), 1);
    // nothing set since entry: `c` may be handed on in its own register
    assert!(run(".L1:\nlw $v0, %lo(D_hook)($v0)\nbeqz $v0, .L2\nnop\njalr $v0\nnop\n").is_empty());
    assert!(run(".L1:\nandi $a0, $v0, 0xFF\nbeqz $a0, .L2\nnop\nlw $v0, %lo(D_hook)($v0)\njalr $v0\nnop\n").is_empty());
}

#[test]
fn a_parity_test_is_written_as_a_remainder() {
    use decomprepair_core::value::Value;
    let run = |src: &str, asm: &str| registry::run("rule:parity_test_as_remainder", &Context::new(src, "h").with("asm", Value::str(asm))).expect("the rule runs");
    let src = "void h(s32 n) {\n    if (!(n & 1)) {\n        use(n);\n    }\n}\n";
    let asm = "andi $v0, $s1, 0x1\n";
    let out = run(src, asm);
    assert!(out.len() == 1 && out[0].1.contains("if (n % 2 == 0) {"), "{out:?}");
    // a volatile counter is read as often either way
    assert_eq!(run(&src.replace("s32 n", "volatile s32 n"), asm).len(), 1);
    // an unsigned counter, and a target with no such test
    assert!(run(&src.replace("s32 n", "u32 n"), asm).is_empty());
    assert!(run(src, "andi $v0, $s1, 0x3\n").is_empty());
}

#[test]
fn a_difference_goes_through_the_subtrahends_copy() {
    let run = |src: &str| registry::run("rule:difference_through_subtrahend_copy", &Context::new(src, "h")).expect("the rule runs");
    let src = "void h(Rec *p, f32 x) {\n    f32 d;\n    d = p->m - x;\n    use(d, x);\n}\n";
    let out = run(src);
    assert!(out.len() == 1 && out[0].1.contains("    d = x;\n    d = p->m - d;\n"), "{out:?}");
    assert_eq!(run(&src.replace("f32 x", "volatile f32 x")).len(), 1);
    // the result named like the subtrahend, and a result of another width
    assert!(run(&src.replace("d = p->m - x", "x = p->m - x")).is_empty());
    assert!(run(&src.replace("f32 d;", "f64 d;")).is_empty());
}


#[test]
fn a_member_call_result_can_be_copied_inside_the_same_assignment() {
    let run = |src: &str| {
        registry::run("rule:call_result_chain_order", &Context::new(src, "f"))
            .expect("the rule runs").into_iter().map(|(_, text)| text).collect::<Vec<_>>()
    };
    let src = "typedef struct Node { struct Node *owner; } Node;\ntypedef struct State { Node *node; } State;\nextern State state;\nextern Node *make(void);\nvoid f(void) {\n    Node *p;\n    state.node->owner = make();\n    p = state.node->owner;\n    use(p);\n}\n";
    let fixed = src.replace("state.node->owner = make();\n    p = state.node->owner;", "state.node->owner = p = make();");
    assert_eq!(run(src), [fixed.clone()]);
    assert!(run(&fixed).is_empty());
    let direct = src.replace("state.node->owner", "node->owner").replace("    Node *p;", "    Node *node;\n    Node *p;");
    assert_eq!(run(&direct), [direct.replace("node->owner = make();\n    p = node->owner;", "node->owner = p = make();")]);
    for source in [
        src.replace("Node *p;", "volatile Node *p;"),
        src.replace("Node *node;", "volatile Node *node;"),
        src.replace("extern State state;", "extern volatile State state;"),
        src.replace("struct Node *owner;", "volatile struct Node *owner;"),
        src.replace("Node *p;", "static Node *p;"),
        src.replace("    Node *p;\n", "").replace("extern State state;", "extern State state;\nextern Node *p;"),
        src.replace("p = state.node->owner;", "p = state.node->owner;\n    unrelated();").replace("make()", "make(index++)"),
        src.replace("state.node->owner", "next()->owner"),
        src.replace("p = state.node->owner;", "unrelated();\n    p = state.node->owner;"),
    ] {
        assert!(run(&source).is_empty(), "unsafe or unrelated shape: {source}");
    }
}


#[test]
fn float_zero_assignment_spellings_change_as_a_set_without_touching_expressions() {
    let run = |src: &str| {
        registry::run("rule:ido_float_zero_compare_int_literal", &Context::new(src, "f").with("asm", decomprepair_core::value::Value::str("mtc1 $zero, $f0\n")))
            .expect("the rule runs").into_iter().map(|(_, text)| text).collect::<Vec<_>>()
    };
    let src = "void f(void) {\n    float chance;\n    state.actor->timer = 0.0f;\n    chance = 0.0F;\n}\n";
    let children = run(src);
    assert_eq!(children.len(), 3);
    assert!(children.contains(&src.replace("0.0f", "0").replace("0.0F", "0")));
    let untouched = "void f(void) {\n    float chance = 0.0f;\n    x += 0.0f;\n    x = x + 0.0f;\n    x = -0.0f;\n    x = 100.0f;\n    x = 0.01f;\n    x = 0.0f + x;\n    if (x == 0.0f) use(0.0f);\n    /* x = 0.0f; */\n    puts(\"x = 0.0f;\");\n}\n";
    assert!(run(untouched).is_empty());
    assert!(run(&src.replace("0.0f", "0").replace("0.0F", "0")).is_empty());
}

#[test]
fn one_member_read_uses_the_owner_link_while_the_cached_pointer_stays() {
    let run = |src: &str| {
        registry::run("rule:cached_pointer_member_difference_reread", &Context::new(src, "f"))
            .expect("the rule runs").into_iter().map(|(_, text)| text).collect::<Vec<_>>()
    };
    let src = "typedef struct Node { struct Node *child; float pos[3]; } Node;\nextern Node *sentinel;\nvoid f(Node *owner, int pass) {\n    Node *held;\n    float delta;\n    held = owner->child;\n    if (pass == 0 && held != 0 && held != sentinel) {\n        delta = owner->pos[1] - held->pos[1];\n        consume(delta);\n    }\n    callback(owner);\n    consume(held);\n}\n";
    let fixed = src.replace("- held->pos", "- owner->child->pos");
    assert_eq!(run(src), [fixed.clone()]);
    assert!(run(&fixed).is_empty());
    let scalar = src.replace("float pos[3];", "float pos;").replace("pos[1]", "pos");
    assert_eq!(run(&scalar), [scalar.replace("- held->pos", "- owner->child->pos")]);
    let null = src.replace("held != 0", "held != NULL");
    assert_eq!(run(&null), [null.replace("- held->pos", "- owner->child->pos")]);
    // A later callback and cached read must stay; side effects before the selected read must refuse it.
    for source in [
        src.replace("Node *held;", "Node * volatile held;"),
        src.replace("Node *held;", "volatile Node *held;"),
        src.replace("Node *owner,", "volatile Node *owner,"),
        src.replace("struct Node *child;", "struct Node * volatile child;"),
        src.replace("float pos[3];", "volatile float pos[3];"),
        src.replace("Node *held;", "static Node *held;"),
        src.replace("    Node *held;\n", "").replace("extern Node *sentinel;", "extern Node *sentinel;\nextern Node *held;"),
        src.replace("    held = owner->child;", "    expose(&held);\n    held = owner->child;"),
        src.replace("pass == 0", "ready()"),
        src.replace("pass == 0", "pass++ == 0"),
        src.replace("pass == 0", "pass = 0"),
        src.replace("    if (pass", "    mutate(owner);\n    if (pass"),
        src.replace("    if (pass", "    owner->child = sentinel;\n    if (pass"),
        src.replace("        delta =", "        mutate(owner);\n        delta ="),
        src.replace("held != 0", "pass != 0"),
        src.replace("held != 0", "sentinel->held != 0"),
        src.replace("held->pos[1]", "held->pos[pass]"),
        src.replace("Node *held;", "int held;"),
        src.replace("struct Node *child;", "int child;"),
        src.replace("- held->pos[1]", "- other->pos[1]"),
        format!("void f(void) {{\n/*\n{src}*/\n}}\n"),
        "void f(void) { puts(\"held = owner->child;\\nif (held != 0) {\\ndelta = owner->pos[1] - held->pos[1];\"); }\n".to_string(),
    ] {
        assert!(run(&source).is_empty(), "unsafe or unrelated shape: {source}");
    }
}

#[test]
fn two_nested_word_results_get_separate_used_locals_at_their_call_sites() {
    let run = |src: &str| {
        registry::run("rule:paired_word_call_argument_locals", &Context::new(src, "f"))
            .expect("the rule runs").into_iter().map(|(_, text)| text).collect::<Vec<_>>()
    };
    let src = "extern s32 row_total(void);\nvoid f(void *input) {\n    s32 size;\n    void *data;\n\n    data = input;\n    size = measure(0, row_total());\n    observe(size);\n    fill(0, row_total(), data);\n    consume(data);\n}\n";
    let fixed = src.replace("    data = input;", "    s32 __call_arg_measure;\n    s32 __call_arg_fill;\n    data = input;")
        .replace("    size = measure(0, row_total());", "    __call_arg_measure = row_total();\n    size = measure(0, __call_arg_measure);")
        .replace("    fill(0, row_total(), data);", "    __call_arg_fill = row_total();\n    fill(0, __call_arg_fill, data);");
    assert_eq!(run(src), [fixed.clone()]);
    assert!(run(&fixed).is_empty());
    let unrelated = format!("extern s32 unrelated(void);\n{src}");
    assert_eq!(run(&unrelated), [format!("extern s32 unrelated(void);\n{fixed}")]);
    // Keep the intervening statement and both evaluations; no argument work is moved over another call.
    for source in [
        src.replace("extern s32 row_total(void);\n", ""),
        src.replace("extern s32 row_total", "extern u32 row_total"),
        src.replace("extern s32 row_total", "extern float row_total"),
        src.replace("extern s32 row_total", "extern void row_total"),
        src.replace("row_total(void)", "row_total(s32 n)"),
        src.replace("row_total()", "row_total(1)"),
        src.replace("row_total(void)", "row_total()"),
        src.replace("    fill(0, row_total(), data);\n", ""),
        src.replace("    size = measure(0, row_total());\n", ""),
        src.replace("fill(0, row_total(), data)", "fill(0, another_total(), data)"),
        src.replace("    observe(size);", "    measure(0, size);"),
        src.replace("    s32 size;", "    s32 size;\n    s32 __call_arg_measure;"),
        src.replace("s32 size;", "volatile s32 size;"),
        src.replace("void *data;", "void * volatile data;"),
        src.replace("extern s32 row_total(void);", "extern s32 row_total(void);\nextern s32 (* volatile measure)(s32, s32);"),
        src.replace("    void *data;\n", "").replace("extern s32 row_total(void);", "extern s32 row_total(void);\nextern void *data;"),
        src.replace("void *data;", "static void *data;"),
        src.replace("    observe(size);", "    observe(&data);"),
        src.replace("measure(0,", "measure(next(),"),
        src.replace("row_total(), data", "row_total(), next()"),
        src.replace("row_total(), data", "row_total(), owner->data"),
        src.replace("s32 size;", "float size;"),
        src.replace("    size = measure", "    if (input) size = measure"),
        format!("void f(void) {{\n/*\n{src}*/\n}}\n"),
        "void f(void) { puts(\"size = measure(0, row_total());\\nfill(0, row_total(), data);\"); }\n".to_string(),
    ] {
        assert!(run(&source).is_empty(), "unsafe or unrelated shape: {source}");
    }
}

#[test]
fn a_counted_loop_can_keep_its_existing_counter_initialization() {
    let run = |src: &str| {
        registry::run("rule:counted_for_to_while", &Context::new(src, "f"))
            .expect("the rule runs").into_iter().map(|(_, text)| text).collect::<Vec<_>>()
    };
    let src = "void f(s32 limit, s32 seed) {\n    s32 index;\n    index = seed;\n    for (; index < limit - 2; index += 3) {\n        write_item(index);\n    }\n    after();\n}\n";
    let fixed = src.replace("for (; index < limit - 2; index += 3)", "while (index < limit - 2)")
        .replace("        write_item(index);", "        write_item(index);\n        index += 3;");
    assert_eq!(run(src), [fixed.clone()]);
    let initialized = src.replace("    index = seed;\n", "").replace("for (;", "for (index = seed;");
    assert_eq!(run(&initialized), [fixed.clone()]);
    // An empty balanced body must not consume the following statement or scope.
    let empty = src.replace("        write_item(index);\n", "");
    assert_eq!(run(&empty), [fixed.replace("        write_item(index);\n", "")]);
    for source in [
        src.replace("write_item(index);", "if (index & 1) continue;"),
        src.replace("s32 index;", "f32 index;"),
        src.replace("index < limit - 2", ""),
        src.replace("index += 3", ""),
        src.replace("index += 3", "other += 3"),
        src.replace("index += 3", "index++, other++"),
        fixed.clone(),
        format!("void f(void) {{\n/*\n{src}*/\n}}\n"),
        "void f(void) { puts(\"for (; index < limit; index++) {\\nwrite_item(index);\\n}\"); }\n".to_string(),
    ] {
        assert!(run(&source).is_empty(), "unsafe or unrelated loop: {source}");
    }
}

#[test]
fn packed_word_opcode_can_stay_outside_parenthesized_fields() {
    use decomprepair_core::value::Value;
    let run = |src: &str, asm: &str| {
        registry::run("rule:packed_word_opcode_or_fields_grouped", &Context::new(src, "f").with("asm", Value::str(asm)))
            .expect("the rule runs").into_iter().map(|(_, text)| text).collect::<Vec<_>>()
    };
    let src = "#define PUT(p, a, b) consume(p, a, b)\nvoid f(u32 high, u32 low) {\n    PUT(cursor++,\n        0xAB000000 | ((high & 255) << 8) | (low & 255),\n        0);\n}\n";
    let asm = "or $v0, $v1, $a0\n";
    let fixed = src.replace("0xAB000000 | ((high & 255) << 8) | (low & 255)", "0xAB000000 | (((high & 255) << 8) | (low & 255))");
    assert_eq!(run(src, asm), [fixed.clone()]);
    let helper = src.replace("((high & 255) << 8) | (low & 255)", "FIELD(high) | FIELD(low)");
    assert_eq!(run(&helper, asm), [helper.replace("FIELD(high) | FIELD(low)", "(FIELD(high) | FIELD(low))")]);
    assert!(run(src, "").is_empty());
    for source in [
        fixed,
        src.replace(" | (low & 255)", ""),
        src.replace("0xAB000000", "0x10"),
        src.replace(" | ", " || "),
        src.replace("((high & 255) << 8) | (low & 255)", "high | low"),
        format!("void f(void) {{\n/*\n{src}*/\n}}\n"),
        "void f(void) { puts(\"0xAB000000 | (high) | (low),\"); }\n".to_string(),
    ] {
        assert!(run(&source, asm).is_empty(), "unrelated packed word: {source}");
    }
}

#[test]
fn three_inplace_vector_member_adds_can_use_the_bare_block_expression_form() {
    let run = |src: &str| {
        registry::run("rule:vector_add_member_block", &Context::new(src, "f"))
            .expect("the rule runs").into_iter().map(|(_, text)| text).collect::<Vec<_>>()
    };
    let src = "typedef struct VecState { float value[3]; } VecState;\nextern VecState output;\nextern VecState *source;\nvoid f(void) {\n    output.value[0] += source->value[0];\n    output.value[1] += source->value[1];\n    output.value[2] += source->value[2];\n}\n";
    let fixed = "typedef struct VecState { float value[3]; } VecState;\nextern VecState output;\nextern VecState *source;\nvoid f(void) {\n    {output.value[0]=output.value[0]+source->value[0];output.value[1]=output.value[1]+source->value[1];output.value[2]=output.value[2]+source->value[2];}\n}\n";
    assert_eq!(run(src), [fixed.to_string()]);
    let directions = |s: &str| s.replace("extern VecState output;", "extern VecState *output;")
        .replace("extern VecState *source;", "extern VecState source;")
        .replace("output.value", "output->value").replace("source->value", "source.value");
    assert_eq!(run(&directions(src)), [directions(fixed)]);
    assert_eq!(run(&src.replace("source->value", "output.value")), [fixed.replace("source->value", "output.value")]);
    for source in [
        fixed.to_string(),
        src.replace("float value", "volatile float value"),
        src.replace("extern VecState output;", "extern volatile VecState output;"),
        src.replace("extern VecState *source;", "extern VecState * volatile source;"),
        src.replace("extern VecState *source;", "extern volatile VecState *source;"),
        src.replace("float value", "_Atomic(float) value"),
        src.replace("float value", "_Atomic float value"),
        src.replace("float value", "atomic_float value"),
        src.replace("float value", "double value"),
        src.replace("float value", "int value"),
        src.replace("value[3];", "value[4];"),
        src.replace("source->value", "fetch()->value"),
        src.replace("source->value", "source++->value"),
        src.replace("source->value[1]", "source->value[index++]"),
        src.replace("source->value[1]", "other->value[1]"),
        src.replace("source->value[1]", "source->value[2]"),
        src.replace("+=", "-="),
        src.replace("    output.value[1]", "    update();\n    output.value[1]"),
        src.replace("    output.value[0]", "    if (ready)\n    output.value[0]"),
        src.replace("    output.value[0]", "    if (ready) act();\n    else\n    output.value[0]"),
        src.replace("source->value", "source->node->value"),
        format!("void f(void) {{\n/*\n{src}*/\n}}\n"),
        "void f(void) { puts(\"output.value[0] += source->value[0];\\noutput.value[1] += source->value[1];\\noutput.value[2] += source->value[2];\"); }\n".to_string(),
    ] {
        assert!(run(&source).is_empty(), "unsafe or unrelated vector run: {source}");
    }
}
