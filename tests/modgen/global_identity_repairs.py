"""Generators for global_identity_repairs (tests/module_diff.py): typed pointer cells, aliases, with a listing that reaches the addresses."""
from .mips_templates import itype
from .wave5_l_common import wrap

NAME = "func_80001234"
BASES = [0x80001000, 0x80002000, 0x800A0000]
TYPES = ["Foo", "struct Bar", "s32", "volatile", "const", "u8"]


def listing(rng, targets):
    words = []
    for a in targets:
        hi, lo = (a >> 16) & 0xffff, a & 0xffff
        if lo >= 0x8000:
            hi = (hi + 1) & 0xffff
        reg = rng.choice([8, 9, 10])
        words.append(itype(15, 0, reg, hi))
        words.append(itype(rng.choice([35, 43, 33]), reg, rng.choice([2, 4]), lo))
    pc, lines = 0x80001000, []
    for i, w in enumerate(words):
        if rng.random() < .05:
            pc += 8
        lines.append(f"/* {i * 4:X} {pc:08X} {w & 0xffffffff:08X} */  op")
        pc += 4
    return "\n".join(lines)


def make(rng):
    base = rng.choice(BASES)
    offs = [rng.choice([0, 4, 0x10, 8] * 12 + ["010"]) for _ in range(3)]
    cells = []
    targets = []
    for o in offs:
        t = rng.choice(TYPES)
        if rng.random() < .3:
            a = base + (int(o, 0) if isinstance(o, str) and o != "010" else (o if not isinstance(o, str) else 8))
            cells.append(f"(*({t} **)0x{a:08X})")
        else:
            cells.append(f"(*({t} **)(D_{base:08X} + {o if isinstance(o, str) else hex(o)}))")
        if rng.random() < .8:
            targets.append(base + (8 if o == "010" else o))
    decl = [f"extern u8 D_{base:08X}[];"] if rng.random() < .85 else []
    macros = []
    body = []
    for c in cells:
        for _ in range(rng.randint(0, 3)):
            body.append(f"    foo({c});")
        if rng.random() < .3:
            macros.append(f"#define ALIAS{len(macros)} {c}")
            for _ in range(rng.randint(1, 3)):
                body.append(f"    bar(ALIAS{len(macros) - 1});")
    if rng.random() < .1:
        body.append("    Foo *ALIAS0;")
    if rng.random() < .2:
        decl.append(f"extern Foo *D_{base:08X};" if rng.random() < .5 else f"extern Baz *D_{base:08X};")
    header = "\n".join(decl + macros) if rng.random() < .6 else "\n".join(decl)
    pre = "" if rng.random() < .7 else "\n".join(macros) + "\n"
    src = wrap(rng, NAME, "\n".join(body), pre=pre)
    return [src, NAME if rng.random() < .95 else "x", "mips" if rng.random() < .95 else "arm", listing(rng, targets), header]


FUNCTIONS = {"global_identity_repairs.variants": make}
