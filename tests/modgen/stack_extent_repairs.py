"""Generators for stack_extent_repairs (tests/module_diff.py)."""
from . import common

NAMES = ["func_80001000", "load", "f"]
TYPES = ["s32", "u8", "char", "s16", "f32", "f64", "u64", "void *", "M2C_UNK", "struct X"]


def asm(rng, offs):
    rows = []
    for o in offs:
        rows.append(rng.choice([f"sw $s0, {hex(o)}($sp)", f"sd $ra, {o}($sp)", f"addiu $a0, $sp, {hex(o)}", f"swc1 $f20, {o}($sp)", f"sb $t0, {hex(o)}($sp)"]))
    if rng.random() < .03:
        rows.append("sw $a0, 08($sp)")
    return "\n".join(rows)


def function(rng, name, offs):
    lines = []
    for o in offs:
        t = rng.choice(TYPES)
        lines.append(f"    {t} sp{o:X};")
    body = []
    for o in offs:
        v = f"sp{o:X}"
        body.append(rng.choice([f"sprintf(&{v}, \"x\");", f"strcpy(&{v}, name);\n    if ({v} != 0) {{ g(); }}", f"f(&{v});\n    {v} = 1;", f"x = {v};", f"f(& {v}); h(&{v}, {v}.a);", f"y = &{v};", f"return &{v};"]))
    if rng.random() < .1:
        body.append(common.c_text(rng, 3))
    return "void %s(void) {\n%s\n    %s\n}\n" % (name, "\n".join(lines), "\n    ".join(body))


def variants(rng):
    name = rng.choice(NAMES)
    offs = sorted(rng.sample([0x10, 0x18, 0x20, 0x30, 0x38, 0x50, 0x58], rng.randint(1, 3)))
    parts = [function(rng, n, rng.sample(offs, len(offs))) for n in rng.sample(NAMES, rng.randint(1, 2))]
    if not any(f" {name}(" in p for p in parts):
        parts.append(function(rng, name, offs))
    rng.shuffle(parts)
    marks = offs + [rng.choice([0x40, 0x50, 0x58, 0x60, 0x70, 0x30]) for _ in range(rng.randint(0, 2))]
    return ["\n".join(parts), name, asm(rng, marks) if rng.random() < .95 else ""]


FUNCTIONS = {"stack_extent_repairs.variants": variants}
