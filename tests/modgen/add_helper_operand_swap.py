"""Generators for add_helper_operand_swap (tests/module_diff.py): m2c's inline add helpers and their calls."""


def helper(rng, name):
    kw = rng.choice(["inline", "static inline", "inline static", "static"])
    t0, t1 = rng.choice([("s32", "s32"), ("s32", "s32"), ("u8 *", "s32"), ("f32", "int"), ("unsigned int", "unsigned int")])
    a0, a1 = rng.choice([("arg0", "arg1"), ("a", "b"), ("a", "a")])
    l, r = rng.choice([(a0, a1), (a1, a0), (a0, a0), (a0, "c")])
    ret = rng.choice(["s32", "int", "u8 *"])
    return f"{kw} {ret} {name}({t0} {a0}, {t1} {a1}) {{ return {l} + {r}; }}\n"


def call(rng, name):
    arg = lambda: rng.choice(["x", "p->a", "f(1, 2)", "(a + b)", "arr[i]", "g(x)[1]", "0x10"])
    n = rng.choice([2, 2, 2, 2, 1, 3])
    return f"{rng.choice(['y = ', 'z += ', ''])}{name}({', '.join(arg() for _ in range(n))});"


def source(rng):
    names = rng.sample(["inline_fn23", "add2", "addh"], rng.randint(1, 2))
    helpers = "".join(helper(rng, n) for n in names)
    if rng.random() < .1:
        helpers += helper(rng, names[0])
    body = "\n    ".join(call(rng, rng.choice(names)) for _ in range(rng.randint(0, 4)))
    return f"{helpers}\nvoid f(int x) {{\n    {body}\n}}\n"


def args(rng):
    return [source(rng), rng.choice(["f"] * 9 + ["g"]), rng.choice(["", "", "extern int y;"])]


FUNCTIONS = {"add_helper_operand_swap.variants": args}
