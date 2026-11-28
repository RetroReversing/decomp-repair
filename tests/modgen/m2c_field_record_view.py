"""Generators for m2c_field_record_view (tests/module_diff.py)."""
from . import common

BASES = ["arg0", "arg1", "temp_v0", "sp10", "var_a1"]
TYPES = ["s32", "u8", "s16", "f32", "f64", "u64", "M2C_UNK", "M2C_UNK8", "Foo", "s8"]
OFFS = ["0", "4", "8", "0x8", "0xC", "0x10", "0x88", "2", "1", "12", "-4", "0x14", "0x18", "007", "00", "16"]
NAMES = ["func_80001000", "foo", "bar_baz"]


def access(rng, bases):
    base = rng.choice(bases)
    typ = rng.choice(TYPES)
    stars = rng.choice([" *", " *", " *", " **", "*", " ***"])
    return f"M2C_FIELD({base}, {typ}{stars}, {rng.choice(OFFS)})"


def source(rng):
    name = rng.choice(NAMES)
    bases = rng.sample(BASES, rng.randint(1, 3))
    if rng.random() < .5:
        # consistent layouts so the records are actually built
        offs = rng.sample([0, 4, 8, 12, 16, 32], 3)
        lines = []
        for _ in range(rng.randint(1, 6)):
            b = rng.choice(bases)
            o = rng.choice(offs)
            t = rng.choice(["s32", "s32", "u32", "f32"]) if rng.random() < .8 else "s16"
            lines.append(f"    x = M2C_FIELD({b}, {t} *, 0x{o:X}) + 1;")
    else:
        lines = [f"    x = {access(rng, bases)};" for _ in range(rng.randint(0, 6))]
    pre = rng.choice(["", "static int D;\n", "// func_80001000(\n"])
    head = rng.choice([f"s32 {name}(void *arg0) {{", f"void {name}(s32 arg0, s32 arg1)\n{{", f"{name}(a);", f"#define {name}(x) {{"])
    body = pre + head + "\n" + "\n".join(lines) + "\n}\n"
    if rng.random() < .15:
        body += f"typedef struct {{ int a; }} Rec_{name}_{bases[0]};\n"
    if rng.random() < .1:
        body = "M2C_FIELD(" + body
    return name, body


def variants(rng):
    name, body = source(rng)
    return [body, name if rng.random() < .93 else rng.choice(NAMES)]


FUNCTIONS = {"m2c_field_record_view.variants": variants}
