"""Generators for loop_top_test_scope (tests/module_diff.py): loops opening with an exit test, with plain locals declared at the top."""

LOOPS = ["for (;;) {{", "while (1) {{", "while (n > 0) {{", "do {{", "for ( ; ; )  {{", "for (i = 0; i < 3; i++) {{"]
EXITS = ["if (done) break;", "if (x == 3) {{ break; }}", "if (a[i]) {{\n  break;\n}}", "if (done) return;", "k++;", "int z;\n        if (done) break;"]


def args(rng):
    locals_ = rng.sample(["i", "j", "k", "tmp", "p", "q", "n", "done", "x"], rng.randint(2, 5))
    types = {l: rng.choice(["int", "s32", "u8", "char *", "struct S *", "volatile int", "register int", "static int", "unsigned int", "int *"]) for l in locals_}
    decls = "".join(f"    {types[l]} {l};\n" if rng.random() < .93 else f"    {types[l]} {l} = 0;\n" for l in locals_)
    n = rng.randint(1, 3)
    loops = ""
    for _ in range(n):
        use = rng.sample(locals_, rng.randint(1, min(3, len(locals_))))
        stmts = "".join(f"        {u} = {u} + 1;\n" for u in use)
        indent = rng.choice(["        "] * 4 + ["", "  "])
        loops += f"    {rng.choice(LOOPS).format()}\n{indent}{rng.choice(EXITS).format()}\n{stmts}    }}" + "\n"
        if rng.random() < .3:
            loops = loops.replace("    }\n", "    } while (a);\n", 1) if "do {" in loops else loops
    if rng.random() < .25:
        loops += f"    use({rng.choice(locals_)});\n"
    if rng.random() < .1:
        decls = decls.replace("    ", "", 1)
    src = "void f(void) {\n" + decls + loops + "}\n"
    return [src, rng.choice(["f"] * 9 + ["g"])]


FUNCTIONS = {"loop_top_test_scope.variants": args}
