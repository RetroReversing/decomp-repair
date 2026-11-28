"""Generators for global_command_run: batched M2C_FIELD writes through a global cursor."""
from . import common

NAMES = ["func_80001000", "menu_draw", "f"]
PTR_TYPES = ["s32 *", "u32 *", "M2C_UNK *", "M2C_UNK32 *", "void *", "u8 *"]


def source(rng, name):
    lines = []
    if rng.random() < 0.1:
        lines.append("typedef struct { u32 w0; u32 w1; } __repair_cmd;")
    lines.append("extern void *gfx;")
    lines.append(f"void {name}(s32 a, s32 b, s32 c, s32 d) {{")
    lines.append("    void *temp_v1;")
    lines.append("    void *temp_t0;")
    r = rng.random()
    if r < 0.35:
        lines.append("    temp_v1 = gfx + 8;")
        lines.append(f"    M2C_FIELD(gfx, {rng.choice(PTR_TYPES)}, 4) = b;")
        lines.append("    temp_t0 = temp_v1 + 8;")
        lines.append(f"    M2C_FIELD(gfx, {rng.choice(PTR_TYPES)}, 0) = a;")
        lines.append(f"    M2C_FIELD(temp_v1, {rng.choice(PTR_TYPES)}, 4) = d;")
        lines.append("    gfx = temp_v1;")
        lines.append("    gfx = temp_t0;")
        lines.append(f"    M2C_FIELD(temp_v1, {rng.choice(PTR_TYPES)}, 0) = c;")
    elif r < 0.65:
        step = rng.choice(["8", "0x8", "٢", "010", "٠١٠", "0x" + "1" * 40, "9" * 4305])
        lines.append("    temp_v1 = gfx;")
        lines.append(f"    gfx += {step};")
        lines.append("    M2C_FIELD(temp_v1, s32 *, 0) = a;")
        if rng.random() < 0.85:
            lines.append("    M2C_FIELD(temp_v1, u32 *, 4) = b;")
    elif r < 0.85:
        # Entry=True case: M2C_FIELD(gfx, ...) after gfx = temp_v1 + 0x10
        lines.append("    temp_v1 = gfx + 8;")
        lines.append("    M2C_FIELD(gfx, s32 *, 0) = a;")
        lines.append("    M2C_FIELD(gfx, s32 *, 4) = b;")
        lines.append("    gfx = temp_v1 + 8;")
        lines.append("    M2C_FIELD(gfx, s32 *, 8) = c;")
        lines.append("    M2C_FIELD(gfx, s32 *, 12) = d;")
    else:
        lines.append("    temp_v1 = gfx + 8;")
        lines.append("    M2C_FIELD(gfx, s32 *, 0) = temp_v1;")
        lines.append("    gfx = temp_v1;")
    if rng.random() < 0.12:
        lines.append("    use(temp_v1);")
    if rng.random() < 0.12:
        lines.append("    " + common.c_text(rng, 2).replace("\n", " "))
    lines.append("}")
    return "\n".join(lines) + "\n"


def args(rng):
    name = rng.choice(NAMES)
    fn = name if rng.random() < 0.92 else "other"
    return [source(rng, fn), name]


FUNCTIONS = {"global_command_run.variants": args}
