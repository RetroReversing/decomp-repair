"""Generators for void_parameter_return (tests/module_diff.py): a `void` vector helper and the target's epilogue that copies an argument
register into `$v0` (the module's test shape, varied: the copy, what sits between, the parameter types, the body's returns)."""

COPIES = ["addu       $v0, $a0, $zero"] * 6 + ["move       $v0, $a0", "or         $v0, $a1, $zero", "addu       $v0, $zero, $a2", "lw         $v0, 0x0($a0)",
                                                "addu       $v0, $s0, $zero", "move       $v0, $v0", "addu       $v0, $a3, $zero"]
EXTRA = ["", "", "", "", "/* 0 80001000 24840004 */  addiu      $a0, $a0, 4\n", "/* 0 80001000 0C000000 */  jal        g\n", "beqz       $a1, .L1\n",
         ".L1:\n", "/* 0 80001000 AC8F0000 */  sw         $t7, 0x0($a0)\n"]
TYPES = ["void *arg0", "s32 arg0", "u8 arg0", "f32 arg0", "u16 *arg0", "const int arg0", "unsigned int arg0", "struct S *arg0", "s32 *arg0"]
BODIES = [
    "    M2C_FIELD(arg0, f32 *, 0) = arg1;\n",
    "    arg0[0] = arg1[0] + arg2[0];\n    arg0[1] = 2;\n",
    "    *arg0 = 1;\n",
    "    arg0 = 5;\n",
    "    arg0++;\n    foo(arg1);\n",
    "    foo(&arg0);\n",
    "    if (arg1) {\n        return;\n    }\n    foo(arg2);\n",
    "    foo(arg1);\n    return;\n",
    "    foo(arg1);\n    return 1;\n",
    "    if (arg1) { foo(); }\n",
    "    (*arg0)++;\n",
]


def args(rng):
    copy = rng.choice(COPIES)
    extra = rng.choice(EXTRA)
    tail = rng.choice(["/* 20 80001020 03E00008 */  jr         $ra\n"] * 8 + [""])
    if rng.random() < .1:
        tail += "/* 20 80001020 03E00008 */  jr         $ra\n"
    asm = (f"glabel f\n/* 0 80001000 C4A00000 */  lwc1       $fv0, 0x0($a1)\n{extra}/* C 8000100C 00801021 */  {copy}\n"
           f"/* 10 80001010 E4400000 */  swc1       $fv0, 0x0($v0)\n{tail}/* 24 80001024 E4400004 */  swc1       $fv0, 0x4($v0)\nendlabel f\n")
    if rng.random() < .1:
        asm = rng.choice(["", "glabel f\nnop\n", asm.replace("$v0", "$v1")])
    ret = rng.choice(["void"] * 25 + ["s32", "void *", "static void", "extern void", "inline static void"])
    ptype = rng.choice(TYPES[:2] * 3 + TYPES)
    if rng.random() < .7:
        ptype = "void *arg0"
        params = rng.choice(["void *arg0, void *arg1, void *arg2, void *arg3"] * 5 + ["s32 arg0, s32 arg1, s32 arg2, s32 arg3"])
    else:
        params = rng.choice([f"{ptype}, void *arg1, void *arg2", f"{ptype}, f32 arg1, void *arg2", f"s64 x, {ptype}", f"{ptype}", "void"])
    body = rng.choice(BODIES[:3] * 4 + BODIES)
    pre = rng.choice(["", "", "void f(void *arg0, void *arg1, void *arg2);\n", "extern void f(void *arg0);\n",
                      "#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))\n\n"])
    src = f"{pre}{ret} f({params}) {{\n{body}}}\n"
    header = rng.choice(["", "", "", "void f(void *arg0, void *arg1, void *arg2);\n", "s32 f(void);\n"])
    return [src, rng.choice(["f"] * 19 + ["g"]), asm, header]


def param(rng):
    return [rng.choice(["", "glabel f\nmove $v0, $a0\njr $ra\nnop\n", "move $v0, $a2\njr $ra\n", "move $v0, $a1\nlabel:\njr $ra\n", "addu $v0, $a0, $zero\njr $ra\n",
                        "/* 0 */  jal g\n/* 4 */  move $v0, $a0\n/* 8 */  jr $ra\n", "move $a0, $a1\nmove $v0, $a0\njr $ra\n", ".L1:\nmove $v0, $a0\njr $ra\n"])]


FUNCTIONS = {"void_parameter_return.variants": args, "void_parameter_return.incoming_parameter": param}
