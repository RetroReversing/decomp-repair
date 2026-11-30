"""Generators for goto_paths_written_out: the module's own tests' goto-heavy sources (paths, literal carriers, kept labels), mutated."""

CHECK = '''s32 check(s32 which)
{
    s32 ok;

    ok = 1;
    if (which != 0) {
        if (gReady == 1) {
            if (find(0) == 5) {
                if (gFree >= 0x300) {
                    goto block_9;
                }
                goto block_8;
            }
        } else {
            goto block_11;
        }
    } else {
        if (gReady == 1) {
            if (find(1) == 5) {
                if (gFree < 0x100) {
block_8:
                    ok = 0;
                    gOut = 1;
                    goto block_11;
                }
block_9:
                if (gUsed >= 16) {
                    gFull = 1;
                    goto block_11;
                }
            }
        } else {
block_11:
        }
    }
    return ok;
}
'''
PLACE = '''void place(Obj *obj, s32 mode)
{
    s16 var_v0;
    s16 var_v0_2;

    if (mode != 0) {
        if (mode != 1) {
            if (mode == 2) {
                if (flag == 0) {
                    var_v0_2 = -0x2710;
                    goto block_34;
                }
                obj->x = 0;
                var_v0 = 0xDAC;
                goto block_35;
            }
            if (mode == 3) {
                var_v0_2 = 0x2710;
block_34:
                obj->x = var_v0_2;
                var_v0 = 0xDAC;
                goto block_35;
            }
        } else {
            obj->x = 0x2710;
            var_v0 = -0xDAC;
            goto block_35;
        }
    } else {
        obj->x = -0x2710;
        var_v0 = -0xDAC;
block_35:
        obj->y = var_v0;
    }
}
'''
TICK = '''void tick(Obj *obj, s32 mode)
{
    if (mode == 1) {
        if (gCount > 0) {
            gCount--;
            goto block_9;
        }
        gTurn++;
        if (gTurn >= 2U) {
            reset();
            if (gSeat != 1) {
                goto block_5;
            }
            goto block_4;
        }
        goto block_6;
    }
    if (mode == 2) {
        gTurn++;
        if (gTurn >= 3U) {
            reset();
            if (gOther == 1) {
block_4:
                gWinner = gSeat + 1;
            } else {
block_5:
                gWinner = obj->seat;
            }
        }
block_6:
        release(obj);
        return;
    }
    if (mode == 3) {
        if (gCount > 0) {
            gCount--;
            goto block_9;
        }
        stop();
        return;
    }
block_9:
    obj->visible = 0;
}
'''
SMALL = [
    's32 f(s32 a)\n{\n    if (a == 0) {\n        goto out;\n    }\n    g();\n    h();\nout:\n    return a;\n}\n',
    's32 f(s32 a)\n{\n    if (a != 0) {\n        if (a == 1) {\n            goto out;\n        }\n        g();\n    }\n    h();\n    return 0;\nout:\n    return 1;\n}\n',
    's32 f(s32 a)\n{\nloop:\n    a--;\n    if (a != 0) {\n        goto loop;\n    }\n    return a;\n}\n',
    's32 f(s32 a)\n{\n    while (a != 0) {\n        if (a == 3) {\n            goto out;\n        }\n        a--;\n    }\nout:\n    return a;\n}\n',
    's32 f(s32 a)\n{\n    s32 v;\n    if (a) {\n        v = 3;\n        goto end;\n    }\n    v = 4;\n    g();\nend:\n    h(v);\n    return 0;\n}\n',
]
MUT = [
    ("goto block_9;", "goto block_11;"), ("goto block_8;", "goto block_9;"), ("ok = 0;", "s32 q = 0;"), ("gOut = 1;", "return 3;"), ("block_9:", "block_8:"),
    ("return ok;", "return;"), ("return ok;", "ok = 2;"), ("find(0) == 5", "find(0) == 5 && gFull"), ("var_v0 = 0xDAC;", "var_v0 = x;"), ("obj->y = var_v0;", "obj->y = var_v0 + 1;"),
    ("obj->x = 0;", "var_v0 = 7;"), ("block_35:", "block_34:"), ("goto block_35;", "goto block_36;"), ("goto block_9;", "return;"), ("release(obj);", "asm(\"nop\");"),
    ("gTurn++;", "while (gTurn) { goto block_9; }"), ("block_6:", "block_5:"), ("return;\n    }\n    if (mode == 3)", "}\n    if (mode == 3)"), ("gWinner = obj->seat;", "gWinner = obj->seat;\n                release(obj);"),
    ("    s16 var_v0;", "    s16 var_v0;\n    s32 other;"), ("s16 var_v0_2;", "int var_v0_2;"), ("#", "#"), ("ok = 1;", "#define X 1\n    ok = 1;"), ("g();", "g(); goto end;"),
]


def args(rng):
    k = rng.random()
    if k < .3:
        src, name = CHECK, "check"
    elif k < .55:
        src, name = PLACE, "place"
    elif k < .8:
        src, name = TICK, "tick"
    else:
        src, name = rng.choice(SMALL), "f"
    for _ in range(rng.choice([0, 0, 0, 1, 1, 2])):
        old, new = rng.choice(MUT)
        src = src.replace(old, new, 1)
    return [src, name if rng.random() < .97 else "zzz"]


FUNCTIONS = {"goto_paths_written_out.variants": args}
