"""Generators for guarded_copy_merge (tests/module_diff.py): `p = alloc(); if (p != NULL) { q = p; p = NULL; ... }` with the
same-type pointer locals, and the spoilers (other types, &p, q used outside, p used again, no assignment)."""
from . import common


def variants(rng):
    p, q = rng.sample(["p", "obj", "temp_v0", "q2", "node"], 2)
    tp = rng.choice(["Obj *", "Obj*", "struct Obj *", "u8 *", "void **"])
    tq = tp if rng.random() < .85 else rng.choice(["Obj *", "u8 *"])
    decls = [f"    {tp}{p};", f"    {tq}{q};", "    int n;"]
    if rng.random() < .5:
        decls.reverse()
    test = rng.choice([f"{p} != NULL"] * 3 + [f"{p} != 0", f"{p}", f"{p} == NULL", f"{p} != NULL && n"])
    kill = rng.choice([f"        {p} = NULL;\n"] * 3 + [f"        {p} = 0;\n", "", f"        {p} = 0 ;\n", f"        {p} = x;\n"])
    inner = rng.choice([f"        {q}->a = 1;\n        use({q});\n"] * 3 + [f"        {q}->b = {q}->a + 1;\n", f"        f(&{q});\n", f"        h({q}.x, {p});\n",
                        f"        {q}[0] = (*{q}).v;\n", ""])
    pre = rng.choice([f"    {p} = alloc(n);\n"] * 8 + [f"    {p} = a[1];\n", "", f"    {p} == 0;\n"])
    after = rng.choice([""] * 10 + [f"    use({q});\n", f"    use({p});\n", f"    return {q};\n", f"    {q} = 0;\n"])
    head = rng.choice(["", "", "    n = 3;\n"])
    nest = "" if rng.random() > .05 else f"    while (n) {{\n        {q} = {p};\n    }}\n"
    stmt = f"    if ({test}) {{\n        {q} = {p};\n{kill}{inner}    }}\n"
    if rng.random() < .15:
        stmt = f"    if ({p}) {{\n        {q} = {p};\n{kill}{inner}    }}\n" + stmt
    src = "void func_80001000(int a) {\n" + "".join(d + "\n" for d in decls) + head + pre + stmt + nest + after + "}\n"
    if rng.random() < .05:
        src += common.c_text(rng, 4)
    return [src, rng.choice(["func_80001000"] * 12 + ["missing"])]


FUNCTIONS = {"guarded_copy_merge.variants": variants}
