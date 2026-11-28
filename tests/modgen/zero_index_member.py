"""Generators for zero_index_member (tests/module_diff.py): m2c bodies with a zero local indexing D_ arrays and nearby scalars."""
from . import common

ARRAYS = ["D_801E9990", "D_801E9A20", "D_80100000"]
OFFS = [0x8, 0x30, 0x1FF, 0x200, 0x201, 0x0, 0x90, 0x10, 0x30, 0x8, 0x1FF]
TYPES = ["s32", "u8", "s16", "f32", "unsigned int", "unsigned  short", "signed char", "long", "u64", "struct Foo", "volatile s32", "const s32"]


def sym(base, off):
    return f"D_{base + off:08X}"


def body(rng, player, scalars, arr):
    lines = [rng.choice([f"{player} = 0;"] * 6 + [f"{player} = 0 ;", f"{player} = 1;", f"{player} += 2;", f"{player}++;", f"x = &{player};", ""])]
    lines.append(rng.choice([f"{arr}[{player}].x = 1;", f"x = {arr}[{player}];", f"D_80999999[{player}] = 2;", f"q = D_xx[{player}];"]))
    for _ in range(rng.randint(1, 5)):
        s = rng.choice(scalars + [sym(0x801E9990, 0x30)])
        lines.append(rng.choice([f"if ({s} == 1) {{ y = 2; }}"] * 3 + [f"{s} = {player};", f"y = &{s};", f"z = {s}[1];", f"w = {s}.f;", f"foo({s} + 1);",
                                 f"state = step({player});", f"{player} = 0;", f"{player} == 0;", f"{arr}[{player}].y = {s};"]))
    return "\n    ".join(l for l in lines if l)


def variants(rng):
    arr = rng.choice(ARRAYS)
    base = int(arr[2:], 16)
    scalars = [sym(base, rng.choice(OFFS)) for _ in range(rng.randint(1, 3))]
    decls = []
    declared = list(dict.fromkeys(scalars))
    hdr = []
    for sname in declared:
        d = f"extern {rng.choice(TYPES[:7] * 3 + TYPES)} {sname};"
        (hdr if rng.random() < .25 else decls).append(d if rng.random() < .9 else common.c_text(rng, 3))
    player = rng.choice(["player", "sp1C", "i"])
    src = "\n".join(decls) + f"\nextern Foo {arr}[];\nvoid func_80001000(void) {{\n    s32 {player};\n    " + body(rng, player, declared or ["D_80000000"], arr) + "\n}\n"
    if rng.random() < .2:
        src += f"void func_80002000(void) {{\n    {player} = 0;\n    x = {arr}[{player}];\n}}\n"
    return [src, rng.choice(["func_80001000"] * 6 + ["func_80002000", "missing"]), "\n".join(hdr)]


FUNCTIONS = {"zero_index_member.variants": variants}
