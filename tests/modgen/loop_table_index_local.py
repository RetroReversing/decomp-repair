"""Generators for loop_table_index_local: m2c's `*((u8 *) (((char *) (&D)) + EXPR))` reads inside and outside loops."""
NAME = "func_80001234"
EXPRS = ["layer * 0xA0", "i * 4", "i", "(a + b) * 2", "foo(i)", "i++", "x = 3", "n << 2", "i + 1", "0x10", "(layer * 0xA0) + 4"]


def read(rng, sym="D_80001000"):
    return f"*((u8 *) (((char *) (&{sym})) + ({rng.choice(EXPRS)})))" if rng.random() < .5 else \
        f"*((u16 *) (((char *) (&{sym})) + {rng.choice(EXPRS)}))"


def args(rng):
    stmts = []
    for _ in range(rng.randint(1, 4)):
        r = read(rng, rng.choice(["D_80001000", "D_80001000", "D_80002000"]))
        stmts.append(rng.choice([f"x = {r};", f"foo({r}, 1);", f"if ({r} != 0) {{ y = 1; }}", f"else x = {r};", f"x = {r} + {r};", f"return {r};"]))
    body = "\n        ".join(stmts)
    loop = rng.choice(["for (i = 0; i < 4; i++)", "while (i < 4)", "do", "if (i)", "for (;;)", "switch (i)"])
    tail = " while (i < 3);" if loop == "do" else ""
    outside = f"    z = {read(rng)};\n" if rng.random() < .3 else ""
    local = "    s32 __index_D_80001000;\n" if rng.random() < .05 else ""
    src = f"void {NAME}(int i) {{\n    int x;\n{local}{outside}    {loop} {{\n        {body}\n    }}{tail}\n}}\n"
    return [src, rng.choice([NAME] * 15 + ["zz"])]


FUNCTIONS = {"loop_table_index_local.variants": args}
