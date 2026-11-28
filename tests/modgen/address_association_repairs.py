"""Generators for address_association_repairs (tests/module_diff.py): byte-pointer arithmetic base + index + displacement."""


def expr(rng, p):
    k = rng.random()
    idx = rng.choice(["i", "j", "n * 4", "idx", "i * 0x10"])
    disp = rng.choice(["0x10", "4", "8u", "0x7C", "12"])
    if k < .25:
        return f"{p} + {idx} + {disp}"
    if k < .45:
        return f"{p} + {disp} + {idx}"
    if k < .55:
        return f"{p} + ({idx} + {disp})"
    if k < .65:
        return f"{p}[{idx.split()[0]} + {disp}]"
    if k < .8:
        return f"({p} + {idx}) + {disp}"
    if k < .9:
        return f"({p} + {disp}) + {idx.split()[0]}"
    return f"(({p} + {idx}) + {disp})"


def args(rng):
    p = rng.choice(["p", "base", "buf"])
    ptype = rng.choice(["char", "u8", "s8", "unsigned char", "signed  char", "s32", "void"])
    stmts = []
    for k in range(rng.randint(1, 3)):
        e = expr(rng, p)
        form = rng.random()
        if form < .4:
            stmts.append(f"    x{k} = *({e});")
        elif form < .6:
            stmts.append(f"    x{k} = {e};")
        elif form < .75:
            stmts.append(f"    g({e}, 1);")
        elif form < .85:
            stmts.append(f"    x{k} = *(s16 *)(({e}));")
        elif form < .92:
            stmts.append(f"    x{k} = *(u16 *)((char *) ({p} + (s32) off) + 8);")
        else:
            stmts.append(f"    y = {e} * 2;")
    macro = rng.choice(["", "", "#define LOAD(a, b) addr(a, b)\n", "#define LOAD(a, b) addr(a, b) + 1\n"])
    helper = rng.choice(["", "", f"static inline char *addr(char *a, int b) {{\n    return a + b + 4;\n}}\n"])
    call = "    z = addr(p, i);\n" if helper else ""
    src = f"{macro}{helper}void f({ptype} *{p}, s32 i, s32 j, s32 n, s32 off) {{\n{call}" + "\n".join(stmts) + "\n}\n"
    if rng.random() < .05:
        src = src.replace("void f", "volatile s32 q;\nvoid f", 1)
    return [src, rng.choice(["f"] * 14 + ["zz"])]


def terms_args(rng):
    parts = [rng.choice(["a", "(b + 1)", "0x10", "arr[i + 2]", " c ", "(d)", "+e", "f(g)"]) for _ in range(rng.randint(1, 4))]
    return [rng.choice(["+", " + ", "++"]).join(parts) if rng.random() < .9 else "(" + " + ".join(parts) + ")"]


FUNCTIONS = {"address_association_repairs.variants": args, "address_association_repairs.terms": terms_args}
