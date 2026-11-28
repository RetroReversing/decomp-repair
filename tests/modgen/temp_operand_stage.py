"""Generators for temp_operand_stage (tests/module_diff.py)."""
NAME = "func_80001234"
VARS = ["temp_v0", "temp_v1", "var_a0", "w", "r", "x"]


def variants(rng):
    stmts = []
    for _ in range(rng.randint(0, 5)):
        a, b, d = rng.choice(VARS), rng.choice(VARS), rng.choice(VARS)
        k = rng.choice(["0xFF", "255", "0xFFu", "0x1F", "7L"])
        op = rng.choice(["-", "+", "|", "^", "&", "*", "<<", ">>", "/"])
        e = rng.choice(["0x10", "temp_v0", "q + 1", "%s" % a, "z"])
        lp, rp = rng.choice([("(", ")"), ("", ""), ("( ", " )")])
        gap = rng.choice(["\n    ", " ", ""])
        stmts.append("    %s = %s%s & %s%s;%s%s = %s %s %s;" % (a, lp, b, k, rp, gap, d, a, op, e))
        if rng.random() < .5:
            stmts.append("    %s" % rng.choice(["foo(%s);" % a, "%s = 1;" % a, "%s = %s + 1;" % (a, a), "x = 2;", "if (%s == %s) { return; }" % (a, d), "%s == 3;" % a]))
    src = "void %s(void) {\n%s\n}\n" % (NAME, "\n".join(stmts))
    if rng.random() < .04:
        src = "#define K 1\n" + src
    return [src, NAME if rng.random() < .95 else "zz"]


FUNCTIONS = {"temp_operand_stage.variants": variants}
