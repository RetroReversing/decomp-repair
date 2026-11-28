"""Generators for narrow_test_share_repairs: two reads of `(s8) x` in one function, with the things that block it between."""


def read(rng, v, ty):
    return rng.choice([f"if (({ty}) {v} == 0) {{ a(); }}", f"if (({ty}){v} != 0) {{ b(); }}", f"y = ({ty})  {v};", f"z = ({ty}) {v}[1];",
                       f"w = ({ty}) {v}->q;", f"k = ({ty}) {v}(1);"])


def between(rng, v):
    return rng.choice(["", "    use(1);", f"    {v} = 3;", f"    {v} += 1;", f"    {v}++;", f"    h(&{v});", "    goto out;", "    return;",
                       "    case 1: break;", "  lab: x();", "    { q(); }", "    }", "    if (c) {", f"    w = {v} == 3;"])


def source(rng):
    v = rng.choice(["flag", "x"])
    t1 = rng.choice(["s8", "s8", "s16", "signed char", "char", "short", "signed   short"])
    t2 = t1 if rng.random() < .85 else rng.choice(["s8", "s16"])
    decls = rng.choice(["    int a1;\n", "    int a1, b1;\n    u8 buf[4];\n", "", "    struct { int a; } s;\n", "    int c = 3;\n", "    return;\n"])
    mid = "\n".join(between(rng, v) for _ in range(rng.randint(0, 3)))
    third = ""
    if rng.random() < .3:
        third = "\n    " + read(rng, v, t1)
    pre = rng.choice(["", "    p();", "    if (c)", "    for (;;)"])
    return (f"void f(int {v}, int c) {{\n{decls}{pre}\n    {read(rng, v, t1)}\n{mid}\n    {read(rng, v, t2)}{third}\n}}\n")


def args(rng):
    return [source(rng), rng.choice(["f"] * 9 + ["z"])]


FUNCTIONS = {"narrow_test_share_repairs.variants": args}
