"""Generators for return_type_widen (tests/module_diff.py): narrow-returning table lookups, the target's assembly with and without narrowing rows."""

RET = ["u16", "s16", "u8", "s8", "unsigned short", "unsigned  char", "short", "char", "s32", "u32", "static u16", "unsigned", "extern s16", "signed char"]
EXPR = ["-(s32) *(u16 *)(tab + a)", "*(u16 *)(tab + a)", "a + b", "(s32) a", "a ? b : c", "-a, b", "x[1]", "(s16) a + 1", "(u16) a", "f(a)->g", "*p++", "- (s32) a", "a & 0xFF", "a << 2", "(a)", "((u8) a)", "(unsigned char) a", "!a", "a == b"]
CASTS = ["(u16)", "(s16)", "(u8)", "(s8)", "(u16) ", "( u16 )", "(unsigned short)", "(unsigned  char)", "(short)", "(char)", "(s32)"]
ASM = ["glabel f", " lhu $v0, 0($a0)", " negu $v0, $v0", " jr $ra", " nop", " andi $v0, $v0, 0xFFFF", " andi $v0, $v0, 0xff", " sll $v0, $v0, 16", " sra $v0, $v0, 16", " sll $v0, $v0, 2", " andi $v0, $a0, 255", " andi $v0, $v0, 3",
       " /* 1 2 */ addu $v0, $a0, $a1", " andi $v0, $v0, 65535", " sll $v0, $v1, 24", " andi $v1, $v0, 0xffff", " andi $v0,$v0,0xff", " andi $v0, $v0, 0xfff"]


def args(rng):
    ret = rng.choice(RET)
    n = rng.randint(1, 3)
    rets = []
    for _ in range(n):
        c = rng.choice(CASTS) if rng.random() < .8 else ""
        rets.append(f"    return {c}{rng.choice(['', ' '])}{rng.choice(EXPR)};")
    proto = rng.choice(["", "", f"{ret} f(s32 a);\n", f"extern {ret} f(s32 a);\n"])
    src = f"{proto}{ret} f(s32 a)\n{{\n    s32 x;\n" + "\n".join(rets) + "\n}\n"
    if rng.random() < .1:
        src += f"{ret} f(s32 a);\n"
    asm = "\n".join(rng.sample(ASM, rng.randint(0, 6))) if rng.random() < .9 else ""
    if rng.random() < .5:
        asm = "glabel f\n lhu $v0, 0($a0)\n negu $v0, $v0\n jr $ra\n nop"
    header = rng.choice(["", "", f"extern {ret} f(s32 a);\n", f"{ret} f(s32 a);\n", "s32 f(s32 a);\n"])
    return [src, rng.choice(["f"] * 15 + ["g"]), asm, header]


FUNCTIONS = {"return_type_widen.variants": args, "return_type_widen.narrowed": lambda rng: ["\n".join(rng.sample(ASM, rng.randint(0, 6)))]}
