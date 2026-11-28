"""Generators for narrow_call_result_stage (tests/module_diff.py): calls whose argument is a narrow call result in arithmetic."""
from . import common

CALLEES = ["put", "set_value", "func_80001000", "if", "sub_x"]
GETS = ["get", "read_half", "func_80002000"]
OPS = ["-", "+", "&", "|", "^", "- -", "+=", "-=", "*"]
RESTS = ["x", "1", "0x10", "y->z", "(a + b)", "a + b", "foo(3)", "a = 2", "d[1]", "x ", "a - b", "i++", "(s16) k", "a * b"]
ARGS = ["p", "0", "q + 1", "bar(1)", "a, b", "arr[1]", "(u8) z"]


def arg(rng):
    get = rng.choice(GETS)
    inner = f"{get}({rng.choice(['p', 'p', 'p', 'p, 1', 'f(p)', '(s32) p', 'a = 1', ''])}) {rng.choice(OPS[:4] * 3 + OPS)} {rng.choice(RESTS[:5] * 3 + RESTS)}"
    r = rng.random()
    if r < .3:
        return f"(s16) ({inner})"
    if r < .5:
        return inner
    if r < .65:
        return f"({inner})"
    if r < .75:
        return f"(u8) (({inner}))"
    if r < .8:
        return f"(s32) {get}(p)"
    if r < .85:
        return f"(s16) ({inner}) + 1"
    return rng.choice(ARGS)


def statement(rng):
    args = [rng.choice(ARGS) if rng.random() < .8 else "p" for _ in range(rng.randint(0, 2))]
    args.insert(rng.randint(0, len(args)), arg(rng))
    ind = rng.choice(["    ", "    ", "\t", ""])
    tail = rng.choice([";"] * 8 + ["", " ;", " + 1;"])
    return f"{ind}{rng.choice(CALLEES[:3] * 3 + CALLEES)}({', '.join(args)}){tail}"


def source(rng):
    out = ["void f(void) {"]
    for _ in range(rng.randint(1, 5)):
        out.append(statement(rng))
        if rng.random() < .2:
            out.append(rng.choice(["    if (c)", "    x = 1;", "    {", "    }", "    while (1)", "    staged_result = 0;", common.c_text(rng, 3)]))
    out.append("}")
    return "\n".join(out)


def header(rng):
    return rng.choice(["s16 get(s32 a);", "s16 get(s32 a);\nu8 read_half(void *);\nshort func_80002000();", "s16 get(s32);\nu8 read_half(void *);", "short func_80002000();\nint put();", "", "s32 get(void);\nchar func_80001000();", "u16 sub_x(int a);", "s16 get(s32 a);", "s16 get(s32);\nu8 read_half(void *);", "short func_80002000();\nint put();", "s32 get(void);\nchar func_80001000();", "u16 sub_x(int a);"])


def variants(rng):
    src = source(rng)
    if rng.random() < .05:
        src += "\ns16 get(s32 a) { return 0; }\n"
    return [src, rng.choice(["f"] * 6 + ["get", "func_80002000"]), header(rng) if rng.random() < .9 else ""]


FUNCTIONS = {"narrow_call_result_stage.variants": variants}
