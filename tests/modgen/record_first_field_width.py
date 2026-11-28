"""Generators for record_first_field_width (tests/module_diff.py): `typedef struct { T f0; u8 pad[N]; } Name;` records with a global and target loads through `%lo(D)`."""

TYPES = ["u16", "s16", "s32", "u32", "int", "short", "f32", "float", "f64", "double", "u16", "s32", "u32", "Foo"]
OPS = ["lbu", "lb", "lbu", "lb", "lhu", "lh", "lw", "sb", "sh", "sw", "lwc1", "swc1", "ldc1", "sdc1"]


def args(rng):
    recs, decls, asm = [], [], []
    for i in range(rng.randint(1, 3)):
        rn = rng.choice(["Slot", "Row", f"R{i}"]) + (str(i) if rng.random() < .5 else "")
        t = rng.choice(TYPES)
        pad = rng.choice(["u8", "s8", "char", "unsigned char", "u8", "u8", "u16"])
        sp = rng.choice([" ", "  ", "\n    "])
        recs.append(f"typedef struct {{{sp}{t} f0;{sp}{pad} pad[{rng.choice([0, 1, 14, 622])}];{sp}}} {rn};")
        for j in range(rng.randint(1, 2)):
            g = f"D{i}{j}"
            decls.append(rng.choice([f"extern {rn} {g}[];", f"extern {rn} {g};", f"  extern {rn} {g}[4];"] * 3 + [f"extern {rn} {g}"]))
            for _ in range(rng.randint(1, 3)):
                asm.append(f"/* {rng.randint(0, 99)} */ {rng.choice(OPS)} $v0, %lo({g})($a{rng.randint(0, 3)})")
        if rng.random() < .2:
            asm.append(f"lw $v0, %lo({rn})($a0)")
    name = rng.choice(["f", "func_8001", "g"])
    src = "\n".join(recs + decls) + f"\nint {name}(void) {{ return 0; }}\n"
    a = "\n".join(asm)
    return [src, name if rng.random() < .95 else "zz", a if rng.random() < .95 else ""]


FUNCTIONS = {"record_first_field_width.variants": args}
