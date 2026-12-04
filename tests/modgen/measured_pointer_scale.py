"""Generators for measured_pointer_scale (tests/module_diff.py). The cases are the module's own tests: tests/test_measured_pointer_scale.py
is run once with `variants` replaced by a recorder, which collects every (source, name, header, rows) the tests pass (the repairs'
positive shapes and their near misses), and each generated case is one of them with a few random edits: a number, a register, an
identifier, a type, a row dropped or re-marked, a source line removed, the header. Most answers are `[]`, as in real use; the share of
non-empty ones is reported by the runner of this file."""
import importlib
import random
import re
import sys

_CORPUS = []


def corpus():
    if _CORPUS:
        return _CORPUS
    import decomprepair.measured_pointer_scale as module
    test = importlib.import_module("test_measured_pointer_scale")
    real = module.variants

    def recorder(source, name, header, rows):
        _CORPUS.append((source, name, header, [tuple(r) for r in rows]))
        return real(source, name, header, rows)

    test.variants = recorder
    for key in sorted(vars(test)):
        if key.startswith("test_"):
            try:
                getattr(test, key)()
            except Exception as exc:  # a test that needs something else: its recorded calls still count
                print("measured_pointer_scale corpus:", key, type(exc).__name__, file=sys.stderr)
    test.variants = real
    return _CORPUS


NUMS = ["0", "1", "2", "3", "4", "8", "16", "0x10", "0x44", "12", "24", "255", "0xFF", "65535", "0xffff", "5", "7", "104", "0x2", "0x4", "6", "29"]
REGS = ["$a0", "$a1", "$a2", "$v0", "$v1", "$s0", "$s1", "$at", "$zero", "$sp", "$s7", "$t0"]
TYPES = ["u16", "s16", "u8", "s8", "s32", "u32", "f32", "M2C_UNK", "char", "void"]
WORDS = ["table", "words", "i", "n", "index", "offset", "cursor", "value", "records", "first", "second", "arg", "base", "other"]


def mutate_text(rng, text):
    kind = rng.random()
    if kind < .3:
        hits = list(re.finditer(r"0x[0-9a-fA-F]+|\d+", text))
        if hits:
            m = rng.choice(hits)
            return text[:m.start()] + rng.choice(NUMS) + text[m.end():]
    elif kind < .5:
        hits = list(re.finditer(r"\$\w+", text))
        if hits:
            m = rng.choice(hits)
            return text[:m.start()] + rng.choice(REGS) + text[m.end():]
    elif kind < .7:
        hits = list(re.finditer(r"\b[A-Za-z_]\w*\b", text))
        if hits:
            m = rng.choice(hits)
            return text[:m.start()] + rng.choice(WORDS + TYPES) + text[m.end():]
    elif kind < .8:
        if len(text) > 2:
            i = rng.randrange(len(text))
            return text[:i] + text[i + 1:]
    elif kind < .9:
        i = rng.randrange(len(text) + 1)
        return text[:i] + rng.choice([" ", "(", ")", ";", "*", "&", "{", "}", "\n"]) + text[i:]
    else:
        lines = text.split("\n")
        if len(lines) > 1:
            del lines[rng.randrange(len(lines))]
            return "\n".join(lines)
    return text


def args(rng):
    source, name, header, rows = rng.choice(corpus())
    rows = list(rows)
    for _ in range(rng.choice([0, 0, 0, 1, 1, 2, 3])):
        what = rng.random()
        if what < .3 and rows:
            i = rng.randrange(len(rows))
            m, w, c = rows[i]
            if rng.random() < .5:
                w = mutate_text(rng, w)
            else:
                c = mutate_text(rng, c)
            rows[i] = (m, w, c)
        elif what < .4 and rows:
            del rows[rng.randrange(len(rows))]
        elif what < .5 and rows:
            i = rng.randrange(len(rows))
            rows[i] = (rng.choice([" ", "i", "r", "o", "|", "<", ">", "i"]), rows[i][1], rows[i][2])
        elif what < .55 and rows:
            i = rng.randrange(len(rows))
            rows.insert(i, rows[i])
        elif what < .6 and len(rows) > 1:
            i, j = rng.sample(range(len(rows)), 2)
            rows[i], rows[j] = rows[j], rows[i]
        elif what < .85:
            source = mutate_text(rng, source)
        elif what < .93:
            header = rng.choice(["", "extern s32 table;", "extern M2C_UNK words;", "extern u16 records;", "#define K 4\n"])
        else:
            name = rng.choice(["f", "scan", "g"])
    return [source, name, header, [tuple(r) for r in rows]]


FUNCTIONS = {"measured_pointer_scale.variants": args}
