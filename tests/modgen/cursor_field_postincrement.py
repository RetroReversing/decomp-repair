"""Generators for cursor_field_postincrement: a cursor kept in a field, read through a saved old value."""
from . import common

NAMES = ["f", "read_stream", "func_80001000"]


def cursor(rng, base, ty="u8", off=None):
    off = off or rng.choice(["0x20", "0x34", "0x34", "0x10U", "0x00", "20"])
    return rng.choice([
        f"(*({ty} **)((s8 *)({base}) + {off}))".replace("({base})", base) if False else f"(*({ty} **)((s8 *){base} + {off}))",
        f"M2C_FIELD({base}, {ty} **, {off})",
        f"M2C_FIELD({base}, {ty} **, {off})",
        f"{base}->cursor",
        f"{base}->pos",
    ])


def source(rng, name):
    base = rng.choice(["voice", "obj", "arg0"])
    ptr = rng.choice(["u8", "u8", "s8", "char", "void", "u16"])
    cur = cursor(rng, base)
    other_off = rng.choice(["0x24", "0x70", "0x34"])
    other = rng.choice([f"{base}->rate", f"M2C_FIELD({base}, f32 *, {other_off})", f"(*(u16 *)((s8 *){base} + {other_off}))"])
    sites = rng.randint(1, 3)
    lines = [f"void {name}(void *{base}, u8 **ot) {{"]
    olds = [f"old{k}" for k in range(sites)]
    for k in range(sites):
        lines.append(f"    {ptr} *{olds[k]};")
    carrier = rng.random() < 0.15
    if carrier:
        lines.append(f"    {ptr} *q;")
    lines += ["    u8 byte;", "    s32 high;"]
    if rng.random() < 0.15:
        lines.append(f"    union {{ u8 * pointer; unsigned int value; }} shared;")
    for k in range(sites):
        o = olds[k]
        if carrier and k == 0:
            lines.append(f"    q = {cur};")
            lines.append(f"    {o} = q;")
        else:
            lines.append(f"    {o} = {cur};")
        step_cast = rng.choice(["(u8 *) ", "", "(void *) "])
        if rng.random() < 0.1:
            lines.append(f"    {cur} = ({step_cast}({o} + 2));")
        else:
            lines.append(f"    {cur} = {step_cast}({o} + 1);")
        between = rng.choice(["", "", "", f"{other} = 1;", f"{other} = byte;", "advance(obj);", "*ot = 0;", "high = 3;",
                              f"{base}->kind = 2;", "if (high) { high = 1; }", f"{cur} = {o};", "byte = (u8) 1;"])
        if between:
            lines.append("    " + between)
        read = rng.choice([f"byte = *{o};", f"byte = *{o};", f"high = *{o} + 1;", f"byte = *{o} + {o}[1];", f"byte = {o}[0];",
                           f"byte = *{o}++;", f"byte = f(*{o});", f"byte = (*{o});"])
        lines.append("    " + read)
        if rng.random() < 0.2:
            lines.append(f"    {other} = byte + *{o};")
        if rng.random() < 0.3:
            lines.append(f"    {other} = byte;")
    if rng.random() < 0.15:
        lines.append(rng.choice(["    goto out;", "    asm(\"nop\");"]))
    if rng.random() < 0.1:
        lines.append("    " + common.c_text(rng, 3).replace("\n", " "))
    lines.append("}")
    text = "\n".join(lines) + "\n"
    if rng.random() < 0.15:
        text = "static __inline__ u8 same(u8 a) { return a; }\n\n" + text.replace("byte = *", "byte = same(*", 1).replace(";\n", ");\n", 1) if False else "static __inline__ u8 same(u8 a) { return a; }\n\n" + text
    return text


def args(rng):
    name = rng.choice(NAMES)
    fn = name if rng.random() < 0.95 else "other"
    return [source(rng, fn), name] + ([] if rng.random() < 0.8 else [rng.choice(["", "#define X 1\n"])])


FUNCTIONS = {"cursor_field_postincrement.variants": args}
