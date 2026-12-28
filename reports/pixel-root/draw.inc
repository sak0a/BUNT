// Inputs belong to this isolated private bank. No access to title data.
    // The host rejects unsupported ranges. This experiment targets exactly
    // the two known b0-indexed PSs, never general RAW-byte indexing.
    auto pack=[](const uint32_t* packet,const uint32_t* xs,const uint32_t* ys,
                 uint32_t width,uint32_t& result) {
        uint32_t slot=packet[1]&1023u;
        uint32_t x=xs[slot], y=ys[slot];
        if(x==0 || x==0x3fffffffu) {
            result=UINT32_MAX;
            return true;
        }
        if(!width || width>2048 || width%4 || x>65536 || x%4 || y>12 || y%4)
            return false;
        uint64_t address=uint64_t(packet[0])*x+y;
        if(address+4>width) return false;
        result=uint32_t(address);
        return true;
    };
    assert(guarded && indexed);
    static Result a,b,bad;
    unsigned errors=0,neg=0,cases=0,rejected=0;
    for(unsigned slot : {0u,1u,2u,5u,7u,1023u}) {
        const bool skip=slot==5 || slot==7;
        unsigned limit=skip ? 3 : (rangeBytes-shift[slot]-4)/stride[slot];
        root[1]=0xfffffc00u|slot;
        root[2]=0x1234;
        if(!skip) {
            for(unsigned idx : {limit+1, 0x40000002u,UINT32_MAX}) {
                uint32_t offset=17;
                root[0]=idx;
                assert(!pack(root,stride,shift,rangeBytes,offset) && offset==17);
                ++rejected;
            }
        }
        for(unsigned idx : {0u,2u,limit}) {
            for(unsigned mask=0;mask<16;mask++) {
                root[0]=idx;
                root[3]=mask;
                render(0,mask,0,a);
                uint32_t encoded=0;
                assert(pack(root,stride,shift,rangeBytes,encoded));
                root[0]=encoded;
                // Poison both old tables and the typed pair for this slot.
                // Coherent memory, every render above has completed.
                std::swap(stride[slot],shift[slot]);
                std::swap(pairs[slot*2],pairs[slot*2+1]);
                render(1,mask,0,b);
                std::swap(stride[slot],shift[slot]);
                std::swap(pairs[slot*2],pairs[slot*2+1]);
                errors+=memcmp(&a,&b,sizeof a)!=0;
                uint32_t offset=skip?0:idx*4*(1+slot%4)+4*((slot+2)%4);
                assert(skip?encoded==UINT32_MAX:encoded==offset);
                uint32_t z=skip?0:0x3f800000u+slot*rangeBytes/4+offset/4;
                for(unsigned i=0;i<A;i++){
                    unsigned bit=((i/N)&1)*2+(i&1);
                    bool live=!masked || (mask&(1u<<bit));
                    errors+=a.pixel[i].b!=(live ? z : 0xdeadbeefu);
                    errors+=a.stencil[i]!=(live?7:0);
                    errors+=a.depth[i]!=(live?0.25f:1.0f);
                }
                if(mask==15) {
                    root[0]=skip ? 0 : (encoded ^ 4u);
                    render(1,mask,0,bad);
                    uint32_t wrong=0x3f800000u+slot*rangeBytes/4+root[0]/4;
                    assert(wrong!=z);
                    for(unsigned i=0;i<A;i++) errors+=bad.pixel[i].b!=wrong;
                    neg+=memcmp(&b,&bad,sizeof b)!=0;
                }
                cases++;
            }
        }
    }
    printf("%u pairs (%u pixels), %u errors, %u changed roots, %u refused indices\n",cases,cases*A,errors,neg,rejected);
