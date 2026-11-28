"""Generators for shared_return_tail (tests/module_diff.py): m2c's `if (C) { A return V; } B return V;`."""


def stmt(rng):
    return rng.choice(["a += 1;", "b += 1;", "x = foo(a);", "tbl[i] = 3;", "s32 t = 2;", "L1:", "goto out;", "return 2;"] if rng.random() < .2
                      else ["a += 1;", "b += 1;", "x = foo(a);", "tbl[i] = 3;", "p->n = 0;"])


def block(rng, ind, n):
    return "\n".join(f"{ind}    {stmt(rng)}" for _ in range(n))


def source(rng):
    ind = rng.choice(["    ", "  ", "", "\t"])
    v = rng.choice(["best", "0", "-1", "- 1", "x", "best", "1"])
    v2 = v if rng.random() < .9 else "other"
    a = block(rng, ind, rng.randint(0, 3))
    b = block(rng, ind, rng.randint(0, 3))
    cond = rng.choice(["flag", "a < b", "foo(x) == 2", "!p"])
    els = "" if rng.random() > .08 else f" else {{ y = 1; }}"
    pre = "else " if rng.random() < .06 else ""
    inner = f"{pre}if ({cond}) {{\n{a}\n{ind}    return {v};\n{ind}}}{els}\n{b}\n{ind}return {v2};"
    if rng.random() < .3:
        inner = f"if (z) {{\n{ind}{inner}\n{ind}}}\n{ind}return {v};"
    return f"s32 f(s32 a, s32 b) {{\n{ind}s32 x;\n{ind}{inner}\n}}\n"


def args(rng):
    return [source(rng), rng.choice(["f"] * 9 + ["g"])]


FUNCTIONS = {"shared_return_tail.variants": args}
