"""Generators for for_init_to_declaration (tests/module_diff.py): a counter initialised by `for (i = 0; ...)` in each arm of an if/else."""

TYPES = ["u32", "s32", "int", "unsigned int", "s16", "u8", "char", "f32"]


def loop(rng, var, ind, val):
    return f"{ind}for ({var} = {val}; {var} < n; {var}++) {{\n{ind}    a[{var}] = 0;\n{ind}}}\n"


def args(rng):
    ind = "    "
    var = rng.choice(["i", "j", "k"])
    ty = rng.choice(TYPES[:7])
    val = rng.choice(["0", "0", "0", "-1", "1", "0x10", "10u"])
    decls = [f"{ind}{ty} {var};"]
    for x in range(rng.randint(0, 3)):
        decls.append(rng.choice([f"{ind}s32 x{x} = {x};", f"{ind}f32 y{x} = 1.0f;", f"{ind}s32 z{x};", f"{ind}u8 *w{x};"]))
    if rng.random() < .2:
        decls.insert(0, decls.pop())
    kind = rng.random()
    val2 = val if rng.random() < .85 else "2"
    if kind < .5:
        body = f"{ind}if (c) {{\n{loop(rng, var, ind + '    ', val)}{ind}}} else {{\n{loop(rng, var, ind + '    ', val2)}{ind}}}\n"
    elif kind < .6:
        body = f"{ind}if (c) {{\n{loop(rng, var, ind + '    ', val)}{ind}}} else if (d) {{\n{loop(rng, var, ind + '    ', val2)}{ind}}} else {{\n{ind}    g();\n{ind}}}\n"
    elif kind < .7:
        body = loop(rng, var, ind, val) + loop(rng, var, ind, val2)
    elif kind < .8:
        body = f"{ind}if (c) {{\n{loop(rng, var, ind + '    ', val)}{ind}}} else {{\n{ind}    g();\n{ind}}}\n"
    else:
        body = f"{ind}if (c) {{\n{loop(rng, var, ind + '    ', val)}{ind}}} else {{\n{loop(rng, var, ind + '    ', val2)}{ind}}}\n"
    extra = rng.choice(["", "", f"{ind}{var} = 5;\n", f"{ind}p = &{var};\n", f"{ind}h({var});\n", f"{ind}goto end;\n"])
    if rng.random() < .5:
        body = body + extra
    else:
        body = extra + body
    src = "void f(s32 n, s32 c, s32 d) {\n" + "\n".join(decls) + "\n" + body + "}\n"
    return [src, rng.choice(["f"] * 14 + ["zz"])]


FUNCTIONS = {"for_init_to_declaration.variants": args}
