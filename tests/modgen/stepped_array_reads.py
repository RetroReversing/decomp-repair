"""Generators for stepped_array_reads (tests/module_diff.py): the shapes of tests/test_stepped_array_reads.py, mutated."""
from . import common

def make(rng):
    t = rng.choice(["s32", "u32", "s16", "int"])
    n = rng.choice([2, 3, 4])
    stride = rng.choice([8, 8, 8, 4, 16, 12])
    off = rng.choice([4, 4, 2, 0, 8])
    ptr = rng.choice(["char *", "char *", "u8 *", "s32 *"])
    pkind = rng.choice(["s32", "s32", "u32", "s16"])
    loop = rng.choice(["do", "do", "for"])
    reads = [f"        temp_a2 = *({pkind} *)var_t0;"]
    form = rng.choice([0, 1, 2])
    if form == 0:
        reads.append("        temp_a1 = *(table + var_t1);")
    elif form == 1:
        reads.append(f"        temp_a1 = *({pkind} *)((char *)table + var_t1);")
    else:
        reads.append("        temp_a1 = *(table + var_t1);")
    steps = ["        var_t2 += 1;", f"        var_t0 += {stride};", f"        var_t1 += {stride};"]
    if rng.random() < .3:
        steps[0] = rng.choice(["        var_t2++;", "        var_t2 = var_t2 + 1;", "        ++var_t2;"])
    if rng.random() < .2:
        steps[1] = f"        var_t0 = var_t0 + {stride};"
    body = reads + [rng.choice(["        *(u32 *)var_a3 = d[0] - temp_a2 * temp_a1;", "        r += temp_a2 + temp_a1;"])]
    if rng.random() < .7:
        body += steps
    else:
        body = steps[:1] + body + steps[1:]
    body += ["        var_a3 += 4;"] if rng.random() < .4 else []
    if loop == "do":
        loopt = "    do {\n" + "\n".join(body) + f"\n    }} while (var_t2 < {n});\n"
        init = "    var_t2 = 0;\n"
    else:
        loopt = f"    for (var_t2 = 0; var_t2 < {n}; var_t2++) {{\n" + "\n".join(b for b in body if "var_t2" not in b or "temp" in b) + "\n    }\n"
        init = ""
    arr = f"    {t} table[6];\n" if rng.random() < .93 else ""
    src = (f"s32 f(s16 *a) {{\n    u32 out[3];\n    s32 d[3];\n{arr}    {ptr}var_t0;\n    s32 var_t1;\n    s32 var_t2;\n"
           f"    s32 temp_a1;\n    s32 temp_a2;\n    char *var_a3;\n    s32 r;\n\n    table[0] = a[0];\n    var_a3 = out;\n{init}"
           f"    var_t1 = {off};\n    var_t0 = {rng.choice(['table', 'table', '&table[0]', 'out'])};\n{loopt}    return {rng.choice(['out[0]', 'out[0]', '*var_t0', 'r'])};\n}}\n")
    return src


UNION = '''s32 g(s16 *a) {
    union {
        unsigned char bytes[8];
        struct { s32 value; } view_sp10;
        struct { unsigned char pad[4]; s32 value; } view_sp14;
    } m2c_initial_frame;
    s32 var_t1;
    s32 var_t2;
    s32 r;

    r = 0;
    m2c_initial_frame.view_sp10.value = a[0];
    m2c_initial_frame.view_sp14.value = a[1];
    var_t2 = 0;
    var_t1 = 0;
    do {
        r += *(&m2c_initial_frame.view_sp10.value + var_t1);
        var_t2 += 1;
        var_t1 += 4;
    } while (var_t2 < 2);
    return r & m2c_initial_frame.view_sp14.value;
}
'''


def args(rng):
    if rng.random() < .1:
        return [UNION, rng.choice(["g"] * 5 + ["h"])]
    src = make(rng)
    src = common.mutate(rng, src, [("var_t2 += 1;", "var_t2 += 2;"), ("table[6]", "table[0x6]"), ("< 3", "<= 3"), ("s32 var_t1;", "s32 var_t1;\n    s32 var_t1b;"),
                                   ("var_t1 = 4", "var_t1 = 04"), ("do {", "do {\n        continue;")])
    return [src, rng.choice(["f"] * 12 + ["other"])]


FUNCTIONS = {"stepped_array_reads.variants": args}
