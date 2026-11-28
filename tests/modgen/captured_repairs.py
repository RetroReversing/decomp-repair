"""Generators for captured_repairs (tests/module_diff.py): over-long calls with a local prototype, byte offsets on struct
pointers, and a flat switch of argument assignments before one call."""


def call_part(rng):
    n = rng.randint(2, 6)
    arg = lambda: rng.choice(["a", "p->x", "0", "0x10", "(u8)3", "&buf", "foo(1)", "b + 1", "(s16)7", "x.y"])
    args = [arg() for _ in range(n)]
    types = rng.choice([", ".join(["int"] * n), "", "void", ", ".join(["s32"] * (n - 1)), ", ".join(["int"] * (n - 1)) + ", ..."])
    proto = f"{rng.choice(['', 'extern '])}{rng.choice(['void', 's32', 'int', 'unsigned int', 'char'])} cb({types});\n"
    call = f"    cb({', '.join(args)});\n"
    if rng.random() < .1:
        call += "    cb(1);\n"
    return proto, call


def struct_part(rng):
    typ = rng.choice(["Obj", "Rec"])
    decl = f"typedef struct {rng.choice(['', 'S '])}{{ int a; int b; }} {typ};\n"
    ptrs = rng.sample(["p", "q", "r"], rng.randint(1, 2))
    lines = []
    for _ in range(rng.randint(0, 5)):
        lines.append(f"    x = {rng.choice(ptrs)} + {rng.choice(['4', '0x8', 'i', '12', '1'])};\n")
    return decl, f"    {typ} *{ptrs[0]};\n" + (f"    {typ} * {ptrs[1]};\n" if len(ptrs) > 1 else ""), "".join(lines)


def switch_part(rng):
    arms = []
    for i in range(rng.randint(1, 5)):
        sets = " ".join(f"{v} = {rng.choice(['&buf', 'k', '0x10', '5', 'zz'])};" for v in rng.sample(["a1", "a2", "a3"], rng.randint(1, 2)))
        brk = rng.choice(["break;"] * 8 + [""])
        arms.append(f"    case {i}: {sets} {brk}")
    if rng.random() < .85:
        arms.append(f"    default: {rng.choice(['a1 = 0;', 'a2 = 1;'])} break;")
    callee = rng.choice(["fn", "fn"])
    pre = rng.choice(["res = ", "", "x = y + "])
    args = rng.choice(["a1, a2", "a1, a2, a3", "a1, 9", "a1"])
    tail = rng.choice(["", "", "    y = a1;\n"])
    return "    switch (n) {\n" + "\n".join(arms) + f"\n    }}\n    {pre}{callee}({args});\n{tail}"


def args(rng):
    proto, call = call_part(rng)
    sdecl, sloc, sbody = struct_part(rng)
    body = rng.choice([call, "", sloc + sbody, switch_part(rng), switch_part(rng), call + sbody])
    src = sdecl + proto + f"void f(int n) {{\n{sloc if rng.random() < .5 else ''}{body}}}\n"
    if rng.random() < .05:
        src = src.replace("void f", "volatile int v;\nvoid f")
    if rng.random() < .05:
        src = src.replace("{\n", "{\n#if 1\n", 1)
    return [src, rng.choice(["f"] * 9 + ["g"])]


FUNCTIONS = {"captured_repairs.variants": args}
