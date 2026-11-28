"""Generators for zero_conversion_scope (tests/module_diff.py)."""
from . import common

NAMES = ["f", "func_80001000", "g"]
VARS = ["value", "zero", "present", "p", "q"]


def function(rng, name):
    v, z, p, t = rng.sample(["value", "zero", "p", "present", "w", "q"], 4)
    if rng.random() < .05:
        z = v
    zexpr = rng.choice(["0", "0", "(unsigned short) {v} ^ ((unsigned int) {v} & 0xFFFF)", "(u16) {v} ^ ((u32) {v} & 0xffff)",
                        "(u16)\t{v} ^ ({v} & 0xFFFF)", "1"]).format(v=v)
    pre = rng.choice(["do { ", "", "{ ", "x = 1; "])
    load = f"{v} = *{p};" if rng.random() < .9 else f"{v} = {p};"
    inner = f"do {{ {t} = {rng.choice(['', '(short) ', '(s16) '])}({z} < {v}); }} while (0);"
    if rng.random() < .1:
        inner = inner.replace("while (0)", "while (1)")
    decls = []
    for var, ty in ((v, rng.choice(["long", "int", "s32", "u32", "unsigned int", "volatile long", "f32"])), (z, rng.choice(["int", "s32", "u32"])),
                    (p, rng.choice(["volatile int *", "int *", "s32 *", "u32 *", "unsigned int *", "volatile int *volatile ", "float *"])), (t, "int")):
        if rng.random() < .93:
            decls.append(f"{ty} {var};" if not ty.endswith("*") else f"{ty}{var};")
            if rng.random() < .05:
                decls.append(f"int {var};")
    rng.shuffle(decls) if rng.random() < .15 else None
    tail = rng.choice(["return {t};", "return {t} + *(&{v});", "return *(&{p}) != 0;", "return {t};", "if (x) {{ int {v}; }}"]).format(t=t, v=v, p=p)
    body = "\n    ".join(decls) + f"\n    {pre}{load} {z} = {zexpr}; {inner}{' } while (0);' if pre.startswith('do') else (' }' if pre == '{ ' else '')}\n    {tail}"
    return "int %s(void) {\n    %s\n}\n" % (name, body)


def variants(rng):
    name = rng.choice(NAMES)
    parts = [function(rng, n) for n in rng.sample(NAMES, rng.randint(1, 2))]
    if rng.random() < .9 and not any(f' {name}(' in p for p in parts):
        parts.append(function(rng, name))
    if rng.random() < .1:
        parts.append(common.c_text(rng, 6))
    if rng.random() < .1:
        parts.append("#define X 1\n")
    rng.shuffle(parts)
    args = ["\n".join(parts), name]
    r = rng.random()
    if r < .1:
        args.append(rng.choice(["x86", "", "MIPS", "mips"]))
    elif r < .15:
        args.append(None)
    return args


FUNCTIONS = {"zero_conversion_scope.variants": variants}
