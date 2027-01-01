// What does a card win if a mesh program names the vertices and triangles it has, not the most it could have?
// No game and no file of its. Made-up groups with a part of 128 vertices and 128 triangles, drawn by the four forms of
// mesh.hlsl, by turns. run.ps1 builds and starts it. Any card with mesh shaders; the largest one unless --adapter N.
// Ends with one line that says what to do.
#define NOMINMAX
#include <algorithm>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <d3d12.h>
#include <dxgi1_6.h>
#include <fstream>
#include <string>
#include <vector>
#include <wrl/client.h>
using Microsoft::WRL::ComPtr;
using U = uint32_t;
using Bytes = std::vector<char>;

static void must(HRESULT hr, const char *what) {
    if (SUCCEEDED(hr)) return;
    fprintf(stderr, "%s: 0x%08X\n", what, U(hr));
    exit(2);
}

static Bytes file(const std::string &path) {
    std::ifstream in(path, std::ios::binary);
    Bytes all((std::istreambuf_iterator<char>(in)), {});
    if (all.empty()) { fprintf(stderr, "no %s, start run.ps1\n", path.c_str()); exit(2); }
    return all;
}

template <class T, D3D12_PIPELINE_STATE_SUBOBJECT_TYPE K> struct alignas(void *) Part {
    D3D12_PIPELINE_STATE_SUBOBJECT_TYPE kind = K;
    T value{};
};

static const U WIDE = 2560, HIGH = 1440, RECORDS = 65536, FORMS = 4;
static const char *NAMES[FORMS] = {"today", "once", "counts", "counts-first"};

static ComPtr<ID3D12Device2> device;
static ComPtr<ID3D12CommandQueue> queue;
static ComPtr<ID3D12RootSignature> root;
static ComPtr<ID3D12Resource> target, picture, records, numbers, times;
static ComPtr<ID3D12QueryHeap> marks;
static D3D12_CPU_DESCRIPTOR_HANDLE view;
static ComPtr<ID3D12Fence> fence;
static UINT64 turn = 0;

static ComPtr<ID3D12Resource> buffer(UINT64 size, D3D12_HEAP_TYPE heap, D3D12_RESOURCE_STATES state) {
    D3D12_HEAP_PROPERTIES p{heap};
    D3D12_RESOURCE_DESC d{};
    d.Dimension = D3D12_RESOURCE_DIMENSION_BUFFER;
    d.Width = size;
    d.Height = d.DepthOrArraySize = d.MipLevels = 1;
    d.SampleDesc.Count = 1;
    d.Layout = D3D12_TEXTURE_LAYOUT_ROW_MAJOR;
    ComPtr<ID3D12Resource> made;
    must(device->CreateCommittedResource(&p, D3D12_HEAP_FLAG_NONE, &d, state, nullptr, IID_PPV_ARGS(&made)), "a buffer");
    return made;
}

struct Recorder {
    ComPtr<ID3D12CommandAllocator> memory;
    ComPtr<ID3D12GraphicsCommandList6> list;
    Recorder() {
        must(device->CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT, IID_PPV_ARGS(&memory)), "a list's memory");
        must(device->CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, memory.Get(), nullptr, IID_PPV_ARGS(&list)), "a list");
    }
    void run() {
        must(list->Close(), "the list");
        ID3D12CommandList *all[] = {list.Get()};
        queue->ExecuteCommandLists(1, all);
        must(queue->Signal(fence.Get(), ++turn), "a signal");
        HANDLE done = CreateEventA(nullptr, FALSE, FALSE, nullptr);
        must(fence->SetEventOnCompletion(turn, done), "a wait");
        if (WaitForSingleObject(done, 30000)) { fprintf(stderr, "the card does not come back: 0x%08X\n", U(device->GetDeviceRemovedReason())); exit(2); }
        CloseHandle(done);
        must(memory->Reset(), "a list's memory");
        must(list->Reset(memory.Get(), nullptr), "the list");
    }
};

static void change(ID3D12GraphicsCommandList6 *list, ID3D12Resource *what, D3D12_RESOURCE_STATES from, D3D12_RESOURCE_STATES to) {
    D3D12_RESOURCE_BARRIER b{};
    b.Transition = {what, D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES, from, to};
    list->ResourceBarrier(1, &b);
}

static void open(U adapter) {
    ComPtr<IDXGIFactory6> factory;
    must(CreateDXGIFactory2(0, IID_PPV_ARGS(&factory)), "DXGI");
    ComPtr<IDXGIAdapter1> card;
    must(factory->EnumAdapterByGpuPreference(adapter, DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE, IID_PPV_ARGS(&card)), "no such adapter");
    DXGI_ADAPTER_DESC1 desc;
    card->GetDesc1(&desc);
    must(D3D12CreateDevice(card.Get(), D3D_FEATURE_LEVEL_12_0, IID_PPV_ARGS(&device)), "the device");
    LARGE_INTEGER driver{};
    card->CheckInterfaceSupport(__uuidof(IDXGIDevice), &driver);
    printf("%ls (%04X:%04X), driver %u.%u.%u.%u\n", desc.Description, desc.VendorId, desc.DeviceId, HIWORD(driver.HighPart),
           LOWORD(driver.HighPart), HIWORD(driver.LowPart), LOWORD(driver.LowPart));
    D3D12_FEATURE_DATA_D3D12_OPTIONS7 can{};
    device->CheckFeatureSupport(D3D12_FEATURE_D3D12_OPTIONS7, &can, sizeof can);
    if (can.MeshShaderTier == D3D12_MESH_SHADER_TIER_NOT_SUPPORTED) { fprintf(stderr, "no mesh shaders\n"); exit(2); }
    D3D12_COMMAND_QUEUE_DESC q{};
    must(device->CreateCommandQueue(&q, IID_PPV_ARGS(&queue)), "the queue");
    must(device->CreateFence(0, D3D12_FENCE_FLAG_NONE, IID_PPV_ARGS(&fence)), "a fence");

    D3D12_ROOT_PARAMETER1 params[3]{};
    params[0].ParameterType = D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS;
    params[0].Constants = {0, 0, 4};
    for (U k : {1, 2}) {
        params[k].ParameterType = D3D12_ROOT_PARAMETER_TYPE_SRV;
        params[k].Descriptor.ShaderRegister = k - 1;
    }
    D3D12_VERSIONED_ROOT_SIGNATURE_DESC r{};
    r.Version = D3D_ROOT_SIGNATURE_VERSION_1_1;
    r.Desc_1_1.NumParameters = 3;
    r.Desc_1_1.pParameters = params;
    ComPtr<ID3DBlob> blob, error;
    must(D3D12SerializeVersionedRootSignature(&r, &blob, &error), "the root signature");
    must(device->CreateRootSignature(0, blob->GetBufferPointer(), blob->GetBufferSize(), IID_PPV_ARGS(&root)), "the root signature");

    D3D12_HEAP_PROPERTIES p{D3D12_HEAP_TYPE_DEFAULT};
    D3D12_RESOURCE_DESC t{};
    t.Dimension = D3D12_RESOURCE_DIMENSION_TEXTURE2D;
    t.Width = WIDE;
    t.Height = HIGH;
    t.DepthOrArraySize = t.MipLevels = 1;
    t.Format = DXGI_FORMAT_R8G8B8A8_UNORM;
    t.SampleDesc.Count = 1;
    t.Flags = D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET;
    must(device->CreateCommittedResource(&p, D3D12_HEAP_FLAG_NONE, &t, D3D12_RESOURCE_STATE_RENDER_TARGET, nullptr, IID_PPV_ARGS(&target)), "the picture");
    D3D12_DESCRIPTOR_HEAP_DESC h{D3D12_DESCRIPTOR_HEAP_TYPE_RTV, 1};
    static ComPtr<ID3D12DescriptorHeap> views;
    must(device->CreateDescriptorHeap(&h, IID_PPV_ARGS(&views)), "the view");
    view = views->GetCPUDescriptorHandleForHeapStart();
    device->CreateRenderTargetView(target.Get(), nullptr, view);
    records = buffer(RECORDS * 16, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_COMMON);
    numbers = buffer(RECORDS * 16, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_COMMON);
    times = buffer(64, D3D12_HEAP_TYPE_READBACK, D3D12_RESOURCE_STATE_COPY_DEST);
    picture = buffer(WIDE * 4 * HIGH, D3D12_HEAP_TYPE_READBACK, D3D12_RESOURCE_STATE_COPY_DEST);
    D3D12_QUERY_HEAP_DESC m{D3D12_QUERY_HEAP_TYPE_TIMESTAMP, 2};
    must(device->CreateQueryHeap(&m, IID_PPV_ARGS(&marks)), "the marks");
}

static U random_(U &x) { x ^= x << 13; x ^= x >> 17; x ^= x << 5; return x; }

/// Groups of `part` of 128 vertices on average, each between half as many and half as many more, as meshes come in pieces.
static void fill(Recorder &rec, ID3D12Resource *to, double part) {
    auto from = buffer(RECORDS * 16, D3D12_HEAP_TYPE_UPLOAD, D3D12_RESOURCE_STATE_GENERIC_READ);
    U *at, seed = 0x2545F491;
    must(from->Map(0, nullptr, reinterpret_cast<void **>(&at)), "the records");
    for (U k = 0; k < RECORDS; k++, at += 4) {
        const double own = part <= 0 || part >= 1 ? part : part * (0.5 + random_(seed) % 1001 / 1000.0);
        const U count = U(std::min(1.0, own) * 128 + 0.5);
        const U word[4] = {(random_(seed) % RECORDS) * 16, to == numbers.Get() ? random_(seed) : count, to == numbers.Get() ? random_(seed) : count, random_(seed)};
        memcpy(at, word, 16);
    }
    from->Unmap(0, nullptr);
    change(rec.list.Get(), to, D3D12_RESOURCE_STATE_COMMON, D3D12_RESOURCE_STATE_COPY_DEST);
    rec.list->CopyResource(to, from.Get());
    change(rec.list.Get(), to, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_COMMON);
    rec.run();
}

static ComPtr<ID3D12PipelineState> pipeline(const std::string &dir, U form, const std::string &shape) {
    const Bytes ms = file(dir + "/mesh" + std::to_string(form) + "-" + shape + ".dxil"), ps = file(dir + "/pixel-" + shape.substr(0, shape.find('-')) + ".dxil");
    struct {
        Part<ID3D12RootSignature *, D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_ROOT_SIGNATURE> root;
        Part<D3D12_SHADER_BYTECODE, D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_MS> ms;
        Part<D3D12_SHADER_BYTECODE, D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_PS> ps;
        Part<D3D12_RASTERIZER_DESC, D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_RASTERIZER> raster;
        Part<D3D12_DEPTH_STENCIL_DESC, D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_DEPTH_STENCIL> depth;
        Part<D3D12_RT_FORMAT_ARRAY, D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_RENDER_TARGET_FORMATS> targets;
    } s;
    s.root.value = root.Get();
    s.ms.value = {ms.data(), ms.size()};
    s.ps.value = {ps.data(), ps.size()};
    s.raster.value.FillMode = D3D12_FILL_MODE_SOLID;
    s.raster.value.CullMode = D3D12_CULL_MODE_NONE;
    s.raster.value.DepthClipEnable = TRUE;
    s.targets.value.NumRenderTargets = 1;
    s.targets.value.RTFormats[0] = DXGI_FORMAT_R8G8B8A8_UNORM;
    const D3D12_PIPELINE_STATE_STREAM_DESC d{sizeof s, &s};
    ComPtr<ID3D12PipelineState> made;
    must(device->CreatePipelineState(&d, IID_PPV_ARGS(&made)), "the pipeline");
    return made;
}

/// `draws` draws of `groups` groups each, in microseconds.
static double draw(Recorder &rec, ID3D12PipelineState *with, U draws, U groups, U size, double tick) {
    auto *list = rec.list.Get();
    change(list, target.Get(), D3D12_RESOURCE_STATE_RENDER_TARGET, D3D12_RESOURCE_STATE_COPY_SOURCE);
    change(list, target.Get(), D3D12_RESOURCE_STATE_COPY_SOURCE, D3D12_RESOURCE_STATE_RENDER_TARGET);
    list->SetGraphicsRootSignature(root.Get());
    list->SetPipelineState(with);
    const D3D12_VIEWPORT port{0, 0, float(WIDE), float(HIGH), 0, 1};
    const D3D12_RECT all{0, 0, LONG(WIDE), LONG(HIGH)};
    list->RSSetViewports(1, &port);
    list->RSSetScissorRects(1, &all);
    list->OMSetRenderTargets(1, &view, FALSE, nullptr);
    list->SetGraphicsRootShaderResourceView(1, records->GetGPUVirtualAddress());
    list->SetGraphicsRootShaderResourceView(2, numbers->GetGPUVirtualAddress());
    list->EndQuery(marks.Get(), D3D12_QUERY_TYPE_TIMESTAMP, 0);
    for (U k = 0; k < draws; k++) {
        const U of[4] = {k * groups, size, WIDE, HIGH};
        list->SetGraphicsRoot32BitConstants(0, 4, of, 0);
        list->DispatchMesh(groups, 1, 1);
    }
    change(list, target.Get(), D3D12_RESOURCE_STATE_RENDER_TARGET, D3D12_RESOURCE_STATE_COPY_SOURCE);
    list->EndQuery(marks.Get(), D3D12_QUERY_TYPE_TIMESTAMP, 1);
    change(list, target.Get(), D3D12_RESOURCE_STATE_COPY_SOURCE, D3D12_RESOURCE_STATE_RENDER_TARGET);
    list->ResolveQueryData(marks.Get(), D3D12_QUERY_TYPE_TIMESTAMP, 0, 2, times.Get(), 0);
    rec.run();
    UINT64 *at;
    const D3D12_RANGE read{0, 16}, none{0, 0};
    must(times->Map(0, &read, reinterpret_cast<void **>(&at)), "the times");
    const double us = double(at[1] - at[0]) * tick;
    times->Unmap(0, &none);
    return us;
}

/// The picture of one draw of 2,000 groups.
static std::vector<U> look(Recorder &rec, ID3D12PipelineState *with, double tick) {
    const float clear[4] = {0, 0, 0, 0};
    rec.list->ClearRenderTargetView(view, clear, 0, nullptr);
    draw(rec, with, 1, 2000, 4, tick);
    change(rec.list.Get(), target.Get(), D3D12_RESOURCE_STATE_RENDER_TARGET, D3D12_RESOURCE_STATE_COPY_SOURCE);
    D3D12_TEXTURE_COPY_LOCATION to{picture.Get(), D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT}, from{target.Get(), D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX};
    to.PlacedFootprint.Footprint = {DXGI_FORMAT_R8G8B8A8_UNORM, WIDE, HIGH, 1, WIDE * 4};
    rec.list->CopyTextureRegion(&to, 0, 0, 0, &from, nullptr);
    change(rec.list.Get(), target.Get(), D3D12_RESOURCE_STATE_COPY_SOURCE, D3D12_RESOURCE_STATE_RENDER_TARGET);
    rec.run();
    U *at;
    const D3D12_RANGE none{0, 0};
    must(picture->Map(0, nullptr, reinterpret_cast<void **>(&at)), "the picture");
    std::vector<U> points(at, at + WIDE * HIGH);
    picture->Unmap(0, &none);
    return points;
}

static double middle(std::vector<double> v) { std::sort(v.begin(), v.end()); return v[v.size() / 2]; }

int main(int argc, char **argv) {
    U adapter = 0, rounds = 60;
    std::string dir = ".";
    for (int k = 1; k < argc; k++) {
        if (!strcmp(argv[k], "--adapter") && k + 1 < argc) adapter = atoi(argv[++k]);
        else if (!strcmp(argv[k], "--rounds") && k + 1 < argc) rounds = atoi(argv[++k]);
        else dir = argv[k];
    }
    open(adapter);
    UINT64 rate;
    must(queue->GetTimestampFrequency(&rate), "the clock");
    const double tick = 1e6 / double(rate);
    Recorder rec;
    fill(rec, numbers.Get(), 1);
    struct Shape { const char *name; U draws, groups; } shapes[] = {{"1,000 draws of 10 groups", 1000, 10}, {"10 draws of 1,000 groups", 10, 1000}};
    std::vector<double> won[FORMS]; // Against `once`, at half of the most, in percent of its time.
    printf("10,000 groups, us for all. +- : half of the turns lie within. Once is how JAXE_MESH_ONCE=1 writes, which won nothing in a lap.\n");
    for (const char *kind : {"6-2", "6-4", "14-2", "14-4"}) {
        ComPtr<ID3D12PipelineState> made[FORMS];
        for (U f = 0; f < FORMS; f++) made[f] = pipeline(dir, f, kind);
        const std::string k = kind;
        printf("\n%s rows of four numbers a vertex, counts behind %s reads\n  %-26s %5s", k.substr(0, k.find('-')).c_str(), k.substr(k.find('-') + 1).c_str(), "", "full");
        for (auto *n : NAMES) printf(" %18s", n);
        printf("\n");
        fill(rec, records.Get(), 0.5);
        const auto first = look(rec, made[0].Get(), tick);
        const size_t lit = std::count_if(first.begin(), first.end(), [](U p) { return p != 0; });
        for (U f = 1; f < FORMS; f++) {
            const auto now = look(rec, made[f].Get(), tick);
            size_t other = 0;
            for (size_t n = 0; n < now.size(); n++) other += now[n] != first[n];
            if (other || !lit) {
                printf("ANOTHER PICTURE: %s, %zu of %zu points. The times below say nothing.\n", NAMES[f], other, lit);
                return 1;
            }
        }
        for (const Shape &s : shapes)
            for (double part : {1.0, 0.75, 0.5, 0.25, 0.0}) {
                fill(rec, records.Get(), part);
                std::vector<double> us[FORMS];
                for (U r = 0; r < rounds + 5; r++)
                    for (U f = 0; f < FORMS; f++) {
                        const U which = r & 1 ? FORMS - 1 - f : f; // There and back, so that no form has the better place.
                        const double t = draw(rec, made[which].Get(), s.draws, s.groups, 4, tick);
                        if (r >= 5) us[which].push_back(t);
                    }
                printf("  %-26s %4.0f%%", s.name, part * 100);
                for (U f = 0; f < FORMS; f++) {
                    const double m = middle(us[f]);
                    std::vector<double> off;
                    for (double t : us[f]) off.push_back(std::abs(t - m));
                    printf(" %9.1f +- %5.1f", m, middle(off));
                    if (part == 0.5) won[f].push_back(100 * (1 - m / middle(us[1])));
                }
                printf("\n");
                fflush(stdout);
            }
    }
    printf("\nAt half of the most, against once, least and most of %zu kinds of draws:\n", won[0].size());
    double best = -100;
    const char *which = "";
    for (U f = 0; f < FORMS; f++) {
        const auto [least, most] = std::minmax_element(won[f].begin(), won[f].end());
        printf("  %-13s %+.1f to %+.1f %% less time\n", NAMES[f], *least, *most);
        if (f > 1 && *least > best) best = *least, which = NAMES[f];
    }
    if (best >= 5) printf("A LAP IS WORTH IT with JAXE_MESH_ONCE=%s: 5 %% or more in every kind.\n", which);
    else printf("NO LAP: neither form of own counts wins 5 %% in every kind of draw.\n");
    return 0;
}
