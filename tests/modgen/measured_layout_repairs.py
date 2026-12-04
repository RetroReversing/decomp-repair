"""Generators for measured_layout_repairs: stack-delta rows with unused frame arrays, scoped frame gaps and copy witnesses.
The report dict is what mips_stack.layout answers (plus `frame_only_gap`); `symbols` travels as [name, size, address, kind]."""
from types import SimpleNamespace

from . import common
from .mips_stack import structured


def report_of(rows):
    from decomprepair import mips_stack
    try:
        report = mips_stack.layout(rows)
        report["frame_only_gap"] = mips_stack.frame_only_gap(rows)
    except Exception:
        report = {"frame_delta": None}
    return report


def frame_rows(rng, negative):
    rows = structured(rng)
    rows = [r for r in rows if r[1] or r[2]]
    if negative:
        rows = [[m, b, a] for m, a, b in rows]
    return rows


def unused_source(rng, delta):
    count = rng.choice([abs(delta), abs(delta), 8, 16, 4, 0x20, 100])
    nm = rng.choice(["frame_pad", "pad", "padding0", "unused1", "frameX", "other"])
    ty = rng.choice(["char", "u8", "unsigned char", "s8", "s32"])
    decls = f"    {ty} {nm}[{rng.choice([str(count), hex(count)])}];\n"
    if rng.random() < .3:
        decls += f"    volatile u64 {rng.choice(['spare', 'word'])};\n"
    mode = rng.random()
    if mode < .25:
        n = rng.choice([32, 48, 64])
        views = " ".join(f"struct {{ {'unsigned char pad[%d]; ' % o if o else ''}{k} value; }} view_sp{h};"
                         for o, k, h in rng.sample([(0, "s32", "10"), (4, "u32", "14"), (0, "M2C_UNK", "18"), (2, "s16", "1C"), (1, "u8", "20")], rng.randint(1, 3)))
        decls = f"    union {{ unsigned char bytes[{n}]; {views} }} m2c_initial_frame;\n"
        uses = "    use(m2c_initial_frame.view_sp10.value);\n" if rng.random() < .7 else "    use(1);\n"
    else:
        uses = rng.choice(["    use(1);\n", f"    use({nm});\n", "    use(2);\n"])
    body = decls + "    s32 x;\n\n" + uses
    if rng.random() < .1:
        body = body.replace("    s32 x;", "    {\n        s32 x;\n    }")
    return f"void f(void)\n{{\n{body}}}\n"


def uniform_rows(rng, negative):
    rows = clean_rows(rng)
    if rng.random() < .5:
        rows = [[m, a, b] if m == " " else [rng.choice(["s", "s", "r"]) if m == "s" else m, a, b] for m, a, b in rows]
    if negative:
        rows = [[m, b, a] for m, a, b in rows]
    return rows


def unused(rng):
    negative = rng.random() < .75
    rows = frame_rows(rng, negative) if rng.random() < .3 else uniform_rows(rng, negative)
    report = report_of(rows)
    if rng.random() < .1:
        rows.append([rng.choice(["r", "d"]), "nop", "move $a0, $a1"])
    delta = report.get("frame_delta") or -8
    text = unused_source(rng, delta)
    if rng.random() < .05:
        text += common.c_text(rng, 4)
    return [text, rng.choice(["f"] * 15 + ["gone"]), rows, report]


def clean_rows(rng):
    """A prologue/epilogue whose frame grows uniformly by a multiple of 8: what frame_only_gap accepts."""
    frame, gap = rng.choice([0x20, 0x28, 0x30]), rng.choice([8, 16, 24])
    saves = rng.sample(["$ra", "$fp", "$s0", "$s1"], rng.randint(1, 3))
    rows = [["s", f"addiu $sp, $sp, -{frame}", f"addiu $sp, $sp, -{frame - gap}"]]
    for k, r in enumerate(saves):
        rows.append(["s", f"sw {r}, {frame - 4 - 4 * k}($sp)", f"sw {r}, {frame - 4 - 4 * k - gap}($sp)"])
    rows += [[" ", "nop", "nop"]] * rng.randint(0, 3)
    for k, r in enumerate(saves):
        rows.append(["s", f"lw {r}, {frame - 4 - 4 * k}($sp)", f"lw {r}, {frame - 4 - 4 * k - gap}($sp)"])
    rows.append(["s", f"addiu $sp, $sp, {frame}", f"addiu $sp, $sp, {frame - gap}"])
    return rows


def scoped(rng):
    rows = clean_rows(rng) if rng.random() < .85 else frame_rows(rng, False)
    callee = rng.choice(["foo", "bar"])
    at = rng.randint(1, max(1, len(rows) - 1)) if len(rows) < 4 else len(rows) // 2
    off = rng.choice([0x10, 0x14])
    reg = rng.choice([0, 0, 1])
    extra = [[" ", f"lw $t0, {off}($sp)", f"lw $t0, {off}($sp)"], [" ", f"addiu $a{reg}, $sp, {off}", f"addiu $a{reg}, $sp, {off}"],
             [" ", f"jal {callee}", f"jal {callee}"]]
    if rng.random() < .15:
        extra.append([" ", f"jal {callee}", f"jal {callee}"])
    rows[at:at] = extra
    report = report_of(rows)
    nm = rng.choice(["local", "out"])
    ty = rng.choice(["s32", "u32", "s32", "float"])
    prelude = rng.choice(["", "    x = 1;\n", f"    {callee}2();\n"] if rng.random() < .1 else ["", "    x = 1;\n"])
    args = rng.choice([f"&{nm}", f"&{nm}", f"&{nm}, 2", f"1, &{nm}", f"{nm}", f"&{nm}, &{nm}"])
    text = f"void f(void)\n{{\n    {ty} {nm};\n{prelude}    {callee}({args});\n{rng.choice(['', '', '    use(1);\n'])}}}\n"
    if rng.random() < .1:
        text = text.replace("void f(void)\n{", "void f(void)\n{\n    s32 __repair_stack_padding;" if rng.random() < .3 else "void f(void)\n{\n    volatile s32 v;")
    return [text, rng.choice(["f"] * 15 + ["gone"]), rows, report]


def witness_rows(rng, hi=True):
    r = rng.sample(["$a0", "$a1", "$a2", "$a3", "$t0", "$t1", "$v0"], 4)
    d, s1, s2 = "D_80001000", "D_80002000", rng.choice(["D_80002004"] * 4 + ["D_80003000"])
    base, hi1, ra, hi2, rb = r[0], r[1], r[2], rng.choice([r[1]] * 6 + [r[3]]), r[3]
    if rng.random() < .04:
        ra = base
    rows = [[" ", f"lui {base}, %hi({d})", f"lui {base}, %hi({d})"],
            [" ", f"addiu {base}, {base}, %lo({d})", f"addiu {base}, {base}, %lo({d})"],
            [" ", f"lui {hi1}, %hi({s1})", f"lui {hi1}, %hi({s1})"],
            [" ", f"lw {ra}, %lo({s1})({hi1})", f"lw {ra}, %lo({s1})({hi1})"],
            [" ", f"lui {hi2}, %hi({s2})", f"lui {hi2}, %hi({s2})"],
            [" ", f"lw {rb}, %lo({s2})({hi2})", f"lw {rb}, %lo({s2})({hi2})"],
            [rng.choice(["s", "r", " "]), f"sw {ra}, {rng.choice(['0', '', '0x0'])}({base})", f"sw {ra}, 0({base})"],
            [rng.choice(["s", "r"]), f"sw {rb}, {rng.choice(['4', '0x4', '8'])}({base})", f"sw {rb}, 4({base})"]]
    if rng.random() < .2:
        rows.insert(rng.randint(0, len(rows)), [" ", "nop", "nop"])
    if rng.random() < .1:
        rows.insert(rng.randint(0, len(rows)), [" ", "", "nop"])
    return rows, (d, s1, s2)


def witness(rng):
    return [witness_rows(rng)[0]]


def paired(rng):
    rows, (d, s1, s2) = witness_rows(rng)
    form = rng.random()
    decl = rng.choice([f"extern s32 {s1}, {s2};", f"extern s32 {s1};\nextern s32 {s2};", f"extern s32 {s1}, {s2};", f"extern s32 {s1};"])
    header = rng.choice([decl, decl, decl, "", decl + "\nextern s32 other;"])
    if form < .5:
        stmt = f"M2C_FIELD(&{d}, s32 *, 0) = {s1};\n    M2C_FIELD(&{d}, s32 *, 4) = {s2};"
    else:
        stmt = f"{{ s32 *p = (s32 *) &{d}; p[0] = {s1}; p[1] = {s2}; }}"
    if rng.random() < .1:
        stmt += " /* c */"
    if rng.random() < .1:
        stmt = stmt.replace("{ s32", "{ s32 /* x */", 1)
    text = f"void f(void)\n{{\n    {stmt}\n}}\n"
    syms = [[d, rng.choice([8] * 6 + [4]), 0x80001000, rng.choice(["data", "bss"] * 5 + ["text"])],
            [s1, 4, rng.choice([0x80002000] * 8 + [0x80002001]), rng.choice(["data", "bss"])],
            [s2, 4, rng.choice([0x80002004] * 8 + [0x80002005]) if s2.endswith("4") else 0x80003000, rng.choice(["data", "bss"])]]
    symbols = None if rng.random() < .05 else syms
    flags = rng.choice([[], [], [], ["-O2"], ["-fstrict-aliasing"]])
    return [text, rng.choice(["f"] * 15 + ["gone"]), header, rows, symbols, flags]


def _paired_python(source, name, header, rows, symbols, flags):
    from decomprepair import measured_layout_repairs as m
    table = None
    if symbols is not None:
        table = SimpleNamespace(by_name={n: SimpleNamespace(size=s, address=a, kind=k) for n, s, a, k in symbols})
    return m.paired_word_copy(source, name, header, rows, table, flags)


def _witness_python(rows):
    from decomprepair import measured_layout_repairs as m
    return list(m.copy_witness(rows))


FUNCTIONS = {"measured_layout_repairs.unused_frame_array": unused, "measured_layout_repairs.scoped_frame_array": scoped,
             "measured_layout_repairs.copy_witness": witness, "measured_layout_repairs.paired_word_copy": paired}
WRAPPERS = {"measured_layout_repairs.copy_witness": _witness_python, "measured_layout_repairs.paired_word_copy": _paired_python}
