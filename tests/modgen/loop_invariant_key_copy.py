"""Generators for loop_invariant_key_copy (tests/module_diff.py): a local read but never written in a loop, with stores after it."""


def args(rng):
    ty = rng.choice(["u16"] * 6 + ["s32", "u8", "int", "float", "unsigned short"])
    loop = rng.choice(["for (;;)"] * 3 + ["while (cur != 0xFFFF)", "while (1)", "for (i = 0; i < pos; i++)", "do", "while (pos > cur)"])
    inner = rng.choice(["    if (pos >= cur)\n    {\n      prev = cur;\n      cur = table[cur];\n      if (cur != 0xFFFF)\n      {\n        continue;\n      }\n    }\n    break;\n"] * 4 +
                       ["    if (pos >= cur)\n    {\n      prev = cur;\n      cur = table[cur];\n    }\n", "    pos--;\n    cur = table[cur];\n", "    cur = table[pos];\n    if (cur) break;\n",
                        "    prev = cur + pos;\n    cur = table[prev];\n    if (&pos) break;\n", "    cur = table[pos++];\n", "    f(&pos);\n    cur = 1;\n", "    cur = table[pos];\n    key = 2;\n"])
    if loop == "do":
        shape = f"  do\n  {{\n{inner}  }} while (cur);\n"
    elif rng.random() < .1:
        shape = f"  {loop} cur = table[pos];\n"
    else:
        shape = f"  {loop}\n  {{\n{inner}  }}\n"
    after = rng.choice(["  table[prev] = pos;\n  table[pos] = cur;\n"] * 3 + ["  table[prev] = pos;\n", "  pos = 0;\n  table[pos] = cur;\n", "  table[pos] = pos;\n  pos++;\n", "", "  g(pos);\n"])
    before = rng.choice(["  head = table[0];\n  pos = group;\n  cur = head;\n"] * 3 + ["  pos = group;\n  cur = table[0];\n", "  cur = head;\n  pos = group;\n", "  pos = group;\n"])
    wrap = rng.choice([("", "")] * 4 + [("  if (group) {\n", "  }\n"), ("  while (group) {\n", "    group--;\n  }\n")])
    decls = f"  {ty} head;\n  {ty} pos;\n  {ty} prev;\n  {ty} cur;\n"
    if rng.random() < .1:
        decls += rng.choice(["  s32 key;\n", "  s32 i;\n", "  volatile s32 v;\n", "  u16 key_copy;\n"])
    else:
        decls += "  s32 i;\n"
    if rng.random() < .2:
        decls = decls.replace("  u16 pos;\n", "  u16 pos, pos2;\n").replace(f"  {ty} pos;\n", f"  {ty} pos, pos2;\n")
    src = f"void f(u16 *table, u8 group)\n{{\n{decls}{wrap[0]}{before}{shape}{after}{wrap[1]}}}\n"
    if rng.random() < .05:
        src = src.replace("  head = table[0];", "#if 1\n  head = table[0];\n#endif")
    if rng.random() < .3:
        src = src.rstrip("\n")
    return [src, rng.choice(["f"] * 30 + ["z"])]


FUNCTIONS = {"loop_invariant_key_copy.variants": args}
