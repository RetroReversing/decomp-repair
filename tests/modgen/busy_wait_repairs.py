"""Generators for busy_wait_repairs.variants: m2c functions that spin on an extern global."""
GLOBALS = ["D_800E4214", "D_800E4218", "gFlag", "D_80001000"]
TYPES = ["s32", "u8", "unsigned int", "const s16", "volatile s32", "signed char", "u32"]


def variants(rng):
    names = rng.sample(GLOBALS, 3)
    decls = [f"extern {rng.choice(TYPES)} {n};" for n in names]
    if rng.random() < .1:
        decls.append(decls[0].replace(" ", "\t", 1))
    if rng.random() < .1:
        decls.append(f"extern {rng.choice(TYPES)} {names[0]};")
    if rng.random() < .1:
        decls.append(f"// extern s32 {names[1]};")
    head = "\n".join(decls)
    waits = []
    for _ in range(rng.randint(1, 3)):
        n = rng.choice(names)
        c = rng.choice([f"{n} != 0", f"{n} == 0", f"({n} & 1) || {names[1]}", f"p->{n}", f"x.{n} == 1", f"!{n}", n])
        w = rng.choice([f"    do {{\n\n    }} while ({c});", f"    do {{ }} while ({c});", f"    while ({c}) {{\n    }}", f"    while ({c});",
                         f"    while ({c}) {{ x++; }}", f"    do {{ y++; }} while ({c});", f"    while ({c}) {{}}",
                         f"    do {{\n    }} while ({c}); // c", f"    do {{ if (a) {{ b(); }} }} while ({c});", f"    if (a) {{ }} while ({c});"])
        waits.append(w)
    body = "\n".join(waits)
    src = f"{head}\n\nvoid f(void) {{\n    s32 x;\n{body}\n}}\nextern s32 other;\n"
    if rng.random() < .1:
        src += f"void g(void) {{ do {{ }} while ({names[2]}); }}\n"
    if rng.random() < .05:
        src = src.replace("}\n", "", 1)
    return [src, rng.choice(["f"] * 20 + ["g", "h"])]


FUNCTIONS = {"busy_wait_repairs.variants": variants}
