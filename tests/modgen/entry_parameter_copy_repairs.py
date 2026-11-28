"""Generators for entry_parameter_copy_repairs (tests/module_diff.py): functions with scalar parameters read at least twice."""
from . import common


def args(rng):
    name = rng.choice(["func_80001000", "f"])
    n = rng.randint(0, 6)
    kinds = ["s32", "u8 *", "unsigned int", "void *", "f32", "const char *", "struct S *", "u16"]
    params = [f"{rng.choice(kinds)} arg{i}" for i in range(n)]
    sig = ", ".join(params) if params else rng.choice(["void", ""])
    if rng.random() < .05 and n:
        sig = sig.replace(" arg0", "", 1)
    decls = rng.choice(["", "    s32 i;\n", "    s32 i;\n    u8 *q;\n", "    void (*cb)(void *);\n", "    s32 i = 0;\n", "    typedef struct { int a; } T;\n"])
    use = lambda: rng.choice([f"arg{rng.randrange(max(n, 1))}", "1"])
    stmts = []
    for _ in range(rng.randint(1, 6)):
        stmts.append(rng.choice([
            f"    i = {use()};", f"    g({use()});", f"    x = {use()} + {use()};", f"    if ({use()}) {{ k(); }}", f"    p = &{use()};",
            f"    {use()} = 3;", f"    s = {use()}->f;", f"    q = &{use()}[1];", f"    h({use()}, {use()});", "    asm(\"nop\");", "    return;"]))
    body = "\n".join(stmts) + "\n"
    if rng.random() < .4:
        body = f"    do {{\n{body}    }} while (0);\n"
    src = f"void {name}({sig}) {{\n{decls}{body}}}\n"
    if rng.random() < .03:
        src = src.replace("arg1", "arg1_in", 1)
    return [src, name if rng.random() < .95 else "other"]


FUNCTIONS = {"entry_parameter_copy_repairs.variants": args}
