"""Generators for shared_float_store_branch (tests/module_diff.py): the positive/negative float threshold ladder with
byte-zero stores, plus the bc1tl/sb asm evidence and the usual spoilers."""
import random

FIELD = "M2C_FIELD(arg0, f32 *, 0x10)"
MACRO = "#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))"


def args(rng):
    fld = rng.choice([FIELD] * 8 + ["M2C_FIELD(arg0, f32 *, 8)", "M2C_FIELD(arg1, s32 *, 8)"])
    fld2 = fld if rng.random() < .97 else FIELD.replace("0x10", "0x14")
    th = rng.choice(["1.5f"] * 5 + ["0.25F", "3.f", "2"])
    th2 = th if rng.random() < .97 else "9.5f"
    store = rng.choice(["M2C_FIELD(arg0, u8 *, 0x20) = 0U;", "M2C_FIELD(arg0, u8 *, 0x20) = 0;", "M2C_FIELD(arg0, s8 *, 4) = 0;"])
    store2 = store if rng.random() < .97 else "M2C_FIELD(arg0, u8 *, 0x21) = 0;"
    gt = rng.choice(["0.0f"] * 9 + ["1.0f"])
    neg = rng.choice(["-"] * 9 + [""])
    ws = rng.choice([" ", "\n        ", "  "])
    src = (f"void func_80001(void *arg0) {{\n    if ({fld} > {gt}) {{{ws}if (!({fld2} < {th})) {{ }} else {{ {store} }}{ws}}} "
           f"else if ({neg}{fld2} < {th2}) {{ {store2} }}\n}}\n")
    if rng.random() < .08:
        src = src.replace("{ if", "{ /* c */ if", 1)
    if rng.random() < .08:
        src = src.replace("arg0)", "arg0) volatile", 1)
    if rng.random() < .1:
        src = src.replace("func_80001", "decomp_float_store_x", 1) + "int decomp_float_store;\n"
    header = rng.choice([MACRO] * 8 + ["", "#define M2C_FIELD(a,b,c) 0"])
    src = (MACRO + "\n" if rng.random() < .3 else "") + src
    asm = rng.choice(["bc1tl $f0, .L1\n sb $zero, 0x20($a0)\n"] * 6 + ["bc1tl .L1\n nop\n", "  bc1tl .L\nsb    $zero , 4($s0)\n", ""])
    return [src, rng.choice(["func_80001"] * 9 + ["other"]), asm, header]


FUNCTIONS = {"shared_float_store_branch.variants": args}
