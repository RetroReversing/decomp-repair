"""Generators for store_across_step (tests/module_diff.py)."""
NAME = "func_80001234"
PTRS = ["p", "q", "out", "dst"]


def stmt(rng):
    p = rng.choice(PTRS)
    v = rng.choice(["x", "0", "c + 1", "*s", "foo(1)", "%s[0]" % p, "-1", "a * b", "y++"])
    k = rng.random()
    step = rng.choice(["%s++" % p, "++%s" % p, "%s += 1" % p, "%s+=1" % p])
    gap = rng.choice([" ", "\n    ", ""])
    if k < .3:
        return "    %s;%s*%s = %s;" % (step, gap, p if rng.random() < .9 else "q", v)
    if k < .55:
        return "    %s[1] = %s;%s%s;" % (p, v, gap, rng.choice(["%s++" % p, "++%s" % p, "%s += 1" % p, "q++"]))
    if k < .65:
        return "    %s;%s*%s == %s;" % (step, gap, p, v)
    if k < .75:
        return "    %s;\n    *%s = %s;" % (step, p, v)
    if k < .85:
        return "    *%s = %s;" % (p, v)
    return "    %s %s= %s;" % (rng.choice(["x", "y"]), rng.choice(["+", ""]), v)


def variants(rng):
    stmts = [stmt(rng) for _ in range(rng.randint(0, 5))]
    src = "void %s(u8 *p) {\n%s\n}\n" % (NAME, "\n".join(stmts))
    if rng.random() < .1:
        src = "void pre(u8 *p) {\n" + stmt(rng) + "\n}\n" + src
    if rng.random() < .04:
        src = "#define K 1\n" + src
    return [src, NAME if rng.random() < .95 else "zz"]


FUNCTIONS = {"store_across_step.variants": variants}
