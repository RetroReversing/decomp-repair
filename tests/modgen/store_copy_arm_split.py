"""Generators for store_copy_arm_split (tests/module_diff.py): an indexed byte store in a decode loop."""


def args(rng):
    ptr = rng.choice(["buf", "buf", "out"])
    idx = rng.choice(["n", "n", "i"])
    val = rng.choice(["cur", "cur", "old"])
    decls = [f"  u8 *{ptr};", "  u8 pad[12];", f"  s32 {idx};", "  s8 *src;", "  s8 *base;", "  u8 *addr;", "  u8 old;", "  u8 cur;"]
    if rng.random() < .15:
        decls[rng.randrange(len(decls))] = "  f32 cur2;"
    if rng.random() < .1:
        decls.insert(rng.randint(0, len(decls)), "  /* c */")
    if rng.random() < .1:
        decls.insert(rng.randint(1, len(decls)), "")
    if rng.random() < .1:
        decls[rng.randrange(len(decls))] = "  s32 a2[3];"
    if rng.random() < .1:
        decls = [d for d in decls if f"{idx};" not in d]
    cast = rng.choice(["", "", "(unsigned char) ", "(u8) "])
    inner = ["      addr = %s + %s;" % (ptr, idx), "      old = *addr;", "      src += 1;", f"      {idx} += 1;"]
    if rng.random() < .7:
        fence = rng.choice([["        *addr = old - 1; cur = *src;"], ["        *addr = old - 1;", "        cur = *src;"], ["        cur = *src;"]])
        inner += ["      do", "      {"] + fence + ["      }", "      while (0);"]
    inner += [f"      {ptr}[{cast}{idx}] = {val};"]
    if rng.random() < .15:
        inner.insert(0, "      " + ptr + "[1] = 0;")
    kind = rng.choice(["do", "do", "for", "while"])
    guard = rng.choice(["cur != 0", "cur"])
    if kind == "do":
        loop = ["    do", "    {"] + inner + ["    }", f"    while ({guard});"]
    elif kind == "for":
        loop = ["    for (;;)", "    {"] + inner + ["    }"]
    else:
        loop = [f"    while ({guard})", "    {"] + inner + ["    }"]
    lines = ["void decode(u8 limit, s32 extra)" if rng.random() < .6 else "void decode(void)", "{"] + decls
    lines += ["  base = table();", "  src = base;", f"  {idx} = 0;", f"  {ptr} = pad;", "  cur = *src;", "  if (cur != 0)", "  {"] + loop + ["  }", f"  finish(pad, {idx}, base);", "}"]
    src = "\n".join(lines) + "\n"
    if rng.random() < .05:
        src = src.replace("table()", "q_as")
    return [src, rng.choice(["decode"] * 30 + ["none"])]


FUNCTIONS = {"store_copy_arm_split.variants": args}
