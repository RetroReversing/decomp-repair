"""Generators for post_loop_copy (tests/module_diff.py): a call-free loop followed by a statement reading an integer local."""
from .wave5_l_common import wrap, noise

NAME = "func_80001234"


def make(rng):
    v = rng.choice(["slot", "var_s5", "id"])
    body = ["    %s %s;" % (rng.choice(["s32", "int", "u8", "unsigned int", "s16"]), v), "    s32 i;", "    s32 n;"]
    if rng.random() < .1:
        body.append("    s32 *q = &%s;" % v)
    body.append("    %s = arg0;" % v)
    inner = rng.choice(["n += i;", "n = foo(i);", "n += %s;" % v, "i++;", "%s++;" % v if rng.random() < .3 else "n++;"])
    kind = rng.choice(["do", "while", "for", "label", "do"])
    if kind == "do":
        body.append("    do {\n        %s\n    } while (i < 4);" % inner)
    elif kind == "while":
        body.append("    while (i < 4) {\n        %s\n    }" % inner)
    elif kind == "for":
        body.append("    for (i = 0; i < 4; i++) {\n        %s\n    }" % inner)
    else:
        body.append("loop:\n    %s\n    if (i) {\n        goto loop;\n    }" % inner)
    body.append("    " + rng.choice(["*(gTable + %s * 0xFF8) = id;" % v, "x = %s + 1;" % v, "%s = 3;" % v, "%s++;" % v, "y = %s * %s;" % (v, v),
                                      "if (%s) { z = 1; }" % v, "return %s;" % v, "foo(%s);" % v, "n = 2;", "{ x = %s; }" % v]))
    body += noise(rng, rng.randint(0, 2))
    src = wrap(rng, NAME, "\n".join(body))
    if rng.random() < .1:
        src = src.replace("arg0", v + "_copy", 1)
    return [src, NAME if rng.random() < .95 else "other"]


FUNCTIONS = {"post_loop_copy.variants": make}
