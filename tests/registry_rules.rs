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
