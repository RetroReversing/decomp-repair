"""Generators for range_bound_locals (tests/module_diff.py): `if ((s16) (w + 0xC000) < x && x < (s16) (0x4000 - w))`."""


def bound(rng, x):
    t = rng.choice(["s16", "s16", "s16", "s16", "s8", "u8", "int"])
    e = rng.choice(["w + 0xC000", "0x4000 - w", "w", "w - 1", "w + 0xC000", "0x4000 - w", "(w)", "p->v + 1", "M2C_FIELD(p, s32 *, 4) - w"] * 3 + ["f(w)", "w = 1", "a ? b : c"])
    return rng.choice([f"({t}) ({e})"] * 4 + [f"({t}) {e.split()[0]}", f"({t})({e})", f"({t}) (({e}))", e])


def args(rng):
    x = rng.choice(["x", "pos"])
    lo, hi = bound(rng, x), bound(rng, x)
    join = rng.choice(["&&"] * 6 + ["||", "&& y &&"])
    r1 = rng.choice(["<", "<=", ">"])
    r2 = rng.choice(["<", ">=", "<", ">"])
    cond = rng.choice([f"{lo} {r1} {x} {join} {x} {r2} {hi}", f"({lo} {r1} {x}) {join} ({x} {r2} {hi})", f"{x} {r1} {lo} {join} {hi} {r2} {x}",
                       f"{lo} {r1} {x} {join} {hi} {r2} z", f"{lo} {r1} {x} && {x} < {hi} && q"])
    pre = rng.choice([""] * 8 + ["    range_low = 0;\n", "    volatile int v;\n"])
    ifs = [f"    if ({cond}) {{ ok = 1; }}" for _ in range(rng.randint(1, 3))]
    src = f"void f(s16 w, s16 {x}) {{\n    int ok;\n{pre}" + "\n".join(ifs) + "\n}\n"
    return [src, "f" if rng.random() < .95 else "zz"]


FUNCTIONS = {"range_bound_locals.variants": args}
