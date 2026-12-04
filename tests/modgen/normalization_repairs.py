"""Generators for normalization_repairs: `t = (s16) v; set(p, t, 5);` call returns with a typed prototype, saved narrow
lifetimes (`x = a; ... (s16) x`), spill frame gaps with masked values and the halfword stores `variants` also asks for."""
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))
from modgen.halfword_store_repairs import ARCHES, TYPEDEFS, header as store_header, stores  # noqa: E402


def header(rng):
    h = store_header(rng)
    if rng.random() < .93:
        h += rng.choice(["void set(s32 *, s16, s32);\n"] * 5 + ["void set(void *, short, int);\n", "void set(char *, s16, int);\n", "void set(s32 *, s32, s32);\n",
                         "void set(s32 *, s16, s32);\nvoid set(s32 *, s16, s32);\n"])
    return h


def body(rng):
    lines = []
    ty = lambda: rng.choice(["s32"] * 6 + ["int", "s16", "u32", "signed int", "short"])  # noqa: E731
    lines += [f"{ty()} t;", f"{ty()} v;", f"{ty()} k;", f"{rng.choice(['s32', 's32', 'int'])} m;"]
    if rng.random() < .8:
        lines.append(rng.choice(["s32 *p;", "s32 *p;", "int *p;", "char *p;", "s32 p;", "s32 *p, *p2;"]))
    if rng.random() < .4:
        lines.append("v = n + 1;")
    if rng.random() < .8:
        lines.append(f"t = ({rng.choice(['s16', 'short', 'signed short', 'u16', 's32'])}) {rng.choice(['v', 'v', 'k', 'n', 'm'])};")
        lines.append(f"{rng.choice(['set', 'set', 'set', 'other'])}({rng.choice(['p', 'p', 'p2', 'n'])}, t, {rng.choice(['5', '0x10', '7u', '0'])});")
    if rng.random() < .5:
        lines.append(f"k = {rng.choice(['0', 'n', 'v'])};")
        for _ in range(rng.randint(1, 3)):
            lines.append(rng.choice([f"k = {rng.choice(['n', 'm', 'v', '4'])};", "foo(k);", f"m = (s16) k;", f"if (n) {{ k = m; }}", "k += 1;", "k = (n + 1);", "k = foo(m);"]))
        lines.append(rng.choice(["m = (s16)k;", "use((short) k);", "bar((s16) k);", "m = ((s16) k);"]))
    for _ in range(rng.randint(0, 3)):
        lines.append(rng.choice([f"{rng.choice(['k', 'v', 'm', 't'])} &= {rng.choice(['0x7f', '0xFF', '255', '0x7fff', '0x8000', '3', '0'])};",
                                 f"m = ({rng.choice(['k', 'v', 'm', 'n'])} & {rng.choice(['0x7f', '15', '0x7fffu', '0xff'])}) + 1;",
                                 f"foo(({rng.choice(['k', 'v'])} & {rng.choice(['0x3f', '7', '0x1ffff'])}));"]))
    if rng.random() < .25:
        lines += stores(rng)
    return "".join(f"    {x}\n" for x in lines)


def scenario(rng, kinds=None):
    """A shaped body: a narrowed call return (0), a saved narrow lifetime (1), masked values for a frame gap (2) or halfword stores (3)."""
    ok = lambda p=.8: rng.random() < p  # noqa: E731
    kind = rng.choice(kinds) if kinds else rng.randint(0, 3)
    lines = []
    if kind == 0:
        ty = lambda: rng.choice(["s32"] * 6 + ["int", "signed int", "s16", "u32"])  # noqa: E731
        lines += [f"{ty()} t;", f"{rng.choice(['s32', 's32', 'int', 'short', 's16', 'u32'])} v;", rng.choice(["s32 *p;"] * 5 + ["int *p;", "char *p;", "s32 p;", "s32 *p, *p2;"])]
        if ok(.3):
            lines.append("v = n + 1;")
        lines.append(f"t = ({rng.choice(['s16', 's16', 'short', 'signed short', 'u16'] if ok(.9) else ['s32'])}) {rng.choice(['v', 'v', 'v', 'n'])};")
        lines.append(f"{rng.choice(['set', 'set', 'set', 'set', 'other'])}({rng.choice(['p', 'p', 'p', 'p2'])}, {rng.choice(['t', 't', 't', 'v'])}, {rng.choice(['5', '0x10', '7u', '0'])});")
        if ok(.3):
            lines.append(rng.choice(["foo(t);", "t = (s16) v;", "use(p);"]))
    elif kind == 1:
        k = "k"
        lines += [f"{rng.choice(['s32', 's32', 'int', 'u32'])} {k};", "s32 a;", "s32 b;", "s16 m;", "s32 w;"]
        for _ in range(rng.randint(1, 3)):
            lines.append(rng.choice([f"{k} = 0;", f"{k} = {rng.choice(['n', '4'])};", "foo(k);", f"{k} = foo(a);", "if (n) { k = a; }", "foo((k));"]))
        for _ in range(rng.randint(1, 3)):
            lines.append(rng.choice([f"{k} = {rng.choice(['a', 'b', 'w'])};"] * 4 + [f"{k} = n;", f"{k} += 1;", "foo(k);"]))
        lines.append(rng.choice(["m = (s16) k;", "foo((short) k);", "m = ((s16) k);", "w = (signed short) k;"]))
        if ok(.3):
            lines.append(f"{k} = {rng.choice(['a', 'b'])};")
    elif kind == 2:
        lines += [f"{rng.choice(['s32', 's32', 'int', 'u32'])} k;", f"{rng.choice(['s32', 'int'])} v;", "s32 m;"]
        for _ in range(rng.randint(1, 4)):
            lines.append(rng.choice([f"{rng.choice(['k', 'v', 'm'])} &= {rng.choice(['0x7f', '0x7fff', '0xFF', '3', '0x3f'])};",
                                     f"m = ({rng.choice(['k', 'v', 'm'])} & {rng.choice(['0x7f', '15', '0x7fffu', '0x7ffe'])}) + 1;",
                                     f"foo(({rng.choice(['k', 'v'])} & {rng.choice(['0x3f', '7', '0x1ffff'])}));", "foo(k);"]))
    else:
        lines += stores(rng)
        lines.insert(0, "s16 k;") if ok(.2) else None
    return lines


def src(rng, kinds=None):
    lines = scenario(rng, kinds)
    if rng.random() < .15:
        lines += [rng.choice(["while (n) { n--; }", "foo(n);", "asm(\"nop\");"])]
    sig = rng.choice(["void f(Rec *r, char *p, char *q, s32 n) {\n"] * 3 + ["void f(s32 n) {\n"])
    if "p" in sig and any(l.startswith(("s32 *p", "int *p", "char *p", "s32 p")) for l in lines):
        sig = "void f(Rec *r, char *q, s32 n) {\n"
    return sig + "".join(f"    {x}\n" for x in lines) + "}\n"


def args_for(kinds):
    return lambda rng: [src(rng, kinds), rng.choice(["f"] * 30 + ["nope"]), (header(rng) if rng.random() < .9 else store_header(rng)), rng.choice(ARCHES[:-1] if rng.random() < .93 else ARCHES)]


args = args_for(None)


def three(rng):
    return args_for([0])(rng)[:3]


def two(rng):
    return args_for([1])(rng)[:2]


def row(rng):
    marker = rng.choice(["s"] * 8 + [" "] * 5 + ["<", ">", "|", "o"])
    kind = rng.randint(0, 5) if rng.random() < .97 else 4
    n = rng.choice([8, 16, 24, 32, 40, 0x18, 0x20, 12, 72])
    m = rng.choice([8, 16, 24, 32, 0x10, 0])
    if kind == 0:
        return [marker, f"addiu $sp, $sp, -{rng.choice([hex(n), str(n)])}", f"addiu $sp, $sp, -{rng.choice([hex(m), str(m)])}"]
    if kind == 1:
        return [marker, f"sw $a0, {rng.choice([0x10, 0x14, 0x18])}($sp)", f"sw $a0, {rng.choice([0x10, 0x18, 0x20, 0x14])}($sp)"]
    if kind == 2:
        return [marker, f"lw $v0, {rng.choice([0x10, 0x14])}($sp)", f"lw $v0, {rng.choice([0x10, 0x14])}($sp)"]
    if kind == 3:
        return [marker, rng.choice(["sw $a0, 0x10($sp)", "lh $v0, 0x14($sp)", "nop", "addiu $sp, $sp, -0x18"]), rng.choice(["sw $a1, 0x10($sp)", "lhu $v0, 0x18($sp)", "nop"])]
    if kind == 4 and rng.random() < .1:
        return [marker, "addiu $sp, $sp, -007", "addiu $sp, $sp, -0x10"]
    return [marker, rng.choice(["move $a0, $v0", "jal foo"]), rng.choice(["move $a1, $v0", "jal bar"])]


def rows(rng):
    if rng.random() < .75:
        gap = 8 * rng.randint(1, 3)
        out = [["s", f"addiu $sp, $sp, -{hex(0x18 + gap) if rng.random() < .5 else 0x18 + gap}", f"addiu $sp, $sp, -{hex(0x18) if rng.random() < .5 else 0x18}"]]
        out.append([" ", rng.choice(["lw $v0, 0x10($sp)", "sw $a0, 0x14($sp)", "lh $v0, 0x10($sp)"]), "nop"])
        for _ in range(rng.randint(0, 2)):
            out.append(["s", "sw $a1, 0x18($sp)", rng.choice([f"sw $a1, {hex(0x18 - gap)}($sp)", "sw $a1, 0x18($sp)", "sw $a1, 0x8($sp)"])])
        for _ in range(rng.randint(0, 2)):
            out.insert(rng.randint(0, len(out)), [" ", "nop", "nop"])
        if rng.random() < .15:
            out.append(row(rng))
        return out
    return [row(rng) for _ in range(rng.randint(0, 6))]


def gap_args(rng):
    return [rows(rng)]


def frame_args(rng):
    return [src(rng, [2]), rng.choice(["f"] * 30 + ["nope"]), rows(rng)]


def before_args(rng):
    s = src(rng)
    return [s, rng.choice(["f"] * 20 + ["g", ""]), "static inline short h(void){return 0;}\n"]


FUNCTIONS = {
    "normalization_repairs.variants": args,
    "normalization_repairs.call_returns": three,
    "normalization_repairs.split_lifetimes": two,
    "normalization_repairs.frame_gap": gap_args,
    "normalization_repairs.frame_variants": frame_args,
    "normalization_repairs.definition_before": before_args,
}
