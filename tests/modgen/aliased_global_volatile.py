"""Generators for aliased_global_volatile: fold pointer/deref aliases to extern scalar globals and add volatile."""
from . import common


def args(rng):
    name = rng.choice(["poll_loop", "func_80005000", "missing"])
    if rng.random() < 0.04:
        return [common.c_text(rng, 20), name]

    types_pool = [
        "s32",
        "u32",
        "unsigned int",
        "unsigned long",
        "signed short",
        "u8",
        "s16",
        "long int",
        "f32",
        "volatile s32",
    ]
    gnames = ["gFlag", "gCount", "gReady", "gTick", "gErr", "gDone"]
    n_globals = rng.choice([1, 2, 3, 5, 6])
    chosen = gnames[:n_globals]

    externs = []
    for g in chosen:
        t = rng.choice(types_pool[:8] if rng.random() < 0.85 else types_pool[8:])
        externs.append((t, g))

    ext_lines = [f"extern {t} {g};" for t, g in externs]
    if rng.random() < 0.08:
        ext_lines.append(f"#define MACRO_{chosen[0]} {chosen[0]}")

    pre_fn = ""
    if rng.random() < 0.08:
        pre_fn = f"void helper(void) {{\n    s32 *p;\n    p = &{chosen[0]};\n}}\n"

    body = []
    for idx, (t, g) in enumerate(externs):
        p = f"p{idx}"
        mode = rng.randrange(5)
        if mode <= 1:
            body.append(f"    {t} *{p};")
            body.append(f"    {p} = &{g};")
            if rng.random() < 0.1:
                body.append(f"    {p} = &{g};")
            body.append(f"    (*{p}) += 1;")
            if rng.random() < 0.7:
                body.append(f"    x = (*{p});")
            if rng.random() < 0.15:
                body.append(f"    *{p}++;")
            if rng.random() < 0.1:
                body.append(f"    use({p});")
        elif mode == 2:
            body.append(f"    (*(&{g})) += 1;")
            if rng.random() < 0.7:
                body.append(f"    while (*&{g}) {{}}")
        elif mode == 3:
            body.append(f"    *&{g} = 0;")
            body.append(f"    if ({g} != 0) {{ return; }}")
        else:
            body.append(f"    *&{g}[0] = 1;")
            body.append(f"    take(&{g});")

        if rng.random() < 0.08:
            body.append(f"    s32 {g} = 0;")
        if rng.random() < 0.1:
            body.append(f"    y = a & {g}; z = a && {g}; w = {g}[0];")

    extra = rng.choice([""] * 9 + ["    asm(\"nop\");", "    #pragma foo"])
    fn_name = "poll_loop" if name == "missing" else name
    src = "\n".join(ext_lines) + "\n" + pre_fn + f"void {fn_name}(s32 a) {{\n    s32 x;\n{extra}\n" + "\n".join(body) + "\n}\n"
    return [src, name]


FUNCTIONS = {"aliased_global_volatile.variants": args}
