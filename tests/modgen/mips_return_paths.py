"""Generators for mips_return_paths (tests/module_diff.py): small spimdisasm functions with branches, delay slots and calls."""
import struct

from decomprepair import mips_return_paths as mod

from . import common

SIMPLE = ["move $v0, $a0", "addiu $v0, $zero, 1", "lw $v0, 0($a0)", "addu $v0, $a0, $a1", "move $v1, $a0", "sw $v0, 0($a1)", "sll $a0, $a0, 2",
          "addiu $a0, $a0, 4", "lui $v0, 0x8000", "mfc1 $v0, $f0", "mtc1 $v0, $f12", "mult $a0, $a1", "mflo $v0", "or $v0, $v0, $a1", "addu $a1, $v0, $a2",
          "nop", "lw $a0, 0($v0)", "sw $a0, 4($v0)", "swc1 $f0, 0x10($sp)", "lwc1 $f0, 0($a0)", "slt $a1, $v0, $a0", "move $v0, $zero", "sltiu $v1, $v0, 3",
          "mthi $a0", "cfc1 $v0, $31", "ctc1 $a0, $31", "addiu $sp, $sp, -0x18", "sw $ra, 0x14($sp)", "# only", "ldc1 $f2, 0($a0)", "teq $a0, $zero"]
DELAY = ["nop", "nop", "nop", "move $v0, $a1", "addiu $v0, $zero, 1", "lw $v0, 0($a0)", "move $a0, $v0", "sw $v0, 0($sp)", "move $v1, $a0", "addu $a0, $v0, $zero",
         "mtc1 $v0, $f12", "mult $a0, $a1", "jr $ra", "beqz $a0, .L1", "sll $a0, $a0, 2", "sw $a0, 0($v0)", "mflo $v0"]
BRANCH = ["beqz $a0, {t}", "bnez $v0, {t}", "bgtz $v0, {t}", "blez $v0, {t}", "bgtz $v0, {t}", "blez $v0, {t}", "bne $a0, $a1, {t}", "beq $v0, $a0, {t}",
          "b {t}", "j {t}", "beqzl $v0, {t}", "bnezl $a0, {t}", "bgezl $v0, {t}", "bc1t {t}", "bltz $a0, {t}", "bgez $v0, {t}", "bgezal $a0, {t}", "bal {t}"]
CALL = ["jal func_80001000", "jal func_80002000", "jalr $t9", "jal 0x80001000"]
WEIRD = ["syscall", "eret", "break", "jr $t9", "jalx foo", "bgezall $a0, {t}", "bnezl $v0, 0x80001010", "bnez $v0, 0x80001000", "j 010", "b 0x_8_0001010", "bnez $v0, 0x+5",
         "tlt $a0, $a1", "break 7", "jr $ra"]


def render(rng, units, labels, sep=None):
    """Lines of a listing from instruction rows; `labels` maps a row index to a label line to put before it."""
    out, pc = [], 0x80001000
    rows = []
    for u in units:
        rows.extend(u)
    for k, row in enumerate(rows):
        if k in labels and rng.random() < .97:
            out.append(labels[k] + ":")
        if rng.random() < .02:
            out.append(rng.choice(["glabel func_80001000", "", "  ", "endlabel func", ".size func, 0x20"]))
        out.append("/* %X %08X %08X */  %s" % (k * 4, pc + 4 * k, rng.getrandbits(32), row))
    sep = sep or rng.choice(["\n", "\n", "\n", "\r\n", "\x0b"])
    return sep.join(out) + rng.choice(["", "\n"]), rows


def program(rng):
    n = rng.randint(1, 9)
    units, names, pending = [], [], []
    count = 0
    for _ in range(n):
        r = rng.random()
        if r < .45:
            units.append([rng.choice(SIMPLE)])
        elif r < .75:
            label = ".L%d" % len(pending)
            pending.append(label)
            row = rng.choice(BRANCH).format(t=label if rng.random() < .93 else rng.choice(["0x80001000", "0x80001008", "0x80001014", "nowhere", "0x1", "0x80009000", "0X80001010", "2147487760"]))
            units.append([row, rng.choice(DELAY)])
        elif r < .9:
            units.append([rng.choice(CALL), rng.choice(DELAY)])
        else:
            units.append([rng.choice(WEIRD).format(t=".L0"), rng.choice(DELAY)])
    exits = rng.randint(1, 2)
    for _ in range(exits):
        units.insert(rng.randint(len(units) // 2, len(units)), ["jr $ra", rng.choice(DELAY[:11])])
    if rng.random() < .85:
        units.append(["jr $ra", rng.choice(DELAY[:11])])
    total = sum(len(u) for u in units)
    # assign each label to a row, mostly later than its branch and at a unit start
    labels, row = {}, 0
    starts = []
    for u in units:
        starts.append(row)
        row += len(u)
    for k, label in enumerate(pending):
        pos = rng.choice(starts) if rng.random() < .85 else rng.randint(0, max(0, total))
        labels[pos] = label
    return units, labels


def listing(rng):
    units, labels = program(rng)
    return render(rng, units, labels)[0]


def callers(rng, name):
    rows = []
    for _ in range(rng.randint(0, 3)):
        rows.append(rng.choice(["nop", "addiu $a0, $zero, 1", "move $a1, $v0"]))
    for _ in range(rng.randint(1, 2)):
        rows.append(f"jal {rng.choice([name, name, name + 'x', 'other'])}")
        rows.append(rng.choice(["nop", "move $a0, $v0", "sw $v0, 0($a0)", "lw $v0, 0($a0)"]))
        for _ in range(rng.randint(0, 5)):
            rows.append(rng.choice(["nop", "move $a0, $v0", "addu $a0, $v0, $zero", "sw $v0, 0($sp)", "mtc1 $v0, $f12", "lw $v0, 0($a0)", "jal g", "beqz $v0, .L", "lw $a0, 0($v0)",
                                    "jr $ra", "addiu $a1, $a1, 1", "mtc1 $a0, $f0", "# c", "move $v0, $zero", "sw $v0, 4($sp)", "swc1 $f0, 0($v0)", "b x", "sll $a0, $v0, 2", "jalr $t9"]))
    return render(rng, [[r] for r in rows], {})[0]


def graph_args(rng):
    asm = listing(rng) if rng.random() < .96 else common.c_text(rng, 8)
    indirect = {}
    if rng.random() < .15:
        indirect = {rng.randint(0, 8): tuple(rng.randint(-1, 12) for _ in range(rng.randint(0, 3)))}
    return [asm, indirect]


def read_args(rng):
    asm = listing(rng) if rng.random() < .97 else common.c_text(rng, 8)
    name = rng.choice(["func_80001000", "func_80002000", "f"])
    caller = callers(rng, name) if rng.random() < .4 else ""
    return [asm, caller, name if rng.random() < .9 else ""]


def one(rng):
    return [listing(rng)]


def transfer_args(rng):
    row = rng.choice(SIMPLE + DELAY + ["bgtz $v0, .L1", "jal f", "div $a0, $a1", "mflo $v0", "move $v0, $a1", "dmfc1 $v0, $f2", "sc $v0, 0($a0)", "tge $a0, $a1", ""])
    return [rng.choice([-1, 0, 3, 7]), row, rng.randint(0, 9)]


def switch_args(rng):
    count = rng.choice([2, 3, 4, 5, 8, 6, 256, 3, 4, 5, 257, 1, 0x4, "0x6"])
    cnt = count if isinstance(count, str) else str(count)
    lead = [rng.choice(SIMPLE) for _ in range(rng.choice([0, 0, 0, 1, 3]))]
    sel = rng.choice(["$a0", "$a1", "$a2"])
    check, index = rng.choice([("$t0", "$t1"), ("$at", "$t2")])
    if rng.random() < .03:
        check = sel
    table = rng.choice(["jtbl_80002000"] * 9 + ["jtbl_8000200G"])
    prefix = [f"sltiu {check}, {sel}, {cnt}", f"beqz {check}, .Lend", f"sll {index}, {sel}, {rng.choice(['2'] * 5 + ['0x2', '3'])}", f"lui $at, %hi({table})",
              f"addu $at, $at, {index}", f"lw {index}, %lo({table})($at)", f"jr {index}", rng.choice(["nop", "nop", "nop", "move $v0, $a0"])]
    if rng.random() < .1:
        prefix[rng.randint(0, 7)] = rng.choice(SIMPLE)
    tail = [rng.choice(SIMPLE + ["jr $ra", "nop"]) for _ in range(rng.randint(3, 12))]
    rows = lead + prefix + tail
    jump = len(lead) + 6
    pc = 0x80001000
    asm, _ = render(rng, [[r] for r in rows], {len(rows) - 1: ".Lend"}, sep="\n" if rng.random() < .93 else None)
    if rng.random() < .05:
        asm = asm.replace(" ", "  ", 1)
    n = int(cnt, 0)
    big = rng.random() < .5
    words = []
    for _ in range(n if n < 300 else 4):
        r = rng.random()
        if r < .85:
            words.append(pc + 4 * rng.randint(jump + 2, len(rows) - 1))
        elif r < .93:
            words.append(pc + 4 * rng.randint(0, jump + 1))
        else:
            words.append(rng.choice([0, 0xFFFFFFFF, 0x80009000]))
    blob = b"".join(struct.pack(">I" if big else "<I", w) for w in words)
    k = rng.random()
    if k < .04:
        blob = None
    elif k < .08:
        blob = blob[:-4]
    return [asm, blob, big if rng.random() < .93 else not big]


def _switch(asm, blob, big):
    return mod.switch_edges(asm, lambda table, n: blob, big)


def _graph(asm, indirect):
    return mod.graph(asm, indirect=indirect or None)


FUNCTIONS = {
    "mips_return_paths.graph": graph_args,
    "mips_return_paths.read": read_args,
    "mips_return_paths.contract": one,
    "mips_return_paths.caller_use": lambda rng: [callers(rng, "func_80001000"), rng.choice(["func_80001000", "func_80001000", "nope"])],
    "mips_return_paths.transfer": transfer_args,
    "mips_return_paths.switch_edges": switch_args,
}
WRAPPERS = {"mips_return_paths.switch_edges": _switch, "mips_return_paths.graph": _graph}
