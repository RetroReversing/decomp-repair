"""Generators for indexed_record_support (tests/module_diff.py): declared records and roots, access expressions, raw MIPS base evidence.

The module's `Records` class is compared through its state (WRAPPERS): the model's types and roots as nested tuples."""
TYPEDEFS = ["typedef unsigned char u8;", "typedef signed char s8;", "typedef unsigned short u16;", "typedef short s16;", "typedef int s32;",
            "typedef unsigned int u32;", "typedef float f32;"]
STRUCTS = ["typedef struct { s32 a; u8 b[3]; s16 c; } Rec;",
           "typedef struct Foo { Rec *p; volatile u32 w; f32 f[2][3]; u8 tail; } Foo;",
           "typedef struct { u8 x; u8 y; u16 z; } Pair;",
           "typedef struct { s32 n; Pair pr[4]; } Table;",
           "typedef struct { s32 a; s32 a; } Dup;",
           "typedef struct { u8 x[0]; } Zero;",
           "typedef struct { u8 big[70000]; } Big;",
           "typedef struct { Unknown u; } Bad;",
           "typedef struct { s32 a } Missing;",
           "typedef struct Rec { s32 again; } Rec;"]
ROOTS = ["Rec tab[8];", "extern volatile s32 gFlag;", "Foo *ptr;", "s32 x, y;", "Pair pairs[2][3];", "Table *table;", "u8 buf[];", "volatile Rec vr;",
         "Rec tab[2];", "extern s32 gFlag;", "u16 half, tab2;", "u8 b0, b1, b2;", "float fl;"]
BODIES = ["void f(s32 i) { x = tab[i].a; }", "void f(void) { asm(\"nop\"); }", "void f(s32 i) { union { s32 a; } u; }", "void f(s32 i) { y = __LINE__; }",
          "void f(s32 i) { s32 x; x = 1; }", "void f(s32 i)\n{\n#line 3\n}\n", "void f(s32 i) { }"]
EXPRS = ["tab[i].a", "tab[i].b[2]", "tab[i + 1].b[2]", "ptr->p", "ptr->p->b[1]", "ptr->f[1][2]", "ptr->f[1]", "ptr.w", "ptr->w", "x", "x[1]", "pairs[1][2].z",
         "pairs[i][j].x", "pairs[1].x", "table->pr[i].y", "table->n", "buf[3]", "vr.a", "vr.b[0x1]", "tab[i]", "tab", "b0", "nothere", "tab[0x10].c", "i[tab]",
         "tab[ i ] . a", "ptr -> p", "tab[1+2].a", "tab[i+j].a", "gFlag", "ptr->tail->x", "ptr->f[i]", "i->x", "M[tab]", "tab[idx->field].a"]


def source_parts(rng):
    n = rng.randint(0, len(TYPEDEFS))
    typedefs = [t for t in TYPEDEFS if rng.random() < .985] if n > 2 else list(TYPEDEFS)
    structs = [s for s in STRUCTS[:4] if rng.random() < .85]
    if rng.random() < .3:
        structs.append(rng.choice(STRUCTS[4:]))
    roots = rng.sample(ROOTS, rng.randint(1, 6))
    for must in (ROOTS[0], ROOTS[2], ROOTS[4], ROOTS[5]):
        if must not in roots and rng.random() < .7:
            roots.append(must)
    body = rng.choice(BODIES[:1] * 5 + BODIES)
    macros = rng.choice(["", "", "", "#define i 3\n", "#define M 1\n", "# define idx 2\n"])
    parts = typedefs + structs
    if rng.random() < .5:
        header = "\n".join(typedefs) + "\n" + macros
        src = "\n".join(structs + roots) + "\n" + body + "\n"
    else:
        header = rng.choice(["", "", macros])
        src = "\n".join(parts + roots) + "\n" + macros + body + "\n"
    return src, header


def records(rng):
    src, header = source_parts(rng)
    return [src, "f" if rng.random() < .95 else "nothere", header]


def access(rng):
    src, header = source_parts(rng)
    return [src, "f", header, rng.choice(EXPRS)]


def _hex(rng, word):
    return "/* %X %08X %08X */" % (rng.randint(0, 0xFFFF), word[0], word[1])


def indexed(rng):
    regs = [2, 3, 4, 5, 8, 16, 29]
    lines = []
    recent = []
    pc = 0x80001000
    for _ in range(rng.randint(0, 16)):
        kind = rng.choice(["lui", "lui", "addiu", "ori", "addu", "lw", "sw", "lb", "lbu", "sh", "other", "jr", "nop", "daddu", "jump"])
        rs, rt, rd = rng.choice(regs), rng.choice(regs), rng.choice(regs)
        if recent and rng.random() < .85:
            rs = rng.choice(recent)
        if recent and rng.random() < .5:
            rt = rng.choice(recent)
        imm = rng.choice([0, 4, 0x24, 0xFFFC, 0x8000, 0x7FFF, 0x1234, 0x8010, rng.randint(0, 0xFFFF)])
        if kind == "lui":
            w = 15 << 26 | rt << 16 | rng.choice([0x8000, 0x8010, 0x1, 0xFFFF, imm])
        elif kind == "addiu":
            w = 9 << 26 | rs << 21 | rt << 16 | imm
        elif kind == "ori":
            w = 13 << 26 | rs << 21 | rt << 16 | imm
        elif kind == "addu":
            w = rs << 21 | rt << 16 | rd << 11 | 33
        elif kind == "daddu":
            w = rs << 21 | rt << 16 | rd << 11 | 45
        elif kind in ("lw", "sw", "lb", "lbu", "sh"):
            op = {"lw": 35, "sw": 43, "lb": 32, "lbu": 36, "sh": 41}[kind]
            w = op << 26 | rs << 21 | rt << 16 | imm
        elif kind == "jr":
            w = rs << 21 | 8
        elif kind == "nop":
            w = 0
        elif kind == "jump":
            w = 3 << 26 | 0x400
        else:
            w = rs << 21 | rt << 16 | rd << 11 | rng.choice([32, 36, 42, 0, 2])
        if kind in ("lui", "addiu", "ori"):
            recent.append(rt)
        elif kind in ("addu", "daddu"):
            recent.append(rd)
        lines.append(_hex(rng, (pc, w)))
        pc += rng.choice([4, 4, 4, 4, 8, 0])
    asm = "\n".join(lines)
    if rng.random() < .05:
        asm = ""
    return [asm, rng.random() < .5]


def _value(v):
    return (v.type, v.size, v.align, v.dims, v.pointer, v.volatile, v.offset, v.declaration)


def _state(model):
    types = {n: ({m: _value(v) for m, v in rec[0].items()}, rec[1], rec[2]) for n, rec in model.types.items()}
    return (model.part is not None, types, {n: _value(v) for n, v in model.roots.items()})


def _records_py(source, name, header):
    from decomprepair.indexed_record_support import Records
    return _state(Records(source, name, header))


def _part_py(source, name, header):
    from decomprepair.indexed_record_support import part
    m = part(source, name, header)
    return None if m is None else _state(m)


def _access_py(source, name, header, expression):
    from decomprepair.indexed_record_support import Records
    value = Records(source, name, header).access(expression)
    return None if value is None else _value(value)


def _bases_py(asm, memory):
    from decomprepair.indexed_record_support import indexed_bases
    return indexed_bases(asm, memory=memory)


FUNCTIONS = {"indexed_record_support.Records": records, "indexed_record_support.part": records,
             "indexed_record_support.access": access, "indexed_record_support.indexed_bases": indexed}
WRAPPERS = {"indexed_record_support.Records": _records_py, "indexed_record_support.part": _part_py,
            "indexed_record_support.access": _access_py, "indexed_record_support.indexed_bases": _bases_py}
