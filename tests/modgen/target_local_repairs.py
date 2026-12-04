"""Generators for target_local_repairs and field_load_repairs: a MIPS listing (`/* a b c */ jal f`, `lw $a0, 4($v0)`) with the C that
calls those functions, address aliases (`p = D_80001000 + 8;` with the byte array and u32 externs), repeated explicit field loads
(`*(s32 *)((u8 *)p + 4)`) and inferred `field_` records, mask conditions, split and reused call results, and staged field values."""
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))

ARCHES = ["mips", "mips", "mips", "ppc", "x86", "arm", "thumb", None]
TYPEDEFS = "typedef int s32; typedef unsigned int u32; typedef unsigned char u8; typedef short s16;\n"


def pick(rng, xs):
    return rng.choice(xs)


def asm_listing(rng):
    out = []
    n = 0
    for _ in range(rng.randint(0, 6)):
        kind = rng.randint(0, 5)
        n += 4
        pre = f"/* {n:X} {0x80000000 + n:08X} {rng.randrange(1 << 32):08X} */ "
        if kind == 0:
            out.append(pre + f"jal {pick(rng, ['bar', 'foo', 'baz'])}")
        elif kind == 1:
            out.append(pre + f"lw $a0, {pick(rng, ['0x4', '8', '0xC', '0x400', '0x404', '6'])}($v0)")
        elif kind == 2:
            out.append(pre + f"lw ${pick(rng, ['a0', 'a1', 't0'])}, {pick(rng, ['0x4', '0x8', '12', '0x10'])}(${pick(rng, ['s0', 's0', 's1'])})")
        elif kind == 3:
            out.append(pre + "nop")
        elif kind == 4:
            out.append(pre + f"lw $a0, {pick(rng, ['0x4', '4'])}($v0)")
        else:
            out.append(pre + f"lw $v0, {pick(rng, ['0x4', '0x8'])}($s0)")
    return "\n".join(out) + ("\n" if rng.random() < .5 else "")


def header(rng):
    t = TYPEDEFS if rng.random() < .9 else ""
    if rng.random() < .3:
        t += pick(rng, ["void foo(int);\n", "void baz(void);\n", "#define foo(x) bar(x)\n"])
    return t


def cond(rng):
    off = lambda: pick(rng, [0, 4, 8, 12, 0x10, 6])  # noqa: E731
    load = lambda: f"*({pick(rng, ['s32', 'int', 'u32', 'unsigned int', 'void *'])} *)((u8 *){pick(rng, ['p', 'p', 'q'])} + {off()})"  # noqa: E731
    form = rng.randint(0, 5)
    if form == 0:
        return f"{load()} == {load()}"
    if form == 1:
        return f"({load()}) != 0 && {load()}"
    if form == 2:
        return f"{load()} < {load()} || n"
    if form == 3:
        return f"foo({load()}) == {load()}"
    if form == 4:
        return f"(*(s32 *)((u8 *)p + 4)) == (*(s32 *)((u8 *)p + 8))"
    return f"x = {load()}"


def body(rng):
    lines = []
    lines += [f"{pick(rng, ['s32', 's32', 'int'])} x;", "s32 *r;", "s32 n;", "u8 a;", "u8 *p;", "s32 y, z;", "void *v;"] if rng.random() < .95 else []
    if rng.random() < .5:
        lines.append(f"x = {pick(rng, ['0', 'n', '1'])};")
    for _ in range(rng.randint(0, 4)):
        kind = rng.randint(0, 11)
        if kind == 0:
            lines.append(f"r = {pick(rng, ['bar', 'foo', 'baz'])}({pick(rng, ['', 'n', 'x'])});")
        elif kind == 1:
            lines.append(pick(rng, ["foo();", "bar();", "baz();", "if (foo()) { n = 1; }", "foo(n);"]))
        elif kind == 2:
            lines.append(f"if ({cond(rng)}) {{ n = {pick(rng, ['1', '2'])}; }}")
        elif kind == 3:
            lines.append(f"y = {pick(rng, ['a & 0xFF', 'a & 255', 'a & 0xff', 'n & 0xFF'])};")
            lines.append(pick(rng, ["if (y != 0) { n = 3; }", "if (y != 0 && n) { n = 4; }", "if (y) { n = 3; }", "n = y + 1;"]))
        elif kind == 4:
            v = pick(rng, ["x", "y", "z"])
            lines += [f"{v} = {pick(rng, ['foo', 'bar'])}(n);", f"use({v});", f"{pick(rng, ['', 'if (n) '])}{v} = {pick(rng, ['foo', 'bar'])}(2);", f"use({v});"]
            if rng.random() < .3:
                lines.append(f"{v} = {pick(rng, ['foo', 'bar'])}(3);")
        elif kind == 5:
            lines += [f"x = foo(1);", "use(x);", "y = foo(2);", "use(y);"]
        elif kind == 6:
            lines += [f"p = D_80001000 + {pick(rng, ['8', '0x8', '4', '0x10'])};", pick(rng, ["D_80001008 = 1;", "use(D_80001008);", "D_80001008 += 2;", "use(&D_80001008);", "n = D_80001008 + D_80001008;"])]
        elif kind == 7:
            lines += [f"x = ((T *)p)->{pick(rng, ['field_4', 'field_8'])};", f"v = (void *)x;"]
        elif kind == 8:
            lines += [f"x = *(s32 *)((u8 *)p + {pick(rng, [4, 4, 8])});", f"y = *(s32 *)((u8 *)q + {pick(rng, [4, 8])});"]
        elif kind == 9:
            lines += [f"x = ((V *)n)->value;", "v = (void *)x;"]
        elif kind == 10:
            lines += [f"x = {pick(rng, ['id', 'ident'])}(D_80001008);"]
        else:
            lines.append(pick(rng, ["while (n) { n--; }", "asm(\"nop\");", "n = n + 1;"]))
    return "".join(f"    {x}\n" for x in lines)


def pre(rng):
    t = ""
    if rng.random() < .7:
        t += pick(rng, ["void bar(void);\n", "extern void bar(void);\n", "void foo(void);\n", "extern void foo(void);\n", "s32 *bar(void);\n"]) + pick(rng, ["", "void baz(void);\n"])
    if rng.random() < .5:
        t += "extern u8 D_80001000[];\n" if rng.random() < .8 else "extern u32 D_80001000;\n"
        t += pick(rng, ["extern u32 D_80001008;\n", "extern unsigned int D_80001008;\n", "extern u32 D_80001010;\n", ""])
    if rng.random() < .35:
        t += "u32 id(u32 x) { return x; }\n" if rng.random() < .7 else "unsigned int ident(unsigned int a) { return (unsigned int)a; }\n"
    if rng.random() < .3:
        t += pick(rng, ["typedef struct { unsigned char pad[4]; int field_4; unsigned int field_8; } T;\n", "typedef struct { int field_0; unsigned short field_4; } T;\n",
                        "typedef struct { unsigned char pad[2]; int field_4; } T;\n", "typedef struct { int field_0; unsigned int field_4; unsigned char pad[4]; int field_C; } T;\n"])
    if rng.random() < .3:
        t += "typedef struct { int value; } V;\n"
    return t


def src(rng):
    sig = pick(rng, ["void f(u8 *q) {\n", "void f(u8 *q, s32 n) {\n"])
    return pre(rng) + sig + body(rng) + "}\n"


def scenario(rng, kinds=None):
    """One shaped case: (pre, body lines, asm) that reaches a repair, each precondition broken now and then."""
    ok = lambda p=.8: rng.random() < p  # noqa: E731
    pre_t, lines, asm = "", [], []
    kind = rng.choice(kinds) if kinds else rng.randint(0, 7)
    n = [0]

    def insn(text):
        n[0] += 4
        asm.append(f"/* {n[0]:X} {0x80000000 + n[0]:08X} {rng.randrange(1 << 32):08X} */ {text}")
    if kind == 0:  # call argument from the previous call's result
        first, second = pick(rng, ["bar", "baz"]), pick(rng, ["foo", "qux"])
        pre_t += f"void {first}(void);\n" if ok(.3) else f"s32 *{first}(s32);\n"
        pre_t += (f"void {second}(void);\n" if ok(.9) else f"extern void {second}(void);\n") + (f"void {second}(void);\n" if ok(.05) else "")
        lines += ["s32 *r;", f"r = {first}({pick(rng, ['', '1', 'n'])});" if ok(.9) else "r = 0;"]
        if ok(.2):
            lines.append(pick(rng, ["n = 1;", "r = 0;", "use(n);", "r += 1;"]))
        lines.append(f"{second}();")
        if ok(.1):
            lines.append(f"{second}();")
        insn(f"jal {first}")
        if ok(.1):
            insn("nop")
        insn(f"jal {second}")
        insn(f"lw $a0, {pick(rng, ['0x4', '0x8', '0x10', '4', '0x404', '6'])}($v0)" if ok(.9) else "lw $a1, 0x4($v0)")
    elif kind == 1:  # known-address alias
        base = pick(rng, ["80001000", "80002000"])
        off = pick(rng, [8, 4, 0x10])
        glob = f"{int(base, 16) + off:08X}" if ok(.9) else "80009999"
        pre_t += f"extern u8 D_{base}[];\n" if ok(.9) else f"extern u32 D_{base};\n"
        pre_t += f"extern u32 D_{glob};\n"
        if ok(.4):
            pre_t += pick(rng, ["u32 id(u32 x) { return x; }\n", "unsigned int ident(unsigned int a) { return (unsigned int)a; }\n"])
        lines += ["u8 *p;", f"p = D_{base} + {off if ok(.5) else hex(off)};"]
        for _ in range(rng.randint(1, 3)):
            lines.append(pick(rng, [f"use(D_{glob});", f"n = D_{glob} + 1;", f"id(D_{glob});", f"ident(D_{glob});", f"use(&D_{glob});", f"D_{glob} = 1;" if ok(.15) else f"foo(D_{glob});"]))
        if ok(.1):
            lines.append("p = 0;")
    elif kind == 2:  # mask condition
        lines += [f"{pick(rng, ['u8', 'u8', 'unsigned char', 's32'])} a;", "s32 y;", "s32 z;"]
        lines.append(f"y = a & {pick(rng, ['0xFF', '255', '0xff', '0XFF'])};")
        for _ in range(rng.randint(1, 3)):
            lines.append(pick(rng, ["if (y != 0) { n = 3; }", "if (y != 0 && n) { n = 4; }", "z = y != 0;", "n = (y != 0);", "if (y) { n = 3; }" if ok(.15) else "if (y != 0) { n = 5; }"]))
        if ok(.3):
            lines.append(pick(rng, ["y = a & 0xFF;", "y = n;", "y = a & 0xF;"]))
            lines.append("if (y != 0) { n = 6; }")
    elif kind == 3:  # result slot reuse / split
        v, w = pick(rng, ["x", "y"]), pick(rng, ["y", "z"])
        if ok(.8) and v == w:
            w = "z"
        c1 = pick(rng, ["foo", "bar"])
        c2 = c1 if ok(.75) else pick(rng, ["foo", "bar"])
        pre_t += "s32 foo(s32);\ns32 bar(s32);\n"
        lines += ["s32 x, y, z;"] if ok(.5) else ["s32 x;", "s32 y;", "s32 z;"]
        lines += [f"{v} = {c1}(1);", f"use({v});", f"{w} = {c2}(2);", f"use({w});"]
        if ok(.25):
            lines += [f"{v} = {c1}(3);", f"use({v});"]
        if ok(.1):
            lines.insert(rng.randint(2, len(lines)), pick(rng, ["if (n) goto done;", "while (n) { n--; }", "switch (n) { case 1: break; }"]))
    elif kind == 4:  # staged value
        pre_t += "typedef struct { int value; } V;\n" if ok(.9) else ""
        lines += ["void *x;" if ok(.9) else "s32 x;", "void *v;" if ok(.9) else "s32 v;", "x = ((V *)n)->value;", "v = (void *)x;"]
        if ok(.4):
            lines.append("use(v);")
    elif kind == 5:  # repeated fields and inferred record access
        for off in rng.sample([0, 4, 8, 12, 16], rng.randint(1, 3)):
            ty = pick(rng, ["s32", "int", "u32", "unsigned int", "void *"])
            for _ in range(rng.randint(1, 3)):
                lines.append(pick(rng, ["x = ", "use(", "y = "]) + f"*({ty} *)((u8 *){pick(rng, ['p', 'q'])} + {off})" + (");" if lines and False else ";"))
        lines = [("s32 x; s32 y;" if False else l) for l in lines]
        lines.insert(0, "s32 x, y;")
        lines = [l.replace("use(*", "use(*").replace("use(", "use(") for l in lines]
        lines = [l if not l.startswith("use(") else l[:-1] + ");" for l in lines]
    elif kind == 6:  # inferred record read back through its field
        pre_t += pick(rng, ["typedef struct { unsigned char pad[4]; int field_4; unsigned int field_8; } T;\n", "typedef struct { int field_0; unsigned short field_4; } T;\n",
                            "typedef struct { unsigned char pad[2]; int field_4; } T;\n", "typedef struct { int field_0; unsigned int field_4; unsigned char pad[4]; int field_C; } T;\n",
                            "typedef struct { int field_0; unsigned char field_4; unsigned short field_6; } T;\n"])
        lines += ["s32 x;"] + [f"x = ((T *){pick(rng, ['p', 'q'])})->{pick(rng, ['field_0', 'field_4', 'field_8', 'field_C', 'field_6'])};" for _ in range(rng.randint(1, 4))]
    else:  # a field-load order condition and its listing
        offs = rng.sample([0, 4, 8, 12, 0x10], 2)
        ty = pick(rng, ["s32", "int", "u32"])
        base = pick(rng, ["p", "p", "p", "p", "q"])
        load = lambda o: f"*({ty} *)((u8 *){base} + {o})"  # noqa: E731
        if ok(.3):
            lines += ["s32 x;", f"x = {pick(rng, ['1', 'n', '0'])};"]
        lines.append(pick(rng, [f"if ({load(offs[0])} == {load(offs[1])}) {{ n = 1; }}", f"if (({load(offs[0])}) != 0 && {load(offs[1])}) {{ n = 2; }}",
                                f"if ({load(offs[0])} < {load(offs[1])} || n) {{ n = 3; }}", f"if (foo({load(offs[0])}) == {load(offs[1])}) {{ n = 4; }}"]))
        reg = pick(rng, ["s0", "s0", "s1"])
        insn(f"lw $a0, {hex(offs[0])}(${reg})")
        insn(f"lw $a1, {pick(rng, [hex(offs[1]), hex(offs[1]), str(offs[1]), hex(offs[0] + 4)])}(${reg if ok(.9) else 's2'})")
    return pre_t, lines, "\n".join(asm) + ("\n" if asm else "")


def full(rng, kinds=None):
    pre_t, lines, asm = scenario(rng, kinds) if rng.random() < .85 else (pre(rng), [], asm_listing(rng))
    if rng.random() < .3:
        lines += [l for l in body(rng).splitlines() if rng.random() < .5 and not l.strip().startswith(("u8 *p", "s32 n", "s32 *r;"))]
    decls = [d for d in ("u8 *p;", "s32 n;") if not any(l.strip() == d for l in lines)]
    sig = pick(rng, ["void f(u8 *p, u8 *q, s32 n) {\n", "void f(u8 *p, u8 *q, s32 n) {\n", "void f(u8 *q, s32 n) {\n"])
    if "p" in sig:
        decls = []
    text = pre_t + sig + "".join(f"    {x}\n" for x in decls + lines) + "}\n"
    return [TYPEDEFS + text, pick(rng, ["f"] * 40 + ["nope"]), pick(rng, ARCHES[:1] * 6 + ARCHES), asm, header(rng)]


def of(kinds, cut=2, asm_form=False):
    def gen(rng):
        a = full(rng, kinds)
        return [a[0], a[1], a[3], a[4]] if asm_form else a[:cut]
    return gen


two = of(None)
field_args = of([7], 4)
FUNCTIONS = {
    "target_local_repairs.call_arguments": of([0], asm_form=True),
    "target_local_repairs.aliases": of([1]),
    "target_local_repairs.records": of([5, 6, 5], 3),
    "target_local_repairs.masks": of([2]),
    "target_local_repairs.split_results": of([3]),
    "target_local_repairs.value_lifetimes": of([3, 4]),
    "target_local_repairs.call_result_pass": of([3, 4]),
    "target_local_repairs.variants": full,
}
