"""Generators for one_goto_run_copy: the module's own per-player chain with a labelled run ending in `return`, flat and nested
`goto` shapes, and mutations that remove a `goto`, the `return`, add a declaration, label, `case`, a directive or an inner-block name."""
from . import common

C = common.test_constants("one_goto_run_copy")
CHAIN = C["CHAIN"]
SMALL = [
    "void f(void) { if (a) { goto out; } if (d) { goto out; } b(); out: c(); return; }",
    "void f(int a, int d) {\n    if (a) {\n        goto out;\n    }\n    if (d) goto out;\n    b();\n    return;\nout:\n    c();\n    g(1, 2);\n    return;\n}\n",
    "void f(int a, int d, int e) {\n    if (a) {\n        goto done;\n    } else if (d) {\n        goto done;\n    } else if (e) {\n        goto done;\n    }\n    goto fail;\ndone:\n    start(a);\n    return;\nfail:\n    x = 1;\n}\n",
    "void f(int a) {\n    while (a) {\n        if (a == 3) {\n            goto out;\n        }\n        if (a == 4) {\n            goto out;\n        }\n        a--;\n    }\n    return;\nout:\n    h(a, 3);\n    return;\n}\n",
    "void f(int a) {\n    if (a) { goto out; }\n    { if (a > 3) goto out; }\n    k();\nout:\n    h(a);\n    if (a) { g(); }\n    return;\n}\n",
]
EDITS = [
    ("goto success;", "goto fail;"), ("        return;\n    }\nfail:", "        s32 q;\n        return;\n    }\nfail:"), ("start(obj);", "start(obj); loop: x();"),
    ("        return;\n    }\nfail:", "        goto fail;\n        return;\n    }\nfail:"), ("slide(obj, 300, 499);", "slide(obj, 300, 499); break;"),
    ("success:", "success: ;"), ("ok = 0;", "s32 ok2; ok = 0;"), ("start(obj);", "#define Q 1\n        start(obj);"), ("start(obj);", "start(obj); /* c */"),
    ("start(obj);", "start(obj); // c"), ("        return;\n    }\nfail:", "    }\nfail:"), ("goto fail;\nsuccess", "goto success;\nsuccess"),
    ("if (ok) {\n                goto success;", "if (ok) goto success; if (ok) {\n                goto success;"), ("\n    obj->state = 99;", "\n    return;"),
    ("start(obj);", "start(obj, &&x);"), ("start(obj);", "s32 *p = start(obj);"), ("start(obj);", "T *p = 0; start(obj);"),
    ("slide(obj", "case 3: slide(obj"), ("slide(obj, 300, 499);", "a = (b) * c; slide(obj, 300, 499);"),
]
SMALL_EDITS = [
    ("goto out;", "goto o2;"), ("return;", "c();"), ("c();", "c(); return;"), ("b();", "b();\n    out2: ;"), ("c();", "int z; c();"),
    ("goto out;", "goto out; goto out;"), ("out:", "out2:"), ("g(1, 2);", "x * y; g(1, 2);"), ("h(a, 3);", "{ int w; w = 1; } h(a, 3);"),
]


def args(rng):
    r = rng.random()
    if r < .6:
        src = common.mutate(rng, CHAIN, EDITS, rounds=(0, 0, 1, 1, 2))
    else:
        src = common.mutate(rng, rng.choice(SMALL), SMALL_EDITS, rounds=(0, 1, 1, 2))
    if rng.random() < .03:
        src = src.replace("}", "", 1)
    return [src, "f" if rng.random() < .96 else "g"]


FUNCTIONS = {"one_goto_run_copy.variants": args}
