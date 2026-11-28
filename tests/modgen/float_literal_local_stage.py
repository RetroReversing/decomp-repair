"""Generators for float_literal_local_stage (tests/module_diff.py): `dst = (src * K) / D;` float expressions."""


def variants(rng):
    names = ["a", "b", "res", "arg1", "t"]
    stmts = []
    decls = []
    params = ["f32 a"]
    for _ in range(rng.randint(1, 3)):
        dst = rng.choice(names[1:])
        src = "a" if rng.random() < .85 else rng.choice(names)
        fac = rng.choice(["2.0f"] * 4 + ["0.5f", "-1.5f", "+3.f", "4.0F", "2.0", "2f"])
        div = rng.choice(["3.0f"] * 4 + ["7.f", "1.0F", "x"])
        stmts.append(rng.choice([f"    {dst} = ({src} * {fac}) / {div};"] * 6 + [f"  {dst}=({src}*{fac})/{div};", f"    {dst} = {src} * {fac} / {div};"]))
        decls.append(rng.choice([f"f32 {dst};"] * 12 + [f"f32 {dst}, q;", f"s32 {dst};", f"f32 *{dst};", f"f32 {src};"]))
        if rng.random() < .1:
            stmts.append(rng.choice([f"    p = &{dst};", f"    q = &{src};", f"    o.{src} = 1;", "    asm(\"nop\");"]))
    if rng.random() < .1:
        params.append("f32 b")
    src = "void fn(%s)\n{\n" % ", ".join(params) + "\n".join("    " + d for d in dict.fromkeys(decls)) + "\n" + "\n".join(stmts) + "\n}\n"
    header = rng.choice([""] * 10 + ["#define res 3\n", "#define f32 volatile float\n", "typedef volatile float f32;", "  #  undef f32", "#define t foo"])
    if rng.random() < .05:
        src = "typedef volatile s32 f32;\n" + src
    return [src, "fn" if rng.random() < .95 else "x", header]


FUNCTIONS = {"float_literal_local_stage.variants": variants}
