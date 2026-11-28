"""Generators for recomputed_offset_for_loop (tests/module_diff.py): m2c do-loops with a recomputed byte offset."""


def loop(rng, off, counter, start, scale, limit, extra):
    inside = rng.choice(["if (*(s32 *)(%s + table) < score) {\n            score = 1;\n        }" % off, "g(%s);" % off, "x += %s;" % off])
    if extra:
        inside += "\n        " + extra
    inc = rng.choice(["%s += 1;" % counter] * 4 + ["%s++;" % counter, "++%s;" % counter, "%s += 2;" % counter])
    tscale = scale if rng.random() < .9 else "12"
    return (f"    {off} = {start} * {scale};\n    do {{\n        {inside}\n        {inc}\n        {off} = {counter} * {tscale};\n"
            f"    }} while ({counter} < {limit}U);\n")


def args(rng):
    counter, off = "i", "off"
    start = rng.choice(["0"] * 8 + ["1", "0x1", "2", "00", "07"])
    scale = rng.choice(["4", "4", "8", "0x4"])
    n = rng.randint(1, 3)
    offs = [off] + [f"{off}{k}" for k in range(1, n)]
    decl = "".join(f"    s32 {o};\n" for o in offs if rng.random() > .04)
    if rng.random() < .05:
        offs[-1] = off  # one offset shared by two loops
    pre = rng.choice([f"{counter} = {start};\n    "] * 8 + [f"{counter} = 0;\n    ", f"{counter} = 1;\n    ", "", f"{counter} = 0x0;\n    "])
    arms = []
    for k in range(n):
        o = offs[k]
        extra = rng.choice(["", "", "", "", "", f"{o} = 0;", "continue;", f"y = {o} + 1;", f"{o}++;"])
        arms.append(loop(rng, o, counter, start, scale, rng.choice(["10", "0x10", "3", "1"]), extra))
    k = rng.random()
    if k < .35:
        body = pre + "".join(arms)
    elif k < .7 and n > 1:
        body = f"    {counter} = {start};\n    if (c) {{\n    " + arms[0] + "    } else {\n    " + arms[1] + "    }\n"
    elif k < .85:
        body = f"    if (c) {{\n    {counter} = {start};\n" + arms[0] + "    } else {\n    " + f"{counter} = {start};\n" + "".join(arms[1:]) + "    }\n"
    else:
        body = f"    if (c) {{\n    {counter} = 0;\n" + "    }\n    " + "".join(arms)
    src = f"s32 f(s32 *table, s32 score, s32 c) {{\n    s32 {counter};\n{decl}{body}    return score;\n}}\n"
    return [src, rng.choice(["f"] * 12 + ["g"])]


FUNCTIONS = {"recomputed_offset_for_loop.variants": args}
