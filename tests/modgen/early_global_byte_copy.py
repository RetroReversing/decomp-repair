"""Generators for early_global_byte_copy (tests/module_diff.py)."""


def args(rng):
    g = rng.choice(["gFlag", "G", "cursor2"])
    pre = rng.choice([f"extern u8 {g};\nextern u8 cursor;\n", f"extern s8 {g};\n", f"extern char {g};\n", f"extern unsigned char {g};\n",
                      f"extern u32 {g};\n", ""])
    lines = []
    for _ in range(rng.randint(0, 6)):
        lines.append(rng.choice(["  a = cursor;", "  b = a ^ 1;", "  x = y + 1;", "  call2(a);", "  p->f = 1;", "  *(s32 *)(q + 4) = 0;",
                                 f"  {g} = 0;", "  tbl[i] = 3;", "  a++;", "  return;", "  /* c */", ""]))
        if rng.random() < .15:
            lines += rng.choice([["  do {", "    k = 1;", "  } while (0);"], ["  {", "    m = 2;", "  }"], ["  if (z) {", "    n = 3;", "  }"]])
    cond = rng.choice([f"if ({g})", f"if ({g} != 0)", f"if ({g} == 0)", f"if ({g} > 1)"])
    arm = [rng.choice([f"    func_8000({a1}, {g});", f"    f({g});", f"    h = {g};", f"    {g} = 0;", f"    foo({g}, {g});", "    z = 1;"]) for a1 in ["a"] * rng.randint(1, 3)]
    lines += [f"  {cond}", "  {"] + arm + ["  }"]
    if rng.random() < .2:
        lines += [f"  k = {g};"]
    src = pre + "void handler(void)\n{\n  s32 a;\n" + "\n".join(lines) + "\n}\n"
    if rng.random() < .1:
        src = src.replace("s32 a;", "volatile s32 a;")
    return [src, rng.choice(["handler"] * 15 + ["nope"])]


FUNCTIONS = {"early_global_byte_copy.variants": args}
