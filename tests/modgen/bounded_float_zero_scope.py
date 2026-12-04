"""Generators for bounded_float_zero_scope (tests/module_diff.py): the module's own pitch function mutated by text edits (literals,
operators, extra writes, loops, labels, macros, typedefs, a second carrier or output), with asm and flags that sometimes refuse."""
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))
from modgen.common import mutate, test_constants  # noqa: E402

C = test_constants("bounded_float_zero_scope")
SOURCE = C["SOURCE"]
ASM = C["ASM"]
EDITS = [("pitch -= 10.0f;", "pitch -= 9000.0f;"), ("pitch -= 10.0f;", "pitch += 9999.5f;"), ("pitch -= 10.0f;", "pitch -= 10001.0f;"),
         ("pitch -= 10.0f;", "pitch -= 1.f;"), ("pitch -= 10.0f;", "pitch -= .5f;"), ("pitch -= 10.0f;", "pitch *= 10.0f;"), ("pitch -= 10.0f;", "pitch = other;"),
         ("sink();", "send(&pitch);"), ("sink();", "break;"), ("sink();", "L: sink();"), ("pitch = input;", "if (flag) pitch = input;"),
         ("pitch = input;", "if (flag) { pitch = input; }"), ("pitch = input;", "pitch = input2;"), ("extern s8 input;", "extern s32 input;"),
         ("extern s8 input;", "extern s8 input;\nextern s8 input2;"), ("extern s32 output;", "extern s32 output;\nextern s32 output2;"),
         ("f32 pitch, pan;", "f32 pitch, pan, pitch;"), ("f32 pitch, pan;", "f32 pitch;\n    f32 pan;"), ("s32 old;", "s32 old;\n    s32 old2;"),
         ("s32 old;", "s32 old;\n    s32 old = 1;"), ("if (flag) output = 0;", "if (flag) output = 0; use(old);"), ("if (flag) output = 0;", "output = 0;"),
         ("if (flag) output = 0;", "if (flag) { output = 0; } output = 0;"), ("pan = read_pan();", "while (flag) pan = read_pan();"),
         ("pan = read_pan();", "pan = pitch++;"), ("pan = read_pan();", "use(&old);"), ("pitch > 10.0f", "pitch < -10.0f"), ("pitch > 10.0f", "pitch > 10.0"),
         ("    pitch = input;", "\n    pitch = input;"), ("    pitch = input;", "x(); pitch = input;"), ("    pitch = input;", "    if (a)\n    pitch = input;"),
         ("void f(void) {", "#define input 3\nvoid f(void) {"), ("void f(void) {", "void f(void) {\n#if 1"), ("pitch", "PITCH"),
         ("sink();", "pitch = pitch + 1.0f; sink();"), ("sink();", "do { sink(); } while (0);"), ("f32 pitch", "f32 volatile pitch")]
HEADERS = ["", "", "", "typedef long s8;", "typedef signed char s8;", "typedef char s8;", "#define s32 int", "#define pitch 1\n", "typedef volatile s32 s32;",
           "#define M pitch\n", "#undef old\n", "#define output out\n"]
ASMS = [ASM, ASM, ASM, ASM.replace("$f22", "$f24"), ASM.replace("$f20", "$fs0").replace("$f22", "$FS1"), "", ASM.upper(), "sdc1 $fs0,0($sp)\nsdc1 $f22,8($sp)"]
FLAGS = [["-O1"], ["-O1"], ["-O1"], ["-O2"], [], ["-g", "-O1"], ["-O1", "-G0"]]


def args(rng):
    src = mutate(rng, SOURCE, EDITS, rounds=(0, 0, 1, 1, 2, 3))
    return [src, rng.choice(["f"] * 14 + ["nope"]), rng.choice(ASMS), rng.choice(FLAGS), rng.choice(HEADERS)]


FUNCTIONS = {"bounded_float_zero_scope.variants": args}
