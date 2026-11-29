"""Generators for symbol_width_repairs: `extern char D_[]` accessed as bytes while the target's `%lo(D_)` accesses are wider."""
OPS = ["lw", "sw", "lh", "lhu", "sh", "lb", "lbu", "sb", "lwc1", "swc1", "lwu", "ldc1"]


def asm_for(rng, sym, ops):
    lines = []
    for op in ops:
        lines.append(rng.choice(["", "/* 10 */ "]) + f"{op} $v0, %lo({sym})($at)" if not op.endswith("c1") else f"{op} $f0, %lo({sym})($at)")
    return "\n".join(lines)


def source(rng, sym):
    reads = rng.randint(1, 3)
    body = []
    for i in range(reads):
        body.append(rng.choice([f"    x = *({sym} + {i});", f"    *({sym} + {i}) = x;", f"    x = *({sym}+i);", f"    x = *({sym} + 4 * i);"]))
    unk = ""
    if rng.random() < .5:
        t = rng.choice(["M2C_UNK", "M2C_UNK", "s32", "u16", "s16", "u8"])
        unk = "".join(f"    x = *(({t} *)((s8 *)&{sym}2 + {i}));\n" for i in range(rng.randint(1, 3)))
    guard = ""
    if rng.random() < .4:
        guard = f"    if (*(s32 *)((s8 *)&{sym}3 + i) == 0) {{ x = 1; }}\n"
    return (f"extern char {sym}[];\nextern char {sym}2[];\nextern char {sym}3[];\nvoid f(s32 i) {{\n    s32 x;\n" + "\n".join(body) + f"\n{unk}{guard}}}\n")


def args(rng):
    sym = "D_8010D784"
    src = source(rng, sym)
    ops = []
    for s in (sym, sym + "2", sym + "3"):
        ops.append(asm_for(rng, s, [rng.choice(OPS) for _ in range(rng.randint(0, 3))] if rng.random() < .85 else [rng.choice(OPS)]))
    asm = "\n".join(o for o in ops if o)
    if rng.random() < .05:
        asm = ""
    return [src, "f" if rng.random() < .95 else "g", asm]


def guarded(rng):
    sym = "D_8010D784"
    src = f"extern char {sym}[];\nvoid f(s32 i) {{\n    s32 x;\n    if (*(s32 *)((s8 *){sym} + i) == 0) {{ x = 1; }}\n    if (*(s32 *)((u8 *)&{sym} + i) != 0) {{ x = 2; }}\n    x = *(s32 *)((char *)&{sym} + i) == 0;\n}}\n"
    asm = rng.choice(["lbu $v0, %lo(" + sym + ")($at)", "lb $v0, %lo(" + sym + ")($at)", "lw $v0, %lo(" + sym + ")($at)", ""])
    return [src, "f", asm]


def rows_lh(rng):
    sym = rng.choice(["D_1", "D_8010D784"])
    rows = []
    for _ in range(rng.randint(0, 3)):
        ops = f"$v0, %lo({sym})($at)"
        rows.append([rng.randint(0, 9), rng.choice([f"lh {ops}", f"lw {ops}", f"lhu {ops}"]), rng.choice([f"lw {ops}", f"lh {ops}", f"lw $v1, %lo({sym})($at)"])])
    return rows


def halfword(rng):
    sym = "D_8010D784"
    stmt = f"    x = *(volatile s32 *)({sym} + off);"
    prefix = rng.choice(["    s32 a = 0;\n    s16 *p = q;\n    s32 off = 0, b = 0;\n", "    s32 off;\n", "    s32 a = 0;\n    s16 *p = q;\n    s32 off = 0, b = 0;\n"])
    src = f"extern char {sym}[];\nvoid f(s16 *q) {{\n{prefix}    s32 x;\n{stmt}\n}}\n"
    rows = rows_lh(rng)
    rows = [[r[0], r[1].replace("D_1", sym), r[2].replace("D_1", sym)] for r in rows]
    return [src, "f", rows]


def byte(rng):
    sym = "D_8010D784"
    helper = "s8 conv(s8 v) { return v; }\n" if rng.random() < .9 else ""
    src = f"extern char {sym}[];\n{helper}void f(s32 off) {{\n    s32 x;\n    x = conv(*((u16 *)({sym} + off)));\n}}\n"
    rows = []
    for _ in range(rng.randint(1, 3)):
        a = int(sym[2:], 16)
        b = a + rng.choice([1, 1, 1, 2, 0])
        rows.append([rng.randint(0, 9), f"lb $v0, %lo({sym})($at)" if rng.random() < .9 else "lb $v0, 0($at)", f"lb $v0, %lo(D_{b:08X})($at)" if rng.random() < .8 else f"lb $v0, %lo({sym})($at)"])
    header = rng.choice(["", "", "#define s8 char\n"])
    return [src, "f", rows, header]


def measured(rng):
    sym = "D_8010D784"
    src = f"extern char {sym}[];\nvoid f(s32 i) {{\n    s32 x;\n    x = *({sym} + i);\n    *({sym} + i) = x;\n}}\n"
    ops = f"$v0, %lo({sym})($at)"
    rows = []
    for a, b in [("lhu", "lbu"), ("sh", "sb")][:rng.randint(0, 2)]:
        rows.append([0, f"{a} {ops}", f"{b} {ops}"])
    if rng.random() < .3:
        rows.append([1, f"sh {ops}", f"lw {ops}"])
    asm = f"lhu {ops}\nsh {ops}" if rng.random() < .85 else f"lbu {ops}"
    header = rng.choice(["", "", f"#define {sym} 5\n"])
    return [src, "f", header, asm, rows]


FUNCTIONS = {"symbol_width_repairs.variants": args, "symbol_width_repairs.guarded_indexed_variants": guarded,
             "symbol_width_repairs.signed_halfword_load_variants": halfword, "symbol_width_repairs.signed_byte_base_variants": byte,
             "symbol_width_repairs.measured_halfword_update_variants": measured}
