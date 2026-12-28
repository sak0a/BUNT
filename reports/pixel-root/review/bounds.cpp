#include <cassert>
#include <cstdint>
#include <cstdio>
#include <initializer_list>
int main() {
#include "pack.inc"
  uint32_t root[4]={0,0,0xdeadbeef,0xf};
  uint32_t stride[1024]={},shift[1024]={};
  uint64_t accepted=0,refused=0,skips=0;
  // The host accepts a guarded skip before inspecting the unused address.
  auto probe=[&](uint32_t slot,uint32_t x,uint32_t y,uint32_t width,uint32_t idx) {
    stride[slot]=x;
    shift[slot]=y;
    root[0]=idx;
    root[1]=0xfffffc00u|slot;
    uint32_t out=0x5a5a1234;
    bool ok=pack(root,stride,shift,width,out);
    assert(root[0]==idx&&root[1]==(0xfffffc00u|slot)&&root[2]==0xdeadbeef&&root[3]==15);
    if(x==0||x==0x3fffffff) {
      assert(ok&&out==UINT32_MAX);
      ++skips;
      return;
    }
    // Use division over the remaining byte extent, independent of pack's multiply.
    const bool valid=width>=4&&width<=2048&&width%4==0&&x%4==0&&x<=65536&&y<=12&&y%4==0&&y<width&&idx<=(width-4-y)/x;
    if(valid){
      assert(ok&&out!=UINT32_MAX&&out<width&&out%4==0);
      uint32_t product=x*idx, shifted=product+y;
      uint32_t control=shifted<y?product:shifted;
      control=control>2147483584u?2147483584u:control;
      assert(control==out);++accepted;
    }else{
      assert(!ok&&out==0x5a5a1234);++refused;
    }
  };
  for(uint32_t slot=0;slot<1024;slot++)
    for(uint32_t x:{0u,1u,3u,4u,8u,12u,16u,64u,512u,65536u,65540u,0x3fffffffu,0xfffffffcu})
    for(uint32_t y:{0u,1u,4u,8u,12u,16u,128u,260u,UINT32_MAX})
    for(uint32_t width:{0u,1u,4u,12u,16u,252u,256u,2044u,2048u,2052u})
    for(uint32_t idx:{0u,1u,2u,63u,127u,255u,511u,512u,0x40000000u,UINT32_MAX})
      probe(slot,x,y,width,idx);
  for(uint32_t width=4;width<=2048;width+=4)
    for(uint32_t x=4;x<=65536;x+=4)for(uint32_t y:{0u,4u,8u,12u}){
      uint32_t last=y<width ? (width-4-y)/x : 0;
      probe((x+y)%1024,x,y,width,last);
      probe((x+y)%1024,x,y,width,last+1);
    }
  assert(accepted==33898496 && refused==43347968 && skips==1843200);
  printf("accepted=%llu refused=%llu skip=%llu\n",(unsigned long long)accepted,(unsigned long long)refused,(unsigned long long)skips);
}
