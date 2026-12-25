//! The rule that replaced most of the `abs_idiom` module makes the children the module makes. Apart from tests/rule_files.rs, the
//! rule engine's own: this one needs the module.
use decomprepair_core::modules::abs_idiom;
use decomprepair_core::rule_files as rf;

const TWO: &str = "void f(void *arg0) {\n    s32 var_v0;\n    s32 var_v0_2;\n    s32 temp_ft1;\n\n    var_v0 = (s32) (M2C_FIELD(arg0, f32 *, 4) - M2C_FIELD(arg0, f32 *, 8));\n    if (var_v0 < 0) {\n        var_v0 = -var_v0;\n    }\n    temp_ft1 = (s32) M2C_FIELD(arg0, f32 *, 0xC);\n    var_v0_2 = temp_ft1;\n    if (temp_ft1 < 0) {\n        var_v0_2 = -var_v0_2;\n    }\n}\n";

const BARE: &str = "void f(s32 a) {\n    if (a < 0) {\n        a = -a;\n    }\n    g(a);\n}\n";

const ASM: &str = "glabel f\n/* 0 80001000 04420001 */  bltzl      $v0, .L80001008\n/* 4 80001004 00021023 */  negu       $v0, $v0\n.L80001008:\n/* 8 80001008 03E00008 */  jr         $ra\nendlabel f\n";

#[test]
fn the_abs_idiom_rule_makes_what_the_module_made() {
    let loaded = rf::load_files(&rf::shipped());
    let rule = loaded.get("abs_idiom").expect("a shipped rule");
    let abs_in_source = format!("int abs(int);\n{TWO}");
    let cases: Vec<(String, String, &str)> = vec![
        (TWO.into(), ASM.into(), ""),
        (BARE.into(), ASM.into(), "int abs(int);\n"),
        (BARE.into(), ASM.into(), ""),
        (TWO.into(), ASM.replace("negu", "addu"), ""),
        (TWO.into(), ASM.replace("negu       $v0, $v0", "subu       $v0, $zero, $v0"), ""),
        (TWO.into(), ASM.replace("negu       $v0, $v0", "subu       $v0, $v1, $v0"), ""),
        (TWO.replace("s32 var_v0;", "f32 var_v0;"), ASM.into(), ""),
        (BARE.replace("< 0", "< 1"), ASM.into(), ""),
        (BARE.replace("}\n    g(a)", "} else {\n        g();\n    }\n    g(a)"), ASM.into(), ""),
        (BARE.replace("s32 a", "void *a"), ASM.into(), ""),
        (format!("void f(s32 a) {{\n{}}}\n", (0..10).map(|i| format!("    if (a < 0) {{\n        a = -a;\n    }}\n    g{i}(a);\n")).collect::<String>()), ASM.into(), ""),
        (abs_in_source, ASM.into(), ""),
    ];
    let mut fired = 0;
    for (source, asm, header) in &cases {
        let c = |s: &str| s.chars().collect::<Vec<char>>();
        let want: Vec<(String, String)> =
            abs_idiom::variants(&c(source), &c("f"), &c(asm), &c(header)).into_iter().map(|(f, t)| (f.into_iter().collect(), t.into_iter().collect())).collect();
        assert_eq!(rule.apply(source, "f", asm, header), want, "{source}");
        fired += !want.is_empty() as usize;
    }
    assert!(fired >= 4, "the cases must include ones where the rule fires");
}
