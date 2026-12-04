"""Generators for narrow_store_repairs.variants and machine_drafts: a captured assignment stored through a narrow field
(`r->b = (t = x + y);`, staged through a typed temporary), and a three-store sum on a narrow field (`r->a = s; r->a = r->a + w; r->a = r->a + 3;`)
folded into one cast, with interval-bounded locals; typedef'd and external records, wrong field types, macros, address-taken locals, calls."""
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))

TYPEDEFS = "typedef int s32; typedef unsigned int u32; typedef short s16; typedef unsigned char u8; typedef unsigned short u16; typedef signed char s8;\n"
ARCHES = ["mips", "mips", "x86", "ppc", "arm", None]


def header(rng):
    f = [rng.choice(["s16"] * 6 + ["u8", "s8", "u16", "s32", "int", "short", "unsigned short", "float", "u32"]) for _ in range(3)]
    if rng.random() < .1:
        f[0] = "volatile " + f[0]
    t = f"typedef struct {{ {f[0]} a; {f[1]} b; {f[2]} c; }} Rec;\n"
    if rng.random() < .1:
        t += "extern Rec g;\n"
    if rng.random() < .05:
        t += rng.choice(["#define t 1\n", "#define Rec int\n", "#define bump(x) (t = x)\n"])
    return (TYPEDEFS if rng.random() < .93 else "") + t


def body(rng):
    lines = []
    ty = lambda: rng.choice(["s32"] * 8 + ["int", "s16", "u32"])  # noqa: E731
    lines += [f"{ty()} t;", f"{ty()} k;", f"{rng.choice(['s16', 's16', 's32', 'u8'])} w;", f"{ty()} s;"]
    if rng.random() < .1:
        lines.append(f"{ty()} t;")
    writes = [f"k = {rng.choice(['5', '7', '0x10', '300', '-2', 'n'])};", f"w = {rng.choice(['k + 2', 'k / 2', '(s16)k', '3', 'k - 9', '(unsigned short)k', 'k * 2'])};",
              f"s = {rng.choice(['3', '4', 'k', '100', 'w'])};"]
    rng.shuffle(writes) if rng.random() < .2 else None
    lines += writes
    obj = rng.choice(["r->"] * 8 + ["g."])
    fld = lambda: obj + rng.choice(["a", "a", "b", "c"])  # noqa: E731
    if rng.random() < .6:
        lines += rng.sample([f"{obj}c = 4;", f"{obj}a = 1;", "n = n + 1;"], rng.randint(0, 2))
        f = fld()
        rhs = rng.choice(["x + y", "x", "k + w", "x - 1", "x + y", "x + 2", "x - y", "x * y", "foo(x)", "t + 1", "x / 2"])
        lines.append(f"{f} = (t = {rhs});" if rng.random() < .9 else f"{f} = (k = {rhs});")
        lines += rng.sample([f"{obj}b = 2;", f"{obj}c = u;", "bar(t);", "use(0);"], rng.randint(0, 2))
    if rng.random() < .7:
        lines.append(rng.choice(["foo(n);", "foo(n);", "bar(x);", "use(t);"]))
    if rng.random() < .7:
        f = fld()
        seed = rng.choice(["s", "s", "k", "w", "n"])
        other = rng.choice(["w"] * 5 + ["k", "s", "n", "x", "w + 1"])
        left = rng.choice([f, other])
        rhs = f"{f} + {other}" if left == f else f"{other} + {f}"
        lines += [f"{f} = {seed};", f"{f} = {rhs};", f"{f} = {f} + {rng.choice(['0', '3', '12', '7', '1', '99999999999'])};"]
    if rng.random() < .1:
        lines.append(rng.choice(["foo(&k);", "bar(&w);", "while (n) { n--; }", "if (n) { k = 1; }"]))
    return "".join(f"    {x}\n" for x in lines)


def src(rng):
    sig = rng.choice(["void f(Rec *r, s32 x, s32 y, s32 n) {\n", "void f(Rec *r, s32 x, s32 y, s32 n) {\n", "void f(s32 x, s32 y, s32 n) {\n"])
    return sig + body(rng) + "}\n"


def args(rng):
    return [src(rng), rng.choice(["f"] * 30 + ["nope"]), header(rng), rng.choice(ARCHES)]


def drafts(rng):
    cands = [[rng.choice(["m2c", "draft"]), src(rng)] for _ in range(rng.randint(0, 3))]
    return [cands, "f", header(rng), rng.choice(ARCHES)]


def python_drafts(source_list, name, header, arch):
    from decomprepair import narrow_store_repairs
    return [list(x) for x in narrow_store_repairs.machine_drafts([tuple(c) for c in source_list], name, header, arch)]


FUNCTIONS = {"narrow_store_repairs.variants": args, "narrow_store_repairs.machine_drafts": drafts}
WRAPPERS = {"narrow_store_repairs.machine_drafts": lambda *a: [tuple(x) for x in python_drafts(*a)]}
