"""Generators for slot_loop_scaffold (tests/module_diff.py): a save-slot reset loop with the four scaffolding shapes mixed in."""


def args(rng):
    pre = ["typedef short s16;"]
    if rng.random() < .8:
        pre.append(rng.choice(["inline static s32 inline_fn(s32 arg0)\n{\n  return -arg0;\n}", "static inline int inline_fn(int arg0)\n{\n  return arg0 + 1;\n}"]))
    vol = rng.random() < .8
    pre.append("extern %s s16 tbl[4];" % ("volatile" if vol else ""))
    pre.append("extern s16 base[10];")
    lines = ["  s32 i;", "  s16 *p;", "  s32 j = 0;"]
    for k in range(rng.randint(1, 3)):
        lines.append(rng.choice(["  tbl[i] = inline_fn(1);", "  tbl[i] = inline_fn(2);", "  tbl[j] = 0;", "  p = &base[i];", "  p = base + i;", "  p = &base[i + 1];",
                                 "  x = D_800E076B[i * 4];", "  y = D_800E076A[i << 2];", "  tbl[i] = 3;"]) if rng.random() < .9 else "  q = &base[j];")
    src = "\n".join(pre) + "\nvoid reset(s32 arg0)\n{\n" + "\n".join(lines) + "\n  for (i = 0; i < 4; i++) {\n    tbl[i] = inline_fn(1);\n    p = &base[i];\n  }\n}\n"
    return [src, rng.choice(["reset"] * 20 + ["nope"])]


FUNCTIONS = {"slot_loop_scaffold.variants": args}
