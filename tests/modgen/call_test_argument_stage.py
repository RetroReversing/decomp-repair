"""Generators for call_test_argument_stage (tests/module_diff.py): statements with zero-test call arguments."""
from . import common

NAMES = ["update", "f", "func_80001000"]
LOADS = ["*(void **)((char *)(r) + 0xD4)", "(*(s32 *)((char *)(r) + 0x60)) & 0x2000", "*(s32 *)r", "((s32 *)r)[1]", "r->flags & 0x2000",
         "arg0 != 0", "count(r)", "x", "*p++", "r->a = 3", "*(volatile u8 *)r", "(u8) *q", "tab[i]", "*(f(r))", "sizeof(*r)"]
ZEROS = ["NULL", "0", "0U", "(void *) 0", "(void*)0", "0x0", "1"]
CALLS = ["hit", "cast", "find", "other", "if", "while", "pair", "u32"]


def arg(rng):
    r = rng.random()
    if r < .55:
        e = rng.choice(LOADS)
        z = rng.choice(ZEROS)
        a = f"{e} != {z}" if rng.random() < .8 else f"({e}) != {z}"
        return f"({a})" if rng.random() < .3 else a
    return rng.choice(["arg0", "1", "0", "&table", "arg0 + 0x24", "g(r)", "((x))"])


def stmt(rng):
    call = rng.choice(CALLS)
    args = ", ".join(arg(rng) for _ in range(rng.randint(1, 4)))
    form = rng.choice(["{c}({a});", "hit = {c}({a});", "if (({c}({a}) << 0x18) != 0) {{", "{c}({a}) {{", "}} else if ({c}({a})) {{",
                       "for (i = 0; {c}({a}); i++) {{", "x = {c}({a}, {c}({a}));", "{c}({a}); y = 1;", "{c}({a})"])
    ind = rng.choice(["    ", "  ", "\t", ""])
    return ind + form.format(c=call, a=args)


def source(rng, name):
    body = "\n".join(stmt(rng) for _ in range(rng.randint(1, 6)))
    pre = rng.choice(["", "    stagedTest0 = 1;\n", "    stagedTest1 = 2;\n"])
    head = rng.choice([f"void {name}(void *arg0)\n{{\n", f"void {name}(void *arg0) {{\n", f"void {name}(void *arg0)\n{{ \n", f"static int {name}(void)\n{{\n"])
    return f"extern int g(int);\n{head}    void *r;\n    s32 hit;\n{pre}\n{body}\n}}\n"


def variants(rng):
    name = rng.choice(NAMES)
    return [source(rng, name if rng.random() < .97 else rng.choice(["zz", ""])), name]


FUNCTIONS = {"call_test_argument_stage.variants": variants}
