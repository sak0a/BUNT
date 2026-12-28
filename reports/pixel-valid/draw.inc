    // #69's pack lambda and a per-variant host_slot flag are supplied above.
    assert(guarded && indexed);
    struct Packet { uint32_t offset, slot; };
    auto prepare=[&](Packet& p) {
        uint32_t offset;
        if(!pack(root,stride,shift,rangeBytes,offset) || offset==UINT32_MAX)
            return false;
        p={offset, host_slot ? root[1]&1023u : root[1]};
        return true;
    };
    static Result a,b,bad;
    unsigned errors=0,neg=0,cases=0,rejected=0;
    for(unsigned slot : {0u,1u,2u,3u,5u,7u,1022u,1023u}) {
        const bool skip=slot==5 || slot==7;
        unsigned limit=skip ? 3 : (rangeBytes-shift[slot]-4)/stride[slot];
        root[1]=0xfffffc00u|slot;
        root[2]=0x1234;
        for(unsigned idx : {limit+1, 0x40000002u}) {
            Packet p{17,18};
            root[0]=idx;
            assert(!prepare(p) && p.offset==17 && p.slot==18);
            if(!skip) ++rejected;
        }
        for(unsigned idx : {0u,2u,limit}) {
            for(unsigned mask=0;mask<16;mask++) {
                root[0]=idx;
                root[1]=0xfffffc00u|slot;
                root[3]=mask;
                Packet p{17,18};
                bool ready=prepare(p);
                assert(ready==!skip);
                render(0,mask,0,a);
                uint32_t offset=skip?0:idx*4*(1+slot%4)+4*((slot+2)%4);
                uint32_t z=skip?0:0x3f800000u+slot*rangeBytes/4+offset/4;
                for(unsigned i=0;i<A;i++){
                    unsigned bit=((i/N)&1)*2+(i&1);
                    bool live=!masked || (mask&(1u<<bit));
                    errors+=a.pixel[i].b!=(live ? z : 0xdeadbeefu);
                    errors+=a.stencil[i]!=(live?7:0);
                    errors+=a.depth[i]!=(live?0.25f:1.0f);
                }
                if(!ready) {
                    assert(p.offset==17 && p.slot==18);
                    continue;  // original draw only for null and CBV
                }
                assert(p.offset==offset && p.slot==(host_slot?slot:root[1]));
                root[0]=p.offset;
                root[1]=p.slot;
                std::swap(stride[slot],shift[slot]);
                std::swap(pairs[slot*2],pairs[slot*2+1]);
                render(1,mask,0,b);
                std::swap(stride[slot],shift[slot]);
                std::swap(pairs[slot*2],pairs[slot*2+1]);
                errors+=memcmp(&a,&b,sizeof a)!=0;
                if(mask==15) {
                    root[0]=p.offset ^ 4u;
                    render(1,mask,0,bad);
                    uint32_t wrong=0x3f800000u+slot*rangeBytes/4+root[0]/4;
                    assert(wrong!=z);
                    for(unsigned i=0;i<A;i++) errors+=bad.pixel[i].b!=wrong;
                    neg+=memcmp(&b,&bad,sizeof b)!=0;
                    root[0]=p.offset;
                    root[1]=p.slot ^ 1u;
                    render(1,mask,0,bad);
                    wrong=0x3f800000u+(slot^1u)*rangeBytes/4+p.offset/4;
                    assert(wrong!=z && memcmp(&b,&bad,sizeof b)!=0);
                    for(unsigned i=0;i<A;i++) errors+=bad.pixel[i].b!=wrong;
                }
                ++cases;
            }
        }
    }
    printf("%u pairs (%u pixels), %u errors, %u changed roots, %u refused indices\n",cases,cases*A,errors,neg,rejected);
