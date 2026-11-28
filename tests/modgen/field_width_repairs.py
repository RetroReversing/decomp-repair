"""Generators for field_width_repairs (tests/module_diff.py): M2C_FIELD offsets and extern globals against the target's loads."""
from . import common

OPS = ["lb", "lbu", "lh", "lhu", "lw", "lwc1", "ldc1", "sb", "sh", "sw", "swc1", "sdc1"]


def asm(rng):
    rows = []
    for _ in range(rng.randint(0, 8)):
        op = rng.choice(OPS)
        if rng.random() < .55:
            off = rng.choice(["0x10", "16", "0x14", "8", "-4", "0", "", "-0x8", "0X10", "010" if rng.random() < .03 else "0x20"])
            base = rng.choice(["a0", "s0", "v0", "sp", "fp", "s8", "a1"])
            rows.append(f"{op} $t0, {off}(${base})")
        else:
            sym = rng.choice(["D_80001000", "gFlag", "D_80002000"])
            rows.append(f"{op} $t1, %lo({sym})($at)" if rng.random() < .1 else f"{op} $t1, %lo({sym})")
    return "\n".join(rows) + rng.choice(["", "\n"])


def source(rng, name):
    ty = lambda: rng.choice(["s32", "s16", "u16", "u8", "s8", "f32", "f64", "u32", "char", "float", "void", "Foo"])
    field = lambda: f"M2C_FIELD({rng.choice(['arg0', 'p'])}, {ty()} *, {rng.choice(['0x10', '16', '0x14', '8', '-4', '0', '-0x8', '0x20', '0X10', '010'])})"
    ext = "".join(f"extern {ty()} {s};\n" for s in rng.sample(["D_80001000", "gFlag", "D_80002000"], rng.randint(0, 3)))
    uses = "".join(f"    {rng.choice(['x = ', 'y = *', ''])}{rng.choice([field(), 'D_80001000', 'gFlag + 1', 'D_80002000;', 'f(D_80001000)', '&gFlag', 'o->D_80001000', 'D_80002000 = 3'])};\n"
                   for _ in range(rng.randint(0, 5)))
    inner = rng.choice(["", "", "extern s32 D_80001000;\n"])
    return f"{ext}\nvoid {name}(void *arg0) {{\n    void *p;\n{inner}{uses}}}\n"


def args(rng):
    name = rng.choice(["f", "func_80001000"])
    a = asm(rng)
    return [source(rng, name if rng.random() < .95 else "other"), name, a if rng.random() < .93 else ""]


FUNCTIONS = {"field_width_repairs.variants": args}
