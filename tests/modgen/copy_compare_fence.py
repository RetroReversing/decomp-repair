"""Generators for copy_compare_fence: a copy `a = v;`, statements, then `if (v >= N)`, with hazards between (the module's test shape, mutated)."""


def args(rng):
    ind = "    "
    op = rng.choice([">=", ">", "<", "<=", "==", "!="])
    bound = rng.choice(["0x100", "0x100U", "-1", "10", "0", "0xff"])
    between = [rng.choice(["hi = (word >> 24) - 4;", "mask = (~hi) >> 31; res = hi & mask;", "hi = 3;", "hi = (word >> 24) - 4;", "res = (hi & 3) | (mask << 1);"] * 3
                          + ["out = 1;", "level = 7;", "level += 1;", "g(level);", "level++;", "if (hi) { hi = 0; }", "lab: hi = 2;", "x = out;"])
               for _ in range(rng.randint(0, 3))]
    decls = [f"{ind}s32 {n};" for n in ["word", "level", "out", "hi", "mask", "res"]]
    rng.shuffle(decls)
    copy = rng.choice([f"{ind}out = level;"] * 8 + [f"{ind}out = out;", f"{ind}do {{\n{ind}out = level;", f"{ind}  out = level;", f"{ind}res = hi;"])
    tail = rng.choice(["        out = 0xFF;", "        out = 0;", "        g();"])
    cond = f"{ind}if (level {op} {bound})\n{ind}{{\n{tail}\n{ind}}}"
    lines = [f"{ind}word = obj[4];", f"{ind}level = (word & 0xFF) + 4;", copy] + [f"{ind}{b}" for b in between] + [cond, f"{ind}obj[4] = out | (res << 24);"]
    if rng.random() < .1:
        lines.insert(2, f"{ind}cmpFlag = 1;")
    if rng.random() < .05:
        lines.insert(3, f"{ind}__asm__(\"nop\");")
    src = "void fade(u32 *obj)\n{\n" + "\n".join(decls) + "\n" + "\n".join(lines) + "\n}\n"
    if rng.random() < .05:
        src = src.replace("    s32 ", "    ", 3)
    return [src, rng.choice(["fade"] * 19 + ["x"])]


FUNCTIONS = {"copy_compare_fence.variants": args}
