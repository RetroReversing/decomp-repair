"""Generators for paired_call_argument_inline_repairs (tests/module_diff.py): `local = expr;` then a call that reads the local once."""


def pair(rng, local):
    ind = rng.choice(["        ", "    ", "\t"])
    expr = rng.choice([
        "M2C_FIELD(rec, u8 *, 0x1E) + 0x6F", "M2C_FIELD(rec, u8 *, 0x1E) + 0x6D", "flag + 1", "a", "b * 2 - c", "(a + b) & 0xFF",
        "f(x)", "x++", "a == b", "*p", "&q", "a & b", "a & 3", "a, b", "M2C_FIELD(r, s32 *, (4))", "flag + 1", "a", "b * 2 - c", "(a + b) & 0xFF",
    ])
    callee = rng.choice(["send", "g", "M2C_X"])
    call = rng.choice([
        f"{callee}(ctx, {local} & 0xFF);", f"{callee}(ctx, {local} & 0xFF);", f"{callee}(ctx, {local} & 0xFF);", f"{callee}({local});", f"{callee}(ctx, {local}, {local});", f"{callee}(h(1), {local});",
        f"{callee}(ctx, {local} + 1)", f"{callee}(ctx, other);", f"{callee}(a[{local}], 2);", f"{callee}(ctx, {local} = 3);",
        f"{callee}(ctx, {local}->x);", f"{callee}(ctx, (u8) {local}) ;",
    ])
    mid = rng.choice(["", "", "", "", "", f"{ind}z = 1;\n"])
    return f"{ind}{local} = {expr};\n{ind}{call}\n{mid}{ind}break;\n"


def args(rng):
    name = rng.choice(["f"] * 9 + ["a::b"])
    locals_ = rng.sample(["var_a1", "x", "temp"], rng.randint(1, 2))
    decls = "".join(f"    s32 {l};\n" for l in locals_ if rng.random() < .9)
    if rng.random() < .1:
        decls += "    asm(\"nop\");\n"
    cases = ""
    for i in range(rng.randint(1, 4)):
        cases += f"    case {i}:\n" + pair(rng, rng.choice(locals_))
    extra = rng.choice(["", "", "", "", "", "    use(var_a1);\n", "    use(x);\n"])
    src = f"void {name}(s32 flag) {{\n{decls}    switch (flag) {{\n{cases}    }}\n{extra}}}\n"
    return [src, name if rng.random() < .95 else "zz"]


FUNCTIONS = {"paired_call_argument_inline_repairs.variants": args}
