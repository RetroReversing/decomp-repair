"""Generators for stack_array_extent (tests/module_diff.py): `type spNN[count];` arrays passed to calls, with assembly stack marks
beyond the array so the room is larger than the declared count."""
from . import common

NAMES = ["func_80001000", "load", "f"]
TYPES = ["s32", "u8", "char", "s16", "f32", "u64", "void", "M2C_UNK", "struct X"]


def variants(rng):
    name = rng.choice(NAMES)
    offs = sorted(rng.sample([0x10, 0x18, 0x20, 0x28, 0x30, 0x40], rng.randint(1, 3)))
    decls, body, marks = [], [], []
    for o in offs:
        t = rng.choice(TYPES[:7] if rng.random() < .9 else TYPES)
        count = rng.choice(["2", "3", "0x2", "1", "0", "4", "02" if rng.random() < .05 else "2"])
        decls.append(f"    {t} sp{o:X}[{count}];")
        v = f"sp{o:X}"
        body.append(rng.choice([f"f({v});", f"g(1, {v}, 2);", f"h( {v} );", f"x = {v}[0];", f"k(&{v});", f"m({v}, {v});"]))
        marks.append(o + rng.choice([4, 8, 0xC, 0x10, 0x14, 0x20, 0x400, 0x500]))
    if rng.random() < .1:
        body.append(common.c_text(rng, 3))
    asm = "\n".join(rng.choice([f"sw $s0, {hex(m)}($sp)", f"addiu $a0, $sp, {hex(m)}", f"sb $t0, {m}($sp)"]) for m in marks)
    src = "void %s(void) {\n%s\n    %s\n}\n" % (name, "\n".join(decls), "\n    ".join(body))
    if rng.random() < .1:
        src = "void other(void) {}\n" + src
    return [src, name if rng.random() < .96 else "zz", asm if rng.random() < .95 else ""]


FUNCTIONS = {"stack_array_extent.variants": variants}
