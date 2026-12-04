"""Generators for stack_slot_record_copy: m2c's word-by-word stack record copied into a table slot."""
from . import common


def source(rng, name):
    words = rng.choice([4, 4, 4, 3, 2, 6])
    offs = [f"{i*4:#X}".replace("0X", "0x") if i else "0x0" for i in range(words)]
    names = [("sp" + format(i * 4, "X")) for i in range(words)]
    size = words * 4 if rng.random() > .04 else words * 4 + 4
    defs = []
    for n, o in zip(names, offs):
        ty = rng.choice(["s32"] * 12 + ["u32", "f32"])
        defs.append(f"#define {n} (*({ty} *)(sp + {o}))")
    if rng.random() < .03:
        defs.append(defs[0])
    arr = rng.choice(["u8", "u8", "s8", "char"])
    lines = [f"extern s32 gTable;", "extern s32 gCount;", ""] + defs
    lines.append(f"void {name}(void *arg0) {{")
    lines += ["    s32 *count;", f"    {arr} sp[{size}];", "    s32 n;", "    void *slot;", ""]
    fence = rng.random() < .5
    wrap = (lambda s: f"do {{ {s} }} while (0);") if fence else (lambda s: s)
    lines.append("    do { count = &gCount; n = (*count); } while (0);")
    lines.append("    if (n < 64) {")
    inits = []
    for i, n in enumerate(names):
        if rng.random() < .85 or i == 0:
            inits.append(wrap(f"{n} = (s32) M2C_FIELD(arg0, f32 *, {i*4});"))
    bump = rng.choice(["(*count) = n + 1;", "gCount = n + 1;", "*count = n + 1;"])
    if rng.random() < .8:
        pos = rng.randint(0, len(inits))
        inits.insert(pos, rng.choice([f"do {{ {bump} }} while (0);", f"{{ {bump} }}", bump]))
    lines += [f"        {s}" for s in inits]
    lines.append("        slot = (n * 0x10) + gTable;")
    order = list(range(words))
    rng.shuffle(order)
    base = rng.choice(["slot", "slot", "slot", "arg0"])
    cast = rng.choice(["", "", "(s32) ", "(u32) "])
    for i in order:
        off = i * 4 + (0 if rng.random() > .1 else 4)
        lines.append(f"        M2C_FIELD({base if rng.random() > .02 else 'p'}, s32 *, {off:#x}) = {cast}{names[i]};".replace("0X", "0x"))
    if rng.random() < .05:
        lines.append(f"        use(&{names[0]});")
    if rng.random() < .05:
        lines.append("        use(sp);")
    lines += ["    }", "}"]
    if rng.random() < .04:
        lines.insert(len(lines) - 2, "    __repair_frame = 1;")
    return "\n".join(lines) + "\n"


def args(rng):
    name = "append" if rng.random() < .95 else "other"
    return [source(rng, "append"), name]


FUNCTIONS = {"stack_slot_record_copy.variants": args}
