"""Generators for field_increment_reread: a temporary holding `place +/- step`, stored back and re-read, with hazards between."""


def args(rng):
    ind = "    "
    style = rng.random()
    ty = rng.choice(["s32", "s32", "u32", "int", "unsigned int", "u16", "M2C_UNK"])
    if style < .55:
        base = rng.choice(["self", "self", "other"])
        off = rng.choice(["0x34", "0x34", "010", "0x38", "52"])
        pty = rng.choice(["s32 *", "s32 *", "u16 *", "u32 *"])
        place = f"M2C_FIELD({base}, {pty}, {off})"
        stored = place if rng.random() < .9 else f"M2C_FIELD({base}, {pty}, 0x40)"
        other = lambda: f"M2C_FIELD(self, {rng.choice(['s32', 'u16'])} *, {rng.choice(['0x3C', '0x6A', '0x34', '0x3A'])})"
    elif style < .85:
        place = "self->timer"
        stored = place
        other = lambda: rng.choice(["self->frame", "self->phase", "self->timer", "peer->frame"])
    else:
        place = "gTimer"
        stored = place
        other = lambda: rng.choice(["gFrame", "gOther", "*ptr", "arr[1]", "self->x"])
    op = rng.choice(["+", "-", "+"])
    step = rng.choice(["1", "2", "0x10", "010", "3U"])
    lines = [f"{ind}sum = {place} {op} {step};", f"{ind}{stored} = sum;"]
    for _ in range(rng.randint(0, 3)):
        k = rng.random()
        if k < .3:
            lines.append(f"{ind}{other()} = (s32) ({other()} + 0x123);")
        elif k < .6:
            lines.append(f"{ind}{other()} = {other()} + (sum >> 2);")
        elif k < .7:
            lines.append(f"{ind}other(self);")
        elif k < .8:
            lines.append(f"{ind}if (sum) {{ x = 1; }}")
        elif k < .85:
            lines.append(f"{ind}sum = 3;")
        elif k < .9:
            lines.append(f"{ind}x = sum ? 1 : sum;")
        else:
            lines.append(f"{ind}{other()} += sum;")
    if rng.random() < .8:
        lines.append(f"{ind}done(self);")
    decl2 = rng.choice(["", f"{ind}s32 sum2;\n", f"{ind}s32 *ptr;\n"])
    if style >= .85 and rng.random() < .7:
        pre = "s32 gTimer;\ns32 gFrame;\n"
    else:
        pre = ""
    src = f"{pre}void tick(void *self)\n{{\n{ind}{ty} sum;\n{decl2}\n" + "\n".join(lines) + "\n}\n"
    if rng.random() < .1:
        src = src.replace("sum", "tmp")
    return [src, rng.choice(["tick"] * 19 + ["nope"])]


FUNCTIONS = {"field_increment_reread.variants": args}
