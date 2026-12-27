struct Vertex { float4 position:SV_Position; [[vk::location(1)]] float4 tc:TEXCOORD0; [[vk::location(2)]] float misc:TEXCOORD1; };
[outputtopology("triangle")]
[numthreads(32,1,1)]
void main(uint t : SV_GroupIndex, out vertices Vertex vert[3], out indices uint3 tri[1]) {
  SetMeshOutputCounts(3,1);
  if (t < 3) {
    float2 xy=float2((t << 1) & 2, t & 2);
    vert[t].position = float4(xy*2-1,0,1);
    vert[t].tc = float4(xy,0,1);
    vert[t].misc = xy.x;
  }
  if (t==0) tri[0]=uint3(0,1,2);
}
