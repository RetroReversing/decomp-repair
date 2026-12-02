"""Generators for priority_tie_declaration_order (tests/module_diff.py): same-type locals, one at function level, one at the top of an inner block."""

TYPES = ["f32", "f32", "s32", "s32", "u8 *", "Vec3", "unsigned int", "const s32", "f32 *", "struct Foo *"]


def args(rng):
    names = ["xoff", "zoff", "a", "b", "c", "d", "temp_f0", "i"]
    rng.shuffle(names)
    lines = ["void func_move(Actor *self, s32 flag) {"]
    nt = rng.randint(1, 4)
    used = names[:]
    tops = []
    for _ in range(nt):
        t = rng.choice(TYPES[:4] + TYPES)
        n = used.pop()
        tops.append((t, n))
        lines.append("    " + rng.choice([f"{t} {n};", f"{t} {n};", f"{t} {n};", f"    {t} {n};"]))
    lines.append("")
    inner = []
    if rng.random() < .8 and used:
        lines.append(rng.choice(["    if (flag) {", "    while (flag--) {", "    for (;;) {", "    {"]))
        for _ in range(rng.randint(1, 2)):
            if not used:
                break
            t = rng.choice([x[0] for x in tops] + TYPES[:3])
            n = used.pop()
            inner.append(n)
            lines.append(rng.choice([f"        {t} {n};", f"        {t} {n};", f"        {t} {n} = 1;", f"        {t} {n}, other_{n};"]))
        allnames = [n for _, n in tops] + inner
        for _ in range(rng.randint(1, 6)):
            x, y = rng.choice(allnames), rng.choice(allnames)
            lines.append(rng.choice([f"        {x} = {y} + 1;", f"        foo({x}, {y});", f"        {x} += {y};", f"        bar(&{x});"]))
        lines.append("    }")
    allnames = [n for _, n in tops] + inner
    for _ in range(rng.randint(0, 8)):
        x = rng.choice(allnames)
        lines.append(rng.choice([f"    {x} = 2;", f"    use({x});", f"    {x} = {x} * 2;"]))
    if rng.random() < .1:
        lines.append(rng.choice(["    asm(\"nop\");", "#ifdef X", "    setjmp(buf);"]))
    lines.append("}")
    src = "\n".join(lines) + "\n"
    return [src, rng.choice(["func_move"] * 30 + ["none"])]


FUNCTIONS = {"priority_tie_declaration_order.variants": args}
