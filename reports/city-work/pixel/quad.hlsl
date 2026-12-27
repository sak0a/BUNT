#ifdef __spirv__
[[vk::push_constant]] struct Push { uint mask; uint shape; } pc;
#else
struct Push { uint mask; uint shape; };
ConstantBuffer<Push> pc : register(b0);
#endif
float4 vert(uint id : SV_VertexID, uint inst : SV_InstanceID) : SV_Position {
    float2 xy=float2(inst&15,inst>>4)*8;
    uint variant=pc.shape;
    float2 edge = id==0?float2(0,0):id==1?float2(1,0):float2(0,1);
    if(variant==0) xy=edge*256;
    else if(variant==1) xy+=float2(inst&1,(inst>>1)&1)+edge*1.25;
    else if(variant==2) xy+=float2((inst*13)%3,(inst*11)%4)+edge*float2(4.5,2.25);
    else if(variant==3) xy+=float2((inst%3)*0.25,1.25)+edge*float2(7.5,6.75);
    else xy+=float2(1,0)+edge*float2(1.25,7.5);
    return float4(xy/64-1,0.25,1);
}
uint4 ps(float4 p : SV_Position) : SV_Target {
    const uint bit=((uint)p.x&1) | (((uint)p.y&1)<<1);
    const bool kill=((pc.mask >> bit)&1)==0;
#if TRIAL
    uint dead=uint(IsHelperLane() || kill);
    dead = dead & QuadReadAcrossX(dead);
#if TRIAL == 2
    dead = QuadReadLaneAt(dead,0); // Wrong. Drops a live bottom row when the top row dies.
#else
    dead = dead & QuadReadAcrossY(dead);
#endif
#endif
    if(kill) discard;
#if TRIAL
    [branch] if(dead!=0) return 0;
#endif
    float2 uv=p.xy;
    [unroll] for(int i=0;i<32;++i) uv=frac(uv*float2(0.875,0.75)+uv.yx*0.25);
    float2 v=uv + ddx_fine(uv) - ddy_fine(uv);
    return asuint(float4(v,uv));
}
