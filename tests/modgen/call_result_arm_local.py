"""Generators for call_result_arm_local (tests/module_diff.py): `v = make(0); ... if (v != NULL) { link(v); v->x = 1; }`."""
NAME = "func_80001234"


def arm(rng, v):
    lines = []
    for _ in range(rng.randint(0, 4)):
        lines.append("        " + rng.choice(["link(%s);", "%s->x = 1;", "foo(%s, 2);", "*((void **) (rec + 0x514)) = %s;", "x = %s == 3;", "%s->a.b = %s;", "y = z.%s;",
                                               "link(%s);", "%s->x = 1;", "foo(%s, 2);", "*((void **) (rec + 0x514)) = %s;", "x = %s == 3;"] * 3 + ["bar(&%s);", "%s = baz();", "%s += 1;"]).replace("%s", v))
    return "\n".join(lines)


def make(rng):
    v = rng.choice(["temp_v0", "p", "obj"])
    decl = rng.choice(["    void *%s;", "    u8 *%s;", "    const char **%s;", "    u8 *%s;", "    void *%s;", "    s32 %s;", "\tstruct Foo *%s;", "    int  *  %s;"]) % v
    pre = rng.choice(["    %s = make(0);", "    %s = make(0);", "    %s = 5;", "    foo(1); bar(2); baz(3); q(4);\n    %s = make(1);", "    x = %s;"]) % v
    cond = rng.choice(["if (%s != NULL) {", "if (%s) {", "if (%s != 0) {", "if ( %s ) {"]) % v
    filler = "\n".join("    x%d = %d;" % (i, i) for i in range(rng.choice([0, 0, 1, 5, 40])))
    mid = rng.choice(["", "    *((void **) (rec + 0x514)) = %s;" % v, "    a; b; c; d; e;"])
    tail = rng.choice(["", "    other(%s);" % v, "    if (%s) {\n        z();\n    }" % v])
    body = "\n".join(x for x in [decl, "    s32 q;", pre, mid, filler, "    " + cond, arm(rng, v), "    }", tail] if x)
    if rng.random() < .05:
        body = body.replace("    s32 q;", "    s32 %s_arm;" % v)
    if rng.random() < .05:
        body = "#if 1\n" + body + "\n#endif"
    if rng.random() < .05:
        body = body.replace("link(", "/* c */ link(")
    pre_c = rng.choice(["", "", "extern int g;\n"])
    src = "%svoid %s(void *rec) {\n%s\n}\n" % (pre_c, NAME, body)
    if rng.random() < .03:
        src = src[:-3]
    return [src, NAME if rng.random() < .95 else "other"]


FUNCTIONS = {"call_result_arm_local.variants": make}
