"""Generators for branch_float_call_inline (tests/module_diff.py): the shape of tests/test_branch_float_call_inline.py, a
shared call after an if/else whose arms set branch-local f32 snapshots, with prototypes, macros and arguments varied."""
import random

MACRO = "#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))\n"
VALUES = ["M2C_FIELD(p, f32 *, 4)", "M2C_FIELD(p, f32 *, 8)", "x", "1.0f", "0.0f", "90.0f - x", "x * 2.0f", "(a + 1.0f)", "M2C_FIELD(p, s32 *, 4)",
          "x++", "foo(x)", "x /* c */", "b * c", "-x", "M2C_FIELD(p, f32 *, 0xC) / x"]


def args(rng):
    names = ["a", "b", "c", "d"][:rng.choice([2, 3, 3, 3, 4])]
    decls = "".join(f"    f32 {n};\n" for n in names + ["x"])
    if rng.random() < .05:
        decls += "    f32 a;\n"
    if rng.random() < .03:
        decls = decls.replace("f32 x", "volatile f32 x")
    arms = []
    for _ in range(2):
        body = []
        for n in names:
            body.append(f"        {n} = {rng.choice(VALUES[:7] if rng.random() < .93 else VALUES)};")
        if rng.random() < .1:
            body.insert(rng.randrange(len(body) + 1), rng.choice(["        z = 1;", "        x = 2.0f;"]))
        arms.append("\n".join(body))
    params = ", ".join(["p"] + names)
    call = rng.choice([f"use({params});"] * 20 + [f"use(p++, {', '.join(names)});", f"use({', '.join(names)}, p);", f"use(change(), {', '.join(names)});", f"use(*p, {', '.join(names)});"])
    protos = ["void use(void *, " + ", ".join(["f32"] * len(names)) + ");\n", "void use(void *p, " + ", ".join(f"f32 {n}" for n in names) + ");\n",
              "void use(void *, s32, " + ", ".join(["f32"] * (len(names) - 1)) + ");\n", ""]
    proto = rng.choice(protos[:2] * 8 + protos[2:])
    src = (proto + f"void f(void *p, int flag) {{\n{decls}    if (flag) {{\n{arms[0]}\n    }} else {{\n{arms[1]}\n    }}\n    {call}\n}}\n")
    header = rng.choice([""] * 12 + ["#define x side_effect()", "#define p 1", "#define use 1", "typedef volatile float f32;"])
    macro = MACRO if rng.random() < .93 else rng.choice(["", "#define M2C_FIELD(a,b,c) side_effect()\n"])
    return [macro + src, rng.choice(["f"] * 9 + ["g"]), header]


FUNCTIONS = {"branch_float_call_inline.variants": args}
