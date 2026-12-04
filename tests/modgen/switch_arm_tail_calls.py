"""Generators for switch_arm_tail_calls (tests/module_diff.py): m2c switches whose arms assign a shared call's arguments."""
from .common import mutate


def arm(rng, k, names):
    parts = []
    if rng.random() < .8:
        parts.append(f"first(&{rng.choice('ACE')}{k}, x);")
    for n in names:
        if rng.random() < .85:
            val = rng.choice([f"&B{k}", "x", f"{k}", f"x + {k}", "y & 0xFF", f"(s32) x", f"D{k}", f"-{k}"])
            parts.append(f"{n} = {val};")
    if rng.random() < .25:
        parts.append(f"t = x & 0xFF; use(t); other(t);")
    if rng.random() < .15:
        parts.append(f"use({rng.choice(names)});")
    tail = rng.choice(["break;", "break;", "break;", "break;", ""])
    return "case %d: %s %s" % (k, " ".join(parts), tail)


def args(rng):
    names = rng.choice([["a", "b"], ["a"], ["a", "b", "c"]])
    n = rng.randint(1, 4)
    arms = " ".join(arm(rng, k, names) for k in range(n))
    if rng.random() < .3:
        arms += " default: " + rng.choice(["break;", "a = 0; break;", ""])
    callargs = ", ".join(names + rng.choice([[], ["rest"], ["1"], ["x", "z"]]))
    func = rng.choice(["second"] * 8 + ["if", "return"])
    decls = "s32 a, b, c; u8 t; " if rng.random() < .8 else ""
    src = f"void f(s32 k, s32 x, s32 y) {{ {decls}switch (k) {{ {arms} }} {func}({callargs}); tail(); }}\n"
    src = mutate(rng, src, [("break;", "return;"), ("case 1", "case 1: case 5"), ("switch (k)", "switch (k + 1)"), ("second(", "second ("),
                            ("a = ", "a += "), ("tail();", "a = 3;"), ("{ s32", "{ volatile s32"), ("&B0", "&B0 + 1"),
                            ("break; case", "break; label: case"), ("t = ", "t = a = ")])
    return [src, rng.choice(["f"] * 9 + ["g"])]


FUNCTIONS = {"switch_arm_tail_calls.variants": args}
