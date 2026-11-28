"""Generators for preheader_order_repairs: pure setup assignments of integer locals before a loop or label."""
import importlib

_m = importlib.import_module("decomprepair.preheader_order_repairs")


def args(rng):
    clean = rng.random() < .75
    name = "f" if clean else rng.choice(["f"] * 9 + ["Foo::bar"])
    ty = rng.choice(["int", "s32", "u32", "unsigned int", "short", "s16", "char", "unsigned char"])
    names = rng.sample(["a", "b", "c", "i", "n", "p", "q"], rng.randint(3, 5))
    decls = "".join(f"    {rng.choice([ty, ty, ty, 'float', 'int *']) if (rng.random() < .12 and not clean) else ty} {v};\n" for v in names)
    if rng.random() < .15 and not clean:
        decls = decls.replace(";\n", " = 0;\n", 1)
    exprs = ["1", "0x10", "{o} * 2", "{o} + {o2}", "(s32) {o}", "{o} << 2", "-{o}", "~{o}", "arg0 + 1"] if clean else ["1", "0x10", "arg0 + 1", "{o} * 2", "{o} + {o2}", "(s32) {o}", "func", "{o} << 2", "{o} < 3", "{o}++", "foo({o})", "-{o}", "~{o}", "{o}->x", "'a'", "0xFFu"]
    stmts = []
    dests = rng.sample(names[:-1], rng.randint(2 if clean and len(names) > 2 else 1, len(names) - 1)) if len(names) > 2 else names[:1]
    if not clean and rng.random() < .1:
        dests = names[:1] * 2
    for v in dests:
        o = o2 = names[-1] if rng.random() < .8 else rng.choice(names)
        stmts.append(f"    {v} = {rng.choice(exprs).format(o=o, o2=o2)};\n")
    sep = rng.choice(["", "", "\n", "    ;\n"] if not clean else [""])
    after = rng.choice(["    for (i = 0; i < 4; i++) {\n        g();\n    }\n", "    while (a < 3) { a++; }\n", "    do { g(); } while (0);\n",
                        "loop:\n    g();\n    goto loop;\n", "    g();\n", "lbl: g();\n", "    if (a) { b = 1; }\n"])
    pre = rng.choice(["", "    if (x)\n", "    {\n"] if not clean else [""])
    if clean:
        after = rng.choice(after.split("@@")) if False else after
    src = f"void {name}(int arg0, int x) {{\n{decls}{pre}{sep.join(stmts)}{after}}}\n"
    if rng.random() < .1 and not clean:
        src = "typedef void (*cb)(int);\n" + src
    if rng.random() < .1 and not clean:
        src = "#define K 3\n" + src
    header = rng.choice(["", "", ""] if clean else ["", "", "typedef signed char s8;\ntypedef short s16;\ntypedef int s32;\n", "void func(void);\n", "typedef void (*cb)(int);\nvoid func(void);\n", "#include <x.h>\n"])
    if rng.random() < .1:
        header = header.replace("typedef", "typedef volatile", 1)
    lang = "c" if clean else rng.choice(["c"] * 9 + ["cpp", None])
    bits = 32 if clean else rng.choice([32] * 9 + [16, None])
    return [src, name if rng.random() < .95 else "g", header, lang, bits]


FUNCTIONS = {"preheader_order_repairs.variants": args}
WRAPPERS = {"preheader_order_repairs.variants": lambda s, n, h, language, bits: _m.variants(s, n, h, language=language, int_bits=bits)}
