"""Generators for offset_store_order: runs of record stores in m2c's spellings (byte offsets, unions, indexes), with locals and barriers."""
NAME = "build"

TYPES = ["f32", "f32", "s32", "u32", "s16", "u16", "s8", "u8", "f64", "unsigned int", "const f32", "int", "short"]
VALUES = ["zero", "arg1", "arg2", "-sy", "0", "1.0f", "(f32) (cy * sx)", "(f32) (cx * cy)", "t * cy", "(f32) (u + sx)", "u", "(f32) -sy", "(s32) t",
          "foo(arg1)", "arg3[1]", "sx++"]


def off(rng, o):
    return rng.choice([str(o), hex(o).upper().replace("0X", "0x"), f"{o:#x}"]) if rng.random() < .5 else str(o)


def store(rng, base, o, ty, val):
    r = rng.random()
    if r < .45:
        return f"(*({ty} *)((char *)({base}) + {off(rng, o)})) = {val};"
    if r < .65:
        return f"*({ty} *)((char *){base} + {off(rng, o)}) = {val};"
    if r < .72:
        return f"*({ty} *)((char *){base}) = {val};"
    if r < .82:
        return f"{{ union {{ f32 f; int i; }} v; v.f = {val}; *(int *)((char *){base} + {off(rng, o)}) = v.i; }}"
    if r < .9:
        return f"{base}[{o // 4}] = {val};"
    return f"{base}[{off(rng, o // 4)}] = {val};"


def args(rng):
    n = rng.randint(3, 9)
    offsets = rng.sample(range(0, 64, 4), n)
    if rng.random() < .1:
        offsets[0] = offsets[1] + rng.choice([0, 2])  # overlap
    base = rng.choice(["arg0", "arg0", "rec"])
    lines = ["    f32 sx; f32 cx; f32 sy; f32 cy; f32 t; f32 u; f32 zero;", "    sx = sinApprox(arg1);" if rng.random() < .8 else ""]
    locals_ = ["    t = cx * sy;", "    u = t * cy;", "    t += sx;", "    sy -= 1;", "    u = foo(t);", "    cx = arg1 * 2;"]
    items = []
    for o in offsets:
        items.append(store(rng, base if rng.random() > .06 else "other", o, rng.choice(TYPES), rng.choice(VALUES)))
    for _ in range(rng.randint(0, 3)):
        items.insert(rng.randint(0, len(items)), rng.choice(locals_).strip())
    if rng.random() < .15:
        items.insert(rng.randint(0, len(items)), rng.choice(["if (arg1) { t = 1; }", "lbl:", "foo(arg1);", "x = *y;"]))
    sep = rng.choice(["\n    ", "\n    ", " "])
    body = "    " + sep.join(items)
    pre = rng.choice(["", "    goto done;\n", "    asm(\"nop\");\n"]) if rng.random() < .08 else ""
    src = f"f32 sinApprox(f32);\nvoid {NAME}(void *{base}, f32 arg1, f32 arg2, f32 arg3, f32 arg4) {{\n{lines[0]}\n{lines[1]}\n{pre}{body}\n}}\n"
    return [src, rng.choice([NAME] * 20 + ["zz"])]


FUNCTIONS = {"offset_store_order.variants": args}
