"""Generators for record_field_array: parallel D_ tables read through a stepped byte offset."""

TYPES = ["s16", "u16", "s32", "u32", "s8", "u8", "f32", "int"]
SIZES = {"s16": 2, "u16": 2, "s32": 4, "u32": 4, "s8": 1, "u8": 1, "f32": 4, "int": 4}


def read(t, addr, off):
    return rng_form(t, addr, off)



def rng_form(t, addr, off):
    form = rng_form.rng.choice([f"*(({t} *) (((char *) (&D_{addr:08X})) + {off}))", f"*(({t} *)(((char *)(&D_{addr:08X})) + {off}))", f"*(({t} *) (((char *) (&D_{addr:08X})) + {off}))", f"*(({t} *) (((char *) &D_{addr:08X}) + {off}))"])
    return form


def args(rng):
    k = rng.choice([0xC, 0xC, 8, 0x10, 4, 12, "0xc"])
    kn = k if isinstance(k, int) else 12
    base = rng.choice([0x800C7E10, 0x80001000])
    n = rng.randint(2, 4)
    fields = []
    for _ in range(n):
        t = rng.choice(TYPES)
        off = rng.choice(range(0, max(kn, 4), SIZES[t]))
        fields.append((base + off if rng.random() > .08 else base + off + 1, t))
    rng_form.rng = rng
    reads = ",\n          ".join(read(t, a, "off") for a, t in fields)
    kf = hex(k) if isinstance(k, int) and rng.random() < .5 else str(k)
    style = rng.choice(["for", "for", "do", "while"])
    step = f"        off += {kf};\n"
    ctr = rng.choice(["i", "i", "j"])
    stepc = rng.choice([f"{ctr}++", f"++{ctr}", f"{ctr} += 1", f"{ctr} += 2"])
    init_for = rng.choice([f"{ctr} = 0, off = 0", f"{ctr} = 0", f"{ctr} = 1, off = 0", f"off = 0, {ctr} = 0"])
    decl = f"    s32 {ctr};\n    s32 off;\n"
    ext = "".join(f"extern s32 D_{base:08X};\n" for _ in range(1)) if rng.random() < .6 else ""
    extra = f"    g(D_{base:08X});\n" if rng.random() < .1 else ""
    if style == "for":
        loop = f"    for ({init_for}; {ctr} < 4U; {stepc}) {{\n        f({reads});\n{step}    }}\n"
        pre = ""
    elif style == "do":
        loop = f"    do {{\n        f({reads});\n{step}        {stepc};\n    }} while ({ctr} < 4);\n"
        pre = f"    {ctr} = 0;\n    off = 0;\n"
    else:
        loop = f"    while ({ctr} < 4) {{\n        f({reads});\n{step}        {stepc};\n    }}\n"
        pre = f"    {ctr} = 0;\n    off = 0;\n"
    src = f"{ext}void f(void) {{\n{decl}{pre}{loop}{extra}}}\n"
    header = rng.choice(["", "", "", f"extern s32 D_{base:08X};\n"])
    return [src, rng.choice(["f"] * 19 + ["g"]), header]


FUNCTIONS = {"record_field_array.variants": args}
