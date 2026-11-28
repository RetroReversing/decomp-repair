"""Generators for m2cfix (tests/module_diff.py): m2c drafts, their assembly, macros. The siblings m2cfix imports that are
not ported (byte_field_macros.expand, hardware_operation_repairs.variants, m2c_integer_derefs.typed_dereferences) are patched
in the Python wrappers to the identity / no variants, as the Rust dispatch's stand-ins are."""
import contextlib
import random

from . import common

NAMES = ["func_80001234", "func_80001240", "func_80002000", "foo", "bar"]
TYPES = ["s8", "u8", "s16", "u16", "s32", "u32", "f32", "f64", "M2C_UNK", "M2C_UNK8", "M2C_UNK16", "M2C_UNK32"]
DS = ["D_80001000", "D_80002000", "D_8000ABCD", "D_800F0010"]
NUMS = ["0", "4", "0x4", "0x10", "8", "0xC", "0x24", "12", "6", "2", "0x90", "0xFF", "150", "255", "007", "3"]
ASM_OPS = ["lbu $v0, 0x4($a0)", "lbu $v1, 0x10($a1)", "lbu $t0, 8($a0)", "lw $v0, 0x4($a0)", "addiu $a1, $zero, 1", "lui $a2, 0x8000", "move $a0, $s0",
           "sw $a1, 0($a0)", "addu $a3, $a0, $a1", "or $a0, $zero, $zero", "sll $t1, $a2, 2", "lbu $a0, 0($a1)", "nop", "beqz $v0, .L80001250", "lbu $t0, 0xC($a0)"]


def asm(rng):
    lines = ["glabel " + rng.choice(NAMES)]
    for _ in range(rng.randint(0, 8)):
        op = rng.choice(ASM_OPS + ["jal " + rng.choice(NAMES), "jal func_80001240_ovl_01", "jal func_80003000_overlay_2", "jalr $t9", "jr $ra", "j .L1"])
        if rng.random() < .5:
            op = f"/* 000000 80001234 27BDFFE8 */  " + op
        if rng.random() < .1:
            op = ". " + op
        lines.append(rng.choice(["", "  ", "    "]) + op)
    return rng.choice(["\n", "\r\n"]).join(lines)


def num(rng):
    return rng.choice(NUMS)


def stmt(rng, name):
    r = rng.random()
    d = rng.choice(DS)
    c = [f"temp_v0 = M2C_FIELD(arg0, s32 *, {num(rng)});", f"temp_v1 = (u8) M2C_FIELD(arg0, s32 *, {num(rng)});", f"temp_v1 = (u8) M2C_FIELD(arg1, u32 *, {num(rng)});",
         f"M2C_FIELD(&{d}, {rng.choice(TYPES[:8])} *, {num(rng)}) = {num(rng)};", f"M2C_FIELD(&{d}, s8 *, {num(rng)}) = {rng.choice(['0x90', '0x7F', '150', '255', '1', '0xFF', '12'])};",
         f"M2C_FIELD(&{d}, s32 *, {num(rng)}) = (s32) (M2C_FIELD(&{d}, s32 *, {num(rng)}) | 0x10);",
         f"var_a1 += {rng.choice(['0x24', '2', '4', '6', '3', '8', '12', '007'])};", f"var_a1 -= {rng.choice(['4', '8', '3'])};", f"*var_a1 = 1;", f"temp_v0 = *var_a1;",
         f"{rng.choice(NAMES)}({rng.choice(['0', 'arg0', 'arg0, 1', 'a0, 0', 'D_80002000', ''])});", f"{name}({rng.choice(['0', '', 'arg0', '1, 2', '(1, 2), 3', f'{name}(0)'])});",
         f"temp_v0 = &{d} + {num(rng)};", f"temp_v0 = *(&{d} + 4);", f"return &{d};", f"x = &{d};", f"y = a + &{d};",
         "arg0 = 1;", "arg1++;", "temp_v0 = arg0 & 0xFF;", f"{rng.choice(NAMES)}(arg0);", "if (temp_v0) {\n        return 1;\n    }",
         f"temp_f0 = M2C_UNK32;", "x = M2C_ERROR(bad thing);", "// comment { }", "while (var_a1 != 0) {\n        var_a1 -= 4;\n    }", "temp_v0 = &arg0;"]
    return rng.choice(c)


def prototypes(rng):
    out = []
    for _ in range(rng.randint(0, 3)):
        out.append(rng.choice(["s32 func_80001240(s32, s32);", "void func_80003000(f32);", "s32 func_80002000(s32 a, f32 b);", "void func_80004000(f32 *);",
                               "u8 *func_80004000(s32 a);", "s32 osVirtualToPhysical(u32, u32, s32); /* extern */", "void osFoo(void); /* extern */",
                               "extern s32 D_80001000;", "extern u8 D_80002000;", "extern M2C_UNK D_80002000;", "extern char D_8000ABCD[];", "extern s32 D_800F0010[4];",
                               "void func_80002000(double x); extra", "void func_80003000(const f32 value);", "void *func_800F(s32);"]))
    return out


def draft(rng):
    name = rng.choice(NAMES)
    params = rng.choice(["void", "", "s32 arg0", "s32 arg0, s32 arg1", "s32 arg2", "u8 *arg0", "s32 arg3", "s32 a", "s32 arg0, u16 *arg1"])
    head = "\n".join(prototypes(rng))
    local = rng.choice(["", "    s32 temp_v0;\n", "    u16 *var_a1;\n", "    s16 *var_a1;\n", "    s32 *var_a1;\n", "    f32 *var_a1;\n    u8 *var_a2;\n", "    u64 *var_a1;\n"])
    body = "\n".join("    " + stmt(rng, name) for _ in range(rng.randint(0, 7)))
    ret = rng.choice(["s32", "void", "static s32"])
    return rng.choice(["", head + "\n" if head else ""]) + f"{ret} {name}({params}) {{\n{local}{body}\n}}\n", name


def with_macros(rng):
    return rng.choice(["", "#ifndef M2C_DEFINES\n#define M2C_UNK s32\n#endif\n", "#define M2C_FIELD(p, t, o) (*(t)((u8 *)p + o))\n"])


def refine(rng):
    d, name = draft(rng)
    if rng.random() < .1:
        name = rng.choice(NAMES)
    return [d, name, asm(rng)]


def stack_array(rng):
    name = rng.choice(NAMES)
    typ = rng.choice(["u8", "s8", "char", "unsigned char", "unsigned  char"])
    n = rng.choice(["8", "0x10", "1", "4096", "4097", "16", "08"])
    inc = rng.choice(["i += 1;", "i++;", "i += 2;"])
    init = rng.choice(["i = 0;", "i = 0;", "i = 1;", ""])
    fill = rng.choice(["do { i += 1; *p = 3; p = &(&buf)[i]; }", "do {\n i++;\n *p = x + 1;\n p = &(&buf)[i];\n}", "do { i++; *p = i; p = &(&buf)[i]; }", "do { i++; *p = 1; p = &buf[i]; }"])
    decl = rng.choice([f"{typ} buf;", f"{typ} buf;", f"volatile {typ} buf;", f"{typ}  buf ;"])
    use = rng.choice(["foo(&buf);", "foo(buf);", "y = &buf;", "foo(&buf, &(&buf)[0]);"])
    stmts = [decl, "    u8 *p;\n    s32 i;", f"    {init}", f"    p = &buf;", f"    {fill} while (i < {n});" if "do" in fill else "", "    " + use, "    " + inc, "    #define Q 1" if rng.random() < .05 else ""]
    rng.shuffle(stmts) if rng.random() < .15 else None
    src = f"s32 {name}(void) {{\n" + "\n".join(stmts) + "\n}\n"
    if rng.random() < .1:
        src = f'INCLUDE_ASM("a", {name});\n'
    return [src, name, rng.choice([False, True])]


def static_helpers(rng):
    parts = []
    for _ in range(rng.randint(0, 5)):
        parts.append(rng.choice(["inline s32 helper(s32 a) { return a; }\n", "static inline void h(void) {}\n", "  inline int x(void);\n", "// inline void c(void)\n", '"inline"\n',
                                 "void f(void) {\n    inline_fn();\n}\n", "inline\nvoid y(void) {}\n", "\tinline static s32 z(void) { }\n", "/* inline u8 q */\n", "s32 inlined;\n"]))
    return ["".join(parts)]


def expand_macros(rng):
    pieces = [with_macros(rng)]
    fdef = rng.choice(["", "#define F(P, T, O) (*(T*)((u8*)(P)+(O)))\n", "#define F(P,T,O) (*(T*)((char*)(P)+(O)))\n", "#define F(a, b, c) (*(b*)((unsigned char*)(a) + (c)))\n",
                       "#define F(P, T, O) (*(T*)((s8*)(P)+(O)))\n", "#define F(P, P, O) (*(T*)((u8*)(P)+(O)))\n", "#undef F\n"])
    header = rng.choice(["", fdef, "#undef F\n"]) if rng.random() < .3 else ""
    if rng.random() < .7:
        pieces.append(fdef)
    for _ in range(rng.randint(0, 5)):
        pieces.append(rng.choice([f"x = M2C_FIELD(arg0, s32 *, {num(rng)});\n", f"x = M2C_FIELD(M2C_FIELD(arg0, s32 *, 4), u8 *, {num(rng)});\n", "x = M2C_FIELD(arg0, s32 *);\n",
                                  "x = M2C_FIELD(arg0, s32 *, 4;\n", f"y = F(arg0, s32, {num(rng)});\n", f"y = F(F(arg0, s32 *, 4), u8, {num(rng)});\n", "y = F(a, b);\n",
                                  "y = F(a, unsigned int, 4);\n", "y = F(a, const s32 *, 4);\n", "y = F(a, 3 + 4, 4);\n", "// F(a, s32, 4)\n", 's = "F(a, s32, 4)";\n',
                                  "M2C_UNK8 a; M2C_UNK16 b; M2C_UNK32 c; M2C_UNK d; M2C_UNKX e;\n", "z = M2C_ERROR(oops (x));\n", "#ifndef M2C_DEFINES\nx\n#endif\n",
                                  "y = F(a, s32, (1 + (2)));\n"]))
    return ["".join(pieces), header]


def closing(rng):
    t = common.c_text(rng, 10) + rng.choice(["", ")", "(x)", "))"])
    return [t, rng.randint(0, len(t) + 1)]


def split_top(rng):
    return [rng.choice(["a, b, c", "f(a, b), c", "", "a,", ",", "x[1, 2], {3, 4}, (5)", "a, (b, c", "((a, b)), c)", "s32 *, 4"]) + rng.choice(["", ", z"])]


def own_calls(rng):
    d, name = draft(rng)
    return [d, name, rng.randint(0, 4)]


def declare(rng):
    d, name = draft(rng)
    w = rng.choice([None, [], [0], [1], [2, 3], [0, 1, 2], [3]])
    return [d, name, w]


def pass_through(rng):
    d, name = draft(rng)
    return [d, name, rng.choice([[0], [1], [2], [1, 2], [3], [2, 3], [0, 1]])]


def asm_only(rng):
    return [asm(rng)]


def overlay(rng):
    src = "\n".join(rng.choice(["func_80001240_ovl_01();", "func_80001240_ovl_02();", "x = func_80003000_overlay_2;", "func_80001240();", "// func_80001240_ovl_01()",
                                "func_80003000_overlay_3(1);", "func_80004000_ovl_9();", "func_8000ABCD_ovl_01();"]) for _ in range(rng.randint(0, 5)))
    a = "\n".join(rng.choice(["jal func_80001240_ovl_01", "jal func_80001240_ovl_07", "jal func_80003000_overlay_2", "jal func_80004000_ovl_9", "jal func_8000ABCD_ovl_01",
                              "jal func_8000abcd_ovl_02", "nop", "jal foo"]) for _ in range(rng.randint(0, 4)))
    return [src, a]


def float_param(rng):
    return [", ".join(rng.choice(["f32 x", "f32", "float", "double d", "const f32 v", "f32 *p", "s32 a", "", "void", "u8", "f64 q", "const  float  z"]) for _ in range(rng.randint(0, 3)))]


def field(rng):
    return expand_macros(rng)


def byte_loads(rng):
    if rng.random() < .7:  # the shape the repair acts on: a (u8) read of a word field the assembly reloads as a byte
        name = rng.choice(NAMES)
        off = rng.choice(["0x4", "4", "0x10", "8"])
        reads = [f"temp_v1 = (u8) M2C_FIELD(arg0, s32 *, {off});" for _ in range(rng.choice([1, 1, 2]))]
        mid = [rng.choice(["x = arg0;", "arg0 = 1;", "arg0++;", "y = &arg0;", "foo(1);", "if (x) {", f"{name}(1);", "M2C_FIELD(arg0, s32 *, 0) = 1;", ""]) for _ in range(rng.randint(0, 2))]
        pre = mid[:1] if rng.random() < .5 else []
        body = "\n".join("    " + x for x in pre + reads + mid[1:])
        d = f"s32 {name}({rng.choice(['s32 *arg0', 'u8 *arg0', 's32 arg0', 's32 *arg0, s32 arg1'])}) {{\n{body}\n}}\n"
        a = "glabel x\n" + rng.choice([f"lbu $v0, {off}($a0)", f"lbu $v0, {off}($a1)", "lbu $v0, 0x4($a0)", f"addiu $a0, $a0, 1\nlbu $v0, {off}($a0)", f"lbu $v1, {off}($a0)\nnop"]) + "\n" + rng.choice(["", "jal foo", "nop"])
        return [d, name, a]
    d, name = draft(rng)
    if rng.random() < .1:
        d = "#define M2C_FIELD(a,b,c) 0\n" + d
    return [d, name, asm(rng) if rng.random() < .3 else "glabel x\n" + rng.choice(["lbu $v0, 0x4($a0)", "lbu $v1, 0x10($a1)", "lbu $t0, 8($a0)", "lbu $v0, 4($a0)", "lbu $t0, 0($a0)"]) + "\n" + rng.choice(["", "nop\nlbu $v0, 3($a0)", "jal foo", "addiu $a1, $zero, 1"])]


def _patched(func):
    """The real Python function with the three unported siblings patched (see this file's docstring)."""
    def run(*args):
        from decomprepair import byte_field_macros, hardware_operation_repairs, m2c_integer_derefs
        saved = (byte_field_macros.expand, hardware_operation_repairs.variants, m2c_integer_derefs.typed_dereferences)
        byte_field_macros.expand = lambda source, header='': source
        hardware_operation_repairs.variants = lambda *a, **k: []
        m2c_integer_derefs.typed_dereferences = lambda body, name: body
        try:
            return func(*args)
        finally:
            byte_field_macros.expand, hardware_operation_repairs.variants, m2c_integer_derefs.typed_dereferences = saved
    return run


def _real(name):
    def run(*args):
        from decomprepair import m2cfix
        return getattr(m2cfix, name)(*args)
    return run


FUNCTIONS = {"m2cfix.refine_draft": refine, "m2cfix.expand_macros": expand_macros, "m2cfix._field_macros": field, "m2cfix.stack_array": stack_array,
             "m2cfix.static_helpers": static_helpers, "m2cfix._closing": closing, "m2cfix._split_top_level": split_top,
             "m2cfix._complete_own_calls": own_calls, "m2cfix._declare_arguments": declare, "m2cfix._pass_arguments_through": pass_through,
             "m2cfix.argument_registers_written": asm_only, "m2cfix.overlay_call_aliases": overlay, "m2cfix._float_scalar_parameter": float_param,
             "m2cfix._byte_field_loads": byte_loads}
WRAPPERS = {"m2cfix.refine_draft": _patched(_real("refine_draft")), "m2cfix.expand_macros": _patched(_real("expand_macros"))}
