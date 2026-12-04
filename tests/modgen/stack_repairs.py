"""Generators for stack_repairs (tests/module_diff.py): functions with leading scalar locals, parameters and some unused or address-taken ones."""
import itertools

TYPES = ["s32", "u8", "s16", "f32", "int", "unsigned char", "char *", "u32 *", "void *", "float", "register s32", "Foo *", "long", "signed short", "unsigned  int"]
NAMES = ["a", "b", "c", "d", "e", "f1", "g_", "x2", "tmp", "i"]


def decl(rng, name):
    t = rng.choice(TYPES)
    sep = "" if t.endswith("*") and rng.random() < .3 else " "
    return f"{t}{sep}{name};"


def args(rng):
    fname = rng.choice(["f"] * 9 + ["Foo::bar"])
    n = rng.randint(0, 7)
    plain = rng.random() < .5
    if plain:
        n = max(n, 3)
    names = rng.sample(NAMES, n)
    ind = rng.choice(["    ", "\t", "  "])
    lines = []
    for nm in names:
        r = rng.random()
        if plain:
            lines.append(f"{ind}{rng.choice(TYPES[:6])} {nm};")
        elif r < .08:
            lines.append(f"{ind}{rng.choice(TYPES[:5])} {nm} = 0;")
        elif r < .14:
            lines.append(f"{ind}s32 {nm}[4];")
        else:
            lines.append(ind + decl(rng, nm))
    params = ", ".join(f"{rng.choice(TYPES[:12])} p{k}" if rng.random() < .85 else rng.choice(["void", "register s32 q", "s32 p0 /* c */"]) for k in range(rng.randint(0, 4)))
    stmts = []
    for nm in names:
        if rng.random() < .6:
            stmts.append(f"{ind}{nm} = {rng.choice(['1', 'p0', 'g()'])};")
        if rng.random() < .1:
            stmts.append(f"{ind}use(&{nm});")
        if rng.random() < .1:
            stmts.append(f"{ind}x.{nm} = 1;")
    extra = rng.choice(["", "", "", f"{ind}asm(\"nop\");", f"{ind}goto end;", "#ifdef X\n#endif", f"{ind}p0 = (int)&p0;"])
    body = "\n".join(lines + [""] + stmts + ([extra] if extra else []))
    src = f"void g(void);\ns32 {fname}({params}) {{\n{body}\n}}\n"
    return [src, fname if rng.random() < .95 else "g"]


FUNCTIONS = {"stack_repairs.variants": args, "stack_repairs.declaration_moves": args}
