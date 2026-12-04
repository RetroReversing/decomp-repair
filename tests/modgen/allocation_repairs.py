"""Generators for allocation_repairs (tests/module_diff.py): a function with declaration blocks (pointers, scalars, `sp<hex>` slots and arrays),
a pointer set once and passed to calls, a byte-fill loop and runs of `a = atom;` assignments, plus the stack-offset diff rows."""

SCALARS = ["s32", "u32", "int", "s16", "u16", "unsigned int", "short"]
PTRS = ["u8 *", "char *", "s8 *", "struct S *", "T *", "s32 *"]


def source(rng):
    decls = []
    names = ["a", "b", "c", "d", "x", "y", "z"]
    rng.shuffle(names)
    used = names[:rng.randint(3, 6)]
    decls += [f"{rng.choice(SCALARS)} {n};" for n in used]
    ptrs = ["p", "q", "fill", "r"][:rng.randint(1, 4)]
    decls += [f"{rng.choice(PTRS)}{n};" for n in ptrs]
    slots = []
    if rng.random() < .6:
        for off in rng.sample([0x18, 0x1C, 0x20, 0x24], rng.randint(2, 3)):
            slots.append(off)
            decls.append(f"{rng.choice(['s32', 'u32', 'int', 'unsigned int', 'void *'])} sp{off:X};")
    if rng.random() < .35:
        decls.append("u8 buf[4];")
    if rng.random() < .35:
        decls.append(f"{rng.choice(['f32', 'float', 's32'])} sp20[4];")
        decls.append(f"{rng.choice(['f32', 'float', 's32'])} sp30[4];")
    rng.shuffle(decls)
    if rng.random() < .8:
        decls.sort(key=lambda d: ("*" in d, rng.random()))
    body = []
    if rng.random() < .8:
        body.append("p = &st.field;" if rng.random() < .8 else "p = &st;")
        body.append(rng.choice(["g(p);", "g(p, 1);", "k(1, p);", "if (g(p));"]))
        body.append(rng.choice(["h(p);", "h(p, p);", "h(q, p);", "x = h(p);"]))
        if rng.random() < .2:
            body.append("p = q;")
    for _ in range(rng.randint(0, 5)):
        k = rng.choice(used)
        body.append(rng.choice([f"{k} = 0;", f"{k} = 1;", f"{k} = &{rng.choice(used)};", f"{k} = buf;", f"{k} = 0x10;", f"{k} = &st.f;", f"{k} = {rng.choice(used)};", f"{k} = {rng.choice(used)} + 1;"]))
    if rng.random() < .5:
        body.append(f"do {{ *({rng.choice(['fill', 'p', 'q'])}++) = 1; }} while (a);")
    if rng.random() < .15:
        body.append(rng.choice(["for (;;) { }", "while (a) { b = 0; }"]))
    if rng.random() < .1:
        body.insert(0, rng.choice(["volatile s32 v;", "goto end;", "#define a 3"]))
    sep = "\n    "
    return "void f(s32 arg0)\n{\n    " + sep.join(decls) + "\n\n    " + sep.join(body) + "\n}\n", slots


def hdr(rng):
    return rng.choice(["", "", "#define x 1\n", "#define g(a) a\n"])


def args(rng):
    src, _ = source(rng)
    return [src, rng.choice(["f"] * 20 + ["nope"]), hdr(rng)]


def spill(rng):
    return args(rng) + [rng.choice([60, 60, 1, 2, 5, 0])]


def slot_rows(rng, slots):
    rows = []
    for _ in range(rng.randint(0, 3)):
        a, b = (rng.choice(slots + [0x28]) if slots else 0x18), rng.choice([0x18, 0x1C, 0x20, 0x24, 0x28])
        reg = rng.choice(["$a0", "$v0", "$t0"])
        pair = rng.choice([(a, b), (a, b)])
        rows.append((rng.choice(["s", "s", "i", " "]), f"sw {reg}, {pair[0]:#x}($sp)", f"sw {reg}, {pair[1]:#x}($sp)"))
        if rng.random() < .85:
            rows.append((rng.choice(["s", "s", "r"]), f"sw {reg}, {pair[1]:#x}($sp)", f"sw {reg}, {pair[0]:#x}($sp)"))
    if rng.random() < .3:
        rows.append(("s", f"sw $a0, {rng.randint(0, 40)}($sp)", f"sw $a0, {rng.randint(0, 40)}($sp)"))
    if rng.random() < .1:
        rows.append(("s", "lw $a0, 4($sp)", "sw $a0, 4($sp)"))
    return rows


def with_rows(rng):
    src, slots = source(rng)
    slots = slots or [0x18, 0x1C]
    return [src, rng.choice(["f"] * 20 + ["nope"]), slot_rows(rng, slots), hdr(rng)]


def array_rows(rng):
    src, _ = source(rng)
    if rng.random() < .85:
        t1, t2 = rng.choice([("f32", "f32"), ("float", "float"), ("s32", "s32"), ("f32", "s32")])
        n1 = rng.choice(["[4]", "[4]", "[ 4 ]", "[2]"])
        pair = f"    {t1} sp20{n1};\n    {t2} sp30{n1 if rng.random() < .9 else '[4]'};\n"
        src = src.replace("{\n    ", "{\n" + pair + "    ", 1)
    d = rng.choice([4, 8, 0x10, 0x20])
    offs = [0x20, 0x24, 0x30, 0x34] if rng.random() < .85 else rng.sample([0x20, 0x24, 0x30, 0x34, 0x28, 0x38], rng.randint(3, 6))
    rows = []
    for off in offs:
        op = rng.choice(["lw", "sw", "lwc1", "swc1"])
        rows.append((rng.choice(["s", "i", "s"]), f"{op} $f0, {hex(off)}($sp)", f"{op} $f0, {hex(off - d)}($sp)" if rng.random() < .96 else f"lw $f0, {hex(off - d)}($sp)"))
    return [src, rng.choice(["f"] * 20 + ["nope"]), rows, hdr(rng)]


FUNCTIONS = {
    "allocation_repairs.declaration_orders": args,
    "allocation_repairs.spill_local_orders": spill,
    "allocation_repairs.pointer_aliases": args,
    "allocation_repairs.byte_constants": args,
    "allocation_repairs.initialization_orders": args,
    "allocation_repairs.variants": args,
    "allocation_repairs.measured_slot_orders": with_rows,
    "allocation_repairs.measured_array_orders": array_rows,
}
