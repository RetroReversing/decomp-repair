"""Generators for target_guarded_switch_cases: the nested `if (v < 0x1C) { if (v < 20) switch (v) {...} } else if (v != 0x5B) {...}`
selector shape, the sltiu witness lines for 20, 28 and 92, and the usual spoilers."""
from . import common


def witness(rng, full=True):
    nums = [20, 28, 92]
    if not full:
        nums = [n for n in nums if rng.random() < .7]
    out = []
    for n in nums:
        form = rng.choice([hex(n), str(n), hex(n).upper().replace("X", "x")])
        out.append(rng.choice(["sltiu", "sltiu", "slti", "SLTIU"]) + f" $v0, $a0, {form}")
    return "\n".join(rng.choice(["", "/* 8 */ "]) + x for x in out) + "\n"


def source(rng):
    lab = rng.choice(["case 7:", "case 0x7:", "case 07:", "case 10:", "case 0xa:", "case 16:", "case 0x10:", "case 11:"])
    labels = [rng.choice(["case 7:", "case 0x7:"]), rng.choice(["case 10:", "case 0xA:"]), rng.choice(["case 16:", "case 0x10:"])]
    if rng.random() < .15:
        labels[rng.randrange(3)] = lab
    if rng.random() < .05:
        labels.append("default:")
    if rng.random() < .05:
        labels.pop()
    lo = rng.choice(["0x14", "20", "0x14", "21"])
    hi = rng.choice(["0x1c", "0x1C", "28", "0x1c", "29"])
    ne = rng.choice(["0x5B", "91", "0x5b", "0x5B", "92"])
    eq = rng.choice(["0x40", "64", "0x40", "65"])
    v = rng.choice(["v", "v", "v", "w"])
    stmts = "\n".join(f"            {l} x = {i}; break;" for i, l in enumerate(labels))
    last = rng.choice(["z = 3;", "z = 3;", "z = 3;", "foo();", "z = 3; break;"])
    br = rng.choice(["y = 2;", "y = 2;", "bar(v);", "y = 2; continue;"])
    decl = rng.choice(["s32 v;", "int v;", "u8 v;", "u32 v;", "s32 v;", "s32 v;", "float v;", ""]).replace("v;", v + ";")
    close_ne = rng.choice(["} else if", "}\n    else if"])
    return (f"void func_80001(void) {{\n    {decl}\n    {rng.choice(['', 'u8 w;'])}\n{rng.choice(['    ', '\t', ''])}if ({v} < {hi}) {{\n"
            f"        if ({v} < {lo})\n        switch ({v}) {{\n{stmts}\n        }}\n    {close_ne} ({v} != {ne}) {{\n"
            f"        if ({v} == {eq}) {{\n            {br}\n        }}\n    }}{rng.choice([' else {', chr(10) + '    else' + chr(10) + '    {'])}\n            {last}\n    }}\n}}\n"
            if rng.random() < .97 else common.c_text(rng, 10))


def args(rng):
    src = source(rng)
    if rng.random() < .1:
        src = src.replace("{\n    s32", "{\n    goto q; s32", 1)
    name = rng.choice(["func_80001", "func_80001", "other"])
    return [src, name, witness(rng, rng.random() < .85), rng.choice(["", "", "#define s32 int\n", "typedef volatile int s32;"])]


FUNCTIONS = {"target_guarded_switch_cases.variants": args, "target_guarded_switch_cases._witness": lambda rng: [witness(rng, rng.random() < .8)]}
