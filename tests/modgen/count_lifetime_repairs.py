"""Generators for count_lifetime_repairs: a halved u16 local followed by the modular identity guard, `x = (s16)x;` statements, and a
count loaded through a pointer then halved and tested with a goto (the module's docstring and families)."""


def guard_block(rng, a="g1", b="g2"):
    key = rng.choice(["0x13579bdfu"] * 12 + ["0x13579bdf"])
    body = rng.choice(["call();", "x = 1;", "", "z++;", "{ y = 2; }" if False else "y = 2;"])
    return f"    {{ u32 {a} = h; u32 {b} = {a}; {b} += {key}; {b} -= {key}; if ({b} != {a}) {{ {body} }} }}"


def args(rng):
    name = rng.choice(["f", "func_80001000"])
    htype = rng.choice(["u16", "u16", "unsigned short", "s16", "u32"])
    lines = [f"    {htype} h;", "    s32 n;", "    s32 m;", rng.choice(["    s16 x;", "    int x;", "    u32 x;"])]
    if rng.random() < .3:
        lines.append("    int y;")
    if rng.random() < .15:
        lines.append("    s32 k;")
    body = []
    if rng.random() < .8:
        body.append("    h = p->cnt16;")
        body.append(rng.choice(["    h = (u32)h >> 1;"] * 8 + ["    h = (u32) h >> 2;", "    h = h >> 1;"]))
        for _ in range(rng.randint(0, 2)):
            body.append(rng.choice(["    if (c) { y = 1; }", "    q();", "    z = 3;", "    h++;" if rng.random() < .1 else "    y = 2;", "    L1: z = 1;" if rng.random() < .1 else "    z = 2;", "    return;" if rng.random() < .05 else "    y = 0;"]))
        body.append(guard_block(rng))
    for _ in range(rng.randint(0, 2)):
        body.append(rng.choice(["    x = (s16)x;", "    x = (s16)x;", "    y = (s16)y;", "    z = (s16)z;"]))
    if rng.random() < .2:
        body.insert(0, "    x = 3;")
    if rng.random() < .85:
        shift = rng.choice(["1", "1", "1", "k"])
        if shift == "k":
            body.append("    k = 1;" if rng.random() < .8 else "    k = 2;")
        body.append(rng.choice(["    n = p->cnt16;"] * 6 + ["    n = p->cnt32;", "    n = q->cnt16;", "    n = p->cnt16;\n    n = p->cnt16;"]))
        if rng.random() < .3:
            body.append(rng.choice(["    m = n;", "    foo(n);", "    n++;" if rng.random() < .2 else "    m = 5;"]))
        body.append(f"    n = (u32)n >> {shift};")
        body.append(rng.choice(["    if (m < n) { goto done; }"] * 8 + ["    if (m < n) { return; }", "    if (m <= n) { goto done; }", "    if (n) { goto done; }"]))
        if rng.random() < .8:
            body.append("    done: z = 0;")
        body.append(rng.choice(["    x = n;", "    g(n);", "    y = n + 1;", "    s = &n;" if rng.random() < .1 else "    y = n;"]))
    protos = []
    if rng.random() < .8:
        protos.append(rng.choice(["void call(void);", "void call(void);", "void call();", "extern void call(void);", "void other(void);"]))
    header = rng.choice(["typedef unsigned short u16;\n", "typedef unsigned short u16;\n", ""]) + rng.choice(
        ["typedef struct { u16 cnt16; u32 cnt32; } Rec;\n", "typedef struct { u16 cnt16; u32 cnt32; } Rec;\n", "typedef struct { s16 cnt16; u32 cnt32; } Rec;\n", "typedef struct Rec { unsigned short cnt16; } Rec;\n", ""])
    if rng.random() < .08:
        header += "#define call callx\n"
    ptr = rng.choice(["Rec", "Rec", "Rec", "struct Rec", "Other"])
    src = "\n".join(protos) + f"\nvoid {name}({ptr} *p, int c) {{\n" + "\n".join(lines) + "\n" + "\n".join(body) + "\n}\n"
    if rng.random() < .05:
        src = src.replace("p->", "q->", 1)
    if rng.random() < .03:
        src = src.replace("h = p", "volatile h = p") if False else src + "\n/* __repair_phase_count */\n"
    arch = rng.choice(["mips"] * 20 + ["arm", None])
    return [src, name if rng.random() < .96 else "g", arch, header]


FUNCTIONS = {"count_lifetime_repairs.variants": args, "count_lifetime_repairs.guards": args}
