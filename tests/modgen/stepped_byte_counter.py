"""Generators for stepped_byte_counter: word counters stepped by one under a byte or halfword mask (m2c style)."""
import random

from . import common

NAMES = ["func_80001000", "read_bits", "f"]


def mask(rng, operand):
    return rng.choice([
        f"({operand} & 0xFF)", f"({operand} & 0xFFFF)", f"(u8) {operand}", f"((u16) {operand})", f"({operand} & 255)",
        f"{operand} & 0xFF", f"({operand} & 0xF)", f"(s8) {operand}", f"({operand} & 0x0F)", f"({operand} & 0xFFu)",
    ])


def body(rng):
    v, t = rng.sample(["v", "n", "cnt", "t", "i"], 2)
    param = rng.random() < 0.3
    decl_type = rng.choice(["s32", "u32", "int", "unsigned int", "long", "u8"])
    lines = []
    if not param:
        lines.append(f"    {decl_type} {v};")
    lines.append(f"    {rng.choice(['s32', 'u32', 'int'])} {t};")
    shape = rng.choice(["pair", "pair", "fold", "self", "self2", "self3", "inc", "mix"])
    op = rng.choice(["-", "-", "+"])
    cmp = rng.choice(["!= 0xFF", "== 0xFF", "== 0", "!= 0"])
    if not param:
        lines.append(f"    {v} = arg3;")
    loop = rng.choice(["for (;;) {", "while (1) {", "{"])
    lines.append(f"    {loop}")
    if shape == "pair":
        stmt = f"        {t} = {v} {op} 1;\n        {v} = {t};"
        if rng.random() < 0.2:
            stmt = f"        do {{ {t} = {v} {op} 1; }} while (0);\n        {v} = {t};"
        if rng.random() < 0.15:
            stmt = f"        {{ {t} = {v} {op} 1; }}\n        {{ {v} = {t}; }}"
        lines.append(stmt)
        lines.append(f"        if ({mask(rng, t)} {cmp}) {{ g(); }} else break;")
    elif shape == "fold":
        lines.append(f"        if ({mask(rng, '--' + v)} {cmp}) break;")
    elif shape == "self":
        lines.append(f"        {v}--;")
        lines.append(f"        if ({mask(rng, v)} {cmp}) break;")
    elif shape == "self2":
        lines.append(f"        {v} = {v} {op} 1;")
        lines.append(f"        if ({mask(rng, v)} {cmp}) break;")
    elif shape == "self3":
        lines.append(f"        {v} -= 1;")
        lines.append(f"        if (({v} & 0xFF) {cmp}) break;")
    elif shape == "inc":
        lines.append(f"        if ({mask(rng, '++' + v)} {cmp}) break;")
    else:
        lines.append(f"        {t} = {v} - 1;\n        {v} = {t};")
        lines.append(f"        if ({mask(rng, v)} {cmp} && {mask(rng, t)} {cmp}) break;")
    if rng.random() < 0.15:
        lines.append(f"        g(&{v});")
    lines.append("    }")
    if rng.random() < 0.1:
        lines.append(f"    return {t};")
    return param, "\n".join(lines), v


def source(rng, name):
    param, text, v = body(rng)
    head = f"u32 {name}(void *a, int b, int c, s32 {v}) {{" if param else f"u32 {name}(void *a, int b, int c, int arg3) {{"
    out = head + "\n" + text + "\n"
    if rng.random() < 0.1:
        out += "    " + common.c_text(rng, 2).replace("\n", " ") + "\n"
    return out + "}\n"


def args(rng):
    name = rng.choice(NAMES)
    fn = name if rng.random() < 0.95 else "other"
    return [source(rng, fn), name] + ([] if rng.random() < 0.7 else [rng.choice(["", "#define X 1\n"])])


FUNCTIONS = {"stepped_byte_counter.variants": args}
