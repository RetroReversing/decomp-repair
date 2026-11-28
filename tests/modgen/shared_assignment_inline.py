"""Generators for shared_assignment_inline: a local assigned one plain expression in several places and read where used."""


def args(rng):
    name = rng.choice(["f"] * 9 + ["g"])
    local = rng.choice(["var_a0", "t"])
    expr = rng.choice(["base - 0x28", "base + 4", "base", "a * 2", "base * 2 + a", "foo(base)", "base - 0x28", "p->x + 1", "base  -  0x28", "base - n"])
    n = rng.randint(1, 4)
    lines = [f"    {local} = {rng.choice([expr] * 6 + ['base - 0x30'])};" for _ in range(n)]
    if rng.random() < .85:
        lines.insert(0, "    if (kind) {\n        " + f"{local} = {expr};" + "\n    } else {\n        " + f"{local} = {expr};" + "\n    }")
    lines.append(f"    paint({local}, base);")
    if rng.random() < .8:
        lines.append(f"    erase({rng.choice([local, '(' + local + ')', local + ' + 1'])}, base);")
    if rng.random() < .15:
        lines.append(f"    {local}++;")
    if rng.random() < .1:
        lines.append(f"    q = &{local};")
    if rng.random() < .2:
        lines.append("    base = 3;")
    if rng.random() < .1:
        lines.append(f"    x = {local} * 2;")
    rng.shuffle(lines) if rng.random() < .15 else None
    decl = f"    s32 {local};\n" if rng.random() < .93 else ""
    if rng.random() < .3:
        decl += "    s32 n;\n"
    src = f"void {name}(s32 base, s32 a, s32 kind) {{\n{decl}" + "\n".join(lines) + "\n}\n"
    if rng.random() < .05:
        src = src.replace("paint", "asm")
    return [src, name if rng.random() < .95 else "h"]


FUNCTIONS = {"shared_assignment_inline.variants": args}
