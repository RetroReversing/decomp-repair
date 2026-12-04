"""Generators for statement_across_call (tests/module_diff.py): a function of one-line stores, calls and compound statements in the
shapes the module's tests use (a literal store beside a call, a call in an `if` test under an assignment), with a header of prototypes."""
SIMPLE = ["o->flag = 0;", "o->count = 3;", "result = 0;", "M2C_FIELD(o, s32 *, 0x10) = 3;", "*(s32 *)((s8 *)o + 0xC0) = 1;", "x = 0x10;",
          "count *= 8;", "o->f64 = 0.0f;", "y = -1;", "z = 2u;", "o->a.b = 7;", "x = y;", "o->flag == 0;", "label: x = 4;", "case 1: x = 2;"]
CALLS = ["notify(o);", "prepare();", "t = measure(o, r);", "go(o, 1);", "mode = *(s32 *)((s8 *)o + 4);", "o->count = o->flag + 1;", "x = sizeof(int);",
         "count += o->flag;", "notify(o->flag);", "g(buf, count);", "(void)h(o);", "M2C_FIELD(o, s32 *, 0x10) = f(o);"]
COMPOUND = ["if (r <= measure(o, r)) {\n        o->hit = 1;\n    }", "if (more(o) != 0) {\n        n = 8;\n    }", "if (o->flag) {\n        go(o, 2);\n    } else {\n        x = 1;\n    }",
            "while (x) {\n        notify(o);\n    }", "do {\n        x = 1;\n    } while (more(o));", "if (r > 0 && r <= measure(o, r)) {\n        y = 1;\n    }",
            "if (measure(o, r) < 2) y = 3;", "if (pick(o, 1) == 0) {\n        z = 1;\n    }", "switch (mode) {\n    case 1:\n        result = go(o);\n        break;\n    }",
            "for (i = 0; i < 3; i++) {\n        notify(o);\n    }", "{\n        x = 0;\n        notify(o);\n    }"]
HEADER = ["f32 measure(Obj *, f32);\nvoid notify(Obj *);\n", "s32 more(Obj *);\nextern s32 pick(Obj *, s32);\n", "void measure(Obj *, f32);\n", "unsigned int more(Obj *);\nconst char *pick(Obj *, s32);\n",
          "struct S *pick(Obj *, s32);\nstatic s32 more(Obj *);\n", "", "f32 measure(Obj *, f32);\ns32 more(Obj *);\ns32 pick(Obj *, s32);\n"]


def args(rng):
    items = []
    for _ in range(rng.randint(1, 7)):
        pool = rng.choice([SIMPLE] * 3 + [CALLS] * 3 + [COMPOUND] * 2)
        items.append(rng.choice(pool))
    if rng.random() < .08:
        items.insert(rng.randint(0, len(items)), rng.choice(["volatile int v;", "goto out;", "asm(\"nop\");", "#define X 1"]))
    if rng.random() < .15:
        items.insert(0, "s32 result;\n    s32 mode;\n")
    body = "\n    ".join(items)
    tail = rng.choice(["", "\n    return result;"])
    head = rng.choice(["s32 run(void *o) {", "void run(Obj *o, f32 r) {", "static void run(Obj *o)\n{", "s32 run(Obj *o, f32 r, s32 *buf, s32 count) {"])
    src = head + "\n    " + body + tail + "\n}\n"
    if rng.random() < .08:
        src = src[:-2]
    return [src, "run" if rng.random() < .96 else "other", rng.choice(HEADER)]


FUNCTIONS = {"statement_across_call.variants": args}
