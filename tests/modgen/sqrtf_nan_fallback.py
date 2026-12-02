"""Generators for sqrtf_nan_fallback (tests/module_diff.py): the single and double square-root sources of its tests with the target assembly, mutated."""
from modgen.common import mutate

SOURCE = '''f32 sqrtf(f32);
void func_80094350(f32);

void f(void *arg0) {
    f32 temp_fa0;
    f32 temp_fv0;

    temp_fa0 = M2C_FIELD(arg0, f32 *, 0) * M2C_FIELD(arg0, f32 *, 0);
    temp_fv0 = sqrtf(temp_fa0);
    if (temp_fv0 != temp_fv0) {
        func_80094350(temp_fa0);
    }
}
'''
ASM = '''glabel f
/* 0 80001000 C4840000 */  lwc1       $ft0, 0x0($a0)
/* 4 80001004 46042102 */  mul.s      $ft0, $ft0, $ft0
/* 8 80001008 46006004 */  sqrt.s     $fv0, $fa0
/* C 8000100C 46000032 */  c.eq.s     $fv0, $fv0
/* 10 80001010 00000000 */  nop
/* 14 80001014 45010003 */  bc1t       .L80001024
/* 18 80001018 00000000 */  nop
/* 1C 8000101C 0C0250D4 */  jal        func_80094350
/* 20 80001020 00000000 */  nop
.L80001024:
/* 24 80001024 03E00008 */  jr         $ra
/* 28 80001028 00000000 */  nop
endlabel f
'''
TWO = SOURCE.replace('    temp_fv0 = sqrtf(temp_fa0);\n', '''    temp_fv0 = sqrtf(temp_fa0);
    var = temp_fv0;
    if (temp_fv0 != temp_fv0) {
        var = func_80094350(temp_fa0);
    }
    temp_fv0 = sqrtf(var);
''')
DOUBLE_SOURCE = '''f64 func_80059330();

s32 f(f32 *arg0) {
    f64 var_fs0;
    f64 var_fv0;

    var_fv0 = func_80059330((f64) (*arg0 * *arg0));
    if (var_fv0 != var_fv0) {
        var_fv0 = func_80059330();
    }
    return (s32) var_fv0;
}
'''
DOUBLE_ASM = ASM.replace('sqrt.s', 'sqrt.d').replace('c.eq.s', 'c.eq.d').replace('func_80094350', 'func_80059330')
EDITS = [
    ("sqrtf(temp_fa0)", "sqrtf(temp_fa0, 1)"), ("temp_fv0 != temp_fv0", "temp_fv0 != temp_fa0"), ("void f", "f32 f"), ("f32 sqrtf(f32);\n", ""), ("func_80094350(temp_fa0);", "temp_fv0 = func_80094350(temp_fa0);"),
    ("func_80094350(temp_fa0);", "var = func_80094350(temp_fa0);"), ("    f32 temp_fv0;\n", "    f32 temp_fv0;\n    f32 var;\n"), ("    }\n}", "    }\n    return;\n}"),
    ("var_fv0 = func_80059330((f64)", "var_fv0 = helper((f64)"), ("var_fv0 = func_80059330();", "var_fv0 = sqrt();"), ("f64 func_80059330();", "f64 func_80059330();\ndouble sqrt(double);"),
    ("    if (temp_fv0", "    var = temp_fv0;\n    if (temp_fv0"), ("void f(void *arg0) {", "static void f(void *arg0) {"), ("f(void *arg0)", "f(void *arg0, int n)"),
    ("var_fv0 = func_80059330((f64)", "var_fv0 = sqrt((f64)"), ("    var_fv0 = func", "    x = 1;\n    var_fv0 = func"), ("{\n        func_80094350(temp_fa0);", "{\n        func_80094350(temp_fa0); x = 1;"),
]
ASM_EDITS = [("sqrt.s", "add.s "), ("sqrt.d", "add.d "), ("jal        func_80094350", "jal        func_1"), ("jr         $ra", "add.s      $fv0, $fv1, $fv1\n/* 24 */  jr         $ra"),
             ("$fv0, $fa0", "$f0, $fa0"), ("$fv0, $fa0", "$fa0, $fa0"), ("bc1t", "bc1f"), ("nop", "mov.s $f0, $f2"), ("glabel f\n", ""), ("sqrt.s     $fv0", "sqrt.s     $f12")]


def args(rng):
    src, asm = rng.choice([(SOURCE, ASM), (TWO, ASM), (DOUBLE_SOURCE, DOUBLE_ASM), (SOURCE, ASM), (TWO, ASM)])
    src = mutate(rng, src, EDITS, rounds=(0, 0, 1, 1, 2))
    asm = mutate(rng, asm, ASM_EDITS, rounds=(0, 0, 0, 1, 1))
    if rng.random() < .03:
        asm = None
    header = rng.choice(["", "", "", "f32 sqrtf(f32);\n", "double sqrt(double);\n", "extern float sqrtf(float);"])
    return [src, "f" if rng.random() < .96 else "g", asm, header]


def evidence_args(rng):
    return [rng.choice([ASM, DOUBLE_ASM, mutate(rng, ASM, ASM_EDITS, rounds=(1, 2)), "", None, "jal foo\nsqrt.s $f0, $f2\njal  bar baz"])]


FUNCTIONS = {"sqrtf_nan_fallback.variants": args, "sqrtf_nan_fallback.evidence": evidence_args}
