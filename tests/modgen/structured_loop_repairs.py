"""Generators for structured_loop_repairs: functions with a label and one conditional goto back to it."""


def function(rng):
    body = rng.choice(["work(i);", "work(i);\n    i++;", "i++;\n    work2(i);", "switch (i) {\n    case 0:\n        work(1);\n        break;\n    default:\n        break;\n    }\n    i++;"])
    cond = rng.choice(["i < n", "i != n", "n", "!done(i)", "(i < n) && x", "i < n - 1"])
    head = rng.choice(["    i = 0;\n", "    i = 0;\n    n = 5;\n", "    work(0);\n", ""])
    mid = ""
    r = rng.random()
    if r < .1:
        mid = "    if (x) {\n        break_out();\n    }\n"
    elif r < .15:
        mid = "    s32 k;\n"
    elif r < .2:
        mid = "    case 1:\n"
    elif r < .25:
        mid = "    switch (x) {\n    case 0:\n        i++;\n        break;\n    case 1:\n        i--;\n        break;\n    }\n"
    elif r < .3:
        mid = "    if (x) {\n        goto out;\n    }\n"
    elif r < .35:
        mid = "    while (y) {\n        if (z) {\n            break;\n        }\n    }\n"
    elif r < .4:
        mid = "    if (x) {\n        continue;\n    }\n"
    elif r < .43:
        mid = "    {\n"
    latch = rng.choice(["    if ({c}) {{\n        goto top;\n    }}\n", "    if ({c}) goto top;\n", "    if ({c})\n        goto top;\n",
                        "    if ({c}) {{\n        goto top;\n    }} else {{\n        stop();\n    }}\n", "    if ({c}) {{\n        i++;\n        goto top;\n    }}\n"]).format(c=cond)
    tail = rng.choice(["    done();\n", "    return;\n", "out:\n    done();\n", ""])
    extra = ""
    if rng.random() < .15:
        extra = "    goto top;\n"
    if rng.random() < .1:
        head += "    goto top;\n"
    src = f"void func(s32 n, s32 x, s32 y, s32 z) {{\n    s32 i;\n{head}top:\n{mid}    {body}\n{latch}{extra}{tail}}}\n"
    if rng.random() < .05:
        src = src.replace("top:", "top:\ntop2:", 1)
    return src


def args_(rng):
    return [function(rng), rng.choice(["func"] * 20 + ["nope"])]


FUNCTIONS = {"structured_loop_repairs.variants": args_}
