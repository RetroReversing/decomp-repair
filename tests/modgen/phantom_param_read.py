"""Generators for phantom_param_read: an unassigned integer local (m2c's `spNN`) read beside same-typed parameters, with rival narrow parameters read in one statement."""
NAME = "func_80001234"
TYPES = ["u16", "u16", "s16", "u8", "s32", "unsigned short", "u16 *", "char"]


def args(rng):
    ty = rng.choice(["u16", "u16", "s16", "u8", "unsigned short"])
    nparams = rng.randint(1, 4)
    params = [(rng.choice([ty] * 14 + TYPES), f"arg{i}") for i in range(nparams)]
    phantom = rng.choice(["sp1E", "sp12", "sp1E"])
    lines = []
    for p in params:
        k = rng.random()
        if k < .3:
            lines.append(f"    sp{rng.choice(['10', '14', '18'])} = {p[1]};\n")
        elif k < .6:
            lines.append(f"    D_{rng.randint(1, 9)} = {p[1]};\n")
        elif k < .75:
            lines.append(f"    if ({p[1]}) {{\n        foo(1);\n    }} else {{\n        foo(1);\n    }}\n")
        elif k < .85:
            lines.append(f"    while ({p[1]} != 0) {{\n        bar();\n    }}\n")
        else:
            lines.append(f"    x = {p[1]} + 2;\n    y = {p[1]};\n")
    use = rng.choice([f"    field = {phantom};\n", f"    field = {phantom};\n    other = {phantom} + 1;\n", f"    {phantom} = 3;\n    field = {phantom};\n",
                      f"    foo(&{phantom});\n    field = {phantom};\n", f"    field = {phantom}[1];\n", "    field = 0;\n"])
    sig = ", ".join(f"{t} {n}" if not t.endswith("*") else f"{t}{n}" for t, n in params)
    decls = f"    {ty if rng.random() < .93 else "s32"} {phantom};\n" + "".join(f"    s32 sp{x};\n" for x in ("10", "14", "18"))
    pre = rng.choice(["", "", "    asm(\"nop\");\n"])
    src = f"void {NAME}({sig}) {{\n{decls}{pre}{''.join(lines)}{use}}}\n"
    return [src, rng.choice([NAME] * 15 + ["zz"])]


FUNCTIONS = {"phantom_param_read.variants": args}
