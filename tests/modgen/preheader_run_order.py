"""Generators for preheader_run_order (tests/module_diff.py)."""
STMTS = ["p = &buf;", "i = 0;", "q = r;", "do { i = 0; } while (0);", "/*__repair_loop_weight*/ n = 4;", "s = -1;", "t = 0x10;",
         "k = &sp20;", "j = k;", "x = y;", "do { z = 1; } while (0);", "m = f(1);", "i = j;"]


def args(rng):
    lines = ["  s32 i;"]
    for _ in range(rng.randint(0, 3)):
        lines.append("  " + rng.choice(["a = 1;", "g();", "b = c;"]))
    for _ in range(rng.randint(0, 7)):
        t = rng.choice(STMTS)
        if rng.random() < .15:
            t = t.replace("; ", ";").rstrip()
        lines.append(rng.choice(["  ", "  ", "  ", "    "]) + t)
    lines.append(rng.choice(["  do {", "  do {", "  do{", "  while (1) {", "    do {"]))
    lines.append("    i += 1;")
    lines.append("  } while (i < 4);")
    if rng.random() < .2:
        lines = lines + lines[1:]
    src = "void handler(void)\n{\n" + "\n".join(lines) + "\n}\n"
    return [src, rng.choice(["handler"] * 15 + ["nope"])]


FUNCTIONS = {"preheader_run_order.variants": args}
