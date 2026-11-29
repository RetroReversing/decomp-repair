"""Generators for call_scope_repairs: functions of plain call statements, some already wrapped in `do { } while (0);`."""

CALLEES = ["osSetTime", "func_80001000", "init", "gfx_cmd", "set_x", "if_not", "MACRO", "sizeof_x"]


def call(rng):
    return f"{rng.choice(CALLEES)}({rng.choice(['', '1', 'D_80001234', 'a, b', 'g(a)', '&x', '(1)'])});"


def function(rng):
    lines = []
    for _ in range(rng.randint(1, 6)):
        c = call(rng)
        r = rng.random()
        if r < .25:
            lines.append(f"    do {{ {c} }} while (0);")
        elif r < .3:
            lines.append(f"    do {{\n        {c}\n    }} while (0);")
        elif r < .4:
            lines.append(f"    if (a) {{\n        {c}\n    }}")
        elif r < .45:
            lines.append(f"    while (b) {{\n        {c}\n        break;\n    }}")
        elif r < .5:
            lines.append(f"    x = {c}")
        elif r < .55:
            lines.append(f"    {c[:-1]} /* c */ ;")
        elif r < .6:
            lines.append(f"    return {c}")
        elif r < .65:
            lines.append("    f32 q;" if rng.random() < .5 else "    q = 1.0f;")
        else:
            lines.append("    " + c)
    decl = "    s32 x;\n" + ("    f32 f_0;\n" if rng.random() < .5 else "")
    src = "void func(s32 a, s32 b) {\n" + decl + "\n".join(lines) + "\n}\n"
    r = rng.random()
    if r < .06:
        src = src.replace("{\n    s32 x;", "{\n    asm(\"nop\");\n    s32 x;", 1)
    elif r < .1:
        src = "#define init() 0\n" + src
    elif r < .13:
        src = src.replace("a, b", "__LINE__", 1)
    return src


def args_(rng):
    return [function(rng), rng.choice(["func"] * 20 + ["nope"]), rng.choice(["", "", "", "#define gfx_cmd(x) x\n", "#define set_x 1\n"])]


FUNCTIONS = {"call_scope_repairs.variants": args_}
