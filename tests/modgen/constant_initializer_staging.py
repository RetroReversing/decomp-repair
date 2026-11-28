"""Generators for constant_initializer_staging.staged/inlined/variants (tests/module_diff.py): literal-initialized locals."""
TYPES = ["s32", "u32", "int", "unsigned int", "long", "s16", "u8", "unsigned", "char", "Foo", "unsigned  int"]
NUM = ["0", "1", "0x10", "255", "4u", "0x7FL", "100"]


def source(rng):
    n = rng.randint(1, 4)
    names = rng.sample(["a", "b", "c", "d", "e"], n)
    lines = []
    for nm in names:
        t = rng.choice(TYPES[:5] + TYPES) if rng.random() < .8 else "s32"
        lines.append("    %s %s = %s;" % (t, nm, rng.choice(NUM)))
    uses = []
    for nm in names:
        for _ in range(rng.randint(0, 3)):
            uses.append(rng.choice(["    f(%s);", "    x = %s + 1;", "    y = (%s);", "    if (%s) { g(); }"]) % nm)
        r = rng.random()
        if r < .06:
            uses.append("    p = &%s;" % nm)
        elif r < .12:
            uses.append("    %s = 5;" % nm)
        elif r < .16:
            uses.append("    %s++;" % nm)
        elif r < .2:
            uses.append("    s32 %s;" % nm)
        elif r < .24:
            uses.append("    z.%s = 1;" % nm)
        elif r < .27:
            uses.append("    goto %s;\n  %s:" % (nm, nm))
    if rng.random() < .3:
        lines.insert(1 if len(lines) > 1 else 0, "    g();")
    body = "\n".join(lines + uses)
    src = "void func(void)\n{\n%s\n}\n" % body
    if rng.random() < .06:
        src = "#define a 1\n" + src
    if rng.random() < .04:
        src = src.replace("f(", "__LINE__ + f(", 1)
    return src


def args(rng):
    base = "typedef int s32;\ntypedef unsigned int u32;\ntypedef short s16;\ntypedef unsigned char u8;\n"
    header = rng.choice(["", "typedef int Foo;\n", "#define b 3\n", "typedef long Foo;\n", "typedef char Foo;\n", "typedef float s32;\n"]) 
    if rng.random() < .85:
        header = base + header
    return [source(rng), "func" if rng.random() < .97 else "nope", header, rng.choice(["mips", "mips", "ppc", "x86", "", None, "arm"])]


FUNCTIONS = {"constant_initializer_staging.staged": args, "constant_initializer_staging.inlined": args,
             "constant_initializer_staging.variants": args}
