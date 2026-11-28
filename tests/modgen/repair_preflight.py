"""Generators for repair_preflight (tests/module_diff.py): prototypes, calls with the right and wrong argument counts."""
from . import common

CALLEES = ["consume", "g", "helper_80001000", "osSetIntMask"]
PARAMS = ["int", "void", "", "int, int", "s32 a, u8 *b", "int, ...", "unsigned long x, float y", "Foo x", "int a = 3", "struct S *p, int q", "int (*cb)(int, int)", "s16 a, s16 b, s16 c"]
ARGS = ["", "1", "1, 2", "a, f(b, c)", "(1, 2), 3", "x[1, 2]", "\"a,b\", 1", "'c', 2, 3", "a /* , */, b"]


def proto(rng):
    kind = rng.choice(["extern void", "static int", "void", "int *", "const char *", "u32", "Foo", "extern"])
    callee = rng.choice(CALLEES)
    return f"{kind} {callee}({rng.choice(PARAMS)});"


def header(rng):
    parts = [proto(rng) for _ in range(rng.randint(0, 4))]
    if rng.random() < .1:
        parts.insert(rng.randint(0, len(parts)), rng.choice(["#include <x.h>", "#define F 1", "#define G(a) a", "#if A\nint q;\n#endif", "class A;", "// c\n"]))
    text = "\n".join(parts)
    if rng.random() < .1:
        text += rng.choice([" int x", " /* open", "\n"])
    return text


def source(rng, name):
    stmts = []
    for _ in range(rng.randint(0, 5)):
        c = rng.choice(CALLEES + ["other"])
        if rng.random() < .1:
            stmts.append(rng.choice([f"int {c};", f"void (*{c})(int, int);", f"x = {c};"]))
        stmts.append(f"{rng.choice(['', 'x = ', '*'])}{c}({rng.choice(ARGS)});")
    pre = "\n".join(proto(rng) for _ in range(rng.randint(0, 2)))
    if rng.random() < .08:
        pre += "\n#define consume foo"
    return f"{pre}\nvoid {name}(int a) {{\n  " + "\n  ".join(stmts) + "\n}\n"


PLAIN = ["int", "void", "int, int", "s32 a, u8 *b", "unsigned long x, float y", "s16 a, s16 b, s16 c"]


def plain_header(rng):
    return "\n".join(f"extern {rng.choice(['void', 'int', 'u32'])} {c}({rng.choice(PLAIN)});" for c in rng.sample(CALLEES, rng.randint(1, 3)))


def invalid(rng):
    name = rng.choice(["f", "func_1"])
    if rng.random() < .6:
        src = "void %s(int a) {\n  " % name + "\n  ".join(f"{rng.choice(CALLEES)}({rng.choice(ARGS)});" for _ in range(rng.randint(1, 4))) + "\n}\n"
        return [src, name, plain_header(rng)]
    return [source(rng, name if rng.random() < .97 else "zz"), name, header(rng) if rng.random() < .9 else ""] if rng.random() < .9 else [source(rng, name), name]


def drop(rng):
    callee = rng.choice(CALLEES)
    args = rng.choice(ARGS) if rng.random() < .85 else rng.choice(["consume, 1", "F", "G"])
    a = [source(rng, "f"), callee, args]
    if rng.random() < .8:
        a.append(header(rng))
    return a


def arguments(rng):
    return [rng.choice(ARGS + ["", "  ", "a, (b, c), [1, 2], {3, 4}", "f(a,", ")(,"])]


def clean(rng):
    return [common.c_text(rng, 18) + rng.choice(["", " // x", " /* y */ \"s,\" 'c'", "\"unterminated"])]


FUNCTIONS = {"repair_preflight.invalid_call": invalid, "repair_preflight.drop_argument_allowed": drop,
             "repair_preflight.arguments": arguments, "repair_preflight.clean": clean}
