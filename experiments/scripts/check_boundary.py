"""Check 1x controls against matched ledgers; derive an isolated A100 decision boundary."""
import argparse
import csv
from pathlib import Path
import tomllib

EXP_DIR = Path(__file__).resolve().parents[1]
cfg = tomllib.loads((EXP_DIR / 'paper.toml').read_text())
p = cfg['protocol']

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument(
    '--paper-dir',
    type=Path,
    default=EXP_DIR / cfg['crossover']['output_dir'],
    help='directory containing reproduced paper outputs',
)
out = parser.parse_args().paper_dir


def rows(path):
    with path.open(newline='') as f:
        return list(csv.DictReader(f))


def on_time(r):
    if r['status'] != 'completed':
        return False
    first = int(r['first_token_ns'])
    return (first - int(r['arrival_ns']) <= p['ttft_ms'] * 10**6 and
            int(r['last_token_ns']) - first <= (int(r['emitted_tokens']) - 1) * p['tpot_ms'] * 10**6)


for trace in ('conversation', 'toolagent'):
    for control in ('reference', 'unique', 'ample', 'delayed'):
        totals = [0, 0]
        differences = []
        seconds = 0
        for start, end in p['measurement_windows_ms']:
            base = f'{trace}-1-{start}-'
            reference = rows(out / (base + 'nominal.csv'))
            paired = []
            for i, policy in enumerate(('nominal', 'aware')):
                label = policy if control == 'reference' else f'{control}-{policy}'
                directory = out if control == 'reference' else out / 'controls'
                run = rows(directory / (base + label + '.csv'))
                assert [(r['request_id'], r['arrival_ns']) for r in run] == [
                    (r['request_id'], r['arrival_ns']) for r in reference], base + label
                paired.append(run)
                totals[i] += sum(on_time(r) for r in run if p['warmup_ms'] * 10**6 <= int(r['arrival_ns'])
                                 < (p['warmup_ms'] + end - start) * 10**6)
            seconds += (end - start) / 1000
            differences.append(sum(a != b for a, b in zip(*paired)))
            if control == 'unique':
                assert paired[0] == paired[1] and all(r['action'] != 'transfer' for r in paired[0])
        print(trace, control, 'on time:', totals, 'seconds:', seconds, 'different ledger rows:', differences)

# Isolated decision, B free, A unavailable for one 512-token cold service time.
# No queue simulation: common service after prefix arrival cancels in the comparison.
grid = {(r['phase'], int(r['cached_bucket_tokens']), int(r['new_tokens_per_request'])): int(r['predicted_ns'])
        for r in rows(EXP_DIR / cfg['vidur_a100']['path']) if r['batch_size'] == '1'}
chunk = p['prefill_chunk_tokens']
saved = sum(grid['prefill', c, chunk] for c in range(0, 6144, chunk))
backlog = sum(grid['prefill', c, chunk] for c in range(0, 512, chunk)) + grid['decode', 512, 1]
print('A backlog ns:', backlog, 'prefill saved ns:', saved)
for compute in (0.5, 1, 2):
    for bandwidth in (0.5, 1, 2):
        copy = (768 << 20) * 1e9 / (bandwidth * p['link_bytes_per_second'])
        def winner(n):
            return min(('wait', compute * backlog), ('recompute', compute * saved),
                       ('transfer', n * copy), key=lambda x: x[1])[0]
        print(compute, bandwidth, 'idle:', winner(1), 'contested:', winner(2))
