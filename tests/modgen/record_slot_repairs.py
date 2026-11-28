"""Generators for record_slot_repairs (tests/module_diff.py)."""
from . import common


def variants(rng):
    tables = ["D_8011F2F2", "D_8011F2F4", "D_80120000"]
    tabs = [rng.choice(tables) for _ in range(rng.randint(1, 2))]
    decls = []
    for t in tabs:
        decls.append(rng.choice(["extern u8 %s[];", "extern M2C_UNK %s;", "extern s32 %s;", "extern volatile char %s [ ] ;", "extern f32 %s;"]) % t)
    body = []
    if rng.random() < .5:
        body.append("s32 off;")
    for _ in range(rng.choice([1, 1, 2, 3])):
        t = rng.choice(tabs)
        stride = rng.choice(["100", "0x64", "0x40", "12", "4", "8", "0x20"] if rng.random() < .97 else ["010", "9"])
        index = rng.choice(["arg0", "(arg0 & 0xFFFF)", "arg0 + 1", "arg0 / 2", "arg0", "(arg0 & 0xFF)", "k(arg0)", "a++", "x = 1", "&b"] if rng.random() < .85 else ["k(arg0)", "a++", "x = 1", "&b"])
        cast = rng.choice(["(u16 *)", "(u8 *)", "(u32 *)", "(f32 *)", "(s16 *)", "", "", "( u16 * )", "(Foo *)"])
        if rng.random() < .4:
            body.append(f"off = {index} * {stride};")
            operand = "off"
            if rng.random() < .1:
                operand = "off2"
            body.append(f"*(&{t} + {operand}) = *(&{t} + {operand}) | 8;")
        else:
            amp = rng.choice(["", "&", "& "])
            body.append(f"*{cast}({amp}{t} + {index} * {stride}) |= 0x10;")
            if rng.random() < .08:
                body.append(f"h({t});")
            if rng.random() < .1:
                body.append(f"*{cast}({t} + (({index}) * {stride})) = 0;")
    if rng.random() < .1:
        body.append(common.c_text(rng, 4))
    name = "f" if rng.random() < .93 else "g"
    pre = "\n".join(decls) + "\n\n"
    source = pre + "void f(s32 arg0) {\n    " + "\n    ".join(body) + "\n}\n"
    return [source, name]


FUNCTIONS = {"record_slot_repairs.variants": variants}
