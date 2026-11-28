"""Generators for dead_narrow_counter (tests/module_diff.py): empty arms and call-making loops, mutated."""
from .common import mutate

SOURCE = '''void f(s32 arg0) {
    s16 *msg = NULL;

    G = 0;
    for (;;) {
        recv(&msg);
        switch (*msg) {
        case 1:
            if (M == 10) {
            } else if (M < 11) {
                switch (M) {
                case 0:
                    G++;
                    break;
                }
            }
            break;
        case 2:
            G--;
            break;
        }
    }
}
'''
LOOPY = '''void f(s32 n, s32 *list) {
    s32 i;

    for (i = 0; i < n; i++) {
        if (list[i] != 0) {
            fetch(list[i]);
            continue;
        }
        if (i == 3) {
            return;
        }
        draw(i);
        if (n > 4) {
            skip(i);
        } else {
            count(i);
        }
        mark(i);
    }
    while (n) {
        n--;
    }
    do {
        work(n);
    } while (n);
}
'''
EDITS = [
    ("            if (M == 10) {\n            } else ", ""), ("for (;;) {", "{"), ("for (;;) {", "while (1) {"), ("for (;;) {", "do {"), ("G = 0;", "G = 0; dead_count();"), ("G = 0;", "G = dead_count5;"),
    ("G = 0;", "G = dead_count2 + dead_count_b;"), ("    for (;;) {", "    S s = {};\n    for (;;) {"), ("M == 10) {\n            }", "M == 10) {\n            } else {\n            }"),
    ("M == 10) {\n            }", "M == 10) {  }"), ("M == 10) {\n            }", "M == 10) { }"), ("            break;\n        case 2", "            if (a) {}\n            break;\n        case 2"),
    ("recv(&msg);", "recv(&msg);\n        x = {};"), ("void f(s32 arg0)", "void f(s32 arg0) {}\nvoid h(s32 arg0)"),
    ("        mark(i);\n", ""), ("        draw(i);\n", "        i = i + 1;\n"), ("        if (n > 4) {", "        if (n > 4) { }\n        if (n > 5) {"),
    ("            fetch(list[i]);\n", "            n = 1;\n"), ("            continue;\n", "            goto top;\n"), ("            continue;\n", "            break;\n"),
    ("            return;", "            return 1;"), ("            fetch(list[i]);\n            continue;", "            if (n) { }\n            fetch(list[i]);\n            continue;"),
    ("    do {\n        work(n);", "    do {\n        {}\n        work(n);"), ("    s32 i;\n", "    s32 i;\n    s32 dead_count;\n"), ("    s32 i;\n", "    s32 i, dead_count_b;\n"),
    ("        skip(i);\n", "        skip(i);\n        return;\n"), ("        count(i);\n", ""), ("        count(i);\n", "        break;\n"), ("for (i", "for (j"),
]


def args(rng):
    base = rng.choice([SOURCE, LOOPY, LOOPY])
    src = mutate(rng, base, EDITS, rounds=(0, 0, 1, 1, 2))
    args_ = [src, rng.choice(["f"] * 15 + ["g"])]
    if rng.random() < .15:
        args_.append(rng.choice([0, 1, 2, 5, 12, 40]))
    return args_


FUNCTIONS = {"dead_narrow_counter.variants": args}
