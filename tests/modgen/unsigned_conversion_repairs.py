"""Generators for unsigned_conversion_repairs (tests/module_diff.py): m2c's float-to-unsigned expansion (a masked variable form, a
narrowing-cast store through an lvalue, the goto-joined arms, and a scheduling shape), mutated across conditions, masks and spoilers."""
from . import common

SOURCE = '''s32 f(void *arg0) {
    s32 ret;
    f32 temp_fv1;

    temp_fv1 = (f32) (M2C_FIELD(arg0, u8 *, 4) * 0xA);
    if (temp_fv1 >= 2.1474836e9f) {
        ret = ((s32) (temp_fv1 - 2.1474836e9f) | 0x80000000) & 0xFF;
    } else {
        ret = (s32) temp_fv1 & 0xFF;
    }
    return ret;
}
'''

STORE = '''void f(void *p, f32 fv) {
    if (fv >= 2.1474836e9f) {
        *(u16 *)((char *)p + 0x26) = (u16) ((s32) (fv - 2.1474836e9f) | 0x80000000);
    } else {
        *(u16 *)((char *)p + 0x26) = (u16) (s32) fv;
    }
}
'''

SCHED = '''void f(f32 v) {
    s32 r;
    if (v >= 2.1474836e9f) {
        r = (s32) (v - 2.1474836e9f);
        r = r | 0x80000000;
    } else {
        r = (s32) v;
    }
    g(r);
    if (!(v >= 2.1474836e9f)) {
        r = (s32) v;
    } else {
        r = (s32) (v - 2.1474836e9f);
        r = r | 0x80000000;
    }
    g(r);
}
'''

JOINED = '''void f(s32 x)
{
    f32 v;
    f32 t;
    s32 r;
    v = (f32) x;
    if (v > 0.0f) {
        if (v >= 2.1474836e9f) {
            t = v - 2.1474836e9f;
            goto block_7;
        }
        goto block_6;
    }
    v = -(f32) x;
    if (v >= 2.1474836e9f) {
        t = v - 2.1474836e9f;
block_7:
        r = (s32) t | 0x80000000;
    } else {
block_6:
        r = (s32) v;
    }
    g(r);
}
'''

EDITS = [("temp_fv1 >= 2.1474836e9f", "!(temp_fv1 >= 2.1474836e9f)"), ("temp_fv1 >= 2.1474836e9f", "temp_fv1 < 2.1474836e9f"),
         ("temp_fv1 >= 2.1474836e9f", "(u32) temp_fv1 >= 2.1474836e9f"), ("        ret = ((s32)", "        register ret = ((s32)"),
         (" | 0x80000000", ""), ("ret = (s32) temp_fv1", "other = (s32) temp_fv1"), ("& 0xFF;", "& 0xFFFF;"), ("& 0xFF;", "& 255;"), ("& 0xFF;", "& 0xFF0;"),
         ("(s32) temp_fv1 & 0xFF", "(s32) temp_fv1 & 65535"), ("& 0xFF;", ";"), ("2.1474836e9f", "2.1474836e9"), ("    return ret;", "    if (ret) return ret;\n    return 0;"),
         ("        ret = ((s32)", "        if (a) goto x;\n        ret = ((s32)"), ("= (u16) (s32) fv", "= (u8) (s32) fv"), ("(u16) ((s32)", "(u32) ((s32)"),
         ("0x80000000);\n    } else", "0x80000000);\n    } else if (z)"), ("        r = r | 0x80000000;", "        r = r | 0x80000000;\n        for (;;) {}"),
         ("r = (s32) v;\n    }\n    g(r);\n    if", "r = (s32) v;\n    }\n    g(r);\n#if 1\n    if"), ("block_6", "block_5"), ("    g(r);\n}", "    goto block_6;\n}"),
         ("if (v > 0.0f)", "if (x)"), ("    v = -(f32) x;\n", "    v = -(f32) x + 1.0f;\n"), ("r = (s32) t | 0x80000000;", "r = ((s32) t | 0x80000000);"),
         ("temp_fv1 -", "temp_fv2 -"), ("(fv - 2.1474836e9f)", "(fv - 2.1e9f)")]


def variants(rng):
    r = rng.random()
    src, name = ((SOURCE, "f") if r < .3 else (STORE, "f") if r < .5 else (SCHED, "f") if r < .7 else (JOINED, "f") if r < .97
                 else (common.c_text(rng, 10), "f"))
    src = common.mutate(rng, src, EDITS, rounds=(0, 0, 1, 1, 2, 3))
    return [src, name if rng.random() < .97 else "other"]


FUNCTIONS = {"unsigned_conversion_repairs.variants": variants}
