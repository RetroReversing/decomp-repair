"""Generators for call_carrier_pointer_split (tests/module_diff.py): a function whose calls end in a reused pointer local."""
from modgen.common import mutate

SOURCE = '''s32 show();
s32 flush();
s32 tick();

void draw(void *obj, s32 mode) {
    void *temp;
    void *other;
    temp = *(void **)obj;
    *(s32 *)((char *)temp + 0x10) = 1;
    temp = *(void **)obj;
    *(s32 *)((char *)temp + 0x28) = mode;
    show(3, temp);
    other = *(void **)((char *)obj + 4);
    *(s32 *)((char *)other + 0x28) = mode;
    flush(3, other);
    tick(temp);
}
'''

EDITS = [("s32 show();", "s32 show(s32, void *);"), ("s32 flush();", "s32 flush(s32, void *);"), ("show(3, temp);", "show(3, obj);"),
         ("flush(3, other);", "flush(3, mode);"), ("    tick(temp);", "    while (mode--) tick(temp);"),
         ("    void *other;\n", "    void *other;\n    void *temp;\n"), ("temp = *(void **)obj;\n    *(s32", "temp = *(void **)obj;\n    mode = temp;\n    *(s32"),
         ("    tick(temp);\n}", "    }\n    tick(temp);\n}"), ("void draw(void *obj, s32 mode) {\n", "void draw(void *obj, s32 mode) {\n    if (mode) {\n"),
         ("show(3, temp);", "show(3, temp, other);"), ("show(3, temp);", "show(temp);"), ("*(s32 *)((char *)temp + 0x28)", "*(s32 *)((char *)temp + 0x28 + (s32)temp)"),
         ("temp = *(void **)obj;\n    *(s32 *)((char *)temp + 0x10)", "temp = temp;\n    *(s32 *)((char *)temp + 0x10)"), ("void *other;", "u8 *other;"),
         ("other = *", "other = (void *)*"), ("    tick(temp);", "    tick(3, temp);"), ("temp", "tmp"), ("void *temp;", "unsigned char *temp;"),
         ("draw", "drow"), ("{\n    void *temp", "{\n#ifdef X\n    void *temp")]


def args(rng):
    return [mutate(rng, SOURCE, EDITS, (0, 1, 1, 2, 3)), rng.choice(["draw"] * 12 + ["nope"])]


FUNCTIONS = {"call_carrier_pointer_split.variants": args}
