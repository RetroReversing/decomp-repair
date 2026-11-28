"""Generators for dead_local_constant_compare (tests/module_diff.py): `if (index == 4) ...; result = load;` shapes with a dead integer local."""

TYPES = ["s32", "int", "s16", "s8", "u8", "short", "char", "unsigned int", "f32"]
CMPS = ["index == 4"] * 6 + ["index != 7", "-2 != index", "(index) == (3)"] + ["index == 4", "4 == index", "index != 0x10", "index == -1", "(index) == (-3)", "index == 0", "index == result", "index == 5 && c", "a == 40000", "index == 100"]
AFTER = ["result = foo(1);", "result = 9;", "result = a + c;"] * 4 + ["result = foo(1);", "result = result + 1;", "result = 7;", "result++;", "foo(result);", "x = result;", "result == 2;", "{ result = 3; }"]


def args(rng):
    ty = rng.choice(TYPES[:3] * 6 + TYPES)
    pre = rng.choice(["", "", "", "    x = 1;\n", "    goto done;\n", "    done: x = 2;\n"])
    cond = rng.choice(CMPS)
    body = rng.choice(["x = 1;", "{ x = 1; }", "return 1;"])
    after = rng.choice(AFTER)
    mid = rng.choice(["", "", "    y = 2;\n", "    if (z) { goto out; }\n"])
    tail = rng.choice(["    return result;\n", "    return 0;\n", "    out: return result;\n", ""])
    extra = rng.choice([""] * 12 + ["    while (z) { z--; }\n", "    asm(\"nop\");\n"])
    text = f"void f(int index, int a, int c, int z) {{\n    {ty} result;\n    int x, y;\n{pre}    if ({cond}) {body}\n{mid}    {after}\n{extra}{tail}}}\n"
    if rng.random() < .15:
        text = text.replace("    int x, y;\n", "    s32 x;\n    s32 y;\n")
    return [text, rng.choice(["f"] * 19 + ["g"])]


FUNCTIONS = {"dead_local_constant_compare.variants": args}
