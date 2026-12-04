"""Generators for gbi_texture_load (tests/module_diff.py): m2c-shaped texture loader functions on a returned cursor (`void *f(void *arg0,
...)`) whose switch arms or if blocks store the command words at cursor offsets: mostly small arms (the module's regexes are cubic in
an arm's length: 8 commands take Python seconds), sometimes one palette load or load block (4-bit, 8-bit, 16-bit), and the
irregular `switch` with an `if` in its default that becomes an `if`/`else if` chain. Chains of cursor locals, a shared tail through
`goto`, copies of the cursor, and random single mutations (unknown opcode, a value read later, a changed flag, a non-literal offset)."""

import os

# The module's regexes are cubic in an arm's length (Python takes seconds on an 8-command arm, the Rust engine more), so
# big arms are rare by default; GBI_HEAVY=1 makes them common, for a short run.
HEAVY = os.environ.get("GBI_HEAVY") == "1"
CHAIN_AT, BIG_AT = (.15, .5) if HEAVY else (.0005, .005)

SIZ = {"4b": ("0xF5400000", "0xFD500000", "0xF5500000"), "8b": ("0xF5480000", "0xFD480000", "0xF5480000"),
       "16b": ("0xF5500000", "0xFD500000", "0xF5500000")}


def commands(rng, kind):
    """[(w0, w1)] of one load as the strings m2c would store."""
    if kind == "lut":
        return [("0xE3001001", rng.choice(["0x8000", "0x0", "0xC000", "arg2"]))]
    if kind == "pal16":
        return [("0xFD100000", "(s32) M2C_FIELD(((temp_t0 * 8) + gIconPalettes), s32 *, 4)"), ("0xE8000000", "0"), ("0xF5000100", "0x07000000"),
                ("0xE6000000", "0"), ("0xF0000000", "0x0703C000"), ("0xE7000000", "0")]
    if kind == "pal256":
        return [("0xFD100000", "(s32) M2C_FIELD(arg1, s32 *, 0x14)"), ("0xE8000000", "0"), ("0xF5000100", "0x07000000"),
                ("0xE6000000", "0"), ("0xF0000000", "0x073FC000"), ("0xE7000000", "0")]
    render0, image0, load0 = SIZ[kind]
    mask = rng.random() < .6
    w = "M2C_FIELD(arg1, u8 *, 0xC)"
    if kind == "4b":
        line = f"(s32) (((((M2C_FIELD(arg1, u8 *, 0xC) >> 1) + 7) >> 3) << 9) | {render0})"
        dxt = "(s32) (var_a0 / (s32) temp_a1)"
    else:
        line = f"(s32) ((((({w} * {2 if kind == '16b' else 1}) + 7) >> 3) << 9) | {render0})"
        dxt = "(s32) ((0x7FF + temp_a1) / temp_a1)"
    size_w1 = "(s32) (((((M2C_FIELD(arg1, u8 *, 0xC) - 1) * 4) & 0xFFF) << 0xC) | (((M2C_FIELD(arg1, u8 *, 0xD) - 1) * 4) & 0xFFF))"
    flags = "(s32) ((arg2 << 0xE) | ((arg2 * 0x10) | 0x07000000))" if mask else "0x07000000"
    rflags = "(s32) ((arg2 << 0xE) | (arg2 * 0x10))" if mask else "0"
    return [(image0, "(s32) M2C_FIELD(arg1, s32 *, 0x10)"), (load0, flags), ("0xE6000000", "0"), ("0xF3000000", dxt), ("0xE7000000", "0"),
            (line, rflags), ("0xF2000000", size_w1)]


def arm(rng, kinds, cursor, tag):
    cmds = []
    for k in kinds:
        cmds += commands(rng, k)
    n = len(cmds)
    temps = [cursor] + [f"temp_{tag}_{k}" for k in range(1, n + 1)]
    lines = [f"{temps[k]} = {temps[k - 1]} + 8;" for k in range(1, n + 1)]
    chain = rng.random() < .6
    stores = []
    for i, (w0, w1) in enumerate(cmds):
        for off, val in ((0, w0), (4, w1)):
            at = 8 * i + off
            j = rng.randint(max(0, i - 1), i) if chain else 0
            stores.append(f"M2C_FIELD({temps[j]}, s32 *, {at - 8 * j}) = {val};")
    body = (lines if chain else []) + stores
    if rng.random() < .3:
        body.insert(rng.randint(0, len(body)), "temp_a0 = M2C_FIELD(arg1, u8 *, 0xC);")
    final = f"var_{tag}"
    body.append(f"{final} = {temps[-1] if chain else cursor} + {8 if chain else 8 * n};")
    return body, final, (temps[1:] if chain else [])


def variants(rng):
    cursor = rng.choice(["arg0", "arg0", "gfx"])
    form = rng.choice(["switch"] * 3 + ["if"])
    narrow = rng.choice(["u8", "u8", "u16", "s32"])
    r = rng.random()
    big = ["pal16", "pal256", "4b", "8b", "16b"]
    if r < CHAIN_AT:
        kinds_per_arm = [[rng.choice(["4b", "8b", "16b"])] for _ in range(3)]
        form = "chain"
    elif r < BIG_AT:
        kinds_per_arm = [[rng.choice(big)]]
    else:
        kinds_per_arm = [["lut"] * rng.choice([1, 1, 1, 1, 2]) for _ in range(rng.choice([1, 1, 1, 1, 2, 2]))]
    arms, all_temps, finals = [], [], []
    for k, kinds in enumerate(kinds_per_arm):
        body, final, temps = arm(rng, kinds, cursor, f"s{k}")
        arms.append(body)
        all_temps += temps
        finals.append(final)
    decl = [f"    {narrow} temp_t0;", "    u8 temp_a0;", "    u32 temp_a1;", "    s32 var_a0;", "    void *var_v0;"]
    decl += [f"    void *{t};" for t in all_temps] + [f"    void *{f};" for f in finals]
    fname = rng.choice(["draw_icon", "draw"])
    out = ["/* 0xFD000000 */", "extern char gIconPalettes[];", "", f"void *{fname}(void *{cursor}, void *arg1, s32 arg2) {{"] + decl + [""]
    out.append("    temp_t0 = M2C_FIELD(arg1, u8 *, 0xF);")
    shared = rng.random() < .3 and len(arms) >= 2 and form == "switch"
    if form == "chain":
        out.append("    switch (temp_t0) {")
        for i, body in enumerate(arms[:2]):
            out.append(f"    case {4 * (i + 1)}:")
            out += [f"        {l}" for l in body]
            out += [f"        var_v0 = {finals[i]};", "        break;"]
        out += ["    default:", "        if (temp_t0 == 12) {"]
        out += [f"            {l}" for l in arms[2]]
        out += [f"            var_v0 = {finals[2]};", "        }", "        break;", "    }"]
    elif form == "switch":
        out.append("    switch (M2C_FIELD(arg1, u8 *, 0xE)) {")
        for i, body in enumerate(arms):
            out.append(f"    case {4 * (i + 1)}:")
            if shared and i == 1:
                out += [f"        {l}" for l in body] + ["        goto block_9;"]
                continue
            out += [f"        {l}" for l in body[:-1]]
            out.append(f"        {body[-1]}")
            if shared and i == 0:
                out += ["block_9:", f"        M2C_FIELD({finals[0]}, s32 *, 0) = 0xE7000000;", f"        M2C_FIELD({finals[0]}, s32 *, 4) = 0;",
                        f"        var_v0 = {finals[0]} + 8;"]
            else:
                out.append(f"        var_v0 = {finals[i]};")
            out.append("        break;")
        out += ["    default:", f"        var_v0 = {cursor};", "        break;", "    }"]
    else:
        for i, body in enumerate(arms):
            out.append(f"    {'if' if i == 0 else '} else if'} (arg2 == {i}) {{")
            out += [f"        {l}" for l in body]
            out.append(f"        var_v0 = {finals[i]};")
        out += ["    } else {", f"        var_v0 = {cursor};", "    }"]
    out += ["    return var_v0;", "}", ""]
    src = "\n".join(out)
    mutations = [("0xE8000000", "0xDE000000"), ("    return var_v0;", "    gLast = temp_a1;\n    return var_v0;"), ("0x07000000", "0x07000001"),
                 ("0xF5500000", "0xF5400000"), ("0xFD100000", "0xFD100001"), ("0xD) - 1", "0xD) - 2"), ("s32 *, 4)", "s32 *, 5)"),
                 ("var_v0 = ", "var_v0 = 1 + "), (" + 8;", " + 12;"), ("break;", "break; foo();"), ("void *temp", "u8 *temp"), ("u8 temp_t0", "s16 temp_t0"),
                 ("(arg2 << 0xE)", "(arg2 << 0xD)"), ("0xC) >> 1", "0xC) >> 2"), ("temp_t0 * 8", "temp_t0 * 0x8u"), ("s32 *, 0x10", "s32 *, 010"),
                 ("0xE3001001", "0xe3001001"), ("M2C_FIELD(", "M2C_FIELD ("), ("0x8000", "0x08000"), ("s32 *, 8)", "s32 *, 0x_8)"), ("= arg0 + 8", "= arg0 + 8u"),
                 ("0xE3001001;", "0xE3001001; arg2 = 1;")]
    for _ in range(rng.choice([0, 0, 0, 0, 1, 1, 2])):
        old, new = rng.choice(mutations)
        src = src.replace(old, new, 1)
    name = fname if rng.random() > .03 else "nope"
    header = rng.choice(["", "", "typedef struct { int a; } Gfx;\n"])
    return [src, name, header]


FUNCTIONS = {"gbi_texture_load.variants": variants}
