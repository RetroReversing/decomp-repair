"""Generators for guard_counter_compare (tests/module_diff.py): `v = 0; if (n != 0) { ... while (v < n); }`, counter init before or inside the guard."""
from . import common

OPERANDS = ["n", "count", "p->len", "*q", "(u32) m", "n + 1", "f(n)", "n < 3", "a->b", "x"]


def loop(rng, v, n):
    test = rng.choice([f"{v} < {n}", f"{v} < (u32) {n}", f"({v} + 1) < {n}", f"{v} != {n}", f"{v} < other", f"{n} > {v}"])
    return rng.choice([f"do {{ {v}++; }} while ({test});", f"do {{\n            {v} += 1;\n        }} while ({test});", f"while ({test});"])


def source(rng):
    ind = "    "
    out = ["void f(s32 n, u32 count) {", f"{ind}u32 v;"]
    for _ in range(rng.randint(1, 3)):
        v = rng.choice(["v", "i", "j"])
        n = rng.choice(OPERANDS)
        cond = rng.choice([f"{n} != 0", f"{n} != 0", f"{n}", f"({n}) != 0", f"{n}  !=  0"])
        shape = rng.random()
        if shape < .55:
            out.append(f"{ind}{v} = 0;")
            out.append(f"{ind}if ({cond}) {{")
            out.append(f"{ind}{ind}foo();")
            out.append(f"{ind}{ind}{loop(rng, v, n)}")
            out.append(f"{ind}}}")
        else:
            decl = rng.choice(["u32 {0};", "s32 {0};", "unsigned int {0};", "{0};", "u8 {0};", "u32 other;"]).format(v)
            out.append(f"{ind}if ({cond}) {{")
            if rng.random() < .8:
                out.append(f"{ind}{ind}{decl}")
            out.append(f"{ind}{ind}{v} = 0;")
            out.append(f"{ind}{ind}{loop(rng, v, n)}")
            out.append(f"{ind}}}" + rng.choice(["", "", " else {\n        bar();\n    }"]))
        if rng.random() < .2:
            out.append(ind + common.c_text(rng, 4))
        if rng.random() < .05:
            out.append("#ifdef X")
    out.append("}")
    return "\n".join(out)


def variants(rng):
    args = [source(rng), rng.choice(["f"] * 19 + ["g"])]
    r = rng.random()
    if r < .1:
        args.append(rng.choice(["arm", "x86", None]))
    elif r < .5:
        args.append("mips")
    return args


FUNCTIONS = {"guard_counter_compare.variants": variants}
