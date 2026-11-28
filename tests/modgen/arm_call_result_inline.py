"""Generators for arm_call_result_inline (tests/module_diff.py): arms that set a local from a call, then pass it to a call."""


def arm(rng, local, value, ind, same=True):
    ty = rng.choice(["s32 *", "s32 *", "u32 *", "int"])
    decl = f"{ind}{ty}{local};\n\n" if rng.random() < .5 else ""
    call = rng.choice([f"{local} = lookup(rec[20] | 0x9000);", f"{local} = lookup(rec[20]);", f"{local} = lookup(i++);", f"{local} = lookup(x == 1);",
                       f"{local} = lookup(rec[20] | 0x9000);", f"{local} = lookup (a);", f"{local} == lookup(a);"])
    arguments = rng.choice([f"buf, fmt, {local}, lookup({value})", f"buf, fmt, {local}, lookup({value})", f"buf, {local}, fmt", f"buf, {local}, {local}",
                            f"lookup(1), {local}", f"i++, {local}", f"{local}, i = 2", f"buf, fmt, {local} + 1", f"buf, fmt, {local}, lookup({value})"])
    return f"{decl}{ind}{call}\n{ind}sprintf({arguments});\n"


def args(rng):
    local = rng.choice(["name", "name", "p"])
    if rng.random() < .5:
        # the merged shape m2c writes
        a1 = f"        {local} = lookup(rec[20] | 0x9000);\n        id = 0xA2;\n"
        a2 = f"        {local} = lookup(rec[20] | 0x9000);\n        id = 0x16A;\n"
        if rng.random() < .2:
            a2 = a2.replace("rec[20]", "rec[21]")
        tail = rng.choice([f"    sprintf(buf, fmt, {local}, lookup(id));\n", f"    sprintf(buf, fmt, {local}, lookup(id));\n", f"    sprintf(buf, {local});\n", f"    sprintf(buf, fmt, lookup(id), {local});\n"])
        decl = f"    char buf[64];\n    s32 *{local};\n    u32 id;\n\n"
        src = f"void f(s32 flag, u16 *rec)\n{{\n{decl}    if (flag) {{\n{a1}    }} else {{\n{a2}    }}\n{tail}    show(buf);\n}}\n"
    else:
        a = arm(rng, local, "0x16A", "        ")
        b = arm(rng, local, "0xA2", "        ")
        extra = rng.choice(["", "", f"    {local} = 0;\n"])
        src = f"void f(s32 flag, u16 *rec)\n{{\n    char buf[64];\n{extra}\n    if (flag) {{\n{a}    }} else {{\n{b}    }}\n    show(buf);\n}}\n"
    return [src, rng.choice(["f"] * 15 + ["g"])]


FUNCTIONS = {"arm_call_result_inline.variants": args}
