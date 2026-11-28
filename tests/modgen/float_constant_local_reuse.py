"""Generators for float_constant_local_reuse (tests/module_diff.py): float locals reused as constant carriers, varied."""
from . import common


def variants(rng):
    decl = rng.choice(["    f32 pitch, pan;"] * 3 + ["    float pitch, pan;", "    f32 pitch;\n    f32 pan;", "    f32 pitch, pan, extra;", "    s32 pitch, pan;"])
    names = ["pitch", "pan", "extra"]
    lines = ["    pitch = get_pitch();"]
    lit = rng.choice(["10.0f", "1.5F", ".5f", "3.f", "10.0f", "10.0f", "10.0", "7"])
    op = rng.choice(["-=", "+=", "-=", "-=", "+=", "-=", "="])
    pre = rng.choice(["    ", "", "\t", "    "])
    lines.append(f"    if (pitch > 10.0f) {{\n{pre}pitch {op} {lit};\n        send(pitch);\n    }}")
    if rng.random() < .3:
        lines.append(f"    {rng.choice(names)} {rng.choice(['-=', '+='])} {rng.choice(['2.0f', '4.25f'])};")
    nxt = rng.choice(["    pan = get_pan();"] * 5 + ["    pan = pan + 1.0f;", "    pan == 1;", "    send(pan);\n    pan = 2;",
                      "    use(&pan);\n    pan = 1;", "    pan = (pan);", "    pan=0;"])
    lines.append(nxt)
    lines.append("    send(pan);")
    if rng.random() < .1:
        lines.insert(rng.randrange(len(lines)), rng.choice(["    goto end;", "    volatile int z;", "    asm(\"nop\");"]))
    if rng.random() < .15:
        lines.append(common.c_text(rng, 4))
    src = "void f(void) {\n" + decl + "\n" + "\n".join(lines) + "\n}\nvoid g(void) {\n    f32 pan;\n    pan = 1.0f;\n}\n"
    flags = rng.choice([["-O1"]] * 5 + [["-O1", "-G0"], ["-O2"], [], ["-G0", "-O1"]])
    header = rng.choice([""] * 6 + ["typedef float f32;", "typedef volatile float f32;", "#define f32 volatile float", "#undef float"])
    return [src, rng.choice(["f"] * 9 + ["g", "missing"]), flags, header]


FUNCTIONS = {"float_constant_local_reuse.variants": variants}
