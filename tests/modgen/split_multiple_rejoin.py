"""Generators for split_multiple_rejoin (variants, rejoin): the staged-multiple shapes of tests/test_split_multiple_rejoin.py (`two = i * 2;` in one
arm, `three = i * 3;` / `three = two + i;` at the join, `((three * 4) + i) * 8`) and a symbol-address local assigned in one arm and read in the next,
with random edits (other multipliers, a changed `i`, address taken, volatile, labels, extra reads) that make each rule fire or refuse."""


def pick(rng, items):
    return rng.choice(items)


DRAFT = """extern u8 flags;
extern u8 records;
void pick(s32 arg0) {
    u8 *__base_flags;
    s32 two;
    s32 three;
    s32 channel;
    void *record;

    channel = arg0;
    if (channel == 1) {
        two = channel * 2;
        __base_flags = &flags;
        if (__base_flags[1] == 0) {
            if (__base_flags[2] == channel) {
                channel = 2;
                goto block_10;
            }
        }
        goto block_11;
    }
    two = channel * 2;
    if (channel == 2) {
        three = channel * 3;
        if (__base_flags[2] == 0) {
            if (__base_flags[3] == 1) {
                channel = 3;
            }
block_10:
            two = channel * 2;
            goto block_11;
        }
    } else {
block_11:
        three = two + channel;
    }
    record = (void *)((((three * 4) + channel) * 8));
    use(record);
}
"""

EDITS = [("channel * 2", "channel * 4"), ("channel * 3", "channel * 5"), ("two + channel", "two + three"), ("channel * 2;\n    if", "channel * 2;\n    channel++;\n    if"),
         ("three * 4", "three * 2"), ("(((three * 4) + channel) * 8)", "(three + 1)"), ("u8 *__base_flags;", "u8 *__base_flags;\n    volatile s32 vv;"),
         ("s32 two;", "s32 two;\n    s32 other;"), ("two = channel * 2;\n    if (channel == 2)", "two = channel * 2;\n    use(&two);\n    if (channel == 2)"),
         ("__base_flags = &flags;", "__base_flags = &records;"), ("goto block_11;\n    }", "goto block_11;\n    }\n    use(two);"), ("pick", "pick"),
         ("s32 channel;", "s32 channel;\n    s32 four;"), ("(void *)", "(char *)"), ("record = ", "record = two + "), ("channel = 3;", "channel = 3;\n                two = 9;"),
         ("if (__base_flags[2] == 0) {", "if (__base_flags[2] == 0) {\n            __base_flags = &flags;"), ("three = two + channel;", "three = (two) + channel;"),
         ("channel * 3", "(channel << 1) + channel"), ("0x", "0x")]


def mutate(rng, text, rounds):
    for _ in range(rounds):
        old, new = pick(rng, EDITS)
        text = text.replace(old, new, 1)
    return text


def generic(rng):
    arm1 = pick(rng, ["two = i * 2;", "two = i << 1;", "two = (i * 2);", "two = i * 2 + 0;"])
    arm2 = pick(rng, ["three = i * 3;", "three = two + i;", "three = (two + i);", "three = i + i + i;"])
    join = pick(rng, ["three = two + i;", "three = i * 3;"])
    use = pick(rng, ["r = ((three * 4) + i) * 8;", "r = (three * 4 + i) * 8;", "r = three * 4;", "r = two * 3 + three;", "r = (void *)((three << 2) + i);", "r = foo(two, three);"])
    lines = [f"if (i == 1) {{\n{arm1}\n}} else {{\n{arm1}\n{arm2}\n}}", join, use]
    base = pick(rng, ["", "u8 *b;\n", "u8 *b;\nu8 *c;\n"])
    mid = ""
    if base:
        mid = pick(rng, ["if (i) {\nb = &g;\nuse(b[1]);\n} else {\nuse(b[2]);\n}\n", "b = &g;\nif (i) {\nuse(b[0]);\n}\n", "if (i) {\nb = &g;\n}\nuse(b[2]);\nuse(b);\n",
                         "if (i) {\nb = &g;\n} else {\nb = &h;\n}\nuse(b[1]);\n", "if (n) {\nuse(b[1]);\n}\nb = &g;\n"])
    extra = pick(rng, ["", "", "i++;\n", "use(&two);\n", "L:\n"])
    return f"extern u8 g;\nextern u8 h;\nvoid f(s32 i, s32 n) {{\ns32 two;\ns32 three;\nvoid *r;\n{base}" + "\n".join(lines[:1]) + "\n" + extra + "\n".join(lines[1:]) + "\n" + mid + "}\n"


def src(rng):
    if rng.random() < .5:
        return mutate(rng, DRAFT, pick(rng, [0, 0, 1, 1, 2, 3])), "pick"
    return generic(rng), "f"


def args(rng):
    s, n = src(rng)
    return [s, n if rng.random() < .96 else "nope"]


FUNCTIONS = {"split_multiple_rejoin.variants": args, "split_multiple_rejoin.rejoin": args}
