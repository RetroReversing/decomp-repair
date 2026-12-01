"""Generators for loop_body_key_copy (tests/module_diff.py): a narrow local read (never written) in a braced loop body."""


def args(rng):
    ty = rng.choice(["s16"] * 4 + ["u8", "short", "unsigned short", "signed char", "s32", "float"])
    loop = rng.choice(["for (;;)", "while (temp != index)", "while (1)", "for (i = 0; i < n; i++)", "do", "while (n > 0)"])
    inner = rng.choice([
        "    limit = tab[-3];\n    if (temp != index) { temp = tab[temp]; }\n",
        "    if (temp != index)\n    {\n      temp = tab[temp];\n    }\n    n--;\n",
        "    temp = tab[index];\n    n--;\n",
        "    n -= index;\n",
        "    f(&index);\n",
        "    n += index;\n    if (n) break;\n",
        "    n += index;\n    if (n) continue;\n",
        "    n += index;\nretry:\n    n--;\n",
        "    volatile_read(index);\n    n += index;\n",
        "    index++;\n",
    ])
    if loop == "do":
        shape = f"  do\n  {{\n{inner}  }} while (n);\n"
    elif rng.random() < .1:
        shape = f"  {loop} n += index;\n"
    else:
        shape = f"  {loop}\n  {{\n{inner}  }}\n"
    decls = f"  {ty} index;\n  s32 temp;\n  s32 limit;\n  s32 n;\n  s32 i;\n"
    if rng.random() < .15:
        decls += rng.choice(["  index_copy = 0;\n", "  s16 other = 3;\n", "  u8 pad[4];\n"])
    if rng.random() < .1:
        decls += f"  {ty} index;\n"
    pre = rng.choice(["  index = g();\n", "  index = 1;\n  temp = 0;\n"])
    if rng.random() < .1:
        pre = ""
        shape = "  index = 2;\n" + shape
    src = f"void f(s32 *tab)\n{{\n{decls}{pre}{shape}  return;\n}}\n"
    if rng.random() < .05:
        src = src.replace("  index = g();", "#if 1\n  index = g();\n#endif")
    if rng.random() < .1:
        src = src.replace("  s32 temp;\n", "  asm(\"\");\n  s32 temp;\n")
    if rng.random() < .3:
        src = src.rstrip("\n")
    return [src, rng.choice(["f"] * 30 + ["z"])]


FUNCTIONS = {"loop_body_key_copy.variants": args}
