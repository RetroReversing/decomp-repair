"""Generators for loop_role_rename (tests/module_diff.py): functions with several integer locals and loops that first assign one."""

VARS = ["i", "j", "k", "n", "t"]


def loop(rng, v, others):
    w = rng.choice(others + [v])
    kind = rng.choice(["for", "while", "do"])
    if kind == "for":
        return f"  for ({v} = {rng.choice(['0', '1', w])}; {v} < 10; {v}++) {{\n    a[{v}] = {w if rng.random() < .15 else '1'};\n  }}\n"
    if kind == "while":
        return f"  {v} = 0;\n  while ({v} < 5) {{\n    b[{v}] = 1;\n    {v}++;\n  }}\n"
    return f"  {v} = 3;\n  do {{\n    c[{v}] = 2;\n    {v}--;\n  }} while ({v} > 0);\n"


def args(rng):
    names = rng.sample(VARS, rng.randint(2, 4))
    types = ["s32"] * 5 + ["u32", "u8", "int", "unsigned  int", "unsigned int"]
    decls = "".join(f"  {rng.choice(types)} {n};\n" for n in names)
    if rng.random() < .1:
        decls += "  volatile s32 z;\n" if rng.random() < .3 else "  s32 q;\n"
    out = ""
    for n in names:
        if rng.random() < .6:
            out += f"  {n} = 0;\n  g({n});\n"
    for _ in range(rng.randint(1, 4)):
        v = rng.choice(names)
        out += loop(rng, v, [x for x in names if x != v] or [v])
        if rng.random() < .5:
            out += f"  h({rng.choice(names)});\n"
        if rng.random() < .15:
            out += "  if (c) {\n" + loop(rng, rng.choice(names), names) + "  }\n"
    if rng.random() < .05:
        out += "  goto done;\n"
    if rng.random() < .1:
        out += f"  p = &{rng.choice(names)};\n"
    pre = "#define M(a, b) (a + t)\n" if rng.random() < .1 else ""
    src = pre + "void f(s32 *a) {\n" + decls + "\n" + out + "}\n"
    return [src, rng.choice(["f"] * 20 + ["g"])]


FUNCTIONS = {"loop_role_rename.variants": args}
