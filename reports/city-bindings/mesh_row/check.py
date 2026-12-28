"""Generate GFX10 mesh programs with packed words in b0[3].x and .y."""
from pathlib import Path
import re
import shutil
import subprocess as sp
import sys

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent/'mesh'))
import emit

# First copy s20/s21 (mesh user-data 12/13) into s9 before s20 is overwritten.
# Leave the remaining instructions of the original synthetic program intact.
LAYOUT = '''if shape != "group" {
                    let channel = std::env::var("JAXE_ROW_CHANNEL").unwrap().parse::<u32>().unwrap();
                    native.layout.push(RootParam {
                        root: RootType::Constants, table_offset_dwords: 0,
                        sgprs: if shape == "badlayout" { 4 } else { 3 },
                        base_register: 0, user_data: 12, slot: 3,
                    });
                    native.code.splice(..0, (0xbe89_0314u32 + channel).to_le_bytes());
                }
                '''
PROFILES = {'x': (0, 16712191), 'y': (1, 16712191),
            'exact': (0, 16712191), 'no-dead': (1, 16712190)}


def run(tree, out):
    out.mkdir(parents=True)
    for arm in ['base', 'v1', 'off', 'on']:
        build = out/'build'
        fresh = out/arm
        harness = emit.prepare(tree, fresh)
        f = fresh/'crates/jaxe-shader/src/emit/wave_guest.rs'
        trial = emit.splice(f.read_text(), 'if shape == "badlayout" {', 'let p = crate::spill::build', LAYOUT)
        if arm in ('off','on'):
            trial = trial.replace('city-root-predecode-v1', 'city-root-predecode-row3-v2')
        f.write_text(trial)
        if arm != 'base':
            sp.run(['git', 'apply', HERE.parent/'mesh/shader.patch'], cwd=fresh, check=True)
        if arm in ('off','on'):
            sp.run(['git', 'apply', '--include=crates/jaxe-shader/*', HERE/'row.patch'], cwd=fresh, check=True)
        if arm in ('v1','on'):
            f = fresh/'crates/jaxe-shader/Cargo.toml'
            f.write_text(f.read_text().replace('[features]', '[features]\ndefault = ["city-root-predecode"]'))
        shutil.copytree(fresh, build, dirs_exist_ok=True)
        for profile, (channel, mask) in PROFILES.items():
            harness.emit(build, out/f'{profile}-{arm}', 'exact' if profile == 'exact' else 'fixed',
                         mask, overrides={'JAXE_TEST_WAVE_BFE': '4','JAXE_TEST_AMD': '606782',
                                          'JAXE_ROW_CHANNEL': str(channel)})

def normalized(path, channel, candidate):
    """Compare every instruction and edge after exactly one arithmetic substitution."""
    body = sp.check_output(['dxc','-dumpbin',path],text=True).split(
        'define void @main() {\n',1)[1].split('\n}',1)[0]
    assert body.count('{ i32 13, i32 64 }') == 1
    assert body.count('@dx.op.waveReadLaneFirst.i32(') == 1
    row, = re.findall(r'%(\d+) = call %dx.types.CBufRet.i32 @dx.op.cbufferLoadLegacy.i32\(.*?, i32 3\)',body)
    src, = re.findall(rf'%(\d+) = extractvalue %dx.types.CBufRet.i32 %{row}, {channel}$',body,re.M)
    length = sum(bool(line.partition(';')[0].strip()) for line in body.splitlines())
    if not candidate:
        shift, = re.findall(rf'%(\d+) = lshr i32 %{src}, 6$',body,re.M)
        assert len(re.findall(rf'%{shift}\b',body)) == 2
        body = re.sub(rf'^ *%{shift} = lshr i32 %{src}, 6\n','',body,flags=re.M)
        body, n = re.subn(rf'and i32 %{shift}, 2097136$',f'extractvalue %dx.types.CBufRet.i32 %{row}, 3',body,flags=re.M)
        assert n == 1
    assert body.count(f'extractvalue %dx.types.CBufRet.i32 %{row}, 3') == 1
    labels = {}
    canonical = re.sub(r'(%|<label>:)(\d+)', lambda m: m[1]+str(labels.setdefault(m[2],len(labels))), body)
    return length, canonical


def verify(tree, out):
    if not __debug__:
        raise ValueError('enable assertions')
    folders = []
    changes = 0
    count = 0
    for profile, (channel, _) in PROFILES.items():
        for arm in ['base','v1','off','on']:
            folder = out/f'{profile}-{arm}'
            folders.append(folder)
            assert (folder/'feature').read_text() == ('on' if arm in ('v1','on') else 'off')
            for wave in (64,32):
                for shape in emit.SHAPES:
                    path = folder/f'w{wave}-{shape}-128.dxil'
                    original = out/f'{profile}-base'/path.name
                    sp.run(['dxv',path],check=True,stdout=sp.PIPE)
                    changed = profile in ('x','y') and wave == 64 and shape in ('branch','chain') and arm == 'on'
                    assert (path.read_bytes() != original.read_bytes()) == changed, path
                    words = original.with_suffix('.words').read_text()
                    if changed:
                        assert f'{12+channel} 3 Constants {channel}\n' in words
                        words += f'15 3 Other(267) {channel}\n'
                        before,a = normalized(original,channel,False)
                        after,b = normalized(path,channel,True)
                        assert before == after+1 and a == b, path
                        print(profile, shape, before, after, flush=True)
                        changes += 1
                    assert path.with_suffix('.words').read_text() == words, path
                    count += 1
    assert (count, changes) == (256,4)
    print(f'DXV {count}, changed {changes}',flush=True)
    sp.run([sys.executable,'-B',HERE.parent/'mesh_host/replay.py','--row', tree, out/'host', *folders],check=True)


if __name__ == '__main__':
    source = Path(sys.argv[1]).resolve()
    scratch = Path(sys.argv[2]).resolve()
    run(source, scratch)
    verify(source, scratch)
