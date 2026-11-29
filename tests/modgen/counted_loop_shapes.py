"""Generators for counted_loop_shapes (tests/module_diff.py): the module's own test function (m2c's guarded `do`/`while` loops over a
loaded table: a pointer walk, a scaled address, an explicit stride, a shifted product) built from random subsets of its four loop
blocks, with signed/unsigned counters, other guards, `for` loops, a padding array and random single mutations."""

DECLS = {"pad": "    u32 pad[8];\n", "limit": "    u32 limit;\n", "k": "    u32 k;\n", "base": "    u16 *base;\n", "cursor": "    u16 *cursor;\n",
         "word": "    u16 word;\n", "scaled": "    s32 scaled;\n", "stride": "    s32 stride;\n", "entry": "    void *entry;\n",
         "item": "    void *item;\n", "data": "    u8 *data;\n", "walk": "    u8 *walk;\n", "area": "    u32 area;\n", "width": "    u32 width;\n",
         "height": "    u32 height;\n"}


def blocks(rng, itype):
    counter = rng.choice(["i", "i", "j"])
    guard = lambda x: rng.choice([f"{x} != 0", f"{x} != 0", f"{x} > 0", f"0 < {x}", f"{x}"])
    other = "k" if counter == "i" else "m"
    out = []
    step = rng.choice(["i += 1;", "i++;", "++i;", "i = i + 1;"])
    walk = f"""    {counter} = 0;
    if ({guard('limit')}) {{
        cursor = base;
        do {{
            word = *cursor;
            {step.replace('i', counter)}
            *cursor = scale(word) + 1;
            cursor += 1;
        }} while ({counter} < (count >> 1));
    }}
"""
    scaled = f"""    {counter} = 0;
    if ({guard('(*((u32 *) (((char *) ctx) + 0x14)))')}) {{
        do {{
            *((s32 *) (((char *) ((i * 8) + (*((u8 **) (((char *) ctx) + 0x10))))) + 4)) = 1;
            scaled = {counter} * 8; entry = scaled + (*((u8 **) (((char *) ctx) + 0x10)));
            *((void **) (((char *) entry) + 4)) = (void *) ((*((u32 *) (((char *) entry) + 4))) + 2);
            {counter} += 1;
        }} while ({counter} < ((u32) (*((u32 *) (((char *) ctx) + 0x14)))));
    }}
""".replace("(i * 8)", f"({counter} * 8)")
    strided = f"""    {other} = 0;
    if ({guard('(*((u32 *) (((char *) ctx) + 0x1C)))')}) {{
        stride = 0;
        do {{
            item = stride + (*((u8 **) (((char *) ctx) + 0x18)));
            *((s32 *) (((char *) item) + 8)) = 3;
            {other} += 1;
            stride += {rng.choice(['0xC', '12'])};
        }} while ({other} < ((u32) (*((u32 *) (((char *) ctx) + 0x1C)))));
    }}
"""
    shifted = f"""    {other} = 0;
    if ({guard('(*((u32 *) (((char *) ctx) + 0x1C)))')}) {{
        stride = 0;
        do {{
            item = stride + (*((u8 **) (((char *) ctx) + 0x18)));
            data = *((u8 **) (((char *) item) + 8));
            area = ((u32) (width * height)) >> 1;
            if (!((*((u8 *) (((char *) item) + 0))) & 1)) {{
                if (((int) (((u32) (width * height)) >> 1)) != 0) {{
                    walk = data;
                    do {{
                        *walk = (*walk >> 4) | ((*walk & 0xF) * 0x10);
                        ++walk;
                    }} while (((u32) walk) < ((u32) ((((u32) (width * height)) >> 1) + data)));
                }}
            }}
            {other} += 1;
            stride += 0xC;
        }} while ({other} < ((u32) (*((u32 *) (((char *) ctx) + 0x1C)))));
    }}
"""
    if rng.random() < .5:
        shifted = shifted.replace("((u32) ((((u32) (width * height)) >> 1) + data))", "((u32) (area + data))")
    addrsum = f"""    {counter} = 0;
    if ({guard('(*((u32 *) (((char *) ctx) + 0x1C)))')}) {{
        do {{
            item = {counter} * 12 + (*((u8 **) (((char *) ctx) + 0x18)));
            *((s32 *) (((char *) item) + 8)) = 3;
            {counter} += 1;
        }} while ({counter} < ((u32) (*((u32 *) (((char *) ctx) + 0x1C)))));
    }}
"""
    forloop = f"""    for ({counter} = 0; {counter} < n; {counter} += 1) {{
        use({counter});
    }}
"""
    pool = [walk, scaled, strided, shifted, forloop, walk, scaled, strided, shifted, addrsum, addrsum]
    return [rng.choice(pool) for _ in range(rng.randint(1, 4))], counter, other


def variants(rng):
    itype = rng.choice(["u32", "u32", "s32", "int"])
    bl, counter, other = blocks(rng, itype)
    decls = dict(DECLS)
    decls["i" if counter == "i" else "j"] = f"    {itype} {counter};\n"
    decls[other] = f"    {rng.choice(['u32', 'u32', 's32'])} {other};\n"
    if rng.random() < .3:
        decls.pop("pad")
    names = list(decls)
    if rng.random() < .2:
        names.remove(rng.choice(names))
    src = "void unpack(void *ctx) {\n" + "".join(decls[n] for n in names) + "    base = load(ctx);\n    limit = count >> 1;\n" + "".join(bl) + "    done();\n}\n"
    swaps = [("i += 1", "i += 2"), ("do {", "while (1) {"), ("continue;", "break;"), ("u32 ", "s32 "), ("0xC", "0xD"), ("(*cursor", "(*curs"),
             ("+= 1;", "+= 1; continue;"), ("*cursor = ", "cursor = "), (" != 0)", " != 1)"), ("}\n    done", "}\n    goto L;\n    done"), (">> 1", ">> 2")]
    for _ in range(rng.choice([0, 0, 0, 1, 1, 2])):
        old, new = rng.choice(swaps)
        src = src.replace(old, new, 1)
    name = "unpack" if rng.random() > .03 else "nope"
    return [src, name]


FUNCTIONS = {"counted_loop_shapes.variants": variants}
