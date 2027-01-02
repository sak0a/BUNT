// A tight replacement shader (shaders/replace/tight) against today's, on a real card: the results bit for bit, then
// the time of each. Input: the made-up scenes of tools/tight, no game files.
//
// From the repository root. First the shaders and the scenes (python and numpy), in PowerShell:
//   cargo build --locked --release -p bunt-engine
//   $hash = "a25ed0e3d4d521ba"
//   python tools\tight\compare.py $hash --save target\tight\scenes
// Then this program, in an x64 Visual Studio developer shell, or with mingw-w64:
//   cl /nologo /std:c++17 /EHsc /O2 /Fotarget\tight.obj /Fetarget\tight.exe tools\compare_tight_shaders.cpp d3d12.lib dxgi.lib
//   x86_64-w64-mingw32-g++ -std=c++17 -O2 -static -o target/tight.exe tools/compare_tight_shaders.cpp -ld3d12 -ldxgi -ldxguid
// Then compare. Two times the same file instead of two shows how far equal programs lie apart in time:
//   $today = "target\shader-replace\fast-cs\$hash.compute.dxil"     (without fast-cs\ where there is none)
//   .\target\tight.exe target\tight\scenes\$hash $today (Get-Item target\shader-replace\tight\*\$hash.compute.dxil).FullName
// The first argument is a scene (a folder with scene.job) or a folder of scenes. Options:
//   --rounds N (200)  --warmup N (20)  --repeat N (chosen: blocks of about 1 ms)  --no-time
//   --steps N --share X   an output may differ by N steps of its format in a share X of its values (default: none)
//   --compute   on a compute queue   --adapter N   --any-adapter   also WARP and the like   --debug   the D3D12 debug layer
//   --out DIR   keep the results, <scene>.<name>.today and .tight, laid out as the .in files
// Ends with 0 if all scenes are the same, 1 if one differs, 2 if the comparison could not be made or a scene shows nothing:
// it runs no thread, compares no output, or today's program changed none of them (but for a scene marked `quiet`).
//
// What the times cannot tell: the card's clocks are not fixed, its caches are warm from the repeats, nothing else runs
// beside the program, and the scenes are not the game's mix. They compare two programs here, not frames.
//
// Root signature as the engine's (crates/bunt-gpu/src/pipeline/host.rs): user data b0 space0 as root constants, root
// views b/t/u<n> space1, static samplers s<n> space0, both heaps indexed directly. In the scenes slots 4,094 and 4,095
// stand for the heap view 606,783 and the null view 999,999. Here both numbers show the same view.
// Programs that trace rays need structures, which the scenes do not have: they are refused, not covered.
#define NOMINMAX
#include <algorithm>
#include <array>
#include <cmath>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <d3d12.h>
#include <d3d12sdklayers.h>
#include <dxgi1_6.h>
#include <filesystem>
#include <fstream>
#include <map>
#include <memory>
#include <sstream>
#include <string>
#include <vector>
#include <wrl/client.h>
using Microsoft::WRL::ComPtr;
namespace fs = std::filesystem;
using U = uint32_t;
using U64 = uint64_t;
using Bytes = std::vector<unsigned char>;
using List = ID3D12GraphicsCommandList;

static constexpr U HEAP_SLOTS = 1000000, NULL_SLOT = 999999, HEAP_VIEW = 606783, JOB_NULL = 4095, JOB_HEAP_VIEW = 4094, SAMPLERS = 2048;
static constexpr auto COMMON = D3D12_RESOURCE_STATE_COMMON, WRITE = D3D12_RESOURCE_STATE_UNORDERED_ACCESS;
static ComPtr<ID3D12Device> device;

static void messages() {
    ComPtr<ID3D12InfoQueue> log;
    if (!device || FAILED(device.As(&log)))
        return;
    for (U64 i = 0; i < log->GetNumStoredMessages(); i++) {
        SIZE_T size = 0;
        log->GetMessage(i, nullptr, &size);
        Bytes text(size);
        auto *m = reinterpret_cast<D3D12_MESSAGE *>(text.data());
        if (SUCCEEDED(log->GetMessage(i, m, &size)))
            fprintf(stderr, "%s\n", m->pDescription);
    }
    log->ClearStoredMessages();
}
[[noreturn]] static void stop(const std::string &why) {
    fflush(stdout);
    fprintf(stderr, "cannot compare: %s\n", why.c_str());
    if (device && FAILED(device->GetDeviceRemovedReason()))
        fprintf(stderr, "the device is gone: 0x%08X\n", U(device->GetDeviceRemovedReason()));
    messages();
    fflush(stderr);
    std::_Exit(2);
}
static void check_(HRESULT hr, const char *what, int line) {
    if (SUCCEEDED(hr))
        return;
    char text[64];
    snprintf(text, sizeof text, " = 0x%08X, line %d", U(hr), line);
    stop(what + std::string(text));
}
#define check(x) check_((x), #x, __LINE__)
static Bytes slurp(const fs::path &p) {
    std::ifstream f(p, std::ios::binary);
    if (!f)
        stop("no file " + p.string());
    return Bytes(std::istreambuf_iterator<char>(f), {});
}

// The scenes name formats by their VkFormat number. Channels from the lowest bit: f float, u unsigned, n normalized, s signed.
struct Format {
    U vk, texel;
    DXGI_FORMAT view, family;
    const char *channels;
};
#define F(vk, texel, name, family, channels) {vk, texel, DXGI_FORMAT_##name, DXGI_FORMAT_##family, channels}
static const Format FORMATS[] = {
    F(9, 1, R8_UNORM, R8_TYPELESS, "n8"),
    F(13, 1, R8_UINT, R8_TYPELESS, "u8"),
    F(16, 2, R8G8_UNORM, R8G8_TYPELESS, "n8n8"),
    F(20, 2, R8G8_UINT, R8G8_TYPELESS, "u8u8"),
    F(37, 4, R8G8B8A8_UNORM, R8G8B8A8_TYPELESS, "n8n8n8n8"),
    F(38, 4, R8G8B8A8_SNORM, R8G8B8A8_TYPELESS, "s8s8s8s8"),
    F(41, 4, R8G8B8A8_UINT, R8G8B8A8_TYPELESS, "u8u8u8u8"),
    F(43, 4, R8G8B8A8_UNORM_SRGB, R8G8B8A8_TYPELESS, "n8n8n8n8"),
    F(64, 4, R10G10B10A2_UNORM, R10G10B10A2_TYPELESS, "n10n10n10n2"),
    F(68, 4, R10G10B10A2_UINT, R10G10B10A2_TYPELESS, "u10u10u10u2"),
    F(70, 2, R16_UNORM, R16_TYPELESS, "n16"),
    F(74, 2, R16_UINT, R16_TYPELESS, "u16"),
    F(76, 2, R16_FLOAT, R16_TYPELESS, "f16"),
    F(77, 4, R16G16_UNORM, R16G16_TYPELESS, "n16n16"),
    F(78, 4, R16G16_SNORM, R16G16_TYPELESS, "s16s16"),
    F(81, 4, R16G16_UINT, R16G16_TYPELESS, "u16u16"),
    F(83, 4, R16G16_FLOAT, R16G16_TYPELESS, "f16f16"),
    F(91, 8, R16G16B16A16_UNORM, R16G16B16A16_TYPELESS, "n16n16n16n16"),
    F(92, 8, R16G16B16A16_SNORM, R16G16B16A16_TYPELESS, "s16s16s16s16"),
    F(95, 8, R16G16B16A16_UINT, R16G16B16A16_TYPELESS, "u16u16u16u16"),
    F(97, 8, R16G16B16A16_FLOAT, R16G16B16A16_TYPELESS, "f16f16f16f16"),
    F(98, 4, R32_UINT, R32_TYPELESS, "u32"),
    F(99, 4, R32_SINT, R32_TYPELESS, "s32"),
    F(100, 4, R32_FLOAT, R32_TYPELESS, "f32"),
    F(101, 8, R32G32_UINT, R32G32_TYPELESS, "u32u32"),
    F(103, 8, R32G32_FLOAT, R32G32_TYPELESS, "f32f32"),
    F(106, 12, R32G32B32_FLOAT, R32G32B32_TYPELESS, "f32f32f32"),
    F(107, 16, R32G32B32A32_UINT, R32G32B32A32_TYPELESS, "u32u32u32u32"),
    F(109, 16, R32G32B32A32_FLOAT, R32G32B32A32_TYPELESS, "f32f32f32f32"),
    F(122, 4, R11G11B10_FLOAT, R11G11B10_FLOAT, "f11f11f10"),
    F(123, 4, R9G9B9E5_SHAREDEXP, R9G9B9E5_SHAREDEXP, "u9u9u9u5"),
};
#undef F
static const Format &format(U vk) {
    for (auto &f : FORMATS)
        if (f.vk == vk)
            return f;
    stop("VkFormat " + std::to_string(vk) + " is not in the list of this program");
}

struct Resource {
    std::string name;
    bool image = false, volume = false, written = false;
    const Format *fmt = nullptr;
    U w = 1, h = 1, depth = 1, layers = 1, mips = 1;
    U64 size = 0;
    Bytes data;
    DXGI_FORMAT made = DXGI_FORMAT_UNKNOWN;
    ComPtr<ID3D12Resource> gpu, upload;
    std::vector<D3D12_PLACED_SUBRESOURCE_FOOTPRINT> at;
    std::vector<D3D12_RESOURCE_STATES> use; // each part as the program needs it
    bool root = false;                      // read by its address alone: the card knows no end of it
    ComPtr<ID3D12Heap> pages;
    U parts() const { return image ? mips * layers : 1; }
};
struct View {
    U slot;
    std::string res, kind, a, b, c;
};
struct Sampler {
    U space, at;
    int linear, address, compare;
};
struct Scene {
    std::string name;
    std::vector<Resource> res;
    std::vector<View> views;
    std::vector<std::array<U, 3>> dispatches;
    std::vector<std::string> dumps;
    std::map<std::pair<U, U>, std::string> roots;
    std::vector<Sampler> heapSamplers, rootSamplers;
    bool quiet = false; // nothing may be written
    Resource &find(const std::string &n) {
        for (auto &r : res)
            if (r.name == n)
                return r;
        stop("scene " + name + " has no resource " + n);
    }
};
static U level(U size, U mip) { return std::max(1u, size >> mip); }

static Scene read(const fs::path &dir) {
    Scene s;
    s.name = dir.filename().string();
    std::ifstream job(dir / "scene.job");
    auto load = [&](const std::string &file) { return slurp(fs::exists(file) ? fs::path(file) : dir / fs::path(file).filename()); };
    for (std::string line, k, file; std::getline(job, line);) {
        std::istringstream in(line);
        if (!(in >> k) || k[0] == '#' || k == "spv" || k == "layout" || k == "wave")
            continue;
        if (k == "buf") {
            Resource r;
            in >> r.name >> r.size >> file;
            if (file != "-")
                r.data = load(file);
            r.data.resize(r.size);
            s.res.push_back(r);
        } else if (k == "img") {
            Resource r;
            U type, vk, texel;
            r.image = true;
            in >> r.name >> type >> vk >> r.w >> r.h >> r.depth >> r.layers >> r.mips >> texel >> file;
            r.volume = type == 2;
            r.fmt = &format(vk);
            for (U m = 0; m < r.mips; m++)
                r.size += U64(level(r.w, m)) * level(r.h, m) * level(r.depth, m) * r.layers * r.fmt->texel;
            r.data = file == "-" ? Bytes(r.size) : load(file);
            if (texel != r.fmt->texel || r.data.size() != r.size)
                stop(r.name + ": " + std::to_string(r.data.size()) + " bytes, wants " + std::to_string(r.size));
            s.res.push_back(r);
        } else if (k == "view") {
            View v;
            in >> v.slot >> v.res >> v.kind >> v.a >> v.b >> v.c;
            s.views.push_back(v);
        } else if (k == "root") {
            U set, binding;
            in >> set >> binding >> file;
            s.roots[{set, binding}] = file;
        } else if (k == "heapsampler" || k == "rootsampler") {
            Sampler p{};
            if (k == "rootsampler")
                in >> p.space;
            in >> p.at >> p.linear >> p.address >> p.compare;
            if (k == "rootsampler")
                p.at -= 1000;
            (k == "rootsampler" ? s.rootSamplers : s.heapSamplers).push_back(p);
        } else if (k == "dispatch") {
            std::array<U, 3> d;
            in >> d[0] >> d[1] >> d[2];
            s.dispatches.push_back(d);
        } else if (k == "dump") {
            in >> file;
            s.dumps.push_back(file);
        } else if (k == "quiet")
            s.quiet = true;
        else
            stop("unknown line: " + line);
    }
    return s;
}

// What a container binds (PSV0, as crates/bunt-gpu/src/shader_replace.rs reads it).
struct Binding {
    U kind, space, lower, upper, resource;
    bool operator==(const Binding &o) const {
        return kind == o.kind && space == o.space && lower == o.lower && upper == o.upper && resource == o.resource;
    }
};
enum Kind : U { SAMPLER = 1, CONSTANTS = 2, RAW_READ = 4, RAW_WRITE = 7 };
struct Program {
    fs::path path;
    Bytes code;
    std::vector<Binding> binds;
    U lanes[2]{}, threads[3]{};
};
static Program program(const fs::path &path) {
    Program p;
    p.path = path;
    p.code = slurp(path);
    auto at = [&](size_t i) {
        U v = 0;
        if (i + 4 > p.code.size())
            stop(path.string() + " is cut short");
        memcpy(&v, &p.code[i], 4);
        return v;
    };
    if (p.code.size() < 32 || memcmp(p.code.data(), "DXBC", 4))
        stop(path.string() + " is no DXIL container");
    bool found = false;
    for (U i = 0; i < at(28); i++) {
        size_t part = at(32 + 4 * i), psv = part + 8;
        at(part);
        if (memcmp(&p.code[part], "PSV0", 4))
            continue;
        found = true;
        U info = at(psv), count = at(psv + 4 + info), stride = count ? at(psv + 8 + info) : 0;
        p.lanes[0] = at(psv + 20);
        p.lanes[1] = at(psv + 24);
        for (U j = 0; j < 3 && info >= 48; j++)
            p.threads[j] = at(psv + 4 + 36 + 4 * j);
        for (U j = 0; j < count; j++) {
            size_t r = psv + 12 + info + j * stride;
            p.binds.push_back({at(r), at(r + 4), at(r + 8), at(r + 12), stride >= 24 ? at(r + 16) : 0});
        }
    }
    if (!found)
        stop(path.string() + " has no PSV0 part");
    for (auto &b : p.binds)
        if (b.resource == 16)
            stop(path.filename().string() + " traces rays (t" + std::to_string(b.lower) + "): not covered by this program");
    return p;
}

static ComPtr<ID3D12Resource> buffer(D3D12_HEAP_TYPE type, U64 size) {
    D3D12_HEAP_PROPERTIES heap{};
    heap.Type = type;
    D3D12_RESOURCE_DESC d{};
    d.Dimension = D3D12_RESOURCE_DIMENSION_BUFFER;
    d.Width = size;
    d.Height = d.DepthOrArraySize = d.MipLevels = 1;
    d.SampleDesc.Count = 1;
    d.Layout = D3D12_TEXTURE_LAYOUT_ROW_MAJOR;
    if (type == D3D12_HEAP_TYPE_DEFAULT)
        d.Flags = D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS;
    auto state = type == D3D12_HEAP_TYPE_UPLOAD     ? D3D12_RESOURCE_STATE_GENERIC_READ
                 : type == D3D12_HEAP_TYPE_READBACK ? D3D12_RESOURCE_STATE_COPY_DEST
                                                    : COMMON;
    ComPtr<ID3D12Resource> r;
    check(device->CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &d, state, nullptr, IID_PPV_ARGS(&r)));
    return r;
}

static D3D12_FILTER filter(const Sampler &s) {
    U f = s.linear ? D3D12_FILTER_MIN_MAG_MIP_LINEAR : D3D12_FILTER_MIN_MAG_MIP_POINT;
    return D3D12_FILTER(f | (s.compare >= 0 ? 0x80 : 0));
}
// Vulkan counts both from 0, D3D12 from 1.
static D3D12_COMPARISON_FUNC compare(const Sampler &s) { return s.compare >= 0 ? D3D12_COMPARISON_FUNC(s.compare + 1) : D3D12_COMPARISON_FUNC_ALWAYS; }
static D3D12_TEXTURE_ADDRESS_MODE address(const Sampler &s) { return D3D12_TEXTURE_ADDRESS_MODE(s.address + 1); }

struct Bench {
    Scene s;
    ComPtr<ID3D12CommandQueue> queue;
    ComPtr<ID3D12CommandAllocator> memory;
    ComPtr<List> list;
    ComPtr<ID3D12Fence> fence;
    U64 serial = 0;
    ComPtr<ID3D12DescriptorHeap> views, samplers;
    ComPtr<ID3D12RootSignature> root;
    struct Argument {
        Binding b;
        Resource *r;
        bool constants() const { return b.kind == CONSTANTS && !b.space; }
    };
    std::vector<Argument> args;

    Bench(const fs::path &dir, D3D12_COMMAND_LIST_TYPE type, const Program &p) : s(read(dir)) {
        D3D12_COMMAND_QUEUE_DESC q{};
        q.Type = type;
        check(device->CreateCommandQueue(&q, IID_PPV_ARGS(&queue)));
        check(device->CreateCommandAllocator(type, IID_PPV_ARGS(&memory)));
        check(device->CreateCommandList(0, type, memory.Get(), nullptr, IID_PPV_ARGS(&list)));
        check(list->Close());
        check(device->CreateFence(0, D3D12_FENCE_FLAG_NONE, IID_PPV_ARGS(&fence)));
        plan(p);
        for (auto &r : s.res)
            r.image ? texture(r) : plain(r);
        descriptors();
        signature(p);
        begin();
        // All parts from COMMON to what the program needs, with the scene's contents.
        for (auto &r : s.res) {
            if (r.image)
                move(r, COMMON, D3D12_RESOURCE_STATE_COPY_DEST);
            else
                move(r, r.use[0], D3D12_RESOURCE_STATE_COPY_DEST);
            fill(r);
            for (U i = 0; i < r.parts(); i++)
                barrier(r, i, D3D12_RESOURCE_STATE_COPY_DEST, r.use[i]);
        }
        run();
    }

    void barrier(const Resource &r, U part, D3D12_RESOURCE_STATES from, D3D12_RESOURCE_STATES to) {
        D3D12_RESOURCE_BARRIER b{};
        b.Transition = {r.gpu.Get(), part, from, to};
        list->ResourceBarrier(1, &b);
    }
    void move(const Resource &r, D3D12_RESOURCE_STATES from, D3D12_RESOURCE_STATES to) {
        barrier(r, D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES, from, to);
    }
    void writes() {
        D3D12_RESOURCE_BARRIER b{};
        b.Type = D3D12_RESOURCE_BARRIER_TYPE_UAV;
        list->ResourceBarrier(1, &b);
    }
    // Buffers fall back to COMMON between lists, textures keep their state.
    void begin() {
        check(memory->Reset());
        check(list->Reset(memory.Get(), nullptr));
        for (auto &r : s.res)
            if (!r.image)
                move(r, COMMON, r.use[0]);
    }
    void run() {
        for (auto &r : s.res)
            if (!r.image)
                move(r, r.use[0], COMMON);
        check(list->Close());
        ID3D12CommandList *l = list.Get();
        queue->ExecuteCommandLists(1, &l);
        check(queue->Signal(fence.Get(), ++serial));
        check(fence->SetEventOnCompletion(serial, nullptr));
        if (fence->GetCompletedValue() == ~0ull)
            stop("the card stopped");
    }

    // What the program reads and writes, before anything is made.
    void plan(const Program &p) {
        for (auto &r : s.res) {
            auto reads = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;
            r.use.assign(r.parts(), r.image ? reads : D3D12_RESOURCE_STATES(reads | D3D12_RESOURCE_STATE_VERTEX_AND_CONSTANT_BUFFER));
            r.made = r.image ? r.fmt->view : DXGI_FORMAT_UNKNOWN;
        }
        for (auto &d : s.dumps)
            s.find(d).written = true;
        for (auto &b : p.binds)
            for (U n = b.lower; b.kind != SAMPLER && n <= b.upper; n++) {
                // hx.py: b<n> space0 is (0, n), b<n> space1 (1, 2000 + n), t<n> (space, n), u<n> (space, 3000 + n).
                U binding = b.kind == CONSTANTS ? (b.space ? 2000 + n : n) : b.kind == RAW_READ ? n : b.kind == RAW_WRITE ? 3000 + n : ~0u;
                auto it = s.roots.find({b.space, binding});
                if (it == s.roots.end())
                    stop("scene " + s.name + " has nothing for a binding of kind " + std::to_string(b.kind) + ", register " + std::to_string(n) +
                         " space" + std::to_string(b.space));
                Resource &r = s.find(it->second);
                args.push_back({{b.kind, b.space, n, n, 0}, &r});
                r.root |= !args.back().constants();
                if (b.kind == RAW_WRITE)
                    r.written = true, r.use[0] = WRITE;
            }
        std::map<std::string, std::vector<bool>> seen;
        for (auto &v : s.views) {
            if (v.res == "null")
                continue;
            Resource &r = s.find(v.res);
            if ((v.kind == "srv" || v.kind == "uav") != r.image)
                stop("a view " + v.kind + " of " + r.name);
            if (!r.image) {
                // `raw` is read only or not: what is read back was written.
                if (v.kind == "rwtyped" || (v.kind == "raw" && r.written))
                    r.written = true, r.use[0] = WRITE;
                continue;
            }
            bool uav = v.kind == "uav", all = v.a == "2da" || v.a == "cube" || v.a == "cubea";
            const Format &f = v.c.empty() ? *r.fmt : format(std::stoul(v.c));
            if (f.view != r.fmt->view) {
                bool word = uav && f.family == DXGI_FORMAT_R32_TYPELESS && r.fmt->texel == 4 && r.fmt->family != r.fmt->view;
                if (f.family != r.fmt->family && !word)
                    stop(r.name + ": D3D12 cannot show its format as VkFormat " + v.c);
                r.made = r.fmt->family;
            }
            auto &reads = seen[r.name];
            reads.resize(r.parts());
            U first = v.b.empty() ? 0 : std::stoul(v.b);
            for (U m = first; m < (uav ? first + 1 : r.mips); m++)
                for (U l = 0; l < (all ? r.layers : 1); l++) {
                    if (uav)
                        r.written = true, r.use[m + l * r.mips] = WRITE;
                    else
                        reads[m + l * r.mips] = true;
                }
        }
        for (auto &[name, reads] : seen)
            for (size_t i = 0; i < reads.size(); i++)
                if (reads[i] && s.find(name).use[i] == WRITE) {
                    printf("note: %s is read and written through views of its own. It is in the state for writes\n", name.c_str());
                    break;
                }
    }

    // A root view has no end, and a program may read far past a small buffer: the table of shifts some 8 MB in, for a
    // word that is no slot. In the scenes that is zero. On a card it hangs where the address belongs to nothing. So such a
    // buffer has zeros up to 16 MB, and behind them the addresses of all a program can reach, without memory: Direct3D
    // has zero there too. (Programs stop at 2 GB: MAX_BYTE in shaders/replace/by-hand/views.hlsli.)
    // The scene file does not say how far a program reads, so a scene that reads past the end cannot be told beforehand.
    static constexpr U64 PAGE = 65536, REACH = 1ull << 31, LEAST = 16ull << 20;
    bool endless(Resource &r, U64 size) {
        D3D12_FEATURE_DATA_D3D12_OPTIONS o{};
        D3D12_FEATURE_DATA_GPU_VIRTUAL_ADDRESS_SUPPORT a{};
        if (FAILED(device->CheckFeatureSupport(D3D12_FEATURE_D3D12_OPTIONS, &o, sizeof o)) || o.TiledResourcesTier < D3D12_TILED_RESOURCES_TIER_2 ||
            FAILED(device->CheckFeatureSupport(D3D12_FEATURE_GPU_VIRTUAL_ADDRESS_SUPPORT, &a, sizeof a)) || a.MaxGPUVirtualAddressBitsPerResource < 32)
            return false;
        auto d = r.upload->GetDesc();
        d.Width = REACH + PAGE;
        d.Flags = D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS;
        if (FAILED(device->CreateReservedResource(&d, COMMON, nullptr, IID_PPV_ARGS(&r.gpu))))
            return false;
        D3D12_HEAP_DESC h{};
        h.SizeInBytes = size;
        h.Properties.Type = D3D12_HEAP_TYPE_DEFAULT;
        h.Flags = D3D12_HEAP_FLAG_ALLOW_ONLY_BUFFERS;
        check(device->CreateHeap(&h, IID_PPV_ARGS(&r.pages)));
        // The first pages have memory, all others are named as having none.
        D3D12_TILED_RESOURCE_COORDINATE at[2]{};
        at[1].X = UINT(size / PAGE);
        D3D12_TILE_REGION_SIZE many[2]{};
        many[0].NumTiles = UINT(size / PAGE);
        many[1].NumTiles = UINT((REACH + PAGE - size) / PAGE);
        D3D12_TILE_RANGE_FLAGS how[2] = {D3D12_TILE_RANGE_FLAG_NONE, D3D12_TILE_RANGE_FLAG_NULL};
        UINT from[2] = {0, 0}, count[2] = {many[0].NumTiles, many[1].NumTiles};
        queue->UpdateTileMappings(r.gpu.Get(), 2, at, many, r.pages.Get(), 2, how, from, count, D3D12_TILE_MAPPING_FLAG_NONE);
        return true;
    }
    void plain(Resource &r) {
        if (r.size >= REACH)
            stop(r.name + ": a buffer of 2 GB or more");
        U64 size = (std::max<U64>(r.size, r.root ? LEAST : PAGE) + PAGE - 1) & ~(PAGE - 1);
        r.upload = buffer(D3D12_HEAP_TYPE_UPLOAD, size);
        if (!r.root || !endless(r, size)) {
            r.gpu = buffer(D3D12_HEAP_TYPE_DEFAULT, size);
            if (r.root)
                printf("note: %s ends after %.0f MB on this card. A program that reads past that may hang it\n", r.name.c_str(), double(size >> 20));
        }
        void *m;
        check(r.upload->Map(0, nullptr, &m));
        memset(m, 0, size);
        memcpy(m, r.data.data(), r.data.size());
        r.upload->Unmap(0, nullptr);
    }
    void texture(Resource &r) {
        bool uav = std::count(r.use.begin(), r.use.end(), WRITE) != 0;
        D3D12_HEAP_PROPERTIES heap{};
        heap.Type = D3D12_HEAP_TYPE_DEFAULT;
        D3D12_RESOURCE_DESC d{};
        d.Dimension = r.volume ? D3D12_RESOURCE_DIMENSION_TEXTURE3D : D3D12_RESOURCE_DIMENSION_TEXTURE2D;
        d.Width = r.w;
        d.Height = r.h;
        d.DepthOrArraySize = UINT16(r.volume ? r.depth : r.layers);
        d.MipLevels = UINT16(r.mips);
        d.Format = r.made;
        d.SampleDesc.Count = 1;
        d.Flags = uav ? D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS : D3D12_RESOURCE_FLAG_NONE;
        if (FAILED(device->CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &d, COMMON, nullptr, IID_PPV_ARGS(&r.gpu))))
            stop(r.name + ": the card does not take this texture (VkFormat " + std::to_string(r.fmt->vk) + (uav ? ", written)" : ")"));
        r.at.resize(r.parts());
        U64 total = 0;
        device->GetCopyableFootprints(&d, 0, r.parts(), 0, r.at.data(), nullptr, nullptr, &total);
        r.upload = buffer(D3D12_HEAP_TYPE_UPLOAD, total);
        unsigned char *m;
        check(r.upload->Map(0, nullptr, reinterpret_cast<void **>(&m)));
        rows(r, [&](U64 file, U64 mapped, U64 n) { memcpy(m + mapped, r.data.data() + file, n); });
        r.upload->Unmap(0, nullptr);
    }
    // The files hold mip after mip, in each all layers or slices, without gaps.
    template <class Copy> static void rows(const Resource &r, Copy copy) {
        U64 file = 0;
        for (U m = 0; m < r.mips; m++) {
            U64 row = U64(level(r.w, m)) * r.fmt->texel;
            U h = level(r.h, m);
            for (U l = 0; l < r.layers; l++) {
                auto &f = r.at[m + l * r.mips];
                for (U y = 0; y < h * level(r.depth, m); y++, file += row)
                    copy(file, f.Offset + U64(f.Footprint.RowPitch) * y, row);
            }
        }
    }

    D3D12_CPU_DESCRIPTOR_HANDLE cpu(ID3D12DescriptorHeap *heap, D3D12_DESCRIPTOR_HEAP_TYPE type, U slot) {
        auto h = heap->GetCPUDescriptorHandleForHeapStart();
        h.ptr += SIZE_T(slot) * device->GetDescriptorHandleIncrementSize(type);
        return h;
    }
    void descriptors() {
        auto kind = D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV;
        D3D12_DESCRIPTOR_HEAP_DESC hd{};
        hd.Type = kind;
        hd.NumDescriptors = HEAP_SLOTS;
        hd.Flags = D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE;
        check(device->CreateDescriptorHeap(&hd, IID_PPV_ARGS(&views)));
        D3D12_SHADER_RESOURCE_VIEW_DESC none{}; // the engine's: descriptor::host::null_view
        none.Format = DXGI_FORMAT_R8G8B8A8_UNORM;
        none.ViewDimension = D3D12_SRV_DIMENSION_TEXTURE2D;
        none.Shader4ComponentMapping = D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING;
        none.Texture2D.MipLevels = 1;
        for (U i = 0; i < HEAP_SLOTS; i++)
            device->CreateShaderResourceView(nullptr, &none, cpu(views.Get(), kind, i));
        for (auto &v : s.views) {
            if (v.res == "null")
                continue;
            show(v, s.find(v.res), cpu(views.Get(), kind, v.slot));
            if (v.slot == JOB_NULL || v.slot == JOB_HEAP_VIEW)
                show(v, s.find(v.res), cpu(views.Get(), kind, v.slot == JOB_NULL ? NULL_SLOT : HEAP_VIEW));
        }
        hd.Type = D3D12_DESCRIPTOR_HEAP_TYPE_SAMPLER;
        hd.NumDescriptors = SAMPLERS;
        check(device->CreateDescriptorHeap(&hd, IID_PPV_ARGS(&samplers)));
        std::vector<Sampler> all(SAMPLERS, Sampler{0, 0, 1, 2, -1});
        for (auto &p : s.heapSamplers) {
            if (p.at >= SAMPLERS)
                stop("sampler slot " + std::to_string(p.at));
            all[p.at] = p;
        }
        for (U i = 0; i < SAMPLERS; i++) {
            D3D12_SAMPLER_DESC d{};
            d.Filter = filter(all[i]);
            d.AddressU = d.AddressV = d.AddressW = address(all[i]);
            d.MaxAnisotropy = 1;
            d.ComparisonFunc = compare(all[i]);
            d.MaxLOD = 16;
            device->CreateSampler(&d, cpu(samplers.Get(), D3D12_DESCRIPTOR_HEAP_TYPE_SAMPLER, i));
        }
    }
    void show(const View &v, const Resource &r, D3D12_CPU_DESCRIPTOR_HANDLE at) {
        D3D12_SHADER_RESOURCE_VIEW_DESC t{};
        D3D12_UNORDERED_ACCESS_VIEW_DESC u{};
        t.Shader4ComponentMapping = D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING;
        if (!r.image) {
            bool raw = v.kind == "raw";
            const Format &f = format(raw ? 98 : std::stoul(v.a));
            U64 offset = raw && !v.a.empty() ? std::stoull(v.a) : 0;
            if (offset % 16)
                stop(r.name + ": a raw view has to begin at a multiple of 16 bytes");
            t.Format = u.Format = raw ? DXGI_FORMAT_R32_TYPELESS : f.view;
            t.ViewDimension = D3D12_SRV_DIMENSION_BUFFER;
            u.ViewDimension = D3D12_UAV_DIMENSION_BUFFER;
            t.Buffer.FirstElement = u.Buffer.FirstElement = offset / f.texel;
            t.Buffer.NumElements = u.Buffer.NumElements = U((r.size - offset) / f.texel);
            t.Buffer.Flags = raw ? D3D12_BUFFER_SRV_FLAG_RAW : D3D12_BUFFER_SRV_FLAG_NONE;
            u.Buffer.Flags = raw ? D3D12_BUFFER_UAV_FLAG_RAW : D3D12_BUFFER_UAV_FLAG_NONE;
            if (v.kind == "rwtyped" || (raw && r.use[0] == WRITE))
                device->CreateUnorderedAccessView(r.gpu.Get(), nullptr, &u, at);
            else
                device->CreateShaderResourceView(r.gpu.Get(), &t, at);
            return;
        }
        U mip = v.b.empty() ? 0 : std::stoul(v.b);
        t.Format = u.Format = v.c.empty() ? r.fmt->view : format(std::stoul(v.c)).view;
        if (v.kind == "uav") {
            if (v.a == "3d")
                u.ViewDimension = D3D12_UAV_DIMENSION_TEXTURE3D, u.Texture3D = {mip, 0, ~0u};
            else if (v.a == "2da")
                u.ViewDimension = D3D12_UAV_DIMENSION_TEXTURE2DARRAY, u.Texture2DArray = {mip, 0, r.layers, 0};
            else
                u.ViewDimension = D3D12_UAV_DIMENSION_TEXTURE2D, u.Texture2D = {mip, 0};
            device->CreateUnorderedAccessView(r.gpu.Get(), nullptr, &u, at);
            return;
        }
        if (v.a == "3d")
            t.ViewDimension = D3D12_SRV_DIMENSION_TEXTURE3D, t.Texture3D = {mip, ~0u, 0};
        else if (v.a == "2da")
            t.ViewDimension = D3D12_SRV_DIMENSION_TEXTURE2DARRAY, t.Texture2DArray = {mip, ~0u, 0, r.layers, 0, 0};
        else if (v.a == "cube")
            t.ViewDimension = D3D12_SRV_DIMENSION_TEXTURECUBE, t.TextureCube = {mip, ~0u, 0};
        else if (v.a == "cubea")
            t.ViewDimension = D3D12_SRV_DIMENSION_TEXTURECUBEARRAY, t.TextureCubeArray = {mip, ~0u, 0, r.layers / 6, 0};
        else
            t.ViewDimension = D3D12_SRV_DIMENSION_TEXTURE2D, t.Texture2D = {mip, ~0u, 0, 0};
        device->CreateShaderResourceView(r.gpu.Get(), &t, at);
    }

    void signature(const Program &p) {
        std::vector<D3D12_ROOT_PARAMETER> rp(args.size());
        U words = 0;
        for (size_t i = 0; i < args.size(); i++) {
            auto &a = args[i];
            U count = U(a.r->size / 4);
            words += a.constants() ? count : 2;
            if (a.constants()) {
                rp[i].ParameterType = D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS;
                rp[i].Constants = {a.b.lower, a.b.space, count};
                continue;
            }
            rp[i].ParameterType = a.b.kind == CONSTANTS  ? D3D12_ROOT_PARAMETER_TYPE_CBV
                                  : a.b.kind == RAW_READ ? D3D12_ROOT_PARAMETER_TYPE_SRV
                                                         : D3D12_ROOT_PARAMETER_TYPE_UAV;
            rp[i].Descriptor = {a.b.lower, a.b.space};
        }
        if (words > 64)
            stop("the user data of " + s.name + " does not fit a root signature: " + std::to_string(words) + " words");
        std::vector<D3D12_STATIC_SAMPLER_DESC> fixed;
        for (auto &b : p.binds)
            for (U n = b.lower; b.kind == SAMPLER && n <= b.upper; n++) {
                auto it = std::find_if(s.rootSamplers.begin(), s.rootSamplers.end(), [&](auto &x) { return x.space == b.space && x.at == n; });
                if (it == s.rootSamplers.end())
                    stop("scene " + s.name + " has no sampler s" + std::to_string(n) + " space" + std::to_string(b.space));
                D3D12_STATIC_SAMPLER_DESC d{};
                d.Filter = filter(*it);
                d.AddressU = d.AddressV = d.AddressW = address(*it);
                d.MaxAnisotropy = 1;
                d.ComparisonFunc = compare(*it);
                d.MaxLOD = 16;
                d.ShaderRegister = n;
                d.RegisterSpace = b.space;
                fixed.push_back(d);
            }
        auto flags = D3D12_ROOT_SIGNATURE_FLAGS(0x400 | 0x800); // both heaps indexed directly
        D3D12_ROOT_SIGNATURE_DESC d{U(rp.size()), rp.data(), U(fixed.size()), fixed.data(), flags};
        ComPtr<ID3DBlob> blob, error;
        if (FAILED(D3D12SerializeRootSignature(&d, D3D_ROOT_SIGNATURE_VERSION_1, &blob, &error)))
            stop(error ? static_cast<char *>(error->GetBufferPointer()) : "no root signature");
        check(device->CreateRootSignature(0, blob->GetBufferPointer(), blob->GetBufferSize(), IID_PPV_ARGS(&root)));
    }
    ComPtr<ID3D12PipelineState> pipeline(const Program &p) {
        D3D12_COMPUTE_PIPELINE_STATE_DESC d{};
        d.pRootSignature = root.Get();
        d.CS = {p.code.data(), p.code.size()};
        ComPtr<ID3D12PipelineState> pso;
        HRESULT hr = device->CreateComputePipelineState(&d, IID_PPV_ARGS(&pso));
        if (FAILED(hr)) {
            char text[100];
            snprintf(text, sizeof text, ": 0x%08X. It asks for waves of %u to %u", U(hr), p.lanes[0], p.lanes[1]);
            stop("the driver refuses " + p.path.string() + text);
        }
        return pso;
    }

    void fill(const Resource &r) {
        if (!r.image)
            list->CopyBufferRegion(r.gpu.Get(), 0, r.upload.Get(), 0, r.upload->GetDesc().Width);
        for (U i = 0; r.image && i < r.parts(); i++)
            copy(r, i, r.upload.Get(), true);
    }
    void copy(const Resource &r, U part, ID3D12Resource *linear, bool in) {
        D3D12_TEXTURE_COPY_LOCATION image{}, rows{};
        image.pResource = r.gpu.Get();
        image.Type = D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX;
        image.SubresourceIndex = part;
        rows.pResource = linear;
        rows.Type = D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT;
        rows.PlacedFootprint = r.at[part];
        list->CopyTextureRegion(in ? &image : &rows, 0, 0, 0, in ? &rows : &image, nullptr);
    }
    // What the program writes, as the scene has it.
    void restore() {
        for (auto &r : s.res) {
            for (U i = 0; r.written && i < r.parts(); i++)
                barrier(r, i, r.use[i], D3D12_RESOURCE_STATE_COPY_DEST);
        }
        for (auto &r : s.res)
            if (r.written)
                fill(r);
        for (auto &r : s.res)
            for (U i = 0; r.written && i < r.parts(); i++)
                barrier(r, i, D3D12_RESOURCE_STATE_COPY_DEST, r.use[i]);
    }
    void bind() {
        ID3D12DescriptorHeap *heaps[] = {views.Get(), samplers.Get()};
        list->SetDescriptorHeaps(2, heaps);
        list->SetComputeRootSignature(root.Get());
        for (U i = 0; i < args.size(); i++) {
            auto &a = args[i];
            auto at = a.r->gpu->GetGPUVirtualAddress();
            if (a.constants())
                list->SetComputeRoot32BitConstants(i, U(a.r->size / 4), a.r->data.data(), 0);
            else if (a.b.kind == CONSTANTS)
                list->SetComputeRootConstantBufferView(i, at);
            else if (a.b.kind == RAW_READ)
                list->SetComputeRootShaderResourceView(i, at);
            else
                list->SetComputeRootUnorderedAccessView(i, at);
        }
    }
    void dispatch(ID3D12PipelineState *pso) {
        list->SetPipelineState(pso);
        for (auto &d : s.dispatches) {
            list->Dispatch(d[0], d[1], d[2]);
            writes();
        }
    }
    std::vector<Bytes> results(ID3D12PipelineState *pso) {
        begin();
        restore();
        bind();
        dispatch(pso);
        std::vector<ComPtr<ID3D12Resource>> out;
        for (auto &n : s.dumps) {
            Resource &r = s.find(n);
            out.push_back(buffer(D3D12_HEAP_TYPE_READBACK, r.upload->GetDesc().Width));
            for (U i = 0; i < r.parts(); i++) {
                barrier(r, i, r.use[i], D3D12_RESOURCE_STATE_COPY_SOURCE);
                if (r.image)
                    copy(r, i, out.back().Get(), false);
                else
                    list->CopyBufferRegion(out.back().Get(), 0, r.gpu.Get(), 0, r.upload->GetDesc().Width);
                barrier(r, i, D3D12_RESOURCE_STATE_COPY_SOURCE, r.use[i]);
            }
        }
        run();
        std::vector<Bytes> read;
        for (size_t i = 0; i < out.size(); i++) {
            Resource &r = s.find(s.dumps[i]);
            Bytes b(r.size);
            unsigned char *m;
            check(out[i]->Map(0, nullptr, reinterpret_cast<void **>(&m)));
            if (r.image)
                rows(r, [&](U64 file, U64 mapped, U64 n) { memcpy(b.data() + file, m + mapped, n); });
            else
                memcpy(b.data(), m, b.size());
            D3D12_RANGE none{};
            out[i]->Unmap(0, &none);
            read.push_back(b);
        }
        return read;
    }
};

struct Difference {
    U64 values = 0, differ = 0, steps = 0;
};
// Every channel by its bits. All NaNs are one value, 0 and -0 are two.
static Difference difference(const Resource &r, const Bytes &a, const Bytes &b) {
    struct Channel {
        char kind;
        U at, bits;
    };
    std::vector<Channel> channels;
    U total = 0;
    for (const char *c = r.image ? r.fmt->channels : "u32"; *c;) {
        char *end;
        U bits = strtoul(c + 1, &end, 10);
        channels.push_back({*c, total, bits});
        total += bits;
        c = end;
    }
    Difference d;
    size_t texel = total / 8;
    for (size_t i = 0; i + texel <= a.size(); i += texel) {
        d.values += channels.size();
        if (!memcmp(&a[i], &b[i], texel))
            continue;
        for (auto &c : channels) {
            U64 top = 1ull << (c.bits - 1);
            bool sign = c.kind == 's' || (c.kind == 'f' && c.bits >= 16);
            auto value = [&](const Bytes &x) {
                U64 v = 0;
                memcpy(&v, &x[i + c.at / 8], std::min<size_t>(8, texel - c.at / 8));
                return (v >> (c.at % 8)) & (2 * top - 1);
            };
            auto nan = [&](U64 v) {
                U mantissa = c.bits == 32 ? 23 : c.bits == 16 ? 10 : c.bits == 11 ? 6 : 5;
                return c.kind == 'f' && (v & (sign ? top - 1 : ~0ull)) > ((c.bits == 32 ? 255ull : 31ull) << mantissa);
            };
            auto order = [&](U64 v) { return !sign || !(v & top) ? int64_t(v) : c.kind == 'f' ? -int64_t(v & (top - 1)) - 1 : int64_t(v) - int64_t(2 * top); };
            U64 x = value(a), y = value(b);
            if (x == y || (nan(x) && nan(y)))
                continue;
            d.differ++;
            d.steps = std::max<U64>(d.steps, U64(std::llabs(order(x) - order(y))));
        }
    }
    return d;
}

struct Options {
    U rounds = 200, warmup = 20, repeat = 0, steps = 0, adapter = 0;
    double share = 0;
    bool time = true, compute = false, any = false, debug = false;
    std::string out;
};
static double quantile(std::vector<double> v, double at) {
    std::sort(v.begin(), v.end());
    return v[size_t(at * double(v.size() - 1) + .5)];
}

static void times(Bench &b, ID3D12PipelineState *today, ID3D12PipelineState *tight, const Options &o) {
    // today tight tight today, then the same the other way round: neither a drift nor the place in the list favours one.
    static constexpr U BLOCKS = 8;
    static const bool TIGHT[BLOCKS] = {false, true, true, false, true, false, false, true};
    ComPtr<ID3D12QueryHeap> heap;
    D3D12_QUERY_HEAP_DESC qh{};
    qh.Type = D3D12_QUERY_HEAP_TYPE_TIMESTAMP;
    qh.Count = 2 * BLOCKS;
    check(device->CreateQueryHeap(&qh, IID_PPV_ARGS(&heap)));
    auto back = buffer(D3D12_HEAP_TYPE_READBACK, 16 * BLOCKS);
    U64 frequency = 0;
    check(b.queue->GetTimestampFrequency(&frequency));
    // Microseconds of one run of the scene in each block. A block begins with the scene's own inputs. Before the first
    // one both programs run once without being timed.
    auto round = [&](U repeat) {
        b.begin();
        b.bind();
        b.dispatch(today);
        b.dispatch(tight);
        for (U i = 0; i < BLOCKS; i++) {
            b.restore();
            b.writes();
            b.list->EndQuery(heap.Get(), D3D12_QUERY_TYPE_TIMESTAMP, 2 * i);
            for (U n = 0; n < repeat; n++)
                b.dispatch(TIGHT[i] ? tight : today);
            b.list->EndQuery(heap.Get(), D3D12_QUERY_TYPE_TIMESTAMP, 2 * i + 1);
        }
        b.list->ResolveQueryData(heap.Get(), D3D12_QUERY_TYPE_TIMESTAMP, 0, 2 * BLOCKS, back.Get(), 0);
        b.run();
        U64 *t;
        check(back->Map(0, nullptr, reinterpret_cast<void **>(&t)));
        std::array<double, BLOCKS> us;
        for (U i = 0; i < BLOCKS; i++)
            us[i] = double(t[2 * i + 1] - t[2 * i]) * 1e6 / double(frequency) / repeat;
        D3D12_RANGE none{};
        back->Unmap(0, &none);
        return us;
    };
    auto first = round(1), guess = first;
    for (U i = 0; i < 4; i++)
        guess = round(1);
    U repeat = o.repeat ? o.repeat : U(std::clamp(1000. / std::max(1e-3, guess[3]), 1., 512.));
    for (U i = 0; i < o.warmup; i++)
        round(repeat);
    std::vector<double> sets[2], change;
    U lower = 0;
    for (U i = 0; i < o.rounds; i++) {
        auto t = round(repeat);
        double sum = 0;
        for (U n = 0; n < BLOCKS; n++) {
            sets[TIGHT[n]].push_back(t[n]);
            sum += TIGHT[n] ? t[n] : -t[n];
        }
        change.push_back(sum / (BLOCKS / 2));
        lower += change.back() < 0;
    }
    printf("    the very first blocks: %.2f %.2f %.2f %.2f us. That round and %u more are warm-up, not counted\n", first[0], first[1], first[2], first[3],
           o.warmup + 4);
    for (U i = 0; i < 2; i++)
        printf("    %-6s %9.2f us a run, middle half %.2f to %.2f, least %.2f\n", i ? "tight" : "today", quantile(sets[i], .5), quantile(sets[i], .25),
               quantile(sets[i], .75), quantile(sets[i], 0));
    double middle = quantile(change, .5), low = quantile(change, .25), high = quantile(change, .75);
    printf("    tight - today %+.2f us (%+.2f %%), middle half %+.2f to %+.2f, below 0 in %u of %u rounds%s\n", middle, 100 * middle / quantile(sets[0], .5),
           low, high, lower, o.rounds, low < 0 && high > 0 ? ": no difference that this can tell" : "");
    printf("    (a round: today tight tight today, tight today today tight, %u runs a block)\n", repeat);
}

enum class Result { Same, Differs, Nothing };
static Result scene(const fs::path &dir, const Program &today, const Program &tight, const Options &o) {
    printf("%s\n", dir.filename().string().c_str());
    auto b = std::make_unique<Bench>(dir, o.compute ? D3D12_COMMAND_LIST_TYPE_COMPUTE : D3D12_COMMAND_LIST_TYPE_DIRECT, today);
    auto a = b->pipeline(today), n = b->pipeline(tight);
    U64 threads = 0, groups = 0;
    printf("  groups");
    for (auto &d : b->s.dispatches) {
        threads += U64(d[0]) * d[1] * d[2] * today.threads[0] * today.threads[1] * today.threads[2];
        groups += U64(d[0]) * d[1] * d[2];
        printf(" %ux%ux%u", d[0], d[1], d[2]);
    }
    printf(", %.0f threads\n", double(threads));
    for (auto &r : b->s.res)
        if (std::count(r.use.begin(), r.use.end(), WRITE) && !std::count(b->s.dumps.begin(), b->s.dumps.end(), r.name))
            printf("  WARNING %s is bound for writing and not compared\n", r.name.c_str());
    if (!groups || b->s.dumps.empty()) {
        printf("  ERROR the scene %s\n", groups ? "compares no output" : "runs no thread");
        return Result::Nothing;
    }
    auto x = b->results(a.Get()), again = b->results(a.Get()), y = b->results(n.Get());
    bool good = true, changed = false;
    for (size_t i = 0; i < b->s.dumps.size(); i++) {
        const Resource &r = b->s.find(b->s.dumps[i]);
        for (auto *side : {&x, &y})
            if (!o.out.empty())
                std::ofstream(fs::path(o.out) / (b->s.name + "." + r.name + (side == &x ? ".today" : ".tight")), std::ios::binary)
                    .write(reinterpret_cast<const char *>((*side)[i].data()), std::streamsize((*side)[i].size()));
        Difference self = difference(r, x[i], again[i]), d = difference(r, x[i], y[i]);
        bool ok = d.differ == 0 || (d.steps <= o.steps && double(d.differ) <= o.share * double(d.values));
        good &= ok;
        changed |= x[i] != r.data;
        printf("  %s %-16s VkFormat %3u  values %9.0f  differ %7.0f  most steps %.0f%s%s\n", ok ? "ok " : "BAD", r.name.c_str(), r.image ? r.fmt->vk : 98,
               double(d.values), double(d.differ), double(d.steps), x[i] == r.data ? "  (today's changed nothing here)" : "",
               self.differ ? "  (today's differs from itself: a race)" : "");
    }
    if (!changed && !b->s.quiet) {
        printf("  ERROR today's program changed none of these outputs\n");
        return good ? Result::Nothing : Result::Differs;
    }
    if (o.time) {
        if (threads && threads < 100000)
            printf("    a small dispatch: on a card most of its time is the fixed cost of any dispatch\n");
        times(*b, a.Get(), n.Get(), o);
    }
    messages();
    fflush(stdout);
    return good ? Result::Same : Result::Differs;
}

int main(int argc, char **argv) {
    Options o;
    std::vector<std::string> names;
    for (int i = 1; i < argc; i++) {
        std::string a = argv[i];
        auto number = [&] {
            if (i + 1 >= argc)
                stop("no number after " + a);
            return atof(argv[++i]);
        };
        if (a == "--rounds")
            o.rounds = std::max(1u, U(number()));
        else if (a == "--warmup")
            o.warmup = U(number());
        else if (a == "--repeat")
            o.repeat = U(number());
        else if (a == "--steps")
            o.steps = U(number());
        else if (a == "--share")
            o.share = number();
        else if (a == "--adapter")
            o.adapter = U(number());
        else if (a == "--out") {
            if (i + 1 >= argc)
                stop("no folder after --out");
            o.out = argv[++i];
            fs::create_directories(o.out);
        } else if (a == "--no-time")
            o.time = false;
        else if (a == "--compute")
            o.compute = true;
        else if (a == "--any-adapter")
            o.any = true;
        else if (a == "--debug")
            o.debug = true;
        else if (a.rfind("--", 0) == 0)
            stop("unknown option " + a);
        else
            names.push_back(a);
    }
    if (names.size() != 3) {
        fprintf(stderr, "tight <scene or folder of scenes> <today.dxil> <tight.dxil> [options: see the head of the source]\n");
        return 2;
    }
    Program today = program(names[1]), tight = program(names[2]);
    if (!(today.binds == tight.binds))
        stop("the two programs do not bind the same. The engine refuses such a tight one");
    if (today.code == tight.code)
        printf("the two files are the same: this shows the noise of the times and nothing else\n");
    std::vector<fs::path> scenes;
    if (fs::exists(fs::path(names[0]) / "scene.job"))
        scenes.push_back(fs::path(names[0]));
    else if (fs::is_directory(names[0]))
        for (auto &e : fs::directory_iterator(names[0]))
            if (fs::exists(e.path() / "scene.job"))
                scenes.push_back(e.path());
    std::sort(scenes.begin(), scenes.end());
    if (scenes.empty())
        stop("no scene.job in " + names[0]);

    ComPtr<ID3D12Debug> layer;
    if (o.debug) {
        check(D3D12GetDebugInterface(IID_PPV_ARGS(&layer)));
        layer->EnableDebugLayer();
    }
    ComPtr<IDXGIFactory6> factory;
    check(CreateDXGIFactory2(0, IID_PPV_ARGS(&factory)));
    ComPtr<IDXGIAdapter1> adapter;
    check(factory->EnumAdapterByGpuPreference(o.adapter, DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE, IID_PPV_ARGS(&adapter)));
    DXGI_ADAPTER_DESC1 desc;
    check(adapter->GetDesc1(&desc));
    LARGE_INTEGER driver{};
    adapter->CheckInterfaceSupport(__uuidof(IDXGIDevice), &driver);
    printf("adapter %ls (%04X:%04X), driver %u.%u.%u.%u\n", desc.Description, desc.VendorId, desc.DeviceId, HIWORD(driver.HighPart), LOWORD(driver.HighPart),
           HIWORD(driver.LowPart), LOWORD(driver.LowPart));
    if ((desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE) || desc.VendorId == 0x1414 || desc.VendorId == 0x10005) {
        if (!o.any)
            stop("this is a software adapter (WARP, llvmpipe). --any-adapter runs it all the same");
        printf("A software adapter: its times say nothing of a card.\n");
    }
    check(D3D12CreateDevice(adapter.Get(), D3D_FEATURE_LEVEL_11_0, IID_PPV_ARGS(&device)));
    D3D12_FEATURE_DATA_SHADER_MODEL model{};
    model.HighestShaderModel = D3D_SHADER_MODEL(0x66);
    D3D12_FEATURE_DATA_D3D12_OPTIONS options{};
    D3D12_FEATURE_DATA_D3D12_OPTIONS1 waves{};
    check(device->CheckFeatureSupport(D3D12_FEATURE_D3D12_OPTIONS, &options, sizeof options));
    check(device->CheckFeatureSupport(D3D12_FEATURE_D3D12_OPTIONS1, &waves, sizeof waves));
    if (FAILED(device->CheckFeatureSupport(D3D12_FEATURE_SHADER_MODEL, &model, sizeof model)) || model.HighestShaderModel < 0x66 ||
        options.ResourceBindingTier < D3D12_RESOURCE_BINDING_TIER_3)
        stop("it needs shader model 6.6 and resource binding tier 3. This adapter has " + std::to_string(model.HighestShaderModel >> 4) + "." +
             std::to_string(model.HighestShaderModel & 15) + " and tier " + std::to_string(options.ResourceBindingTier));
    printf("the card has waves of %u to %u\n", waves.WaveLaneCountMin, waves.WaveLaneCountMax);
    for (auto *p : {&today, &tight}) {
        std::string lanes = p->lanes[1] == ~0u ? "waves of any size" : "waves of " + std::to_string(p->lanes[0]) + " to " + std::to_string(p->lanes[1]);
        printf("%s %s: %s, %zu bytes\n", p == &today ? "today" : "tight", p->path.string().c_str(), lanes.c_str(), p->code.size());
    }
    printf("Ray tracing is not covered: a program that traces is refused.\n");
    U bad = 0, nothing = 0;
    for (auto &dir : scenes) {
        Result r = scene(dir, today, tight, o);
        bad += r == Result::Differs;
        nothing += r == Result::Nothing;
    }
    if (nothing)
        printf("%u of %zu scenes show nothing, see ERROR above\n", nothing, scenes.size());
    if (bad)
        printf("%u of %zu scenes differ\n", bad, scenes.size());
    else if (!nothing)
        printf("no difference in %zu scenes\n", scenes.size());
    return bad ? 1 : nothing ? 2 : 0;
}
