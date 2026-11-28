"""Generators for counter_append_scope_repairs: two-table appends through a global counter."""
from .wave5_l_common import wrap

NAMES = ["f", "func_80001234", "append"]


def source(rng, name):
    field = rng.choice(["f"] * 8 + ["g"])
    first = rng.choice(["u8", "s16", "u32", "u8", "int", "s16", "u32", "u8 *"])
    typedefs = rng.choice(["typedef struct { %s f; u8 pad[3]; } Rec;\n", "typedef struct Tag { %s f; u8 pad[3]; } Rec;\n", "typedef struct { %s f; } Rec;\n",
                           "typedef struct { u8 pad; %s f; } Rec;\n"]) % first
    decls = typedefs + rng.choice(["extern Rec ARR1[];\n"] * 6 + ["extern Rec ARR1[4];\n", "extern Rec ARR1;\n"]) + "extern u8 ARR2[];\nextern u8 G;\n"
    stmts = []
    for _ in range(rng.randint(1, 3)):
        v1 = rng.choice(["v1", "v1 + 1", "v1", "G", "k"])
        s = "    ARR1[G].%s = %s; OFF = G * %s;\n" % (field, v1, rng.choice(["0xC", "12", "8"]))
        s += rng.choice(["    *((u8 *) (ARR2 + OFF)) = v2;\n", "    *((s32 *) (ARR2 + OFF)) = v2 + 1;\n", "    *((u8 *) (ARR2 + OTHER)) = v2;\n"] + ["    *((u8 *) (ARR2 + OFF)) = v2;\n"] * 6)
        s += rng.choice(["    G += 1;\n", "    G++;\n", "    G += 1;\n", "    G += 2;\n", "    } while (0);\n    G += 1;\n"])
        if "while (0)" in s:
            s = "    do {\n" + s
        stmts.append(s)
    body = "".join(stmts)
    if rng.random() < .1:
        body += "    x = OFF;\n"
    if rng.random() < .05:
        body = "    s32 __repair_append_count;\n" + body
    return wrap(rng, name, body, decls, "void", "s32 v1, s32 v2")


def args(rng):
    name = rng.choice(NAMES)
    return [source(rng, name if rng.random() < .96 else "other"), name]


FUNCTIONS = {"counter_append_scope_repairs.variants": args}
