"""Generators for guarded_do_for_repairs (tests/module_diff.py): m2c's guarded do/while loops with and without a counter step, continue and goto."""
from .wave5_l_common import wrap

NAME = "func_80001234"


def loop(rng, depth=0):
    i, n = rng.choice([("i", "n"), ("var_s0", "arg1"), ("p", "q")])
    cond = rng.choice([f"{i} < {n}", f"{i} < {n} && x", f"({i} < {n})", f"{n} > {i}", f"x != 0", f"{i}<{n}"])
    cond2 = cond if rng.random() > .12 else cond.replace("<", "<=")
    if rng.random() < .1:
        cond2 = " " + cond.replace(" ", "  ") + " "
    stepline = rng.choice([f"{i}++;", f"++{i};", f"{i} += 1;", f"{i} = {i} + 1;", f"{i} += 2;", f"p->{i}++;", f"{i}--;", f"{i}++ ;", f"x{i}++;"])
    inner = [rng.choice(["foo(i);", "a[i] = 0;", "bar();", "y = y + 1;"]) for _ in range(rng.randint(0, 2))]
    if rng.random() < .1:
        inner.append(rng.choice(["continue;", "goto out;", "if (z) { continue; }"]))
    if rng.random() < .1:
        inner.append("/* c */")
    if depth == 0 and rng.random() < .25:
        inner.append(loop(rng, 1))
    tail = [stepline] if rng.random() > .08 else []
    body = "\n".join("        " + x for x in inner + tail)
    guard = rng.choice([f"    if ({cond}) {{\n        do {{\n{body}\n        }} while ({cond2});\n    }}",
                        f"    if ({cond}) {{ do {{\n{body}\n        }} while ({cond2}); }}",
                        f"    if ({cond}) {{\n        do {{\n{body}\n        }} while ({cond2})\n    }}",
                        f"    if ({cond}) do {{\n{body}\n        }} while ({cond2});"])
    return guard


def variants(rng):
    parts = [loop(rng) for _ in range(rng.randint(1, 4))]
    src = wrap(rng, NAME, "\n    y = 0;\n".join(parts), "", "void", "s32 arg1")
    return [src, NAME if rng.random() > .03 else "zz"]


FUNCTIONS = {"guarded_do_for_repairs.variants": variants}
