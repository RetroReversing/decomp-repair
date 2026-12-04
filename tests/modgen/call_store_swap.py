"""Generators for call_store_swap (tests/module_diff.py)."""
CALLS = ["func_80117EC8(arg0, 1);", "g(p);", "h();", "func_80000010(a, b);", "if (x);", "return f(1);"]
STORES = ["*(s32 *)(p + 0xA4) = 0;", "p->x = 1;", "arr[2] = a;", "s.f = g(1);", "q->y == 1;", "x = 1;", "*(u8 *)(p + 4) = 3;",
          "a[0].b = 2;", "p->z = h();"]


def args(rng):
    lines = []
    arms = rng.randint(1, 4)
    for _ in range(arms):
        c = rng.choice(CALLS[:4] if rng.random() < .8 else CALLS)
        arm = ["  " + c]
        if rng.random() < .85:
            arm.append(rng.choice(["  ", "  ", "    "]) + rng.choice(STORES))
        if rng.random() < .3:
            arm.append("  y = 2;")
        lines += ["  case 1:"] if False else []
        lines += arm
        if rng.random() < .3:
            lines.append("  break;")
    src = "void handler(s32 a)\n{\n  switch (a)\n  {\n" + "\n".join(lines) + "\n  }\n}\n"
    return [src, rng.choice(["handler"] * 15 + ["nope"])]


FUNCTIONS = {"call_store_swap.variants": args}
