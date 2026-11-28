"""Generators for variadic_home_spill (tests/module_diff.py): argument-register home spills at the head of the target,
and fixed or volatile parameter lists with prototypes, like m2c's printf-like wrappers."""
import random

TYPES = ["s32", "u32", "volatile s32", "s64", "f32", "f64", "char *", "const char *", "int", "double", "long long", "unsigned"]


def spills(rng):
    start = rng.choice([0, 0, 0, 1, 1, 2])
    lines = []
    if rng.random() < .3:
        lines.append(rng.choice(["glabel func_80001", ".set noreorder", "/* 0 */ nonmatching", "endlabel func_80001"]))
    for k in range(start, 4):
        off = rng.choice([4 * k] * 12 + [4 * k + 4, 0])
        o = rng.choice([hex(off), str(off), f"0x{off:X}"]) if off else rng.choice(["", "0x0", "0", "00"])
        if rng.random() < .03:
            o = "0" + str(off) if off else "08"
        lines.append(rng.choice(["", "/* 0010 24 */ "]) + f"sw $a{k}, {o}($sp)")
        if rng.random() < .03:
            break
    lines.append(rng.choice(["addiu $sp, $sp, -0x18", "jal foo", "sw $ra, 0x14($sp)"]))
    return "\n".join(lines)


def params(rng):
    n = rng.randint(0, 4)
    out = []
    for i in range(n):
        out.append(f"{rng.choice(TYPES)} {rng.choice(['arg%d' % i, 'a%d' % i, 'fmt'])}")
    if rng.random() < .05:
        out.append("...")
    return ", ".join(out) if out else rng.choice(["", "void"])


def args(rng):
    ps = params(rng)
    proto = rng.choice(["", "", "void func_80001(%s);\n" % ps, "extern int func_80001(%s);\n" % rng.choice(["", "void", ps]),
                        "static void func_80001 (s32 a);\n", "return func_80001(%s);\n" % ps])
    uses = rng.choice(["", "callee();", "callee(arg0);", "callee(a1);", "callee(fmt);", "callee(arg1, arg2);"])
    src = f"{proto}void func_80001({ps}) {{\n    {uses}\n}}\n"
    if rng.random() < .05:
        src = src.replace("void func_80001", "void func_80001_x", 1)
    return [src, rng.choice(["func_80001"] * 9 + ["zzz"]), spills(rng)]


FUNCTIONS = {"variadic_home_spill.variants": args}
