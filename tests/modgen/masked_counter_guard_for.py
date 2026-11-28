"""Generators for masked_counter_guard_for (tests/module_diff.py): a guarded do/while over a masked counter, mutated."""
from .common import mutate

SOURCE = """s32 walk(s32 count)
{
    u32 n;
    u32 i;
    u16 node;

    node = head;
    i = 0;
    if ((count & 0xFFFF) != 0)
    {
        n = count & 0xFFFF;
        do
        {
            node = next[node];
            i++;
        } while ((i & 0xFFFF) < n);
    }
    return node;
}
"""
NOCACHE = """s32 walk(s32 count)
{
    u32 i;
    u16 node;

    node = head;
    i = 0;
    if (count > 0)
    {
        do
        {
            node = next[(i & 0xFF)];
            i += 1;
        } while ((i & 0xFF) < count);
    }
    return node;
}
"""
EDITS = [
    ("(count & 0xFFFF) != 0", "count != 0"), ("(count & 0xFFFF) != 0", "(count & 0xFFFF) > 0"), ("(count & 0xFFFF) != 0", "(count & 0xFFFF)"), ("(count & 0xFFFF) != 0", "count == 0"),
    ("n = count & 0xFFFF;", "n = count & 0xFF;"), ("n = count & 0xFFFF;", ""), ("n = count & 0xFFFF;", "n = count & 0xFFFF; i = 3;"), ("(i & 0xFFFF) < n", "(i & 0xFFFF) < n + 1"),
    ("(i & 0xFFFF) < n", "(i & 0xFFFF) <= n"), ("(i & 0xFFFF) < n", "(u32) (i & 0xFFFF) < n"), ("(i & 0xFFFF) < n", "(i & 65535) < n"), ("(i & 0xFFFF) < n", "(i & 0xff) < n"),
    ("(i & 0xFFFF) < n", "(i & 0xFFFF) < count"), ("(i & 0xFFFF) < n", "(i & 0xFFFF) < (count & 0xFFFF)"), ("(i & 0xFFFF) < n", "(i & 0xFFFF) < (count & 0xFFFF)) && x"),
    ("(i & 0xFFFF) < n", "(i & 0xFFF) < n"), ("(i & 0xFFFF) < n", "(i & 0xFFFF) < 010"), ("(i & 0xFFFF) < n", "(i & 0xFFFF) < (count & 08)"), ("(i & 0xFFFF) < n", "(i & 0xFFFF) < (count & 0xFFFF)"),
    ("            i++;\n", "            i += 1;\n"), ("            i++;\n", "            ++i;\n"), ("            i++;\n", "            i += 2;\n"), ("            i++;\n", "            continue;\n            i++;\n"),
    ("            i++;\n", "            i++;\n            i++;\n"), ("node = next[node];", "node = next[(i & 0xFFFF)];"), ("node = next[node];", "node = next[i];"), ("node = next[node];", "if (n) goto out; node = next[node];"),
    ("node = next[node];", "node = next[(i & 0xFFFF)] + n;"), ("    u32 n;\n", "    u32 n;\n    u32 j;\n"), ("    u32 i;\n", "    u16 i;\n"), ("    u32 i;\n", ""), ("    i = 0;\n", ""),
    ("    i = 0;\n", "    i = 0;\n    i = 0;\n"), ("    i = 0;\n", "    i = 0;\n    use(i);\n"), ("    return node;", "    return node + i;"), ("    return node;", "    return node + n;"),
    ("    }\n    return", "    } else { n = 1; }\n    return"), ("    }\n    return", "    }\n    n = 4;\n    return"), ("do\n        {", "do\n        {\n            {"),
    ("    if (", "    {\n    if ("), ("while ((i", "while (((u32) (i"), ("walk", "wolk"), ("0xFFFF", "0x0FFFF"), ("0xFFFF", "0xffff"), ("count", "count & 0xFFFF"),
]


def args(rng):
    base = rng.choice([SOURCE, SOURCE, NOCACHE])
    src = mutate(rng, base, EDITS, rounds=(0, 0, 0, 1, 1, 2))
    return [src, rng.choice(["walk"] * 15 + ["g"])]


FUNCTIONS = {"masked_counter_guard_for.variants": args}
