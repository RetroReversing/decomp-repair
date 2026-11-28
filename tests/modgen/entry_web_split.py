"""Generators for entry_web_split: a local assigned before the first loop and afresh inside it."""
from .wave5_l_common import wrap, noise

NAME = "func_80001234"


def make(rng):
    ty = rng.choice(["s32", "void *", "u8 *", "unsigned int", "struct Foo *", "const char *", "return", "s16"])
    v = rng.choice(["h", "h", "p"])
    body = ["    %s%s%s;" % (ty, "" if ty.endswith("*") else " ", v)]
    if rng.random() < .4:
        body.append("    s32 i;")
    body += noise(rng, rng.randint(0, 1))
    body.append("    %s = %s;" % (v, rng.choice(["init()", "0", "arg0"])))
    body.append("    setup();")
    body.append("    report(fmt, %s);" % v)
    if rng.random() < .15:
        body.append("    if (%s == 0) { }" % v)
    loop = rng.choice(["for (i = 0; i < 4; i++) {", "while (1) {", "do {", "for (;;) {"])
    inside = []
    first = rng.random()
    if first < .7:
        inside.append("        %s = %s;" % (v, rng.choice(["next()", "%s + 1" % v, "2"])))
    elif first < .85:
        inside.append("        use(%s);" % v)
    else:
        inside.append("        %s == 3;" % v)
    inside += ["    " + n for n in noise(rng, rng.randint(0, 1))]
    inside.append("        use(%s);" % v)
    close = "    }" if "do" not in loop else "    } while (0);"
    body += ["    " + loop] + inside + [close]
    if rng.random() < .12:
        body.append("    %s_entry = 0;" % v)
    return [wrap(rng, NAME, "\n".join(body)), NAME if rng.random() < .95 else "other"]


FUNCTIONS = {"entry_web_split.variants": make}
