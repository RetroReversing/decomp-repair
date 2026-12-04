"""Generators for halfword_store_repairs.sites / local_record_sites / variants: a halfword field, cast store or macro store
fed from a plain int/short local or parameter (`r->a = x;`), and m2c-style `struct { u16 a; s16 b; } locals;` members
stored from locals, with typedef'd and external records, wrong types, address-taken values, volatile, calls and opaque macros."""
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))

TYPEDEFS = "typedef int s32; typedef unsigned int u32; typedef short s16; typedef unsigned char u8; typedef unsigned short u16; typedef signed char s8;\n"
ARCHES = ["mips", "mips", "x86", "ppc", "arm", "thumb", None]


def header(rng):
    f = [rng.choice(["u16"] * 14 + ["unsigned short", "s16", "u8", "s32", "int", "short", "u32"]) for _ in range(3)]
    if rng.random() < .08:
        f[0] = "volatile " + f[0]
    t = f"typedef struct {{ {f[0]} a; {f[1]} b; {f[2]} c; }} Rec;\n"
    if rng.random() < .2:
        t += "extern Rec g;\n"
    if rng.random() < .15:
        t += rng.choice(["#define LOAD(base, off) (*(u16 *)((u8 *)(base) + (off)))\n", "#define LOAD(base, off) (*(s32 *)((u8 *)(base) + (off)))\n",
                         "#define t 1\n", "#define short int\n", "#define bump(x) (x)\n"])
    return (TYPEDEFS if rng.random() < .93 else "") + t


def stores(rng):
    ty = lambda: rng.choice(["s32", "s32", "int", "s16", "s16", "u16", "u32", "s32"])  # noqa: E731
    lines = [f"{ty()} x;", f"{ty()} y;"]
    if rng.random() < .3:
        lines.append(f"{ty()} x2, z;")
    obj = lambda: rng.choice(["r->", "r->", "g."])  # noqa: E731
    fld = lambda: obj() + rng.choice("abc")  # noqa: E731
    lines.append(f"x = {rng.choice(['n + 1', 'n', 'foo(n)', '3'])};")
    for _ in range(rng.randint(1, 3)):
        v = rng.choice(["x", "x", "y", "n"])
        kind = rng.randint(0, 9)
        if kind < 4:
            lines.append(f"{fld()} = {v};")
        elif kind == 4:
            lines.append(f"*(u16 *)(p + {rng.choice([0, 2, 4])}) = {v};")
        elif kind == 5:
            lines.append(f"(*(s16 *)(q + 8)) = {v};")
        elif kind == 6:
            lines.append(f"LOAD(p, {rng.choice([0, 4, 6])}) = {v};")
        elif kind == 7:
            lines.append(f"*(unsigned short *)(p + {rng.choice(['n', '2'])}) = {v};")
        elif kind == 8:
            lines.append(f"{fld()} = {v}{rng.choice([' + 1', '', ''])};")
        else:
            lines.append(rng.choice([f"*(volatile u16 *)(p + 4) = {v};", f"bar(&{v});", f"*(u16 *)(p++) = {v};", f"r->a = {v}; use(0);"]))
    return lines


def records(rng):
    lines = []
    if rng.random() < .8:
        mem = rng.choice(["u16", "s16", "u16", "u8", "s32", "unsigned short"])
        lines.append(f"struct {{ {mem} a; {rng.choice(['s16', 'u16'])} b, c; }} locals;")
    lines += [f"{rng.choice(['s32', 's16', 'u16', 'int'])} v;", f"{rng.choice(['s32', 's32', 'int'])} w, k;"]
    for _ in range(rng.randint(1, 4)):
        m = rng.choice("abc")
        cast = rng.choice(["", "", "(s16) ", "(u16) ", "(s32) ", "(unsigned short) "])
        lines.append(f"locals.{m} = {cast}{rng.choice(['v', 'w', 'k', 'n'])};")
    if rng.random() < .15:
        lines.append(rng.choice(["foo(&v);", "foo(&w);", "bar(locals.a);"]))
    return lines


def src(rng):
    lines = []
    mode = rng.randint(0, 2)
    if mode != 1:
        lines += stores(rng)
    if mode != 0:
        lines += records(rng)
    if rng.random() < .15:
        lines.append(rng.choice(["asm(\"nop\");", "while (n) { n--; }", "if (n) { x = 2; }"]))
    sig = rng.choice(["void f(Rec *r, char *p, char *q, s32 n) {\n", "void f(Rec *r, u8 *p, u8 *q, s32 n) {\n", "void f(Rec *r, char *p, char *q, s16 n) {\n"])
    return sig + "".join(f"    {x}\n" for x in lines) + "}\n"


def args(rng):
    return [src(rng), rng.choice(["f"] * 30 + ["nope"]), header(rng), rng.choice(ARCHES)]


def _sites(*a):
    from decomprepair import halfword_store_repairs as m
    return [(d["start"], d["end"], d["value"], d["line"], d["lhs"]) for d in m.sites(*a)]


def _local_sites(*a):
    from decomprepair import halfword_store_repairs as m
    return [(d["start"], d["end"], d["value"], d["line"], d["lhs"]) for d in m.local_record_sites(*a)]


FUNCTIONS = {"halfword_store_repairs.sites": args, "halfword_store_repairs.local_record_sites": args, "halfword_store_repairs.variants": args}
WRAPPERS = {"halfword_store_repairs.sites": _sites, "halfword_store_repairs.local_record_sites": _local_sites}
