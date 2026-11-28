"""Generators for stack_slots_one_buffer (tests/module_diff.py)."""
from . import common

NAMES = ["f", "func_80006000", "setup"]
WORDS = ["s32", "u32", "M2C_UNK", "M2C_UNK32", "int", "unsigned", "long", "unsigned\tint"]


def source(rng, name):
    if rng.random() < 0.05:
        return common.c_text(rng, 20)
    indent = rng.choice(["    ", "\t"])
    if rng.random() < 0.08:
        ty1 = rng.choice(["s32", "u32", "int"])
        ty2 = ty1 if rng.random() < 0.5 else rng.choice([w for w in ("s32", "u32", "int") if w != ty1])
        pty = rng.choice(["char", "u8", "s8"])
        return (
            f"/* é */\ns32 {name}(void) {{\n"
            f"{indent}{pty} pad[8];\n"
            f"{indent}{{\n{indent}{indent}{ty1} sp10;\n{indent}{indent}g(&sp10);\n{indent}}}\n"
            f"{indent}{{\n{indent}{indent}{ty2} sp10;\n{indent}{indent}h(&sp10);\n{indent}}}\n"
            f"{indent}return 0;\n}}\n"
        )
    n_slots = rng.choice([1, 2, 2, 3, 4])
    offs = rng.sample(["18", "5C", "08", "2c", "A0"], n_slots)
    if rng.random() < 0.02:
        offs[0] = "FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF"
    decls = []
    if rng.random() < 0.3:
        decls.append(f"{indent}f32 sp04;")
    for off in offs:
        ty = rng.choice(WORDS)
        decls.append(f"{indent}{ty} sp{off};")
    pad_count = rng.choice([0, 1, 1, 1, 2])
    for pk in range(pad_count):
        pty = rng.choice(["char", "u8", "s8"])
        pname = rng.choice(["frame_pad", f"pad_{pk}"])
        psize = rng.choice(["504", "13", "4080", "4097", "99999999999999999999"])
        decls.insert(rng.randint(0, len(decls)), f"{indent}{pty} {pname}[{psize}];")
    uses = []
    for i, off in enumerate(offs):
        if rng.random() < 0.1 and i == len(offs) - 1:
            continue  # unused slot
        if rng.random() < 0.12:
            uses.append(f"{indent}h(sp{off});")
        elif rng.random() < 0.12:
            uses.append(f"{indent}h(p->sp{off});")
        elif rng.random() < 0.25:
            uses.append(f"{indent}g(arg1, & \n{indent}sp{off});")
        else:
            uses.append(f"{indent}g(arg1, &sp{off});")
            if rng.random() < 0.3:
                uses.append(f"{indent}h((&sp{off}));")
    unclosed = "" if rng.random() < 0.95 else "\n    if (1) {"
    return (f"/* é */\ns32 {name}(s32 arg0, M2C_UNK arg1) {{\n"
            + "\n".join(decls) + "\n\n" + "\n".join(uses)
            + f"{unclosed}\n{indent}return 0;\n}}\n")


def args(rng):
    name = rng.choice(NAMES)
    fn = name if rng.random() < 0.92 else "other"
    return [source(rng, fn), name]


FUNCTIONS = {"stack_slots_one_buffer.variants": args}
