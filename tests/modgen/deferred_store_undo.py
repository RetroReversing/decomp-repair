"""Generators for deferred_store_undo (tests/module_diff.py): runs of `t = E;` followed by `X = t;` in the same order."""
from . import common


def cases(rng):
    import itertools
    counter = itertools.count()
    lines = ["void f(s32 *p, s32 a) {", "    s32 t0;", "    register s32 t1;", "    s32 *t2;", "    s32 t3, t4;", "    s32 t5;", "    s32 t6;", "    s32 t7;", "    s32 t8;", "    s32 t9;"]
    for _ in range(rng.randint(1, 3)):
        n = rng.randint(1, 4)
        names = [f"t{next(counter)}" for _ in range(n)]
        if rng.random() < .1:
            names = [f"t{rng.randint(0, 3)}" for _ in range(n)]
        exprs = [rng.choice(["a + 1", "p[2] * 3", "g(a)", "a << 2 ", "0", "b"]) for _ in names]
        pre = rng.choice(["    ", "    ", "\t", ""])
        for nm, e in zip(names, exprs):
            lines.append(f"{pre}{nm} = {e};")
        if rng.random() < .1:
            lines.append(rng.choice(["    h();", common.c_text(rng, 3)]))
        order = list(names)
        if rng.random() < .15:
            rng.shuffle(order)
        for k, nm in enumerate(order):
            tgt = rng.choice([f"p[{k}]", f"p[{k}] ", f"*q{k}", f"s->f{k}"])
            lines.append(f"{pre}{tgt} = {nm};")
        if rng.random() < .08:
            lines.append(f"    use({rng.choice(names)});")
    lines.append("}")
    return ["\n".join(lines), "f" if rng.random() < .95 else "x"]


FUNCTIONS = {"deferred_store_undo.variants": cases}
