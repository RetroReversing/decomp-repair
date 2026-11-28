"""Generators for once_flag_volatile (tests/module_diff.py): extern scalar flags tested against zero, then set."""
from . import common

NAMES = ["func_80001000", "start", "f"]
FLAGS = ["D_80002000", "started", "flag", "init", "g"]


def function(rng, name, flags):
    body = []
    for fl in flags:
        test = rng.choice(["if (%s == 0)", "if (!%s)", "if (%s != 0)", "if ( ! %s )", "if (%s == 1)"]) % fl
        setter = rng.choice(["%s = 1;", "%s = 0x1;", "%s = TRUE;", "*%s = 1;", "x.%s = 1;", "%s = y;", "%s = 2u;"]) % fl
        extra = rng.choice(["", "", "p = &%s;" % fl, "%s[0] = 1;" % fl, "q = a & %s;" % fl, "q = a && %s;" % fl])
        body.append(f"{test} {{ {setter} create(); {extra} }}" if rng.random() < .8 else f"{test} {extra}\n{setter}")
    body.append(rng.choice(["", common.c_text(rng, 3)]))
    return "void %s(void) {\n  %s\n}\n" % (name, "\n  ".join(body))


def variants(rng):
    name = rng.choice(NAMES)
    flags = rng.sample(FLAGS, rng.randint(1, 5))
    decls = []
    for fl in rng.sample(FLAGS, rng.randint(0, 5)) + flags:
        t = rng.choice(["u8", "s32", "unsigned int", "signed char", "int", "float", "unsigned  short", "long", "s64"])
        decls.append(rng.choice(["", " ", "\t"]) + f"extern {t} {fl};")
    if rng.random() < .15:
        decls.append(rng.choice(["#define %s 1", "  # define x %s"]) % rng.choice(FLAGS))
    src = "\n".join(decls) + "\n" + function(rng, name, flags)
    if rng.random() < .05:
        src = common.c_text(rng, 6)
    return [src, name]


FUNCTIONS = {"once_flag_volatile.variants": variants}
