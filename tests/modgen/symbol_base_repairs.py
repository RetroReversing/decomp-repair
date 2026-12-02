"""Generators for symbol_base_repairs (tests/module_diff.py): globals named at every use, tables and scalars."""

ARRAY_KINDS = ["char", "u8", "s16", "u16", "s32", "unsigned char", "f32", "struct S", "u32"]
SCALAR_KINDS = ["s32", "u8", "s16", "u32", "u8 *", "struct S *", "unsigned char", "f32", "s32 **", "u16"]


def array_use(rng, d):
    return rng.choice([f"(temp_v1 * 4) + {d}", f"{d} + 0x20", f"{d} + temp_v1", f"{d}[temp_v1]", f"{d} - 0x20", f"g({d}, 2)", f"&{d}[3]", f"{d} + i"])


def scalar_use(rng, d, hand):
    return rng.choice([f"h({d}, 0xE);", f"{d} = 0;", f"{d} += 4;", f"{d} |= 8;", f"g(&{d} - 0x20);", f"x = M2C_FIELD({d}, u8 *, 0x10);",
                       f"y = {d}->f;", f"z = *{d};", f"w = {d}[2];", f"x = {d} + 1;", f"if ({d} < 0xCU) {{ g(1); }}", f"{d}();"])


def args(rng):
    syms = []
    decl = []
    for k in range(rng.randint(1, 3)):
        d = f"D_8010{k}00{rng.randint(0, 9)}"
        if rng.random() < .5:
            kind = rng.choice(ARRAY_KINDS)
            decl.append(f"extern {kind} {d}[];")
            syms.append((d, True))
        else:
            kind = rng.choice(SCALAR_KINDS)
            decl.append(f"extern {kind} {d};")
            syms.append((d, False))
    lines = []
    for _ in range(rng.randint(2, 7)):
        d, arr = rng.choice(syms)
        s = f"x = {array_use(rng, d)};" if arr else scalar_use(rng, d, False)
        lines.append("    " + s)
    # structure: plain, else-if, case labels
    form = rng.random()
    d0, arr0 = syms[0]
    if form < .25:
        body = "\n".join(lines) + "\n"
    elif form < .5:
        body = f"    if (arg0 != 4) {{\n        g(0);\n    }} else if ({d0} < 0xCU) {{\n" + "\n".join(lines) + "\n    }\n"
    elif form < .7:
        body = "    switch (arg0) {\n    case 1:\n" + "\n".join(lines) + "\n        break;\n    default:\n        g(1);\n    }\n"
    elif form < .85:
        body = "    if (arg0) {\n" + "\n".join(lines) + "\n    }\n    " + rng.choice(["g(2);", f"x = {d0};", f"{d0} += 4;"]) + "\n"
    else:
        body = "    label:\n" + "\n".join(lines) + "\n"
    if rng.random() < .1:
        body = "    s32 *__base_" + d0 + ";\n" + body
    local = rng.choice(["", "    s32 x;\n    u8 temp_v1;\n", "    register s32 i;\n    s32 arr[4];\n", "    s32 x, y, z, w;\n"])
    src = "\n".join(decl) + "\n\ns32 f(void *arg0) {\n" + local + body + "}\n"
    if rng.random() < .1:
        src = src.replace("extern", "static", 1)
    asm = ""
    if rng.random() < .6:
        for d, arr in syms:
            if rng.random() < .8 and not arr:
                reg = rng.choice(["$v0", "$at", "$a0"])
                val = rng.choice(["$v1", "$v0", "$t0"])
                mask = rng.choice(["0x80", "0x1", "0xFF", "0x100", "010", "4"])
                rows = [f"lui {reg}, %hi({d})", f"addiu {reg}, {reg}, %lo({d})", f"lbu {val}, 0({reg})", f"ori {val}, {val}, {mask}", f"sb {val}, 0({reg})"]
                if rng.random() < .1:
                    rows[1] = "nop"
                asm += "\n".join(f"/* {i*4:X} 80000000 3C020000 */  {r}" for i, r in enumerate(rows)) + "\n"
                # a matching one-shot update in the C
                if rng.random() < .7:
                    m = mask if mask != "010" else "8"
                    src = src.replace("    x = ", f"    {d} |= {m};\n    x = ", 1) if rng.random() < .5 else src.replace("{\n", f"{{\n    {d} |= {m};\n", 1)
    return [src, rng.choice(["f"] * 25 + ["nope"]), asm if rng.random() < .85 else ""]


FUNCTIONS = {"symbol_base_repairs.variants": args}
