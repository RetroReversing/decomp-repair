"""Generators for clamp_barrier_repairs (tests/module_diff.py)."""
NAME = "func_80001234"


def variants(rng):
    lines = ["    s32 t;", "    s32 v;"]
    for _ in range(rng.randint(1, 3)):
        x = rng.choice(["x", "arg0", "h"])
        c = rng.choice(["0x20", "32", "0x1F"])
        t = rng.choice(["t", "t", "d"])
        lines.append("    %s = %s - %s;" % (t, x, c))
        if rng.random() < .9:
            brace = rng.choice(["{", ""])
            gt = rng.choice([">= 0", ">= 0", "> 0"])
            again_x = x if rng.random() < .9 else "y"
            pre = rng.choice(["", "", "x = x + 1;", "x++;", "foo(x);", "x |= 3;"])
            lines.append("    if (%s %s) %s\n        %s v = %s - %s;\n        if (%s >= 0x25) v = 0x24;\n    else v = 0;" % (
                t, gt, brace, pre, again_x, c, t))
        if rng.random() < .3:
            lines.append("    %s = %s;" % (x, rng.choice(["(u16) p", "q >> 8", "r & 0xFFFF", "*(u8 *) p", "H(s)"])))
    src = "void %s(s32 x, s32 arg0) {\n%s\n}\n" % (NAME, "\n".join(lines))
    args = [src, NAME if rng.random() < .95 else "zz"]
    if rng.random() < .3:
        args.append(rng.choice([0, 1, 2, 5, 12]))
    return args


FUNCTIONS = {"clamp_barrier_repairs.variants": variants}
