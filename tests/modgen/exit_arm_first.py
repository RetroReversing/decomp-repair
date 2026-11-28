"""Generators for exit_arm_first (tests/module_diff.py)."""
NAME = "func_80001234"
CONDS = ["x == 0", "x != 0", "a < b", "a >= 3", "!(a <= b)", "x", "a && b", "(x == 0)", "f(x) > 1", "!x", "a == b || c", "x & 4"]
EXPRS = ["f(mask)", "temp_v0 + 1", "0x10", "7", "-1", "1u", "a * 2", "10L", "0xFFu", "g()"]


def arm(rng):
    return "{ %s = %s; }" % (rng.choice(["next", "done", "v"]), rng.choice(EXPRS))


def variants(rng):
    stmts = []
    for _ in range(rng.randint(0, 4)):
        k = rng.random()
        if k < .75:
            stmts.append("    if (%s) %s else %s" % (rng.choice(CONDS), arm(rng), arm(rng)))
        elif k < .85:
            stmts.append("    if (%s) %s" % (rng.choice(CONDS), arm(rng)))
        elif k < .92:
            stmts.append("    if (%s) { a = 1; b = 2; } else %s" % (rng.choice(CONDS), arm(rng)))
        else:
            stmts.append("    if (x) %s\n    else %s" % (arm(rng), arm(rng)))
    src = "void %s(void) {\n%s\n}\n" % (NAME, "\n".join(stmts))
    if rng.random() < .04:
        src = "#define K 1\n" + src
    return [src, NAME if rng.random() < .95 else "zz"]


FUNCTIONS = {"exit_arm_first.variants": variants}
