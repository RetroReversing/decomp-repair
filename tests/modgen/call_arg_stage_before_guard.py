"""Generators for call_arg_stage_before_guard (tests/module_diff.py): `if (...) { var = 0; }` followed by `call(p + 0x24, 1, var);`."""
from . import wave90a_shapes as w


def args(rng):
    name = w.pick_name(rng)
    base = rng.choice(["p", "arg1", "obj", "q"])
    kind = rng.choice(["void *", "u8 *", "struct Foo *", "s32 **", "unsigned char  *"])
    params = rng.choice([f"{kind}{base}", f"s32 x, {kind} {base}", f"s32 {base}"])
    decls = ["s32 var;", "s32 x;"]
    if rng.random() < .5:
        decls.append(f"{kind}{base};")
    stmts = []
    for _ in range(rng.choice((1, 1, 2, 3))):
        off = rng.choice(["0x24", "8", "0X10", "0x1F"])
        spacing = rng.choice([" + ", " + ", "+", " +"])
        inner = rng.choice(["var = 0;", "var = x + 1;", "x == 1;", "var = 0; x = 1;", "", "func(1);", "y = 2;"])
        stmts += ["var = 1;", rng.choice(["if (!(a > b))", "if (x)", "if(x != 0)", "while (x)", "else"]), "{"]
        stmts += ["    " + s for s in inner.split("; ") if s] if inner else []
        stmts += ["}"]
        tail = rng.choice([", 1, var)", ", var)", ")", ", 1, var, 2)"])
        stmts.append(f"{rng.choice(['call', 'func_80001000', 'if'])}({base}{spacing}{off}{tail};")
        if rng.random() < .4:
            stmts.insert(0, "x = 0;")
        if rng.random() < .3:
            stmts.append(w.noise(rng))
    src = w.func(rng, name, decls, stmts, header="")
    src = src.replace("(" + rng.choice(["s32 arg0", "void", "s32 arg0, u8 *arg1", "void *arg0"]) + ")", "(" + params + ")", 1)
    for old in ["s32 arg0, u8 *arg1", "void *arg0", "s32 arg0", "void)"]:
        src = src.replace("(" + old, "(" + params, 1) if "(" + old in src else src
    if rng.random() < .03:
        stmts = [s for s in stmts if "_arg" not in s]
        src = src.replace("var = 1;", base + "_arg = 1;", 1)
    return [src, w.target(rng, name)]


FUNCTIONS = {"call_arg_stage_before_guard.variants": args}
