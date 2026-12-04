"""Generators for split_store_chain (tests/module_diff.py): bodies seeded from the module's own tests (a chained store split by m2c, a
staged compound, a fenced update, a reused local stored twice) with lines dropped, swapped, duplicated, wrapped in fences or blocks and
retargeted, so each of the six rewrites fires on some inputs and declines on others."""
import random
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

HEAD = "typedef short s16;\ntypedef unsigned short u16;\ntypedef signed char s8;\ntypedef int s32;\n"

CODE_LINES = [
    "phase = (*(s32 *)((char *)(p) + 0x30)) + 0x400;",
    "(*(s32 *)((char *)(p) + 0x30)) = phase;",
    "value = (*(u16 *)((char *)(p) + 0x14)) + 0x21;",
    "(*(s16 *)((char *)(p) + 0x12)) = value;",
    "kept = (*(s16 *)((char *)(p) + 0x12));",
    "(*(s8 *)((char *)(p) + 0x63)) = (~(phase >> 8));",
    "(*(s8 *)((char *)(p) + 0x62)) = (~(phase >> 8));",
    "(*(u16 *)((char *)(p) + 0x14)) = (u16) value;",
    "(*(s16 *)((char *)(p) + 0x16)) = value;",
    "(*(s16 *)((char *)(p) + 0x20)) = (*(s16 *)((char *)(p) + 0x12)) * 3;",
]
CODE_DECLS = ["s16 kept;", "s16 value;", "s32 phase;"]
FENCED_LINES = [
    "*(s32 *)((char *)p + 0x34) += 1;",
    "phase = *(s32 *)((char *)p + 0x3C) + 0x2000;",
    "*(s32 *)((char *)p + 0x3C) = phase;",
    "scale = (u16)(*(u16 *)((char *)p + 0x10) + 0x1E);",
    "*(u16 *)((char *)p + 0x10) = scale;",
    "*(u16 *)((char *)p + 0xE) = scale;",
    "*(s8 *)((char *)p + 0x73) = (~(phase >> 0xC));",
    "*(s8 *)((char *)p + 0x72) = (~(phase >> 0xC));",
]
FENCED_DECLS = ["s32 phase;", "s32 scale;"]
REUSED_LINES = [
    "value = a + 1;",
    "store(value);",
    "value = M2C_FIELD((a * 8), s32 *, 0x18);",
    "result = M2C_FIELD(voice, s32 *, 0x44);",
    "M2C_FIELD(voice, s32 *, 0x80) = value;",
    "M2C_FIELD(voice, s32 *, 4) = value;",
]
REUSED_DECLS = ["s32 value;", "s32 result;"]
EXTRA = ["touch(p);", "kept = (*(s16 *)((char *)(p) + 0x16));", "kept = (*(s16 *)((char *)(q) + 0x40));", "kept = *q;", "p = 0;", "phase = phase + 1;",
         "(*(s16 *)((char *)(p) + 0x12)) = 0;", "value = 3;", "scale = 2;", "result = value;", "while (a--) {", "}", "goto done;"]
SWAPS = [("0x12", "0x14"), ("s16", "u16"), ("0x400", "0x401"), ("(p)", "(q)"), ("phase", "scale"), ("value", "kept"), ("0x62", "0x61"), ("s32 *", "s16 *")]


def build(rng, lines, decls, kind):
    lines = list(lines)
    for _ in range(rng.choice([0, 0, 1, 2, 3])):
        k = rng.random()
        if k < .3 and len(lines) > 3:
            lines.pop(rng.randrange(len(lines)))
        elif k < .5:
            i = rng.randrange(len(lines) - 1)
            lines[i], lines[i + 1] = lines[i + 1], lines[i]
        elif k < .65:
            lines.insert(rng.randrange(len(lines) + 1), rng.choice(EXTRA))
        elif k < .8:
            i = rng.randrange(len(lines))
            lines.insert(i, lines[i])
        else:
            old, new = rng.choice(SWAPS)
            i = rng.randrange(len(lines))
            lines[i] = lines[i].replace(old, new, 1)
    wrapped = []
    mode = rng.choice(["plain", "plain", "do", "block", "mixed", "wholedo"])
    for line in lines:
        m = mode
        if m == "mixed":
            m = rng.choice(["plain", "do", "block"])
        if m == "do" and not line.endswith("{") and line != "}":
            wrapped.append(f"    do {{ {line} }} while (0);")
        elif m == "block" and not line.endswith("{") and line != "}":
            wrapped.append(f"    {{ {line} }}")
        else:
            wrapped.append("    " + line)
    if mode == "wholedo":
        wrapped = ["    do {"] + wrapped + ["    } while (0);"]
    ds = "\n".join("    " + d for d in decls)
    if kind == "reused":
        sig = "s32 h(void *voice, s32 a)"
        tail = rng.choice(["    return result;", "    return result + value;", ""])
    else:
        sig = "void step(void *p)"
        tail = ""
    brace = rng.choice(["\n{\n", " {\n"])
    return f"{HEAD}{sig}{brace}{ds}\n\n" + "\n".join(wrapped) + ("\n" + tail if tail else "") + "\n}\n", ("h" if kind == "reused" else "step")


def args(rng):
    kind = rng.choice(["code", "code", "fenced", "reused", "reused"])
    lines, decls = {"code": (CODE_LINES, CODE_DECLS), "fenced": (FENCED_LINES, FENCED_DECLS), "reused": (REUSED_LINES, REUSED_DECLS)}[kind]
    src, name = build(rng, lines, decls, kind)
    return [src, name if rng.random() < .96 else "other"]


FUNCTIONS = {"split_store_chain.variants": args}
