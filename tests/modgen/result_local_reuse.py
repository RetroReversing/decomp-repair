"""Generators for result_local_reuse (tests/module_diff.py)."""
NAME = "func_80001234"


def variants(rng):
    decls = ["    s32 temp_v0;", "    s32 var_a0;", "    s32 temp_a1;", "    s32 sum;"]
    if rng.random() < .2:
        decls[1] = "    u32 var_a0;"
    if rng.random() < .1:
        decls.append("    unsigned s32 q;")
    if rng.random() < .1:
        decls.pop(rng.randrange(len(decls)))
    body = []
    if rng.random() < .9:
        body.append("    temp_v0 = f(x);")
    cond = rng.choice(["temp_v0 == 0", "temp_v0", "temp_a1 < temp_v0", "0x10 == temp_v0", "g(temp_v0) != 3"])
    arm1 = rng.choice(["var_a0 = 0x64;", "var_a0 = 1;", "var_a0 = temp_a1;"])
    arm2 = rng.choice(["var_a0 = (temp_a1 * 0x4650) / temp_v0;", "var_a0 = temp_v0 + 1;"])
    if rng.random() < .1:
        arm2 = arm2.replace("var_a0", "var_b")
    body.append("    if (%s) { %s } else { %s }" % (cond, arm1, arm2))
    if rng.random() < .8:
        body.append("    if (temp_a1 < var_a0) { var_a0 = temp_a1; }")
    body.append("    sum += var_a0;")
    for _ in range(rng.randint(0, 2)):
        body.append("    " + rng.choice(["temp_v0 = f(y);", "foo(temp_v0);", "temp_v0 == 2;", "sum = temp_v0;", "var_a0 = 0;"]))
    if rng.random() < .3:
        body.insert(0, "    var_a0 = 5;")
    if rng.random() < .3:
        body.append(body[-4 if len(body) > 3 else 0])
    src = "void %s(s32 x) {\n%s\n%s\n}\n" % (NAME, "\n".join(decls), "\n".join(body))
    if rng.random() < .04:
        src = "#define K 1\n" + src
    return [src, NAME if rng.random() < .95 else "zz"]


FUNCTIONS = {"result_local_reuse.variants": variants}
