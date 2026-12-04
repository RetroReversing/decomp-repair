"""Generators for switch_label_arms.variants: the spawner switch of tests/test_switch_label_arms.py (arms that goto labels inside the switch, one
`do { } while (0)` goto, a word update written as one expression) with random edits: other goto targets, a goto in an `if`, a repeated label, another
mask, a `case` that is reached by falling through, locals used outside the switch, volatile/asm."""

CODE = '''typedef int s32;
typedef unsigned int u32;
typedef unsigned char u8;
typedef struct { unsigned char pad[136]; int value; } Rec;
extern s32 gHits;
extern s32 gKeep;

void arms(void *p, s32 kind, s32 n, s32 on)
{
    u32 v;
    u32 mask;
    u8 code;
    s32 flag;
    s32 kept;
    kept = 0;
    switch (kind) {
    case 1:
        v = ((Rec *) p)->value;
        mask = 0xFE1FFFFF;
        code = 0x2F;
        goto set_code;
    case 2:
        v = ((Rec *) p)->value;
        mask = 0xFE1FFFFF;
        code = 0x2C;
        goto set_code;
    case 3:
        v = ((Rec *) p)->value;
        mask = 0xFE1FFFFF;
        code = 0x30;
        set_code:
        *(u8 *) ((char *) p + 0x82) = code;
        flag = 0x600000;
        apply:
        v &= mask;
        v |= flag;
        ((Rec *) p)->value = v;
        break;
    case 4:
        v = ((Rec *) p)->value;
        mask = 0xFE1FFFFF;
        kept = 5;
        *(u8 *) ((char *) p + 0x82) = 0x1E;
        do {
            flag = 0x800000;
            goto apply;
        } while (0);
    case 5:
        *(u8 *) ((char *) p + 0x82) = 9;
        break;
    }
    gKeep = kept;
    if ((n << 0x18) != 0) {
        gHits = on;
    }
}
'''

EDITS = [("goto set_code;", "goto missing;"), ("        do {\n            flag = 0x800000;\n            goto apply;\n        } while (0);", "        flag = 0x800000;\n        if (on) {\n            goto apply;\n        }\n        break;"),
         ("0xFE1FFFFF", "0xFE1FFF00"), ("    case 5:\n        *(u8 *) ((char *) p + 0x82) = 9;", "    case 5:\n        gHits = 2;\n        ((Rec *) p)->value = (s32) ((((Rec *) p)->value & 0xFE1FFFFF) | 0x600000);\n        *(u8 *) ((char *) p + 0x82) = 9;"),
         ("    kept = 0;\n", "    kept = 0;\n    mask = 1;\n"), ("    gKeep = kept;", "    gKeep = kept + v;"), ("        apply:", "        apply:\n        gHits = 1;"),
         ("        flag = 0x600000;", "        flag = 0x600000;\n        use(flag);"), ("        v |= flag;\n", "        v |= flag;\n        v |= 1;\n"), ("    s32 flag;", "    s32 flag;\n    volatile s32 vv;"),
         ("        set_code:\n", "        set_code:\n        gHits = 3;\n"), ("        code = 0x30;", "        code = 0x30;\n        mask = 7;"), ("        break;\n    case 4:", "        break;\n    case 4:\n        use(1);"),
         ("kind", "mode"), ("u32 mask;", "u32 mask, extra;"), ("    case 2:", "    default:"), ("        v = ((Rec *) p)->value;\n        mask = 0xFE1FFFFF;\n        code = 0x2C;", "        v = ((Rec *) p)->value;\n        mask = 0xFE1FFFFF;\n        v = 5;\n        code = 0x2C;"),
         ("void arms(", "void arms2("), ("switch (kind) {", "switch (kind) {\n    case 0:\n        break;"), ("goto set_code;", "goto apply;"), ("    s32 kept;\n", "    s32 kept;\n    asm(\"nop\");\n")]

SIMPLE = '''void arms(s32 *p, s32 k) {
    s32 a;
    s32 b;
    switch (k) {
    case 1:
        a = 1;
        goto tail;
    case 2:
        a = 2;
        goto tail;
    case 3:
        a = 3;
    tail:
        b = a + 1;
        *p = b;
        break;
    }
}
'''


def source(rng):
    text = CODE if rng.random() < .75 else SIMPLE
    for _ in range(rng.choice([0, 0, 1, 1, 2, 3])):
        old, new = rng.choice(EDITS)
        text = text.replace(old, new, 1)
    return text


def args(rng):
    return [source(rng), rng.choice(["arms"] * 30 + ["nope"])]


FUNCTIONS = {"switch_label_arms.variants": args}
