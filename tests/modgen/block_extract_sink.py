"""Generators for block_extract_sink (tests/module_diff.py): a bare `{ T v = LOAD; A...; W = v; }` scope followed by plain assignments."""


def scope(rng, ind):
    ty = rng.choice(["f32", "s32", "unsigned int", "const u8 *", "struct S"])
    load = rng.choice(["*(f32 *)(marker + 0x38)", "p->x", "g[2]", "q"])
    mids = [rng.choice(["var_s6 = 1;", "sp37 = arg1;", "t = *p;", "t = a + b;", "x = v;", "y = f(1);", "z = (s32) w;", "k = (a + b) * 2;"])
            for _ in range(rng.choice([0, 1, 2, 2, 3]))]
    store = rng.choice(["cameraAngles[1] = pitch;", "*q = pitch;", "p->y = pitch;", "cam = pitch;", "(*r) = pitch;", "w = other;", "v == pitch;"])
    body = f"\n{ind}  {ty} pitch = {load};" + "".join(f"\n{ind}  {m}" for m in mids) + f"\n{ind}  {store}"
    return f"{ind}{{{body}\n{ind}}}\n"


def args(rng):
    name = rng.choice(["f"] * 9 + ["a::b"])
    ind = rng.choice(["  ", "    "])
    parts = []
    for _ in range(rng.randint(1, 2)):
        parts.append(f"{ind}cameraAngles[0] = yaw;\n")
        parts.append(scope(rng, ind))
        for _ in range(rng.randint(0, 5)):
            parts.append(ind + rng.choice(["temp_s4 = &table + kind * 0xE8;", "u = 1;", "pitch = 2;", "cameraAngles = 3;", "n = *m;", "o = f(1);", "e = 0;"]) + "\n")
    body = "".join(parts)
    if rng.random() < .15:
        body = f"{ind}if (c) {{\n{body}{ind}}}\n{ind}tail = 0;\n"
    src = f"void {name}(s32 arg1) {{\n{body}}}\n"
    return [src, name if rng.random() < .95 else "zz", rng.choice(["mips"] * 9 + ["arm", None])]


FUNCTIONS = {"block_extract_sink.variants": args}
