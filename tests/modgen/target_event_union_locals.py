"""Generators for target_event_union_locals (tests/module_diff.py)."""

NAMES = ["f", "dispatch_audio", "func_80006000"]


def build_source(rng, name):
    lines = [
        "    s32 unksp29;",
        "    s32 unksp2A;",
        "    s32 sp20;",
        "    void *sp24;",
        "    s32 sp28;",
        "    u8 sp2C;",
    ]
    if rng.random() < 0.06:
        lines.pop(rng.randrange(len(lines)))
    if rng.random() < 0.08:
        lines.append("    volatile s32 v;")
    if rng.random() < 0.06:
        lines.append("    s32 __repair_event;")
    body = [
        "    {",
        "        void *sp24_a1;",
        "        s32 sp28_a1;",
        "        sp20 = 0x16; sp24_a1 = voice; sp28_a1 = value;",
        "        alEvtqPostEvent(queue, &sp20, delay);",
        "    }",
        "    {",
        "        void *sp24_a2;",
        "        u8 sp2C_a1;",
        "        s32 sp28_a2;",
        "        sp20 = 0x17; sp24_a2 = voice; sp2C_a1 = chan; sp28_a2 = value;",
        "        alEvtqPostEvent(queue, &sp20, delay);",
        "    }",
        "    sp20 = 6; sp24 = voice; sp2C = chan; sp28 = value;",
        "    alEvtqPostEvent(queue, &sp20, delay);",
        "    {",
        "        s32 sp28_a3;",
        "        sp20 = 0x15; sp28_a3 = 0x80; unksp29 = key; unksp2A = 0;",
        "        alEvtqPostEvent(queue, &sp20, delay);",
        "    }",
    ]
    extra = rng.choice([
        "", "", "", "",
        "    use(sp24);",
        "    use(sp20);",
        "    other(&sp20);",
        "    __LINE__;",
    ])
    if extra:
        body.append(extra)
    return f"void {name}(void) {{\n" + "\n".join(lines + body) + "\n}\n"


def build_asm(rng, base):
    lines = []
    for _ in range(2):
        lines += [
            f"addiu $a1, $sp, {rng.choice([hex(base), str(base)])}",
            f"sh $v0, 0x{base:x}($sp)",
            f"sw $s1, 0x{base + 4:x}($sp)",
            "jal alEvtqPostEvent",
            f"sw $v1, 0x{base + 8:x}($sp)",
        ]
    lines.append(f"sb $v0, 0x{base + 12:x}($sp)")
    for off in (base + 8, base + 9, base + 10):
        if rng.random() < 0.88:
            lines.append(f"{rng.choice(['sb', 'SB'])} $v0, {rng.choice([f'0x{off:x}', f'0x{off:X}', str(off)])}($sp)")
    if rng.random() < 0.03:
        lines.append("sh $v0, 010($sp)")
    return "\n".join(lines) + "\n"


def args(rng):
    name = rng.choice(NAMES)
    fn = name if rng.random() < 0.93 else "other"
    base = rng.choice([0x20] * 7 + [0x24, 0x1C])
    src = build_source(rng, fn)
    asm = None if rng.random() < 0.05 else build_asm(rng, base)
    r = rng.random()
    if r < 0.25:
        return [src, name, asm]
    if r < 0.30:
        return [src, name, asm, None]
    hdr = rng.choice(["", "#define chan collision", "#define sp24 x", "typedef volatile int s32;", "/* ok */"])
    return [src, name, asm, hdr]


FUNCTIONS = {"target_event_union_locals.variants": args}
