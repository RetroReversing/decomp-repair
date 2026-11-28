"""Generators for member_store_global_load (tests/module_diff.py): runs of `(*(T *)((char *)(p) + OFF)) = E;` stores before a
read of an extern global (source or header), with stores of other bases breaking runs and offsets of every spelling."""

TYPES = ["f32", "u8", "s32", "unsigned  short", "void *", "Foo *", "unsigned", "f64", "char"]
OFFS = ["0", "4", "8", "0x10", "0x0", "00", "08", "012", "0x1F", "", "16"]
NEXT = ["if (gTargetObject != NULL) {\n    g(p);\n  }", "while (gCount > 0) { n++; }", "x = gValue;", "if (gTable[0] != 0) { g(p); }",
        "g(gTargetObject);", "if (p != NULL) { g(p); }", "y = gOther + 1;", "return;"]


def store(rng, base, ind):
    off = rng.choice(OFFS)
    plus = f" + {off}" if off else ""
    pb = rng.choice([f"({base})", base, f"( {base} )"])
    ty = rng.choice(TYPES)
    value = rng.choice(["a", "(f32) b", "1", "a + b ", "  c"])
    return f"{ind}(*(\n{ty} *)((char *){pb}{plus})) = {value};\n".replace("(*(\n", "(*(" if rng.random() < .8 else "(*(\n")


def args(rng):
    ind = rng.choice(["  ", "", "\t"])
    body = ""
    for _ in range(rng.randint(1, 3)):
        for _ in range(rng.randint(1, 3)):
            body += store(rng, rng.choice(["p", "p", "p", "q"]), ind)
        if rng.random() < .3:
            body += f"{ind}n = 1;\n"
        body += f"{ind}" + rng.choice(NEXT) + "\n"
    ext = ["extern void *gTargetObject;", "extern s32 gTable[4];", "extern s32 gCount;", "extern u8 gValue;", "extern int gOther;",
           "extern void g(void *);", "extern s32 *gptr;"]
    pool = [e for e in ext if rng.random() < .6]
    where = rng.random()
    src_ext = "\n".join(pool) + "\n" if where < .6 else ""
    header = "\n".join(pool) + "\n" if where >= .5 else ""
    src = f"{src_ext}void f(void *p, void *q, f32 a, f32 b, f32 c)\n{{\n  s32 n;\n{body}}}\n"
    return [src, "f" if rng.random() < .95 else "g", header]


FUNCTIONS = {"member_store_global_load.variants": args}
