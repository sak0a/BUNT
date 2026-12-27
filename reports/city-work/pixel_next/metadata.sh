set -eu
for i in 0 1 2 3; do
    dxc -T cs_6_6 -E main -spirv -fspv-target-env=vulkan1.2 -DTEST_COMPUTE=1 -DMODE=$i metadata.hlsl -Fo meta$i.spv
    spirv-val --target-env vulkan1.2 meta$i.spv
    dxc -T ps_6_6 -E main -DMODE=$i metadata.hlsl -Fo meta$i.dxil
    dxv meta$i.dxil
    dxc -dumpbin meta$i.dxil > meta$i.ll
    python3 -B - "$i" <<'PY'
import sys,re
mode=int(sys.argv[1])
s=open('meta%d.ll'%mode).read().split('define void @main() {')[1].split('\n}')[0]
loads=re.findall(r'@dx.op.rawBufferLoad.i32\(.*i8 (\d+), i32 4\)',s)
assert loads==[['1','1'],['1'],['3'],['1']][mode],loads
print('mode',mode,'DXIL statements',sum(bool(line.strip()) for line in s.splitlines()),'read masks',loads)
PY
done
g++ -std=c++17 -O2 metadata.cpp -l:libvulkan.so.1 -o metadata
./metadata
