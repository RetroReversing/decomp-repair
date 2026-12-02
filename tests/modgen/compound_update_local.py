"""Generators for compound_update_local (tests/module_diff.py): compound updates of globals, fields, elements and dereferences."""
import random

from modgen.common import mutate

PRELUDE = '''typedef struct { u8 pad0[0x20]; s32 unk20; u8 pad24[4]; s32 used; } Pool;
extern Pool gPool;
extern s32 gCounts[];
extern s32 gEnd;
void fill(u8 *, s32, s32);

'''

BODY = '''s32 reserve(s32 idx, u8 *buf) {
    s32 count;
    s32 end;

    end = gEnd;
    count = gCounts[idx];
    gPool.used += count * 12;
    count *= 8;
    fill(buf, end, count);
    end += count;
    return end;
}
'''

STATEMENTS = ["gPool.used += count * 12;", "gCounts[idx] = gCounts[idx] + count * 12;", "gEnd -= 4;", "*(u16 *)((char *)buf + 0x10) |= 2;",
              "gPool.used = gPool.used + count | 1;", "gPool.used += fill2(count);", "gCounts[idx++] += 1;", "gOther.used += 1;",
              "gEnd <<= 2;", "gEnd = gEnd - (count << 1);", "p->unk20 ^= 3;", "gEnd |= count > 1;", "gPool.used *= 3;", "gEnd >>= count;",
              "((Pool *)buf)->used += 1;", "*(s32 *)buf &= 0xFF;", "gEnd = gEnd + sizeof(Pool);", "gEnd += (s32)count;", "gEnd += count, gEnd += 1;"]
EDITS = [("extern s32 gEnd;", "extern s32 gEnd[4];"), ("extern s32 gEnd;", "extern u8 gEnd;"), ("extern s32 gEnd;", "extern volatile s32 gEnd;"),
         ("extern s32 gEnd;", "extern float gEnd;"), ("typedef struct", "#define s32 int\ntypedef struct"), ("extern Pool gPool;", "extern Pool gPool; extern Pool *p;"),
         ("s32 used;", "s16 used;"), ("s32 used;", "u32 used, more;"), ("    s32 end;\n", "    s32 end;\n    Pool *p;\n"), ("s32 idx", "s32 idx, Pool *p"),
         ("    s32 end;\n", "    s32 end;\n    s32 gEnd;\n"), ("    s32 count;\n", "    s32 count;\n    s32 upd1;\n"), ("reserve", "other"),
         ("    s32 end;\n\n    end = gEnd;", "    s32 end = 0;\n    end = gEnd;"), ("    s32 count;\n", "    s32 count, c2;\n"),
         ("typedef struct { u8 pad0[0x20]; s32 unk20;", "typedef struct { u8 pad0[0x20]; s32 unk20, used;")]
HEADERS = ["", "", "extern s32 gHeaderOnly;\n", "typedef unsigned int u32;\n", "#define gEnd 4\n"]
ARCHES = ["mips", "mips", "mips", "arm", "x86", "ppc", "thumb", "none", "sparc"]


def args(rng: random.Random):
    n = rng.randint(1, 3)
    stmts = "\n    ".join(rng.choice(STATEMENTS) for _ in range(n))
    body = BODY.replace("gPool.used += count * 12;", stmts)
    src = mutate(rng, PRELUDE + body, EDITS, (0, 0, 1, 1, 2))
    if rng.random() < .15:
        src = src.replace("    count *= 8;\n", "    count *= 8;\n    if (count) {\n        gEnd += 1;\n    }\n")
    arch = rng.choice(ARCHES)
    return [src, rng.choice(["reserve"] * 25 + ["nope"]), rng.choice(HEADERS), arch if arch != "none" else None]


FUNCTIONS = {"compound_update_local.variants": args}
