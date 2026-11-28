"""Generators for else_if_arm_swap (tests/module_diff.py): two-armed `if (L op R) { A } else { B }` chains (including `else if`), with calls in the
operands and the refusals (`&&`, `||`, `!`, a missing else, an unbraced else, empty operands, unbalanced braces)."""
NAME = "func_80001234"
OPS = ["<", "<=", ">", ">=", "==", "!="]
OPERANDS = ["a", "h - 1", "t", "f(x, 1)", "arr[2]", "x + 1", "(s32) y", "0", "p->q", "g(1) + 2", ""]


def arm(rng, ind):
    return rng.choice([f"\n{ind}    v = t;\n{ind}", f"\n{ind}    v = t + 1 - h;\n{ind}", " g(); ", f"\n{ind}    {{ x = 1; }}\n{ind}", ""])


def cond(rng):
    c = f"{rng.choice(OPERANDS)} {rng.choice(OPS)} {rng.choice(OPERANDS)}"
    if rng.random() < .1:
        c = rng.choice(["a && b", "a < b || c", "!a", "!(a < b)", "a = b", "a < b < c"])
    return c


def variants(rng):
    ind = rng.choice(["    ", "  "])
    chain = f"{ind}if ({cond(rng)}) {{{arm(rng, ind)}}}"
    for _ in range(rng.choice([1, 1, 2])):
        r = rng.random()
        if r < .8:
            chain += f" else if ({cond(rng)}) {{{arm(rng, ind)}}}"
        else:
            break
    r = rng.random()
    if r < .85:
        chain += f" else {{{arm(rng, ind)}}}"
    elif r < .92:
        chain += f"\n{ind}else v = 0;"
    chain += "\n"
    if rng.random() < .1:
        chain += f"{ind}if (u < w) {{ a(); }}\n"
    src = f"void {NAME}(void) {{\n{chain}}}\n"
    if rng.random() < .04:
        src = src[:-3]
    if rng.random() < .04:
        src = "#define A 1\n" + src
    return [src, NAME if rng.random() < .96 else "zz"]


FUNCTIONS = {"else_if_arm_swap.variants": variants}
