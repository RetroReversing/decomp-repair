"""Generators for float_global_array_read (tests/module_diff.py): float externs read in a function, with asm loading them through a register or $at."""
from . import common

NAMES = ["D_801700D0", "D_800099A8", "gScale", "flt_8001", "D_80004000"]


def args(rng):
    syms = rng.sample(NAMES, rng.randint(1, 3))
    decls, body, asm = [], [], []
    for s in syms:
        ty = rng.choice(["f32", "f32", "f32", "float", "f64", "s32", "double"])
        decls.append(rng.choice([f"extern {ty} {s};", f"extern {ty} {s};", f"  extern {ty} {s};", f"extern {ty} {s}[];", f"{ty} {s};"]))
        for _ in range(rng.randint(1, 2)):
            body.append(rng.choice([f"    if (!({s} < {rng.choice(['0.5f', 'y'])})) {{\n        v = t;\n    }}", f"    x = y * {s};", f"    y = {s} + {s};",
                                    f"    do {{ x = 2.0f; }} while (0);", f"    if (a > {s}) {{ v = 1; }}"]))
        if rng.random() < .1:
            body.append(rng.choice([f"    {s} = 1.0f;", f"    p = &{s};", f"    x = {s}++;"]))
        k = rng.random()
        if k < .65:
            reg = rng.choice(["v0", "v1", "a0"])
            asm += [f"/* 4 80083EAC 3C028017 */  lui        ${reg}, %hi({s})", f"/* 8 80083EB0 C44200D0 */  lwc1       $fv1, %lo({s})(${reg})"]
        elif k < .85:
            asm += [f"lui        $at, %hi({s})", f"lwc1       $fv0, %lo({s})($at)"]
        elif k < .93:
            asm += [f"lwc1 $f4, %gp_rel({s})($gp)"]
        else:
            asm += [f"lui $v0, %hi({s}+4)", f"swc1 $f4, %lo({s}+4)($v0)"]
    random_mid = rng.choice(["    t = func_80043248();\n", "    func_1();\n", "    t = 0;\n"])
    stmts = [random_mid] + [b + "\n" for b in body]
    rng.shuffle(stmts)
    prelude = "\n".join(decls) + "\ns32 func_80043248();\n"
    src = prelude + "s32 fn(s32 a) {\n    s32 t;\n    s32 v;\n    f32 x;\n    f32 y;\n\n" + "".join(stmts) + "    return v;\n}\n"
    if rng.random() < .15:
        src += "void other(void) {\n    x = " + syms[0] + ";\n}\n"
    header = ""
    if rng.random() < .1:
        header = rng.choice(decls)
    name = "fn" if rng.random() < .95 else "other"
    return [src, name, header, "\n".join(asm) if rng.random() < .96 else ""]


FUNCTIONS = {"float_global_array_read.variants": args}
