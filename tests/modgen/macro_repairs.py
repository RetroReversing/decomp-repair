"""Generators for macro_repairs (tests/module_diff.py): C text with #define lines, uses of the macros, and a stand-in `generate`.

`variants` takes a callable; both sides get the same deterministic one: a list of `[family, old, new]` rules, each yielding
`(family, text.replace(old, new, 1))` (the Rust is `macro_repairs::rules_generate`)."""
import random

from decomprepair import macro_repairs
from . import common

DEFINES = ["#define FOO 1", "#define BAR(x) ((x) + 1)", "#define BAZ FOO", "#define QUX(a, b) a ## b", "#define LONG 1 \\", "#define VOL volatile", "#define ASM asm",
           "#define STR \"a#b\"", "  #  define  SPACED  3", "#define EMPTY", "#ifdef FOO", "#endif", "#include <x.h>", "#define N 2 // c", "#define M BAR(1) /* # */",
           "#undef FOO", "#define P(x) #x"]
STMTS = ["x = FOO;", "y = BAR(2);", "z = BAZ + 1;", "a = b + c;", "if (x) {", "}", "return x;", "s32 q = 0;", "w = 5;", "t = EMPTY;", "k = N;", "v = M;", "u = SPACED;",
         "func_80001000(x);", "x = x + 1;", "q = q * 2;"]
WORDS = ["x", "y", "= 1", "+ 1", "0", "x = ", ";", "{", "a", "+ c", "FOO", "return", "#", "\n", " ", "BAR(2)"]
NEW = ["", " ", "q", "2", "x = 7;", "foo", "#define Z 1", "# x", "\n", "x = 1;\ny = 2;", "FOO", "if (x) {"]


def text(rng):
    out = []
    for _ in range(rng.randint(0, 10)):
        if rng.random() < .3:
            out.append(rng.choice(DEFINES))
        else:
            out.append(rng.choice(["    ", "", "\t"]) + rng.choice(STMTS) + rng.choice(["", "  /* # */", " // FOO"]))
    if rng.random() < .1:
        out.append(common.c_text(rng, 4))
    return "\n".join(out) + rng.choice(["\n", "", "\n"])


def header(rng):
    if rng.random() < .6:
        return ""
    return "\n".join(rng.choice(DEFINES[:6] + ["#define X1 BAR", "#define FOO 2"]) for _ in range(rng.randint(1, 3))) + "\n"


def rules(rng, src):
    out = []
    for _ in range(rng.randint(0, 5)):
        old = rng.choice(WORDS) if rng.random() < .6 or not src else src[rng.randrange(len(src)):][:rng.randint(1, 8)]
        out.append([rng.choice(["fa", "fb", "fc"]), old, rng.choice(NEW)])
    if out and rng.random() < .2:
        out.append(list(out[0]))
    return out


def generator(spec):
    def generate(masked):
        return [(f, masked.replace(old, new, 1)) for f, old, new in spec]
    return generate


def prepare(rng):
    return [text(rng), header(rng)]


def variants(rng):
    src = text(rng)
    return [src, "f", rules(rng, src), header(rng)]


def diagnostic(rng):
    return [text(rng)]


WRAPPERS = {"macro_repairs.variants": lambda src, name, spec, hdr: macro_repairs.variants(src, name, generator(spec), hdr)}
FUNCTIONS = {"macro_repairs.prepare": prepare, "macro_repairs.variants": variants, "macro_repairs.diagnostic": diagnostic}
