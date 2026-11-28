"""Generators for global_store_forward (tests/module_diff.py): m2c drafts with temporaries stored to externs."""

GT = ["u32", "s8", "s16", "u8", "char", "short", "signed char", "s32", "f32"]
EXPR = ["1 << f(p)", "1 << D_G0", "arg0 + 1", "M2C_FIELD(arg0, s32 *, 4)", "x & 0xFF", "g0 + 2", "temp_a + 1", "0"]


def variants(rng):
    ng = rng.randint(1, 3)
    gnames = ["D_G%d" % i for i in range(ng)]
    tnames = rng.sample(["temp_a", "temp_b", "temp_v0", "temp_v1"], rng.randint(1, 3))
    externs = "".join("extern %s %s;\n" % (rng.choice(GT), g) for g in gnames if rng.random() < .95)
    if rng.random() < .1:
        externs += "extern %s %s;\n" % (rng.choice(GT), rng.choice(gnames))
    decls = "".join("    %s %s;\n" % (rng.choice(["s32", "u8", "u32", "void *"]), t) for t in tnames if rng.random() < .85)
    ind = rng.choice(["    ", "    ", "  ", "\t"])
    lines = []
    for t in tnames:
        g = rng.choice(gnames)
        lines.append("%s%s = %s;" % (ind, t, rng.choice(EXPR) if rng.random() < .9 else "%s + 1" % g))
        for _ in range(rng.randint(0, 2)):
            lines.append(rng.choice(["%sx = 3;", "%scall(1);", "%s%s = 5;" % ("%s", g)]) % ind)
        if rng.random() < .95:
            lines.append("%s%s = %s;" % (ind, g, t))
        use = rng.randint(0, 2)
        for _ in range(use):
            lines.append(rng.choice(["%sif (arg1 & {t}) {{ y = 1; }}", "%s*q |= {t};", "%sz = {t} + 1;", "%sw = &{t};", "%s{t}++;", "%s{t} += 2;"]).format(t=t) % ind)
        if rng.random() < .25:
            lines.append("%s%s = %s;  /* again */" % (ind, t, rng.choice(["0", "%s + 1" % t, "7"])))
        if rng.random() < .1:
            lines.append("%s%s = %s; // x" % (ind, rng.choice(gnames), t))
    if rng.random() < .5:
        rng.shuffle(lines)
    body = decls + "\n".join(lines) + "\n"
    junk = rng.choice(["", "/* extern s32 D_G0; */\n", "static int k;\n"])
    src = externs + junk + "void f(void *arg0, s32 arg1) {\n" + body + "}\n"
    return [src, "f" if rng.random() < .97 else "g"]


FUNCTIONS = {"global_store_forward.variants": variants}
