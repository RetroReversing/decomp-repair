"""Records decompdecomp's row readers on a corpus of difference rows, for the Rust twin (src/search_rows.rs) to match.

Usage (from a decompdecomp checkout's environment, so `decompnet.app` imports):
    PYTHONPATH=<decompdecomp>/src python tools/gen_rows_golden.py tests/golden/search/rows.json

The corpus is hand-written rows for the cases the readers name (register-only, scheduling, frame gap, call, control, paired loads,
masks, grouped copies...) and seeded random mutations of small MIPS sequences, so a branch of `repair_ranking.order` no hand case
reaches is still compared. Each case records what the Python answers: normalized rows, classify, diagnose, matching_topics,
evidence_priority, weak_limits, order (of a fixed family list with every name the preferred lists use), row_coverage and
residual_followups. The generator prints how often each branch of `order` and `classify` was taken."""
import json
import random
import re
import sys
from collections import Counter

from decompnet import diff_summary
from decompnet.app import allocation_evidence, frame_plateau, permuter_focus, region_repairs, repair_ranking, residual_followups, row_coverage, search_frontier
from decompnet.app.snapshot_branch_repairs import missing_masks

REGISTERS = ['$v0', '$v1', '$a0', '$a1', '$a2', '$t0', '$t1', '$t2', '$s0', '$s1', '$s2', '$s3']
OPS = [
    'lw {r}, {o}($sp)', 'sw {r}, {o}($sp)', 'addu {r}, {q}, {p}', 'addiu {r}, {q}, {n}', 'move {r}, {q}', 'lw {r}, {n}({q})', 'sw {r}, {n}({q})',
    'lbu {r}, {n}({q})', 'sh {r}, {n}({q})', 'andi {r}, {q}, 0xffff', 'sll {r}, {q}, 2', 'lui {r}, %hi(D_8001{h})', 'lw {r}, %lo(D_8001{h})({q})',
    'jal func_8002{h}', 'beqz {r}, .L{n}', 'lwc1 $f0, {n}({q})', 'swc1 $f0, {n}({q})', 'li {r}, {n}', 'ori {r}, {q}, %lo(D_8001{h})',
]


def instruction(rng):
    return rng.choice(OPS).format(r=rng.choice(REGISTERS), q=rng.choice(REGISTERS), p=rng.choice(REGISTERS), o=hex(rng.choice(range(0, 0x40, 4))),
                                  n=rng.choice([0, 4, 8, 12, 16, 20, 0x10, 0x24]), h=f'{rng.randrange(0x10000):04X}')


def register_swap(text, mapping):
    return re.sub(r'\$[a-z]\w*', lambda m: mapping.get(m[0], m[0]), text)


def rows_of(target, candidate, rng, kinds):
    """Position-aligned rows with the marker the judge would give (a simplification: the readers only look at the rows)."""
    rows, i, j = [], 0, 0
    while i < len(target) or j < len(candidate):
        t = target[i] if i < len(target) else ''
        c = candidate[j] if j < len(candidate) else ''
        if t and c and t == c:
            rows.append((' ', t, c))
            i, j = i + 1, j + 1
        elif t and c:
            plain = lambda s: re.sub(r'\$\w+', '$reg', s)
            if plain(t) == plain(c):
                marker = 'r'
            elif '$sp' in t and '$sp' in c:
                marker = 's'
            elif 'o' in kinds and rng.random() < .5:
                marker = 'o'
            elif rng.random() < .3:
                marker = '|'
            else:
                marker = 'i'
            rows.append((marker, t, c))
            i, j = i + 1, j + 1
        elif t:
            rows.append(('<', t, ''))
            i += 1
        else:
            rows.append(('>', '', c))
            j += 1
    return rows


def random_case(rng):
    length = rng.randrange(3, 14)
    target = [instruction(rng) for _ in range(length)]
    if rng.random() < .3:
        target.insert(0, 'addiu $sp, $sp, -0x%x' % rng.choice([0x18, 0x20, 0x28]))
        target.append('addiu $sp, $sp, 0x%x' % abs(int(target[0].split(', ')[-1], 16)))
    candidate = list(target)
    kinds = set()
    for _ in range(rng.randrange(0, 4)):
        kind = rng.choice(['swap', 'registers', 'frame', 'delete', 'insert', 'operand', 'cycle', 'call', 'loads'])
        if kind == 'swap' and len(candidate) > 2:
            k = rng.randrange(len(candidate) - 1)
            candidate[k], candidate[k + 1] = candidate[k + 1], candidate[k]
            kinds.add('o')
        elif kind in ('registers', 'cycle'):
            a, b = rng.sample(REGISTERS, 2)
            mapping = {a: b, b: a} if kind == 'cycle' else {a: b}
            candidate = [register_swap(x, mapping) for x in candidate]
        elif kind == 'frame':
            candidate = [re.sub(r'-?0x[0-9a-f]+\(\$sp\)', lambda m: '0x%x($sp)' % (int(m[0].split('(')[0], 16) + 8), x) if '($sp)' in x else x for x in candidate]
            candidate = [x.replace('$sp, $sp, -0x', '$sp, $sp, -0x1') if '$sp, $sp, -0x' in x else x for x in candidate]
        elif kind == 'delete' and len(candidate) > 2:
            candidate.pop(rng.randrange(len(candidate)))
        elif kind == 'insert':
            candidate.insert(rng.randrange(len(candidate) + 1), instruction(rng))
        elif kind == 'operand':
            k = rng.randrange(len(candidate))
            candidate[k] = re.sub(r'\b\d+\b|0x[0-9a-f]+', lambda m: str(int(m[0], 0) + 4), candidate[k], count=1)
        elif kind == 'call':
            candidate.insert(rng.randrange(len(candidate) + 1), 'jal func_8002%04X' % rng.randrange(0x10000))
        elif kind == 'loads':
            candidate = ['lw $v0, 0($a0)', 'lw $v1, 4($a0)'] + candidate if rng.random() < .5 else candidate
            target = ['lw $v1, 4($a0)', 'lw $v0, 0($a0)'] + target if rng.random() < .0 else target
    return [list(r) for r in rows_of(target, candidate, rng, kinds)]


HAND = [
    [['r', 'addu $v0, $a0, $a1', 'addu $v1, $a0, $a1']],
    [['r', 'move $s0, $v0', 'move $s1, $v0'], ['r', 'addu $s1, $s0, $a0', 'addu $s0, $s1, $a0']],
    [['o', 'lw $v0, 0($a0)', 'lw $v1, 4($a0)'], ['o', 'lw $v1, 4($a0)', 'lw $v0, 0($a0)']],
    [['|', 'lw $v0, 0($a0)', 'lw $v1, 4($a0)'], ['|', 'lw $v1, 4($a0)', 'lw $v0, 0($a0)']],
    [['s', 'addiu $sp, $sp, -0x18', 'addiu $sp, $sp, -0x20'], ['s', 'sw $ra, 0x14($sp)', 'sw $ra, 0x1c($sp)'], [' ', 'sw $a0, 0x18($sp)', 'sw $a0, 0x18($sp)']],
    [['i', 'jal func_80012340', 'jal func_80012350'], ['r', 'move $a0, $s0', 'move $a0, $s1']],
    [['<', 'andi $v0, $v0, 0xffff', ''], [' ', 'jr $ra', 'jr $ra']],
    [['i', 'lui $at, %hi(D_80010000)', 'lui $at, 1'], ['i', 'lw $v0, %lo(D_80010000)($at)', 'lw $v0, 0($at)']],
    [['i', 'lui $at, %hi(some_symbol)', 'lui $at, 1']],
    [[' ', 'lw $t0, 0($a0)', 'lw $t0, 0($a0)'], [' ', 'lw $t1, 4($a0)', 'lw $t1, 4($a0)'], [' ', 'lw $t2, 8($a0)', 'lw $t2, 8($a0)'],
     ['i', 'sw $t0, 0($a1)', 'sw $t0, 4($a1)'], ['i', 'sw $t1, 4($a1)', 'sw $t1, 8($a1)'], ['i', 'sw $t2, 8($a1)', 'sw $t2, 12($a1)']],
    [['i', 'lw $t0, 0($a0)', 'lw $t0, 0($a0)'], ['i', 'lw $t1, 4($a0)', 'lw $t1, 4($a0)'], ['i', 'lw $t2, 8($a0)', 'lw $t2, 8($a0)'], ['i', 'lw $t3, 12($a0)', 'lw $t3, 12($a0)'],
     ['i', 'sw $t0, 0($a1)', 'sw $t0, 0($a1)'], ['i', 'sw $t1, 4($a1)', 'sw $t1, 4($a1)'], ['i', 'sw $t2, 8($a1)', 'sw $t2, 8($a1)'], ['i', 'sw $t3, 12($a1)', 'sw $t3, 12($a1)']],
    [['i', 'lbu $v0, 0($a0)', 'lw $v0, 0($a0)']],
    [['i', 'trunc.w.s $f0, $f2', 'cvt.w.s $f0, $f2']],
    [['i', 'beqz $v0, .L80010', 'beqz $v0, .L80020'], ['i', 'nop', 'lw $v0, 0($a0)']],
    [['>', '', 'move $s1, $s2'], ['r', 'addu $v0, $s0, $a0', 'addu $v0, $s3, $a0']],
    [['i', 'jal func_80010000', 'jal func_80010000'], ['i', 'jal func_80010000', 'jal func_80010004']],
    # a frame-only gap: the body and the local stack accesses agree, the frame is 8 bytes too small, saved registers shift uniformly
    [['s', 'addiu $sp, $sp, -0x30', 'addiu $sp, $sp, -0x28'], ['s', 'sw $ra, 0x2c($sp)', 'sw $ra, 0x24($sp)'], ['s', 'sw $s0, 0x28($sp)', 'sw $s0, 0x20($sp)'],
     [' ', 'lw $v0, 0x10($sp)', 'lw $v0, 0x10($sp)'], [' ', 'jal func_80012340', 'jal func_80012340'], ['s', 'lw $ra, 0x2c($sp)', 'lw $ra, 0x24($sp)'],
     ['s', 'lw $s0, 0x28($sp)', 'lw $s0, 0x20($sp)'], ['s', 'addiu $sp, $sp, 0x30', 'addiu $sp, $sp, 0x28']],
    [['s', 'addiu $sp, $sp, -0x20', 'addiu $sp, $sp, -0x18'], ['s', 'sw $ra, 0x1c($sp)', 'sw $ra, 0x14($sp)'], [' ', 'sw $a0, 0x10($sp)', 'sw $a0, 0x10($sp)'],
     ['s', 'lw $ra, 0x1c($sp)', 'lw $ra, 0x14($sp)'], ['s', 'addiu $sp, $sp, 0x20', 'addiu $sp, $sp, 0x18']],
    # a partial frame gap (normalization_repairs.frame_gap) without the full frame-only shape
    [['s', 'addiu $sp, $sp, -0x28', 'addiu $sp, $sp, -0x20'], ['s', 'sw $ra, 0x24($sp)', 'sw $ra, 0x1c($sp)'], ['r', 'move $s0, $a0', 'move $s1, $a0']],
    # scheduling only, register cycles, chains, return copy rotation, tail merging, copy near miss
    [['o', 'addu $v0, $a0, $a1', 'subu $v1, $a0, $a1'], ['o', 'subu $v1, $a0, $a1', 'addu $v0, $a0, $a1']],
    [['r', 'addu $s0, $s1, $a0', 'addu $s1, $s0, $a0'], ['r', 'lw $s1, 0($s0)', 'lw $s0, 0($s1)']],
    [['r', 'addu $s0, $s1, $a0', 'addu $s2, $s1, $a0'], ['r', 'lw $s1, 0($s0)', 'lw $s1, 0($s2)']],
    [['>', '', 'move $s1, $v0'], ['r', 'addu $v0, $s0, $a0', 'addu $v0, $s3, $a0']],
    [['o', 'move $v0, $s0', 'lui $a0, 1'], ['o', 'lui $a0, 1', 'move $v0, $s0'], ['o', 'jal func_80012340', 'jal func_80012340']],
    [],
]

FAMILIES = sorted({name for block in re.findall(r'"([a-z_0-9]+)"', open(__import__('decompnet.app.repair_ranking', fromlist=['x']).__file__).read())
                   for name in [block]} | {'unknown_family_a', 'unknown_family_b', 'debug_statement_boundary', 'source_lines', 'cpu-statement-lines', 'cpu-statement-lines-body'})


def features(parent, child):
    """What `Frontier.offer` computes for a child of `parent` (the parts that read rows, and the recovered-region ones)."""
    p, c = [tuple(r) for r in parent], [tuple(r) for r in child]
    normal = permuter_focus.normalized(c)
    mips = 'mips'
    out = {'fitness': search_frontier.structure(c), 'frame_distance': permuter_focus.stack_distance(normal),
           'missing_operations': search_frontier.missing_operations(c), 'axes': search_frontier.shape_axes(normal, mips),
           'baseline_axes': search_frontier.shape_axes(p, mips), 'baseline_missing_operations': search_frontier.missing_operations(p),
           'position_differences': diff_summary.summarize(normal)['position_differences'],
           'kind': permuter_focus.classify(normal), 'unhelpful': search_frontier.unhelpful_detour(mips, p, c),
           'mask_recovery': search_frontier.mask_recovery(p, normal, mips), 'pipeline_recovery': search_frontier.pipeline_recovery(p, normal, mips),
           'allocation_bridge': search_frontier.allocation_bridge(p, normal, mips), 'structure_recovery': search_frontier.structure_recovery(p, normal, mips),
           'repaired_len': len(search_frontier.mismatch_positions(p) - search_frontier.mismatch_positions(c)),
           'frame_gap': frame_plateau.gap(normal, mips)}
    for arch in (None, 'mips'):  # the recovered-region features (app/region_repairs.py), as `Frontier.offer` computes them
        before, after = region_repairs.snapshot(p, arch), region_repairs.snapshot(normal, arch)
        shape = sorted(after['losses'].items()) if after else None
        out[f'regions_{arch or "none"}'] = {'gain': region_repairs.gain(before, after), 'damage': region_repairs.damage(before, after),
                                          'shape': shape, 'scheme': after.get('scheme') if after else None}
    return out


def record(rows):
    tuples = [tuple(r) for r in rows]
    entry = {'rows': rows}
    entry['normalized'] = [list(r) for r in permuter_focus.normalized(tuples)]
    entry['scheduling_only'] = permuter_focus.scheduling_only(tuples)
    for arch in (None, 'mips'):
        key = arch or 'none'
        entry[f'classify_{key}'] = permuter_focus.classify(tuples, arch)
        d = allocation_evidence._diagnose(tuples, arch)
        entry[f'diagnose_{key}'] = {k: ([list(x) if isinstance(x, (tuple, list)) else x for x in v] if isinstance(v, (list, tuple)) else v) for k, v in d.items()}
        entry[f'weak_limits_{key}'] = repair_ranking.weak_limits(tuples, arch or 'mips') if arch else repair_ranking.weak_limits(tuples, 'mips')
    entry['stack_distance'] = permuter_focus.stack_distance(tuples)
    entry['topics'] = repair_ranking.matching_topics(tuples)
    entry['evidence_priority'] = repair_ranking.evidence_priority(tuples)
    entry['order'] = repair_ranking.order(list(FAMILIES), tuples)
    entry['frame_plateau_gap'] = frame_plateau.gap(tuples, 'mips')
    entry['missing_masks'] = missing_masks(tuples)
    entry['mismatch_positions'] = sorted([list(p) for p in search_frontier.mismatch_positions(tuples)])
    entry['bad'] = sorted(list(k) + [0] * (3 - len(k)) if k[0] == 't' else list(k) for k in map(tuple, row_coverage.bad(tuples)))
    return entry


def main(path):
    rng = random.Random(20260506)
    cases = [record(rows) for rows in HAND] + [record(random_case(rng)) for _ in range(900)]
    pairs = []
    for _ in range(300):
        parent = random_case(rng)
        child = [list(r) for r in parent]
        for r in child:
            if r[0] != ' ' and rng.random() < .5:
                r[0], r[2] = ' ', r[1]
        if rng.random() < .3 and child:
            child.insert(rng.randrange(len(child) + 1), ['>', '', instruction(rng)])
        parent_t, child_t = [tuple(r) for r in parent], [tuple(r) for r in child]
        parent_bad = row_coverage.bad(parent_t)
        cover = row_coverage.coverage(parent_bad, child_t)
        pairs.append({'parent': parent, 'child': child, 'residual_kind_none': residual_followups.kind(parent_t, child_t),
                      'residual_kind_mips': residual_followups.kind(parent_t, child_t, 'mips'),
                      'fixed': sorted(list(k) + [0] * (3 - len(k)) if k[0] == 't' else list(k) for k in map(tuple, cover[0])),
                      'broken': sorted(list(k) + [0] * (3 - len(k)) if k[0] == 't' else list(k) for k in map(tuple, cover[1])),
                      'features': features(parent, child)})
    for parent, child in [
        ([['r', 'addu $v0, $a0, $a1', 'addu $v1, $a0, $a1'], ['r', 'addu $v1, $a0, $a2', 'addu $v0, $a0, $a2'], ['i', 'li $t0, 4', 'li $t0, 8']],
         [['r', 'addu $v0, $a0, $a1', 'addu $v1, $a0, $a1'], ['r', 'addu $v1, $a0, $a2', 'addu $v0, $a0, $a2'], [' ', 'li $t0, 4', 'li $t0, 4']]),
        ([['o', 'addu $v0, $a0, $a1', 'subu $v1, $a0, $a1'], ['o', 'subu $v1, $a0, $a1', 'addu $v0, $a0, $a1'], ['i', 'li $t0, 4', 'li $t0, 8']],
         [['o', 'addu $v0, $a0, $a1', 'subu $v1, $a0, $a1'], ['o', 'subu $v1, $a0, $a1', 'addu $v0, $a0, $a1'], [' ', 'li $t0, 4', 'li $t0, 4']]),
        ([['i', 'li $t0, 4', 'li $t0, 8'], ['i', 'li $t1, 4', 'li $t1, 8']], [[' ', 'li $t0, 4', 'li $t0, 4'], ['i', 'li $t1, 4', 'li $t1, 8']]),
    ]:
        parent_t, child_t = [tuple(r) for r in parent], [tuple(r) for r in child]
        cover = row_coverage.coverage(row_coverage.bad(parent_t), child_t)
        pairs.append({'parent': parent, 'child': child, 'residual_kind_none': residual_followups.kind(parent_t, child_t),
                      'residual_kind_mips': residual_followups.kind(parent_t, child_t, 'mips'),
                      'fixed': sorted(list(k) + [0] * (3 - len(k)) if k[0] == 't' else list(k) for k in map(tuple, cover[0])),
                      'broken': sorted(list(k) + [0] * (3 - len(k)) if k[0] == 't' else list(k) for k in map(tuple, cover[1])),
                      'features': features(parent, child)})
    # long sequences (18-47 target instructions): the fixed 16-instruction windows of the region snapshots, which the short cases never reach
    # (a separate generator, so the cases above are unchanged)
    long_rng = random.Random(20260507)
    for _ in range(60):
        target = [instruction(long_rng) for _ in range(long_rng.randrange(18, 48))]
        parent = [['i', t, instruction(long_rng)] if long_rng.random() < .25 else [' ', t, t] for t in target]
        child = [list(r) for r in parent]
        for r in child:
            if r[0] != ' ' and long_rng.random() < .5:
                r[0], r[2] = ' ', r[1]
            elif r[0] == ' ' and long_rng.random() < .08:
                r[0], r[2] = 'i', instruction(long_rng)
        parent_t, child_t = [tuple(r) for r in parent], [tuple(r) for r in child]
        cover = row_coverage.coverage(row_coverage.bad(parent_t), child_t)
        pairs.append({'parent': parent, 'child': child, 'residual_kind_none': residual_followups.kind(parent_t, child_t),
                      'residual_kind_mips': residual_followups.kind(parent_t, child_t, 'mips'),
                      'fixed': sorted(list(k) + [0] * (3 - len(k)) if k[0] == 't' else list(k) for k in map(tuple, cover[0])),
                      'broken': sorted(list(k) + [0] * (3 - len(k)) if k[0] == 't' else list(k) for k in map(tuple, cover[1])),
                      'features': features(parent, child)})
    json.dump({'families': FAMILIES, 'cases': cases, 'pairs': pairs}, open(path, 'w'))
    classes = Counter(c['classify_none'] for c in cases)
    print('classify:', dict(classes))
    first = Counter()
    for c in cases:
        d = c['diagnose_mips']
        first['register_only'] += d['register_only']
        first['scheduling'] += d['scheduling']
        first['allocation_schedule'] += d['allocation_schedule']
        first['register_cycles'] += bool(d['register_cycles'])
        first['frame_only_gap'] += bool(d['frame_only_gap'])
        first['copy_near_miss'] += d['copy_near_miss']
        first['topics'] += bool(c['topics'])
    print('diagnose branches:', dict(first), 'residual kinds:', Counter(p['residual_kind_mips'] for p in pairs))


if __name__ == '__main__':
    main(sys.argv[1])
