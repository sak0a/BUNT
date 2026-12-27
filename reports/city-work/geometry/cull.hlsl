struct Vertex { float4 position:SV_Position; };
struct Prim { bool cull:SV_CullPrimitive; };
[outputtopology("triangle")]
[numthreads(128,1,1)]
void main(uint t : SV_GroupIndex, out vertices Vertex vert[128], out indices uint3 tri[128], out primitives Prim p[128]) {
  SetMeshOutputCounts(128,128);
  vert[t].position = float4(t&1,(t>>1)&1,0,1);
  tri[t] = uint3(0,0,0);
  p[t].cull=true;
  if (t&1) {
     tri[t]=uint3(0,1,2);
     p[t].cull=(t&2)!=0;
  }
}
