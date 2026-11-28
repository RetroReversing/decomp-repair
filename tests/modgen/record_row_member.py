"""Generators for record_row_member (tests/module_diff.py): m2c-style `*((T *) (((char *) (B + (E * S))) + O))` accesses."""
from . import common

NAMES = ["func_80001234", "foo", "Foo::bar"]
TYPES = ["u8", "s8", "u16", "s16", "u32", "s32", "f32", "f32", "s32", "u64", "char"]


def site(rng, base, size):
    e = rng.choice(["idx", "i", "temp_v0", "a + 1", "(x)", "n * 2"])
    off = rng.choice([0x1FE, 0x200, 0x204, 0x1F8, 0x208, 0x1FF, 0x210, 0, 4, 8, 12, "0x20A", "010", 0x400])
    off = off if isinstance(off, str) else rng.choice([hex(off), str(off)])
    sp = lambda: rng.choice(["", " ", "  "])
    size = size if rng.random() < .93 else rng.choice([3, 6, 128, 1])
    t = rng.choice(TYPES)
    body = f"*{sp()}(({t} *) (((char *) ({base} + ({e} * {size}))) + {off}))"
    return body if rng.random() < .9 else body.replace(")) +", "))\n +", 1)


def source(rng, name):
    bases = rng.sample(["temp_s1", "arg0", "owner", "p"], rng.randint(1, 2))
    lines = []
    for _ in range(rng.randint(0, 5)):
        base = rng.choice(bases)
        size = rng.choice([8, 8, 8, 16, 4, 32])
        k = rng.random()
        if k < .7:
            lines.append(f"    {site(rng, base, size)} = {rng.choice(['0', 'x', '1.0f'])};")
        elif k < .8:
            lines.append(f"    y = {site(rng, base, size)};")
        elif k < .9:
            lines.append("    // " + site(rng, base, size) + ";")
        else:
            lines.append("    " + common.c_text(rng, 4))
    brace = rng.choice([" {", "\n{"])
    pre = "#include \"x.h\"\n" if rng.random() < .2 else ""
    return f"{pre}void {name}(s32 arg0){brace}\n" + "\n".join(lines) + "\n}\n"


def args(rng):
    name = rng.choice(NAMES)
    return [source(rng, name), name if rng.random() < .95 else "other"]


FUNCTIONS = {"record_row_member.variants": args}
