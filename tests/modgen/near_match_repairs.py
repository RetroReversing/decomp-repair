"""Generators for near_match_repairs: sums in assignments, forwarded call arguments with a recorded `jal`, sqrt, `&=`, M2C_FIELD updates."""

FIELD = "M2C_FIELD(arg0, f32 *, 0x10)"


def asm(rng, callee):
    regs = rng.sample(["$a0", "$a1", "$a2", "$a3"], rng.randint(0, 4))
    lines = [f"/* 0 */ addiu {r}, $zero, 1" for r in regs]
    if rng.random() < .2:
        lines.insert(0, rng.choice(["beqz $v0, .L1", "jal other", "b .L2"]))
    lines.append(f"jal {callee}")
    lines.append(rng.choice(["nop", "move $a1, $s0", "addiu $a0, $sp, 4"]))
    return "\n".join(lines)


def args(rng):
    ind = "    "
    kind = rng.random()
    callee = rng.choice(["bar", "func_80002000", "baz_80002000"])
    params = rng.choice(["s32 a, s32 b", "s32 a", "void", "", "s32 a, s32 b, s32 c", "int a, f32 f"])
    proto_args = rng.choice(["s32", "s32, s32", "void", "", "s32, ..."])
    call_args = rng.choice(["", "x", "x, y", "x, y, z", "1"])
    lines = [rng.choice(["x = a + b;", "x = (a + b);", "f = f + 1.5f;", "x = g(a) + b;", "x = a++ + b;", "x = 1e+5 + a;", "y = a - b;", "x = (a * 2) + (b);"])
             for _ in range(rng.randint(0, 3))]
    lines.append(f"{callee}({call_args});")
    if rng.random() < .15:
        lines.append(f"{callee}({call_args});")
    protos = rng.choice([f"void {callee}({proto_args});\n", f"extern s32 {callee}({proto_args});\n", "", f"void {callee}({proto_args});\nvoid {callee}({proto_args});\n"])
    src = protos + f"void func_80001({params}) {{\n" + "".join(f"{ind}{l}\n" for l in lines) + "}\n"
    if rng.random() < .05:
        src = src.replace("x =", "vu8 x =", 1)
    return src, asm(rng, callee)


def variants_args(rng):
    src, a = args(rng)
    return [src, rng.choice(["func_80001"] * 9 + ["other"]), a]


def sqrt_args(rng):
    ind = "    "
    proto = rng.choice(["float sqrt(float);", "extern f32 sqrt(f32 x);", "double sqrt(double);", "", "float sqrt(float);\nfloat sqrt(float);"])
    use = rng.choice(["y = sqrt(x);", "y = sqrt (x);", "y = sqrt;", "y = sqrt(x) + sqrt(z);", "y = x;"])
    pre = rng.choice(["", "#define sqrt foo\n", "#define sqrtf bar\n"])
    src = f"{proto}\nvoid func_80001(f32 x) {{\n{ind}{use}\n}}\n"
    header = rng.choice(["", "", "#define sqrt x\n", "f32 sqrtf(f32);\n", pre])
    if rng.random() < .1:
        src = pre + src
    return [src, rng.choice(["func_80001"] * 9 + ["other"]), header]


def bitwise_args(rng):
    ind = "    "
    decls = rng.choice(["u32 a;\nu32 b;\n", "unsigned int a = 1;\nu32 b = 2;\n", "s32 a;\nu32 b;\n", "u32 a, c;\nu32 b;\n"])
    stmts = [rng.choice(["a &= b;", "b &= a;", "a &= a;", "a &= c;", "x = 1;", "b &= MASK;"]) for _ in range(rng.randint(1, 4))]
    src = "void func_80001(void) {\n" + "".join(f"{ind}{d}\n" for d in decls.split("\n") if d) + "".join(f"{ind}{s}\n" for s in stmts) + "}\n"
    header = rng.choice(["", "", "#define b 4\n", "volatile int q;\n"])
    return [src, rng.choice(["func_80001"] * 9 + ["other"]), header]


def float_args(rng):
    ind = "    "
    inc = rng.choice(["(a * b)", "(a)", "a * b", "(a * b) + c", "((a))"])
    fld = rng.choice([FIELD, FIELD, "M2C_FIELD(arg0, s32 *, 0x10)", "M2C_FIELD(arg1, float *, 8)"])
    lhs = fld
    stmts = [f"{lhs} = {inc} + {fld};" if rng.random() < .8 else f"{lhs} = {inc} + other;"]
    stmts.insert(0, rng.choice(["x = 1;", "bar();"]))
    src = "void func_80001(void *arg0) {\n" + "".join(f"{ind}{s}\n" for s in stmts) + "}\n"
    header = rng.choice(["", "", "int repair_float_increment;\n"])
    if rng.random() < .1:
        src = src.replace("x = 1;", "x = repair_float_increment;")
    return [src, rng.choice(["func_80001"] * 9 + ["other"]), header]


FUNCTIONS = {
    "near_match_repairs.variants": variants_args,
    "near_match_repairs.square_rootf": sqrt_args,
    "near_match_repairs.bitwise_operand_order": bitwise_args,
    "near_match_repairs.float_update_order": float_args,
}
