"""Generators for clamp_return_local: the module test's clamp-probe function (plain and inline-field forms, doubled sites) with its measured
rows, mutated (offsets, bound, locals, macros, declarations) and with edited rows."""
from decomprepair.clamp_return_local import variants

from . import common

C = common.test_constants("clamp_return_local")
HEADER = C["HEADER"]
FUNCTION = C["FUNCTION"]
INLINE = C["INLINE"]
ROWS = [
    (" ", "jal absolute", "jal absolute"), (" ", "neg.s $f12, $f0", "neg.s $f12, $f0"), (" ", "c.lt.s $f0, $f2", "c.lt.s $f0, $f2"),
    (" ", "bc1tl .Lnext", "bc1tl .Lnext"), (" ", "sw $zero, 0x18($s0)", "sw $zero, 0x18($s0)"), ("<", "lwc1 $f0, 0x18($s0)", ""),
    (" ", "lui $at, 0xbe80", "lui $at, 0xbe80"), (" ", "ori $at, $at, 0x0", "ori $at, $at, 0x0"), ("i", "mtc1 $at, $f2", "mtc1 $at, $f0"),
    ("|", "nop", "lwc1 $f2, 0x18($s0)"), ("i", "c.lt.s $f0, $f2", "c.lt.s $f2, $f0"),
]
EDITS = [
    ("0x18", "0x28"), ("-0.25f", "-0.5f"), ("-0.25f", "-0.25F"), ("-0.25f", "-0.2500f"), ("-0.25f", "-1e"), ("-0.25f", "-340282356779733661637539395458142568448.0f"),
    ("-0.25f", "-9999999999999999999999999999999999999999.0f"), ("-0.25f", "-0.0f"), ("sample = *((f32*)(((char*)p)+0x18))", "sample = *((f32*)(((char*)other)+0x18))"),
    ("(absolute(input) < 0.01f)", "(absolute(input) < 1)"), ("(flags & mask)", "(flags && mask)"), ("f32 sample;", "float sample;"), ("f32 sample;", "int sample;"),
    ("f32 sample;", "f32 sample, bound2;"), ("absolute(input)", "absolute (input)"), ("*((f32*)(((char*)p)+0x18)) = 0.0f;", "*((f32*)(((char*)p)+0x18)) = 1.0f;"),
    ("sample = *", "sample=*"), ("    f32 bound;", "    f32 bound;\n    s32 q = &sample;"), ("{\n    f32 sample;", "{\n    f32 sample;\n    x = 1;"),
    ("    sample =", "    /* c */ sample ="), ("bound = -0.25f;", "bound = -0.25f; // x"), ("*((f32*)(((char*)p)+0x18))", "*((f32*)(((char*)sample)+0x18))"),
    ("*((f32*)(((char*)p)+0x18))", "*((f32 *) (((char *) p) + 0x18))"), ("0x18", "24"), ("0x18", "0x018"), ("match_demo", "g"),
    ("    if ((", "    if ((a) && (b)) { x(); }\n    if (("), ("\n}", " sample = 1;\n}"),
]
INLINE_EDITS = [
    ("f32* field", "f32 *field"), ("return (f32*)", "return (f32 *)"), ("0x18);\n}", "0x20);\n}"), ("void* base", "void *base"),
    ("static inline", "inline static"), ("static inline", "static"), ("(base)", "(b)"),
]
ROW_EDITS = [
    lambda r: r[:-1], lambda r: [(k, a.replace("0x18", "0x28"), b) for k, a, b in r], lambda r: [(k, a.replace("jal absolute", "jal other"), b) for k, a, b in r],
    lambda r: [(" ", a, a) for _, a, _ in r], lambda r: [(k, a.replace("0xbe80", "0xbf00"), b) for k, a, b in r], lambda r: [(k, a.replace("bc1tl", "bc1t"), b) for k, a, b in r],
    lambda r: [(k, a, b.replace("$f2, 0x18", "$f4, 0x18")) for k, a, b in r], lambda r: [(k, a.replace("c.lt.s $f0, $f2", "c.lt.s $f2, $f2"), b) for k, a, b in r],
    lambda r: [(k, a, b.replace("mtc1 $at, $f0", "nop")) for k, a, b in r], lambda r: r + r, lambda r: r[1:], lambda r: [(k, a.replace("0x0", "0x1"), b) for k, a, b in r],
    lambda r: [(k, a.replace("0x18", "24"), b) for k, a, b in r], lambda r: [(" " if a.startswith("lwc1") else k, a, b) for k, a, b in r],
    lambda r: [(k, a.replace("ori $at, $at, 0x0", "ori $at, $at, 08"), b) for k, a, b in r], lambda r: [(k, a.replace("jal absolute", "jal  absolute"), b) for k, a, b in r],
    lambda r: [(k, a.replace("0xbe80", "0xBE80"), b) for k, a, b in r], lambda r: [(k, a.replace("sw $zero", "sw $at"), b) for k, a, b in r],
    lambda r: [(k, a, b) for k, a, b in r[:2]] + [(k, a, b) for k, a, b in r[3:]], lambda r: [(k, a.replace("lui $at, 0xbe80", "lui $at, 0x"), b) for k, a, b in r],
]
HEADERS = [HEADER, HEADER, HEADER, "", "f32 absolute(f32);\ntypedef volatile f32 f32;", "f32 absolute(f32);\n#define sample x", "f32 absolute(f32);\n#undef f32",
           "f32 absolute(f32);\nvolatile f32 sample;", "f32 absolute(f32);\n#define p 1", "f32 absolute(f32);\n#define absolute x", "f32 absolute(f32 x);"]


def args(rng):
    src = FUNCTION
    if rng.random() < .3:
        body = src[src.index("    if"):src.rindex("}")]
        src = src[:src.rindex("}")] + body + "}"
    if rng.random() < .35:
        src = INLINE + src.replace("*((f32*)(((char*)p)+0x18))", "*field(p)")
        src = common.mutate(rng, src, INLINE_EDITS, rounds=(0, 0, 1))
    src = common.mutate(rng, src, EDITS, rounds=(0, 0, 0, 1, 1, 2))
    if rng.random() < .02:
        src = src.replace("}", "", 1)
    rows = [tuple(r) for r in ROWS]
    if rng.random() < .3:
        rows = rows + rows
    for _ in range(rng.choice((0, 0, 0, 1, 1, 2))):
        try:
            rows = [tuple(r) for r in rng.choice(ROW_EDITS)(rows)]
        except (IndexError, ValueError):
            pass
    return [src, "match_demo" if rng.random() < .97 else "g", [list(r) for r in rows], rng.choice(HEADERS)]


FUNCTIONS = {"clamp_return_local.variants": args}
WRAPPERS = {"clamp_return_local.variants": lambda s, n, r, h: variants(s, n, r, header=h)}
