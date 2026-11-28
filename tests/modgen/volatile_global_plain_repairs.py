"""Generators for volatile_global_plain_repairs (tests/module_diff.py): volatile scalar globals read through casts."""


def variants(rng):
    decls, body = [], []
    for _ in range(rng.randint(1, 3)):
        g = rng.choice(["D_80100000", "gSize", "x"])
        t = rng.choice(["u16", "s16", "unsigned short", "unsigned  char", "f32", "float", "s32", "int", "char", "signed int", "double", "u8", "unsigned int"])
        decls.append(rng.choice([f"extern volatile {t} {g};", f"extern {t} volatile {g};", f"extern volatile {t} {g} ;", f"  extern  volatile  {t}  {g};", f"extern {t} {g};",
                                 f"extern volatile {t} *{g};"]))
        for _ in range(rng.randint(0, 3)):
            body.append(rng.choice([f"    y = *((volatile u16 *) (&{g})) - 1;", f"    y = *((s16 *)&{g}) & 0x3FF;", f"    y = *( ( volatile {t} * ) &{g} );",
                                    f"    y = {g};", f"    p = &{g};", f"    z = *((u16 *) {g});", f"    z = *((volatile u16 *) (&{g}) );", f"    {g} = 1;", f"    /* {g} */"]))
    src = "\n".join(decls) + "\nvoid fn(void)\n{\n" + "\n".join(body) + "\n}\n"
    if rng.random() < .1:
        src = src.replace("extern", "static", 1)
    return [src, "fn" if rng.random() < .95 else "nope", rng.choice(["", "#define x 1"])]


FUNCTIONS = {"volatile_global_plain_repairs.variants": variants}
