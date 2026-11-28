"""Generators for measured_loop_search_target: a linked-list search loop with an invariant `(a + b)` and the matching assembly rows."""
from .wave5_l_common import wrap

NAME = "func_80001234"


def rows(rng):
    node, s, a, b, tmp, val = rng.sample(["$a0", "$a1", "$v0", "$v1", "$t0", "$t1", "$t2", "$s0"], 6)
    a2, b2 = (a, b) if rng.random() < .93 else (b, "$t9")
    left = ["beqz %s, .L8000%d" % (node, rng.randint(1, 9)), "nop", "addu %s, %s, %s" % (s, a, b), "lw %s, 4(%s)" % (tmp, node), "lw %s, 0(%s)" % (val, tmp),
            "beq %s, %s, .L80001000" % (val, s)]
    right = [left[0], "nop", "lw %s, 4(%s)" % (tmp, node), "lw %s, 0(%s)" % (val, tmp), "addu %s, %s, %s" % (s, a2, b2), "beq %s, %s, .L80001000" % (val, s)]
    if rng.random() < .08:
        right[5] = "bne %s, %s, .L80001000" % (val, s)
    if rng.random() < .05:
        left[1] = "move $v0, $v1"
    out = [(" ", "addiu $sp, $sp, -8", "addiu $sp, $sp, -8") for _ in range(rng.randint(0, 3))]
    for k, l in enumerate(left):
        out.append(("|", l, ""))
    for r in right:
        out.append(("|", "", r))
    if rng.random() < .15:
        out = [("|", x, y) for _, x, y in out] + [(" ", "", "")]
    if rng.random() < .08:
        out = []
    return out


def source(rng, name):
    n, a, b = "node", rng.choice(["x"] * 9 + ["xs"]), rng.choice(["y"] * 9 + ["ys"])
    ta, tb = rng.choice(["s32", "s32", "u32", "int"]), rng.choice(["s32", "u32", "s32", "int"] * 5 + ["float"])
    cond = rng.choice(["M2C_FIELD(M2C_FIELD(%s, void **, 4), s32 *, 0) != (%s + %s)", "*(s32 *)(%s) != (%s + %s)", "*(s32 *)(%s) != (%s + %s)", "g(%s) != (%s + %s)"]) % (n, a, b)
    extra = rng.choice([""] * 8 + ["%s = 1;" % a, "%s++;" % b, "if (n) { n = 0; }", "(%s + %s);" % (b, a)])
    body = "    %s %s;\n    %s %s;\n    s32 *node;\n" % (ta, a, tb, b)
    body += "    if (%s != NULL) {\n%s:\n        if (%s) {\n            %s\n            %s = M2C_FIELD(%s, void **, 8);\n            goto loop;\n        }\n    }\n" % (
        n, "loop", cond, extra, n, n)
    if rng.random() < .1:
        body += "    goto loop;\n"
    if rng.random() < .05:
        body = "    volatile s32 v;\n" + body
    return wrap(rng, name, body, "")


def make(rng):
    header = rng.choice([""] * 12 + ["#define x 1\n", "#define y(a) a\n", "int __repair_search_target;\n"])
    return [source(rng, NAME if rng.random() < .97 else "other"), NAME, header, rows(rng)]


FUNCTIONS = {"measured_loop_search_target.variants": make}
