"""Generators for ido_buffer_drafts (tests/module_diff.py): m2c drafts of the four IDO buffer schedules (word queue, float copy,
tagged word copy, checksum), rendered from the module's own templates, with the matching target assembly (labels as in
tests/test_ido_typed_drafts.with_labels) and small mutations so both the firing and the refusing branches occur."""
import re
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from common import mutate

from decomprepair import ido_buffer_drafts as M

TEMPLATES = {"ido_word_queue": M._QUEUE, "ido_linear_float_copy": M._FLOAT, "ido_tagged_word_copy": M._WORDS, "ido_word_checksum": M._CHECKSUM}
SIGS = {"ido_word_queue": ("void *{base}", ("base",)), "ido_linear_float_copy": ("void *{src}, void *{dst}", ("src", "dst")),
        "ido_tagged_word_copy": ("void *{base}, s32 {tag}, s32 {src}, s8 {count}", ("base", "tag", "src", "count")),
        "ido_word_checksum": ("void *{out}, s32 *{src}, s32 {count}, s32 {key}", ("out", "src", "count", "key"))}
NAMES = ["items", "src", "dst", "buf", "a0", "a1", "tmp", "cursor", "n", "key", "out", "base", "tag", "count", "x", "y"]


def with_labels(normalized):
    base = 0x80100DB0
    labels = {int(i): f".L{base + int(i) * 4:08X}" for i in re.findall(r"@(\d+)", normalized)}
    out = []
    for i, insn in enumerate(normalized.splitlines()):
        if i in labels:
            out.append(labels[i] + ":")
        out.append(re.sub(r"@(\d+)", lambda m: labels[int(m[1])], insn))
    return "\n".join(out)


def pattern_text(pattern):
    return pattern.pattern


def render(rng, family, name, tweak):
    """The draft text of `family`'s shape with fresh names, in the function `name`."""
    sig, roles = SIGS[family]
    template = None
    for asm, (fam, shape, params, rs) in M._TARGETS.items():
        if fam == family:
            template = asm
            break
    src = open(M.__file__).read()
    key = {"ido_word_queue": "_QUEUE", "ido_linear_float_copy": "_FLOAT", "ido_tagged_word_copy": "_WORDS", "ido_word_checksum": "_CHECKSUM"}[family]
    body = re.search(key + r" = _shape\('''(.*?)'''\)", src, re.S).group(1)
    names = {}
    pool = NAMES[:]
    rng.shuffle(pool)
    for role in re.findall(r"@([a-z]+)", body):
        if role not in names:
            names[role] = pool.pop() if pool else f"v{len(names)}"
    if tweak and rng.random() < .3:
        victim = rng.choice(sorted(names))
        names[victim] = names[victim] + "_"
    text = re.sub(r"@([a-z]+)", lambda m: names[m[1]], body)
    text = " ".join(text.split())
    if rng.random() < .5:
        text = text.replace("; ", ";\n    ")
    s = sig.format(**{r: names[r] for r in roles})
    if tweak and rng.random() < .15:
        s = s.replace("void", "int", 1)
    return f"void {name}({s}) {{\n    {text}\n}}\n", template


def args(rng):
    family = rng.choice(list(TEMPLATES))
    name = rng.choice(["put", "copy", "f", "func_80001234"])
    source, key = render(rng, family, name, True)
    if rng.random() < .1:
        source = source.replace("M2C_FIELD(", "FIELD(", 1)
    asm = with_labels(key)
    asm = mutate(rng, asm, [("andi $t5, $t3, 15", "andi $t5, $t3, 31"), ("jr $ra", "jr $t0"), ("nop", "sll $zero, $zero, 0"),
                            ("lw $v0, 84($a0)", "lw $v0, 0x54($a0)"), ("addiu $a3, $zero, 16", "addiu $a3, $zero, 0x10"), ("$a0", "$4"),
                            ("sw $zero, 72($a0)", "sw $zero, 74($a0)")], rounds=(0, 0, 0, 0, 1, 2))
    if rng.random() < .1:
        asm = "\n".join("/* 1 0 0 */ " + l if rng.random() < .1 else l for l in asm.splitlines())
    if rng.random() < .05:
        asm = ""
    header = rng.choice(["", "", "", "", "void %s(void *);" % name, "int _m2c_buffer_x;", "extern int other(void);"])
    return [source, name if rng.random() < .95 else "g", asm, header]


def applies_args(rng):
    return [args(rng)[2]]


FUNCTIONS = {"ido_buffer_drafts.variants": args, "ido_buffer_drafts.applies": applies_args}
