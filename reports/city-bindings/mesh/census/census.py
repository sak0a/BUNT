"""Private, read-only capture census. Public output contains counts only."""
import argparse
import os
from pathlib import Path
import re
import subprocess as sp
import sys


def compare(control, candidate):
    def row(data, expected):
        parsed = re.fullmatch(r'([01]) ([1-9][0-9]*) (0|[1-9][0-9]*) ([a-f0-9]{64})', data.strip())
        if not parsed or int(parsed[1]) != expected or int(parsed[3]) > int(parsed[2]):
            raise ValueError('incomplete census')
        return int(parsed[2]), int(parsed[3]), parsed[4]

    n, before, key = row(control, 0)
    m, after, key2 = row(candidate, 1)
    if n != m or before != 0 or key != key2:
        raise ValueError('inconsistent census')
    return n, after


def check():
    key = 'a' * 64
    base = f'0 3 0 {key}'
    good = f'1 3 1 {key}'
    if compare(base, good) != (3, 1):
        raise ValueError()
    for bad in ['', base, good + ' extra', good + '\n' + good, f'1 0 0 {key}',
                f'1 3 4 {key}', f'1 2 1 {key}', '1 3 1 ' + 'b' * 64]:
        try:
            compare(base, bad)
        except ValueError:
            continue
        raise ValueError('bad control accepted')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--self-test', action='store_true')
    parser.add_argument('capture', nargs='?', type=Path)
    args = parser.parse_args()
    check()
    if args.self_test:
        print('Aggregate and mismatch checks passed')
        return
    if not args.capture or not args.capture.is_dir():
        parser.error('expected a private, flat JAXE_SHADER_SAVE capture directory')
    env = {k: v for k, v in os.environ.items() if not k.upper().startswith('JAXE_')}
    env['JAXE_SHADER_OPT'] = '16712191'

    def run(enabled):
        cmd = ['cargo', 'run', '--offline', '--locked', '--quiet', '-p', 'jaxe-shader',
               '--example', 'census']
        if enabled:
            cmd.extend(['--features', 'city-root-predecode'])
        result = sp.run([*cmd, '--', str(args.capture.resolve())], env=env, capture_output=True)
        if result.returncode:
            raise ValueError()
        return result.stdout.decode('ascii')

    n, eligible = compare(run(False), run(True))
    print(f'Mesh programs {n}, admitted {eligible}, unchanged {n - eligible}')


if __name__ == '__main__':
    try:
        main()
    except (OSError, ValueError):
        sys.exit('No score. Check offline dependencies, paired files, translation settings and baseline parity.')
