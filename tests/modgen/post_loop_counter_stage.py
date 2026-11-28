"""Generators for post_loop_counter_stage (tests/module_diff.py): `sum = 0; for (i = 0; i < n; i++) { sum += buf[i]; } if ((sum & 0xFF) != expect) ...`."""

UPDATES = ["sum += buf[i];", "sum = sum + buf[i];", "sum ^= buf[i];", "sum = buf[i];", "x += 1; sum |= x;", "t = sum; sum = t + 1;", "sum++;"]
AFTER = ["if ((sum & 0xFF) != expect) { r = 1; }", "if (sum != expect) { r = 1; }", "r = sum & 0xFFu;", "r = (sum & 0xFF) + (sum & 3);", "r = sum + sum;", "r = i;",
         "while (sum) { r++; }", "for (;;) { r++; }", "} r = 1;", "r = sum;"]
TAIL = ["    return r;\n", "    i = 5;\n    return r + i;\n", "    return r + i;\n", ""]


def args(rng):
    ty = rng.choice(["s32", "s32", "u32", "int", "unsigned int", "signed int", "u8", "short"])
    ty2 = rng.choice([ty, ty, "s32", "u32"])
    init = rng.choice(["for (i = 0; i < n; i++)", "for (i = 0, k = 1; i < n; i++)", "for (i = 1; i < n; i++)", "for (k = 0; k < n; k++)"])
    body = " ".join(rng.choice(UPDATES) for _ in range(rng.randint(1, 2)))
    pre = rng.choice(["    sum = 0;\n", "", "    sum = 0;\n    x = 0;\n"])
    gap = rng.choice(["", "", "\n", "  "])
    after = rng.choice(AFTER)
    src = (f"int f(u8 *buf, int n, int expect) {{\n    {ty} i;\n    {ty2} sum;\n    s32 x;\n    s32 k;\n    s32 t;\n    s32 r;\n{pre}    {init} {{\n        {body}\n    }}{gap}\n    {after}\n{rng.choice(TAIL)}}}\n")
    return [src, rng.choice(["f"] * 19 + ["g"])]


FUNCTIONS = {"post_loop_counter_stage.variants": args}
