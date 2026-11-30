"""Generators for counted_switch_advance: the module test's switch-case source with its measured rows, mutated (offsets, bounds, labels,
extra jumps, declarations, macros) and with edited rows (registers, shifts, branches, markers, missing rows)."""
from decomprepair.counted_switch_advance import variants

from . import common

C = common.test_constants("counted_switch_advance")
SOURCE = C["SOURCE"]
SHARED = ["lbu $v0, 12($s1)", "addiu $v1, $v0, 1", "sll $v0, $v0, 0x18", "sra $v0, $v0, 0x18", "slti $v0, $v0, 3"]
ROWS = [
    *[(" ", op, op) for op in SHARED],
    ("|", "bnez $v0, .Ladvance", "beqz $v0, .Lreset"), ("<", "sb $v1, 12($s1)", ""), ("o", "addiu $v0, $zero, 2", "nop"),
    ("o", "j .Lexit", "j .Lexit2"), ("i", "sb $v0, 7($s1)", "sb $v1, 12($s1)"),
]
EDITS = [
    ("+ 7)) = 2;", "+ 8)) = 2;"), ("        stop(record);", "        goto reset_state;"), ("        break;\n    case 2:", "        stop(record);\n    case 2:"),
    (">= 3", ">= 4"), (">= 3", ">= 0x3"), ("+ 12", "+ 16"), ("u8 previous;", "int previous;"), ("u8 previous;", "u8 previous, extra;"), ("(u8) (previous + 1)", "(u8)(previous+1)"),
    ("(u8) (previous + 1)", "(u8) (previous + 2)"), ("(s8) previous", "(s8)  previous"), ("(s8) previous", "(u8) previous"), ("reset_state:", "reset_state: nop();"),
    ("advance(record);", "advance(record); return;"), ("advance(record);", "advance(record); break;"), ("advance(record);", "x = 1; advance(record);"),
    ("goto reset_state;", "goto reset_state; goto reset_state;"), ("= 2;", "= 02;"), ("= 2;\n        break;", "= 2;\n        break; "), ("{\n    u8 previous;", "{\n    u8 previous;\n    x = 1;"),
    ("(u8 *)", "(s8 *)"), ("previous = ", "previous=*"), ("record) + 12", "other) + 12"), ("(state)", "(state + 1)"), ("if (enabled)", "if (enabled && q)"),
    ("case 1:", "case 1: /* c */"), ("previous = *", "// x\n            previous = *"), ("        else\n", "        else if (a)\n"), ("        break;\n    case 2:", "        break; \n    case 2:"),
    ("            advance(record);", "            advance(&previous);"), ("run", "g"), ("repair_advance_state", "x"), ("case 2:\n        stop(record);\n        break;", "case 2:\n        stop(record);"),
    ("*((s8 *) (((char *) record) + 7)) = 2;", "*((u8 *) (((char *) record) + 7)) = 2;"), ("+ 7)", "+ 12)"),
]
ROW_EDITS = [
    lambda r: r[:-1], lambda r: [(k, a.replace("12(", "16("), b) for k, a, b in r], lambda r: [(k, a.replace("slti $v0, $v0, 3", "slti $v0, $v0, 4"), b) for k, a, b in r],
    lambda r: [(" ", a, a) for _, a, _ in r], lambda r: [(k, a.replace("0x18", "24"), b.replace("0x18", "24")) for k, a, b in r], lambda r: [(k, a.replace("0x18", "16"), b) for k, a, b in r],
    lambda r: [(k, a.replace("bnez", "beqz"), b) for k, a, b in r], lambda r: [(k, a, b.replace("beqz", "bnez")) for k, a, b in r], lambda r: [(k, a.replace("$zero, 2", "$zero, 3"), b) for k, a, b in r],
    lambda r: [(k, a.replace("j .Lexit", "b .Lexit"), b) for k, a, b in r], lambda r: [(k, a.replace("7(", "12("), b) for k, a, b in r], lambda r: [(" ", a, b) if k in "|<" else (k, a, b) for k, a, b in r],
    lambda r: [(k, a, b) for k, a, b in r if k != "<"], lambda r: r[1:], lambda r: r[:4] + r[5:], lambda r: [(k, a.replace("$v1", "$v0"), b) for k, a, b in r],
    lambda r: [(k, a.replace("addiu $v1, $v0, 1", "addiu $v1, $v0, 2"), b) for k, a, b in r], lambda r: [(k, a.replace("12(", "012("), b) for k, a, b in r],
    lambda r: [(k, a.replace("sb $v0, 7", "sb $v0, 12"), b) for k, a, b in r], lambda r: [(k, a, b.replace("slti", "sltiu")) for k, a, b in r],
    lambda r: [(k, a.replace("sb $v1, 12($s1)", "sb $v1, 12($s2)"), b) for k, a, b in r], lambda r: r + r, lambda r: r[::-1],
]
HEADERS = ["", "", "", "", "typedef volatile u8 u8;", "#define u8 s8", "#define record x", "#define previous p", "volatile u8 previous;", "#undef s8", "typedef u8 b;", "volatile u8 *record;"]


def args(rng):
    src = common.mutate(rng, SOURCE, EDITS, rounds=(0, 0, 0, 1, 1, 2))
    if rng.random() < .02:
        src = src.replace("}", "", 1)
    rows = [tuple(r) for r in ROWS]
    for _ in range(rng.choice((0, 0, 0, 1, 1, 2))):
        try:
            rows = [tuple(r) for r in rng.choice(ROW_EDITS)(rows)]
        except (IndexError, ValueError):
            pass
    return [src, "run" if rng.random() < .97 else "g", [list(r) for r in rows], rng.choice(HEADERS)]


FUNCTIONS = {"counted_switch_advance.variants": args}
WRAPPERS = {"counted_switch_advance.variants": lambda s, n, r, h: variants(s, n, r, header=h)}
