"""Generators for mutable_parameter_local (tests/module_diff.py)."""
NAME = "func_80001234"
KINDS = ["Foo *", "const Foo *", "struct Bar *", "u8 *", "volatile Foo *", "s32", "const struct Foo *", "Foo*"]


def variants(rng):
    names = rng.sample(["p", "node", "list", "arg0", "cur", "head"], rng.randint(1, 3))
    kinds = [rng.choice(KINDS) for _ in names]
    params = ", ".join(k + (" " if not k.endswith("*") else "") + n if rng.random() < .8 else k + n for k, n in zip(kinds, names))
    if rng.random() < .05:
        params = ""
    decls = []
    for _ in range(rng.randint(0, 3)):
        decls.append(rng.choice(["    s32 i;", "    u8 *q = 0;", "    s32 a, b = 1;", "    f32 f = 1.5f;", "    struct Foo *t;", "    s32 *x, *y;", "    Foo z = arg;"]))
    stmts = []
    for n in names:
        k = rng.random()
        if k < .6:
            stmts.append("    %s = %s->next;" % (n, n))
        elif k < .75:
            stmts.append("    %s == 0;" % n)
        elif k < .85:
            stmts.append("    foo(&%s);" % n)
        else:
            stmts.append("    %s = %s->next;" % (n, n))
    loop = rng.choice(["while (%s) {" % names[0], "for (;;) {", "do {", "if (1) {", "{"])
    if rng.random() < .1:
        stmts.append("    goto out;")
    body = "\n".join(decls) + "\n" + loop + "\n" + "\n".join(stmts) + "\n}\n"
    if rng.random() < .05:
        body = "#define Z 1\n" + body
    header = rng.choice(["", "", "", "int %sInput;" % names[0]])
    src = "void %s(%s) {\n%s}\n" % (NAME, params, body)
    return [src, NAME if rng.random() < .95 else "zz", header]


FUNCTIONS = {"mutable_parameter_local.variants": variants}
