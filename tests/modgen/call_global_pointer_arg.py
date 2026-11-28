"""Generators for call_global_pointer_arg (tests/module_diff.py): calls that pass an extern integer word."""

WORDS = ["gMessageFlags", "gOther", "gCount", "gState"]
TYPES = ["s32", "u8", "unsigned int", "u16", "unsigned  short", "s16", "float", "volatile s32"]


def call(rng, words):
    callee = rng.choice(["show", "show", "go", "if", "sizeof", "Macro"])
    parts = []
    for _ in range(rng.randint(1, 5)):
        parts.append(rng.choice(words + words + ["0", "mode", "text", "-1", "gTable[0]", " " + words[0] + " ", "next()", "extra = 1", "extra++", "x == y", "(" + words[0] + ")", "sizeof(x)"]))
    return f"{callee}({', '.join(parts)});"


def args(rng):
    words = rng.sample(WORDS, rng.randint(1, 3))
    ext = ""
    header = ""
    for w in words:
        d = f"extern {rng.choice(["", "const "])}{rng.choice(TYPES[:4] * 3 + TYPES)} {w};\n"
        if rng.random() < .3:
            header += d
        elif rng.random() < .93:
            ext += d
        if rng.random() < .02:
            ext += f"extern s32 {w};\n"
    body = []
    for _ in range(rng.randint(1, 5)):
        c = call(rng, words)
        k = rng.random()
        if k < .2:
            c = "{ " + c + " }"
        elif k < .3:
            c = "extra = " + c
        elif k < .4:
            c = "if (mode != 0)\n  {\n    " + c + "\n  }"
        elif k < .45:
            c = "x = 1; " + c
        body.append("  " + c)
    local = rng.choice(["", "", "  s32 gOther;\n", "  s32 extra;\n", "  int *gCount;\n", "  s32 gState_stage;\n", "  u8 gMessageFlags_stage;\n"])
    src = ext + "void handler(char *text, s32 mode)\n{\n" + local + "\n".join(body) + "\n}\n"
    if rng.random() < .03:
        src = src.replace("handler(", "handler (")
    return [src, rng.choice(["handler"] * 15 + ["nope"]), header]


FUNCTIONS = {"call_global_pointer_arg.variants": args}
