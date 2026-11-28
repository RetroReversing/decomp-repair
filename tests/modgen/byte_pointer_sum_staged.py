"""Generators for byte_pointer_sum_staged (tests/module_diff.py): staged and unstaged integer pointer sums."""
from . import common

NAMES = ["func_80001234", "lookup", "step"]
P_DECLS = ["u8 *p;", "char *p;", "void *p;", "s8 *p;", "u8 p[16];", "extern char p[];", "s32 *p;", "u16 *p;", "u8 **p;"]
V_DECLS = ["void *v;", "u8 *v;", "s32 *v;", "s32 v;"]
X_EXPRS = [
    "(arg1 * 0x18)",
    "idx",
    "(s32) idx",
    "0x10",
    "(4)",
    "*q",
    "&idx",
    "foo(idx)",
    "idx++",
    "a & 1",
    "idx + p",
    "other_bp",
    "c ? 1 : 2",
]


def variants(rng):
    fn = rng.choice(NAMES)
    if rng.random() < 0.04:
        return [common.c_text(rng, 10), fn]
    p_decl = rng.choice(P_DECLS)
    v_decl = rng.choice(V_DECLS)
    decls = [f"    {p_decl}", f"    {v_decl}", "    u8 *other_bp;", "    s32 idx, arg1, a, c;", "    s32 *q;"]
    stmts = []
    n_sites = rng.randint(1, 6)
    for k in range(n_sites):
        x = rng.choice(X_EXPRS)
        lhs = "p" if rng.random() < 0.08 else "v"
        rhs = f"{x} + p" if rng.random() < 0.5 else f"p + {x}"
        stmt = f"{lhs} = {rhs};"
        if k == 0 and rng.random() < 0.15:
            stmts.append(f"    if (c) {stmt}")
        else:
            stmts.append(f"    {stmt}")
    def_name = fn if rng.random() < 0.94 else "other_fn"
    src = f"void {def_name}(void) {{\n" + "\n".join(decls + stmts) + "\n}\n"
    return [src, fn]


FUNCTIONS = {"byte_pointer_sum_staged.variants": variants}
