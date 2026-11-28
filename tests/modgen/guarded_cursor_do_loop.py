"""Generators for guarded_cursor_do_loop (tests/module_diff.py): `for (i = 0; test; steps)` loops stepping pointers declared just before."""
from . import common

NAME = "func_80001000"


def variants(rng):
    decls = []
    cursors = rng.sample(["x", "y", "z"], rng.randint(1, 3))
    for c in cursors:
        decls.append(rng.choice([f"    f32 *{c} = &table;", f"    f32 * {c} = (f32 *)((u8 *) &table + 4);", f"    s32 {c} = 0;", f"    {c} = 1;" if rng.random() < .1 else f"    u8 *{c} = p;"]))
    steps = [f"{c} {rng.choice(['+= 9', '++', '+= 0x10'])}" if rng.random() < .85 else f"++{c}" for c in cursors]
    steps.insert(rng.randint(0, len(steps)), rng.choice(["i++", "++i", "i += 2"] * 4 + ["i--"]))
    if rng.random() < .1:
        steps.pop()
    init = rng.choice(["i = 0"] * 6 + ["i=0", "i = 1", "j = 0"])
    cond = rng.choice(["i < n"] * 6 + ["i<n", "", "i < n && x"])
    body = rng.choice(["        use(x);"] * 12 + ["        if (a) { continue; }", "        lab: q();", "        goto out;", "        s::t();"])
    sep = rng.choice([" ", "\n    "])
    loop = f"    for ({init}; {cond}; {', '.join(steps)}){sep}{{\n{body}\n    }}"
    if rng.random() < .1:
        loop = loop.replace("{", "", 1) if False else loop + "\n    z2();"
    gap = rng.choice(["", "", "    k();\n"] )
    src = "void %s(void) {\n%s\n%s%s\n}\n" % (NAME, "\n".join(decls), gap, loop)
    if rng.random() < .1:
        src += common.c_text(rng, 3)
    return [src, NAME if rng.random() < .96 else "zz"]


FUNCTIONS = {"guarded_cursor_do_loop.variants": variants}
