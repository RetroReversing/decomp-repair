"""Generators for terminal_guard_repairs (tests/module_diff.py): a leading `if` whose arm returns, or an if/else ending a void function."""


def stmt(rng):
    return rng.choice(["a = 1;", "work(x);", "x += 2;", "*p = 0;", "g_count++;", "s32 t = 1;", "u8 *q;", "z = x ? 1 : 2;"])


def if_else(rng):
    cond = rng.choice(["a < b", "x", "p != NULL", "a && b", "f(x) == 3", "!flag"])
    arm = " ".join(stmt(rng) for _ in range(rng.randint(1, 2)))
    other = " ".join(stmt(rng) for _ in range(rng.randint(1, 2)))
    gap = rng.choice([" ", "\n    ", ""])
    ret = rng.choice(["", "", "return;", "if (y) { y = 1; }"])
    return f"    if ({cond}) {{ {arm} {ret} }}{gap}else {{ {other} }}\n"


def if_return(rng):
    cond = rng.choice(["a < b", "x", "p != NULL", "a && b", "!flag"])
    pre = rng.choice(["", "", "init();\n    ", "if (q) { q = 0; }\n    "])
    mid = rng.choice(["", "", "    work(1);\n", "    s32 t;\n", "    if (z) z = 0;\n", "    while (z) z--;\n", "    lbl: z = 1;\n"])
    v1, v2 = rng.choice(["1", "x", "-1", "NULL"]), rng.choice(["0", "y", "2"])
    return f"    {pre}if ({cond}) {{ return {v1}; }}\n{mid}    return {v2};\n"


def args(rng):
    kind = rng.random()
    helper = ""
    name = "f"
    if kind < .5:
        body = rng.choice(["", "    init();\n", "    s32 t;\n"]) + if_else(rng)
        ret = "void"
    else:
        body = if_return(rng)
        ret = rng.choice(["s32", "s32", "void"])
    if rng.random() < .3:
        helper = f"static inline void h(void) {{\n{if_else(rng)}}}\n"
        body = rng.choice(["    h();\n", "    h(); h();\n"]) + body
    if rng.random() < .1:
        helper += "#define NULL 0\n"
    src = f"{helper}{ret} {name}(s32 a) {{\n{body}}}\n"
    header = rng.choice(["", "", "#define NULL ((void*)0)\n", "#define X 1\n", "#ifdef A\n#endif\n", "#define NULL 1\n", "struct S { int a; };\n"])
    return [src, name if rng.random() < .9 else rng.choice(["h", "zz"]), header]


FUNCTIONS = {"terminal_guard_repairs.variants": args}
