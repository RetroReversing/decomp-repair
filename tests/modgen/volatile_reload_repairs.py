"""Generators for volatile_reload_repairs (tests/module_diff.py): stores through an extern pointer global, and `p = state;` snapshots of a volatile pointer inside an `if` block."""


def store(rng, g):
    return rng.choice([f"(*(f32 *)((char *)({g}) + 0x{rng.randint(1, 9)}4)) = 0.85f;", f"{g}->f = {rng.randint(0, 3)};", f"{g} -> g = 1;", f"((u8 *){g})[{rng.randint(0, 9)}] = 2;",
                       f"(*(f32 *)((char *)({g}) + 4)) == 1;", f"x = {g};", f"{g}->f == 3;"])


def variants_args(rng):
    g = rng.choice(["D_800B5B14", "gp", "D_1"])
    decl = rng.choice([f"extern void *{g};", f"extern void * {g};", f"extern u8 *{g};", f"extern void *volatile {g};", f"extern struct S *{g};", f"static void *{g};", f"extern s32 {g};"])
    base = rng.choice(["", "", f"    void **__base_{g};\n    __base_{g} = &{g};\n", f"    void ** __base_{g};\n", f"    void **__base_zz;\n"])
    lines = "\n".join("    " + store(rng, g if rng.random() < .93 else "other") for _ in range(rng.randint(0, 4)))
    pre = rng.choice(["", f"extern s32 D_800B0000;\n", f"extern void *{g}2;\n"])
    src = f"{pre}{decl}\nvoid f(void) {{\n{base}{lines}\n}}\n"
    if rng.random() < .1:
        src = src.replace("void f", f"extern void *z;\nvoid f", 1) if False else src + f"extern void *{g};\n"
    return [src, rng.choice(["f"] * 20 + ["h"])]


def split_args(rng):
    sym = rng.choice(["state", "sp"])
    kind = rng.choice(["u8", "u8", "s32", "T"])
    decl = rng.choice([f"extern {kind} *volatile {sym};"] * 9 + [f"extern {kind} *{sym};", f"extern {kind} * volatile {sym};"])
    names = ["p", "q", "r"]
    top = "".join(f"    {kind} *{n};\n" for n in names if rng.random() < .95)
    cond = rng.choice(["if (enabled)"] * 8 + ["while (enabled)", "if (a) { if (b)"])
    stmts = []
    for _ in range(rng.randint(1, 7)):
        n = rng.choice(names)
        k = rng.random()
        if k < .4:
            stmts.append(f"{n} = {sym};")
        elif k < .75:
            stmts.append(f"{n}[{rng.randint(0, 5)}] = {rng.randint(0, 1)};")
        elif k < .8:
            stmts.append(rng.choice([f"consume(&{n});", f"{n}++;", f"{n} = {n} + 1;", f"{n}->f = 1;", f"if (x) return;", "lab:", f"{n} = other;"]))
        else:
            stmts.append(f"{n}[0] = 1;")
    block = "\n        ".join(stmts)
    tail = rng.choice(["", "", "", "    consume(p);\n"])
    inner_close = "" if "if (a) { if (b)" not in cond else "\n    }"
    src = f"\n{decl}\nvoid f(int enabled) {{\n{top}    {cond} {{\n        {block}\n    }}{inner_close}\n{tail}}}\n"
    if rng.random() < .05:
        src = src.replace("void f", "#define X 1\nvoid f", 1)
    return [src, rng.choice(["f"] * 20 + ["h"])]


FUNCTIONS = {"volatile_reload_repairs.variants": variants_args, "volatile_reload_repairs.split_reloads": split_args}
