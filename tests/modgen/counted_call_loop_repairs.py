"""Generators for counted_call_loop_repairs: m2c's counted search loop (both forms), with spoilers that break each condition."""
NAME = "func_80001234"


def shape(rng, ind, i, arg, mask, loop, call, limit, left, found, form):
    t = ind
    if form == 0:
        return (f"{t}{i} = 0;\n{t}{arg} = 0 & 0x{mask};\n{loop}:\n{t}{i} += 1;\n{t}if ({call} == 0) {{\n{t}    {arg} = {i} & 0x{mask};\n"
                f"{t}    if ((u32) ({i} & 0x{mask}) >= {limit}U) {{\n{t}        return {left};\n{t}    }}\n{t}    goto {loop};\n{t}}}\n"
                f"{t}return {found};\n")
    return (f"{t}{i} = 0;\n{t}{arg} = 0 & 0x{mask};\n{t}for (;;) {{\n{t}    {i} += 1;\n{t}    if ({call} != 0) {{\n{t}        break;\n{t}    }}\n"
            f"{t}    {arg} = {i} & 0x{mask};\n{t}    if ((u32) ({i} & 0x{mask}) >= {limit}U) {{\n{t}        return {left};\n{t}    }}\n{t}}}\n"
            f"{t}return {found};\n")


def args(rng):
    i, arg, loop = rng.choice([("var_s0", "var_a0", "loop_2"), ("i", "n", "loop_1")])
    mask = rng.choice(["FFFF", "FF"])
    callee = rng.choice(["f", "g", "(*fn)"])
    call_args = rng.choice([f"{arg}, arg0", f"arg0, {arg}", f"{arg}, {arg}", "arg0", f"{arg}"])
    call = f"{callee}({call_args})"
    if rng.random() < .1:
        call = f"{call} + 1"
    loopsrc = shape(rng, "    ", i, arg, mask, loop, call, rng.choice(["4", "0x10", "8"]), rng.choice(["0", "-1"]), rng.choice(["1", "x"]), rng.randrange(2))
    decl_kind = rng.choice(["u8", "u16", "s32", "unsigned char"])
    decls = f"    {rng.choice(['s32', 'u16'])} {i};\n    {decl_kind} {arg};\n"
    pre = rng.choice(["", "", "    foo();\n"])
    post = ""
    if rng.random() < .1:
        post = f"    use({i});\n"
    if rng.random() < .1:
        post += f"    goto {loop};\n"
    proto = rng.choice([f"s32 {callee.strip('()*')}({rng.choice(['u8 a, void *b', 's8 a, void *b', 'u8 a', 'void *b, u8 a', 'u16 a, int b', ''])});\n", ""])
    src = f"{proto}s32 {NAME}(void *arg0) {{\n{decls}\n{pre}{loopsrc}{post}}}\n"
    return [src, rng.choice([NAME] * 15 + ["zz"])]


FUNCTIONS = {"counted_call_loop_repairs.variants": args}
