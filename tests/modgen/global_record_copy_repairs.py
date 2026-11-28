"""Generators for global_record_copy_repairs (tests/module_diff.py)."""
from . import common
from .wave3_m_common import func


def read(rng, base, off):
    h = f"{off:#x}"
    return rng.choice([
        f"M2C_FIELD({base}, s32 *, {h})", f"M2C_FIELD({base}, u32 *, {off})", f"(s32) M2C_FIELD( {base} , f32 * , {h} )",
        f"((Rec *) {base})->field_{off:X}", f"*(s32 *) ((char *) ({base}) + {h})", f"*(u32 *)((char *)({base}) + {off})"])


def variants(rng):
    n = rng.randint(1, 9)
    addr = rng.choice([0x8011F108, 0x80000100, 0x8011F10C])
    base = rng.choice(["arg0", "arg1", "ptr"])
    off0 = rng.choice([0, 0, 4, 8, 0x10])
    ind = rng.choice(["    ", "    ", "\t"])
    lines = []
    for k in range(n):
        a = addr + 4 * k
        o = off0 + 4 * k
        if rng.random() < .08:
            a += 4
        if rng.random() < .08:
            o += 4
        b = base if rng.random() > .08 else "other"
        lines.append(f"{ind}D_{a:08X} = {read(rng, b, o)};")
    if rng.random() < .15:
        lines.insert(rng.randint(0, len(lines)), rng.choice([f"{ind}x();", "", f"{ind}  D_80000000 = 1;"]))
    if rng.random() < .02:
        lines.append("    if (a) {")
        lines.append(f"    D_{addr:08X} = M2C_FIELD(arg0, s32 *, 010);")
        lines.append("    }")
    body = "\n".join(lines)
    if rng.random() < .05:
        body += "\n" + common.c_text(rng, 4)
    src = func(rng, body)
    sym = f"D_{addr:08X}" if rng.random() > .1 else "D_80000000"
    asm = rng.choice([f"addiu $a2, $a2, %lo({sym})", f"addiu $a2, $a3, %lo({sym})", f"addiu  $v0 , $v0 , %lo( {sym} )", ""])
    if rng.random() < .1:
        src = src.replace("D_8011F108", "D_8011F108", 1)
    name = "func_80001234" if rng.random() < .95 else "missing"
    return [src, name, asm]


FUNCTIONS = {"global_record_copy_repairs.variants": variants}
