"""Generators for large_switch_drafts (tests/module_diff.py): m2c-shaped switch drafts, externs and float spellings."""
import random

FUNCS = ["foo", "bar", "func_80001000", "g"]


def _switch(rng, n, nested=True):
    cases = []
    for k in range(rng.randint(1, 4)):
        label = rng.choice(["case %d" % rng.randint(0, 20), "default", "case 0x%x" % rng.randint(0, 60), "case -1", "case 'a'"])
        owner = n if rng.random() < .5 else rng.randint(1, 3)
        ind = rng.choice(["    ", "", "\t"])
        cases.append(f"{ind}{label}:{rng.choice([' ', '', '  '])}/* switch {owner} */\n        x = {k};\n        break;")
    irr = rng.choice(["", "", "; irregular"])
    return f"    switch (var_v0) {{{rng.choice([' ', '', chr(10)])}/* switch {n}{irr} */\n" + "\n".join(cases) + "\n    }"


def _extern(rng, f):
    ret = rng.choice(["s32 ", "void ", "extern s32 ", "f32 "])
    params = rng.choice(["s32, s32", "void*", "", "s32", "s32, s32, s32"])
    return f"{ret}{f}({params});{rng.choice([' ', '', chr(9)])}/* extern */"


def _call(rng, f):
    args = ", ".join(rng.choice(["a", "b", "nanf", "M2C_BITWISE(void *, fvar)", "(f32) *(ptr + 4)", "g(1, 2)", "(x)"]) for _ in range(rng.randint(0, 3)))
    return rng.choice(["    ", "    y = ", "    x = (f32) *(p + 8); "]) + f"{f}({args});"


def source(rng):
    parts = []
    for f in rng.sample(FUNCS, rng.randint(0, 3)):
        parts.append(_extern(rng, f))
    body = []
    for _ in range(rng.randint(0, 6)):
        k = rng.random()
        if k < .5:
            body.append(_switch(rng, rng.randint(1, 3)))
        elif k < .85:
            body.append(_call(rng, rng.choice(FUNCS)))
        elif k < .9:
            body.append(rng.choice(["    f64 z = (f64) *(q);", "    {", "    }", "    foo(a, nanf);", "    foo(a,\n nanf , b);"]))
        else:
            body.append("    case 2: /* switch 9 */")
    parts.append("void func(void) {\n" + "\n".join(body) + "\n}\n")
    return "\n".join(parts)


def one(rng):
    return [source(rng)]


def rewrite(rng):
    return [source(rng), "func", "", ""]


FUNCTIONS = {f"large_switch_drafts.{n}": one for n in
             ("unprototyped_externs", "cross_switch_cases", "float_loads", "placeholder_arguments", "float_pointer_arguments")}
FUNCTIONS["large_switch_drafts.rewrite"] = rewrite
