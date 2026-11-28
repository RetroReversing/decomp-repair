"""Generators for reassigned_local_inline (tests/module_diff.py): m2c-style bodies with a local assigned from parameters,
read by the next statement (an `if` or a plain statement) and assigned again, with loops, gotos and calls as spoilers."""
import random
from .wave3_m_common import func

VARS = ["id", "v", "temp_v0", "x", "idx"]
PARAMS = ["arg0", "arg1", "t1", "t2"]
EXPRS = ["(u8) {p}", "{p} + 1", "{p} * 2", "{p} & 0xFF", "({p} + {q}) >> 2", "{q}", "foo({p})", "*ptr", "D_80001000[{p}]", "&{p}", "{p}++",
         "{p} == 1", "(s16) {p}", "{p} - {q}", "{v} + 1", "0x10", "-{p}"]
USES = ["if ({v} == 25 || {q} > 3) {{\n        return 0;\n    }}", "if ({q} | ({v} == 25)) return 0;", "foo({v} + 1);", "if ({v}) {{ foo(1); }}", "{q} = {v} + 1;",
        "bar({v});", "{q} = {v};", "if ({v} == 3) {{\n        {p} = 2;\n    }}", "{q} += {v};"]
LATER = ["{v} = (u8) {p};", "{v} = 5;", "{v} = {p} + 3;", "{v} = (u8) {p};", "{v} = 5;", "", "{v} += 1;", "bar({v});", "{q} = {v};", "{v}++;", ""]


def variants(rng):
    v, p, q = rng.choice(VARS), rng.choice(PARAMS), rng.choice(PARAMS)
    if q == p:
        q = "t2"
    fmt = lambda t: t.format(v=v, p=p, q=q)  # noqa: E731
    decl = f"    {rng.choice(['u8', 's32', 'u32', 'int', 'unsigned int', 's16'])} {v};\n" if rng.random() < .9 else ""
    for extra in ("t1", "t2"):
        if rng.random() < .9:
            decl += f"    {rng.choice(['s32', 'u8'])} {extra};\n"
    body = decl
    if rng.random() < .3:
        body += "    " + rng.choice(["foo();", "temp = 1;", "while (x) {\n        y++;\n    }"]) + "\n"
    body += f"    {v} = {fmt(rng.choice(EXPRS))};\n"
    if rng.random() < .15:
        body += rng.choice(["    {\n", "    foo();\n"])
    body += "    " + fmt(rng.choice(USES)) + "\n"
    if rng.random() < .15:
        body += "    " + rng.choice(["while (a) {\n        ", "do {\n        ", "for (;;) {\n        ", "L1:\n    "]) + fmt(rng.choice(LATER)) + "\n"
        body += "    " + rng.choice(["}", "} while (0);", "} while (n);", "goto L1;"]) + "\n"
    later = fmt(rng.choice(LATER))
    if later:
        body += "    " + later + "\n"
    if rng.random() < .25:
        body += f"    {v} = {fmt(rng.choice(EXPRS))};\n    " + fmt(rng.choice(USES)) + "\n"
    if rng.random() < .1:
        body = body.replace(" = ", " = volatile ", 1)
    body += rng.choice(["    return 0;", "", "    return " + v + ";"])
    name = "func_80001234" if rng.random() < .97 else "nothere"
    if rng.random() < .8:
        head = rng.choice(["s32 %s(s32 arg0, s32 arg1) {", "void %s(s32 arg0, s32 arg1)\n{", "static s32 %s(u8 arg0, s32 arg1) {"]) % "func_80001234"
        return [head + "\n" + body + "\n}\n", name]
    return [func(rng, body), name]


FUNCTIONS = {"reassigned_local_inline.variants": variants}
