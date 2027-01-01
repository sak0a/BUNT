// SPDX-License-Identifier: GPL-3.0-or-later
// Runs one compute program (SPIR-V from DXC) on made-up inputs on a software Vulkan device, or prints what
// the compiler of a (made-up) Radeon says of it. Driven by hx.py; the job file's lines are described there.
#include <vulkan/vulkan.h>
#include <array>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <fstream>
#include <map>
#include <sstream>
#include <string>
#include <vector>
using namespace std;
#define CK(x) do { VkResult r_ = (x); if (r_ != VK_SUCCESS) { fprintf(stderr, "%s:%d %s = %d\n", __FILE__, __LINE__, #x, (int)r_); exit(2); } } while (0)
static VkInstance inst; static VkPhysicalDevice phys; static VkDevice dev; static VkQueue queue;
static VkPhysicalDeviceMemoryProperties memProps;
static vector<char> slurp(const string& p) { ifstream f(p, ios::binary); if (!f) { fprintf(stderr, "no file %s\n", p.c_str()); exit(2);} return vector<char>(istreambuf_iterator<char>(f), {}); }
static uint32_t memType(uint32_t bits, VkMemoryPropertyFlags want) {
    for (uint32_t i = 0; i < memProps.memoryTypeCount; i++) if ((bits >> i & 1) && (memProps.memoryTypes[i].propertyFlags & want) == want) return i;
    fprintf(stderr, "no memory type\n"); exit(2);
}
struct Res { bool image = false; VkBuffer buf = 0; VkImage img = 0; VkDeviceMemory mem = 0; VkDeviceSize size = 0; void* map = nullptr;
    VkImageType type; VkFormat fmt; uint32_t w, h, d, layers, mips, texel; VkBuffer staging = 0; VkDeviceMemory smem = 0; void* smap = nullptr; };
static VkBuffer mkbuf(VkDeviceSize size, VkDeviceMemory& mem, void*& map) {
    VkBufferCreateInfo b{VK_STRUCTURE_TYPE_BUFFER_CREATE_INFO}; b.size = max<VkDeviceSize>(size, 16);
    b.usage = VK_BUFFER_USAGE_STORAGE_BUFFER_BIT | VK_BUFFER_USAGE_UNIFORM_BUFFER_BIT | VK_BUFFER_USAGE_UNIFORM_TEXEL_BUFFER_BIT | VK_BUFFER_USAGE_STORAGE_TEXEL_BUFFER_BIT | VK_BUFFER_USAGE_TRANSFER_SRC_BIT | VK_BUFFER_USAGE_TRANSFER_DST_BIT;
    VkBuffer r; CK(vkCreateBuffer(dev, &b, 0, &r)); VkMemoryRequirements q; vkGetBufferMemoryRequirements(dev, r, &q);
    VkMemoryAllocateInfo a{VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO}; a.allocationSize = q.size; a.memoryTypeIndex = memType(q.memoryTypeBits, VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT | VK_MEMORY_PROPERTY_HOST_COHERENT_BIT);
    CK(vkAllocateMemory(dev, &a, 0, &mem)); CK(vkBindBufferMemory(dev, r, mem, 0)); CK(vkMapMemory(dev, mem, 0, VK_WHOLE_SIZE, 0, &map)); memset(map, 0, b.size); return r;
}
static uint32_t dim(uint32_t v, uint32_t m) { return max(1u, v >> m); }
static vector<VkBufferImageCopy> copies(const Res& r) {
    vector<VkBufferImageCopy> v; VkDeviceSize o = 0;
    for (uint32_t m = 0; m < r.mips; m++) { VkBufferImageCopy c{}; c.bufferOffset = o; c.imageSubresource = {VK_IMAGE_ASPECT_COLOR_BIT, m, 0, r.layers}; c.imageExtent = {dim(r.w, m), dim(r.h, m), dim(r.d, m)};
        v.push_back(c); o += (VkDeviceSize)c.imageExtent.width * c.imageExtent.height * c.imageExtent.depth * r.layers * r.texel; }
    return v;
}
static VkDeviceSize bytes(const Res& r) { VkDeviceSize o = 0; for (uint32_t m = 0; m < r.mips; m++) o += (VkDeviceSize)dim(r.w, m) * dim(r.h, m) * dim(r.d, m) * r.layers * r.texel; return o; }
int main(int argc, char** argv) {
    if (argc < 3) { fprintf(stderr, "runner run|stats|asm job\n"); return 2; }
    string mode = argv[1]; bool stats = mode != "run"; ifstream job(argv[2]); if (!job) return 2;
    VkApplicationInfo app{VK_STRUCTURE_TYPE_APPLICATION_INFO}; app.apiVersion = VK_API_VERSION_1_3;
    VkInstanceCreateInfo ic{VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO}; ic.pApplicationInfo = &app; CK(vkCreateInstance(&ic, 0, &inst));
    uint32_t n = 1; VkResult er = vkEnumeratePhysicalDevices(inst, &n, &phys); if (er < 0 || !n) { fprintf(stderr, "no device\n"); return 2; }
    vkGetPhysicalDeviceMemoryProperties(phys, &memProps); VkPhysicalDeviceProperties pp; vkGetPhysicalDeviceProperties(phys, &pp); fprintf(stderr, "device %s\n", pp.deviceName);
    uint32_t ne = 0; vkEnumerateDeviceExtensionProperties(phys, 0, &ne, 0); vector<VkExtensionProperties> ex(ne); vkEnumerateDeviceExtensionProperties(phys, 0, &ne, ex.data());
    auto has = [&](const char* s) { for (auto& e : ex) if (!strcmp(e.extensionName, s)) return true; return false; };
    vector<const char*> on; for (const char* s : {"VK_EXT_mutable_descriptor_type", "VK_EXT_robustness2", "VK_KHR_ray_query", "VK_KHR_acceleration_structure", "VK_KHR_deferred_host_operations", "VK_KHR_pipeline_executable_properties", "VK_KHR_compute_shader_derivatives", "VK_KHR_ray_tracing_position_fetch"}) if (has(s)) on.push_back(s);
    VkPhysicalDeviceMutableDescriptorTypeFeaturesEXT mu{VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_MUTABLE_DESCRIPTOR_TYPE_FEATURES_EXT};
    VkPhysicalDeviceRobustness2FeaturesEXT rb{VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_ROBUSTNESS_2_FEATURES_EXT, &mu};
    VkPhysicalDeviceRayQueryFeaturesKHR rq{VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_RAY_QUERY_FEATURES_KHR, &rb};
    VkPhysicalDeviceAccelerationStructureFeaturesKHR as{VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_ACCELERATION_STRUCTURE_FEATURES_KHR, &rq};
    VkPhysicalDevicePipelineExecutablePropertiesFeaturesKHR pe{VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_PIPELINE_EXECUTABLE_PROPERTIES_FEATURES_KHR, &as};
    VkPhysicalDeviceVulkan13Features f13{VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VULKAN_1_3_FEATURES, &pe};
    VkPhysicalDeviceVulkan12Features f12{VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VULKAN_1_2_FEATURES, &f13};
    VkPhysicalDeviceVulkan11Features f11{VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VULKAN_1_1_FEATURES, &f12};
    VkPhysicalDeviceFeatures2 f2{VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_FEATURES_2, &f11}; vkGetPhysicalDeviceFeatures2(phys, &f2);
    float prio = 1; VkDeviceQueueCreateInfo qc{VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO}; qc.queueCount = 1; qc.pQueuePriorities = &prio;
    VkDeviceCreateInfo dc{VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO, &f2}; dc.queueCreateInfoCount = 1; dc.pQueueCreateInfos = &qc; dc.enabledExtensionCount = on.size(); dc.ppEnabledExtensionNames = on.data();
    CK(vkCreateDevice(phys, &dc, 0, &dev)); vkGetDeviceQueue(dev, 0, 0, &queue);
    struct Bind { uint32_t set, binding; string kind; uint32_t count; }; vector<Bind> binds;
    struct View { uint32_t slot; string res, kind, a, b, c, d; }; vector<View> views; struct Root { uint32_t set, binding; string res; }; vector<Root> roots;
    struct Dump { string res, path; }; vector<Dump> dumps; struct Samp { uint32_t slot; int filter, addr; int cmp; }; vector<Samp> heapS; struct RS { uint32_t set, binding; int filter, addr, cmp; }; vector<RS> rootS;
    map<string, Res> res; string spv, line; int wave = 0; vector<array<uint32_t, 3>> disp;
    while (getline(job, line)) { istringstream s(line); string k; if (!(s >> k) || k[0] == '#') continue;
        if (k == "spv") s >> spv; else if (k == "wave") s >> wave;
        else if (k == "layout") { Bind b; s >> b.set >> b.binding >> b.kind >> b.count; binds.push_back(b); }
        else if (stats) continue;
        else if (k == "buf") { string name, path; VkDeviceSize size; s >> name >> size >> path; Res r; r.size = size; r.buf = mkbuf(size, r.mem, r.map); if (path != "-") { auto d = slurp(path); memcpy(r.map, d.data(), min<size_t>(d.size(), size)); } res[name] = r; }
        else if (k == "img") { string name, path; int type; int fmt; Res r; r.image = true; s >> name >> type >> fmt >> r.w >> r.h >> r.d >> r.layers >> r.mips >> r.texel >> path; r.type = (VkImageType)type; r.fmt = (VkFormat)fmt;
            VkImageCreateInfo c{VK_STRUCTURE_TYPE_IMAGE_CREATE_INFO}; c.imageType = r.type; c.format = r.fmt; c.extent = {r.w, r.h, r.d}; c.mipLevels = r.mips; c.arrayLayers = r.layers; c.samples = VK_SAMPLE_COUNT_1_BIT; if (r.type == VK_IMAGE_TYPE_2D && r.layers >= 6 && r.w == r.h) c.flags |= VK_IMAGE_CREATE_CUBE_COMPATIBLE_BIT;
            c.flags |= VK_IMAGE_CREATE_MUTABLE_FORMAT_BIT; c.usage = VK_IMAGE_USAGE_SAMPLED_BIT | VK_IMAGE_USAGE_TRANSFER_SRC_BIT | VK_IMAGE_USAGE_TRANSFER_DST_BIT; VkFormatProperties fp; vkGetPhysicalDeviceFormatProperties(phys, r.fmt, &fp); if (fp.optimalTilingFeatures & VK_FORMAT_FEATURE_STORAGE_IMAGE_BIT) c.usage |= VK_IMAGE_USAGE_STORAGE_BIT;
            CK(vkCreateImage(dev, &c, 0, &r.img)); VkMemoryRequirements q; vkGetImageMemoryRequirements(dev, r.img, &q); VkMemoryAllocateInfo a{VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO}; a.allocationSize = q.size; a.memoryTypeIndex = memType(q.memoryTypeBits, 0); CK(vkAllocateMemory(dev, &a, 0, &r.mem)); CK(vkBindImageMemory(dev, r.img, r.mem, 0));
            r.size = bytes(r); r.staging = mkbuf(r.size, r.smem, r.smap); if (path != "-") { auto d = slurp(path); if (d.size() != r.size) { fprintf(stderr, "%s: %zu bytes, wants %zu\n", name.c_str(), d.size(), (size_t)r.size); return 2; } memcpy(r.smap, d.data(), r.size); } res[name] = r; }
        else if (k == "view") { View v; s >> v.slot >> v.res >> v.kind >> v.a >> v.b >> v.c >> v.d; views.push_back(v); }
        else if (k == "root") { Root r; s >> r.set >> r.binding >> r.res; roots.push_back(r); }
        else if (k == "heapsampler") { Samp p; s >> p.slot >> p.filter >> p.addr >> p.cmp; heapS.push_back(p); }
        else if (k == "rootsampler") { RS p; s >> p.set >> p.binding >> p.filter >> p.addr >> p.cmp; rootS.push_back(p); }
        else if (k == "dispatch") { array<uint32_t, 3> d; s >> d[0] >> d[1] >> d[2]; disp.push_back(d); }
        else if (k == "dump") { Dump d; s >> d.res >> d.path; dumps.push_back(d); }
        else { fprintf(stderr, "unknown line: %s\n", line.c_str()); return 2; } }
    // Layouts
    vector<VkDescriptorType> mt = {VK_DESCRIPTOR_TYPE_SAMPLED_IMAGE, VK_DESCRIPTOR_TYPE_STORAGE_IMAGE, VK_DESCRIPTOR_TYPE_UNIFORM_TEXEL_BUFFER, VK_DESCRIPTOR_TYPE_STORAGE_TEXEL_BUFFER, VK_DESCRIPTOR_TYPE_UNIFORM_BUFFER, VK_DESCRIPTOR_TYPE_STORAGE_BUFFER};
    auto kind = [](const string& k) { return k == "ubo" ? VK_DESCRIPTOR_TYPE_UNIFORM_BUFFER : k == "ssbo" ? VK_DESCRIPTOR_TYPE_STORAGE_BUFFER : k == "sampler" ? VK_DESCRIPTOR_TYPE_SAMPLER : k == "as" ? VK_DESCRIPTOR_TYPE_ACCELERATION_STRUCTURE_KHR : k == "tex" ? VK_DESCRIPTOR_TYPE_SAMPLED_IMAGE : k == "rwtex" ? VK_DESCRIPTOR_TYPE_STORAGE_IMAGE : VK_DESCRIPTOR_TYPE_MUTABLE_EXT; };
    uint32_t sets = 0; for (auto& b : binds) sets = max(sets, b.set + 1); vector<VkDescriptorSetLayout> sl(sets);
    for (uint32_t i = 0; i < sets; i++) { vector<VkDescriptorSetLayoutBinding> lb; vector<VkMutableDescriptorTypeListEXT> ml; vector<VkDescriptorBindingFlags> bf;
        for (auto& b : binds) if (b.set == i) { VkDescriptorSetLayoutBinding l{}; l.binding = b.binding; l.descriptorType = kind(b.kind); l.descriptorCount = b.count; l.stageFlags = VK_SHADER_STAGE_COMPUTE_BIT; lb.push_back(l); VkMutableDescriptorTypeListEXT m{}; if (b.kind == "heap") { m.descriptorTypeCount = mt.size(); m.pDescriptorTypes = mt.data(); } ml.push_back(m); bf.push_back(VK_DESCRIPTOR_BINDING_PARTIALLY_BOUND_BIT | (b.kind == "as" || b.kind == "ubo" ? 0 : VK_DESCRIPTOR_BINDING_UPDATE_AFTER_BIND_BIT)); }
        VkMutableDescriptorTypeCreateInfoEXT mi{VK_STRUCTURE_TYPE_MUTABLE_DESCRIPTOR_TYPE_CREATE_INFO_EXT}; mi.mutableDescriptorTypeListCount = ml.size(); mi.pMutableDescriptorTypeLists = ml.data();
        VkDescriptorSetLayoutBindingFlagsCreateInfo fi{VK_STRUCTURE_TYPE_DESCRIPTOR_SET_LAYOUT_BINDING_FLAGS_CREATE_INFO, &mi}; fi.bindingCount = bf.size(); fi.pBindingFlags = bf.data();
        VkDescriptorSetLayoutCreateInfo lc{VK_STRUCTURE_TYPE_DESCRIPTOR_SET_LAYOUT_CREATE_INFO, &fi}; lc.flags = VK_DESCRIPTOR_SET_LAYOUT_CREATE_UPDATE_AFTER_BIND_POOL_BIT; lc.bindingCount = lb.size(); lc.pBindings = lb.data(); CK(vkCreateDescriptorSetLayout(dev, &lc, 0, &sl[i])); }
    VkPipelineLayoutCreateInfo plc{VK_STRUCTURE_TYPE_PIPELINE_LAYOUT_CREATE_INFO}; plc.setLayoutCount = sets; plc.pSetLayouts = sl.data(); VkPipelineLayout pl; CK(vkCreatePipelineLayout(dev, &plc, 0, &pl));
    auto code = slurp(spv); VkShaderModuleCreateInfo mc{VK_STRUCTURE_TYPE_SHADER_MODULE_CREATE_INFO}; mc.codeSize = code.size(); mc.pCode = (const uint32_t*)code.data(); VkShaderModule sm; CK(vkCreateShaderModule(dev, &mc, 0, &sm));
    VkPipelineShaderStageRequiredSubgroupSizeCreateInfo ss{VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_REQUIRED_SUBGROUP_SIZE_CREATE_INFO}; ss.requiredSubgroupSize = wave;
    VkComputePipelineCreateInfo cc{VK_STRUCTURE_TYPE_COMPUTE_PIPELINE_CREATE_INFO}; cc.stage = {VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO, wave ? &ss : 0, 0, VK_SHADER_STAGE_COMPUTE_BIT, sm, "main", 0}; cc.layout = pl; if (stats) cc.flags = VK_PIPELINE_CREATE_CAPTURE_STATISTICS_BIT_KHR | VK_PIPELINE_CREATE_CAPTURE_INTERNAL_REPRESENTATIONS_BIT_KHR;
    VkPipeline pipe; CK(vkCreateComputePipelines(dev, 0, 1, &cc, 0, &pipe));
    if (stats) {
        auto P = (PFN_vkGetPipelineExecutablePropertiesKHR)vkGetDeviceProcAddr(dev, "vkGetPipelineExecutablePropertiesKHR"); auto S = (PFN_vkGetPipelineExecutableStatisticsKHR)vkGetDeviceProcAddr(dev, "vkGetPipelineExecutableStatisticsKHR"); auto I = (PFN_vkGetPipelineExecutableInternalRepresentationsKHR)vkGetDeviceProcAddr(dev, "vkGetPipelineExecutableInternalRepresentationsKHR");
        VkPipelineInfoKHR pi{VK_STRUCTURE_TYPE_PIPELINE_INFO_KHR, 0, pipe}; uint32_t c = 0; P(dev, &pi, &c, 0); vector<VkPipelineExecutablePropertiesKHR> pr(c, {VK_STRUCTURE_TYPE_PIPELINE_EXECUTABLE_PROPERTIES_KHR}); P(dev, &pi, &c, pr.data());
        for (uint32_t i = 0; i < c; i++) { printf("executable %s subgroup %u\n", pr[i].name, pr[i].subgroupSize); VkPipelineExecutableInfoKHR ei{VK_STRUCTURE_TYPE_PIPELINE_EXECUTABLE_INFO_KHR, 0, pipe, i};
            if (mode == "stats") { uint32_t k = 0; S(dev, &ei, &k, 0); vector<VkPipelineExecutableStatisticKHR> st(k, {VK_STRUCTURE_TYPE_PIPELINE_EXECUTABLE_STATISTIC_KHR}); S(dev, &ei, &k, st.data()); for (auto& x : st) { printf("%s = ", x.name); if (x.format == VK_PIPELINE_EXECUTABLE_STATISTIC_FORMAT_FLOAT64_KHR) printf("%g\n", x.value.f64); else printf("%llu\n", (unsigned long long)x.value.u64); } }
            else { uint32_t k = 0; I(dev, &ei, &k, 0); vector<VkPipelineExecutableInternalRepresentationKHR> ir(k, {VK_STRUCTURE_TYPE_PIPELINE_EXECUTABLE_INTERNAL_REPRESENTATION_KHR}); I(dev, &ei, &k, ir.data()); vector<vector<char>> t(k); for (uint32_t j = 0; j < k; j++) { t[j].resize(ir[j].dataSize); ir[j].pData = t[j].data(); } I(dev, &ei, &k, ir.data()); for (uint32_t j = 0; j < k; j++) if (strstr(ir[j].name, "ssembly")) printf("== %s\n%s\n", ir[j].name, t[j].data()); } }
        fflush(stdout); _Exit(0); }
    VkDescriptorPoolSize ps[6] = {{VK_DESCRIPTOR_TYPE_MUTABLE_EXT, 1100000}, {VK_DESCRIPTOR_TYPE_SAMPLER, 4200}, {VK_DESCRIPTOR_TYPE_UNIFORM_BUFFER, 64}, {VK_DESCRIPTOR_TYPE_STORAGE_BUFFER, 512}, {VK_DESCRIPTOR_TYPE_SAMPLED_IMAGE, 64}, {VK_DESCRIPTOR_TYPE_STORAGE_IMAGE, 64}};
    VkMutableDescriptorTypeListEXT pl0[6] = {{(uint32_t)mt.size(), mt.data()}}; VkMutableDescriptorTypeCreateInfoEXT pmi{VK_STRUCTURE_TYPE_MUTABLE_DESCRIPTOR_TYPE_CREATE_INFO_EXT}; pmi.mutableDescriptorTypeListCount = 6; pmi.pMutableDescriptorTypeLists = pl0;
    VkDescriptorPoolCreateInfo pc{VK_STRUCTURE_TYPE_DESCRIPTOR_POOL_CREATE_INFO, &pmi}; pc.flags = VK_DESCRIPTOR_POOL_CREATE_UPDATE_AFTER_BIND_BIT; pc.maxSets = sets; pc.poolSizeCount = 6; pc.pPoolSizes = ps; VkDescriptorPool pool; CK(vkCreateDescriptorPool(dev, &pc, 0, &pool));
    vector<VkDescriptorSet> ds(sets); VkDescriptorSetAllocateInfo da{VK_STRUCTURE_TYPE_DESCRIPTOR_SET_ALLOCATE_INFO}; da.descriptorPool = pool; da.descriptorSetCount = sets; da.pSetLayouts = sl.data(); CK(vkAllocateDescriptorSets(dev, &da, ds.data()));
    auto find = [&](const string& n) -> Res& { auto i = res.find(n); if (i == res.end()) { fprintf(stderr, "no resource %s\n", n.c_str()); exit(2); } return i->second; };
    auto sampler = [&](int filter, int addr, int cmp) { VkSamplerCreateInfo c{VK_STRUCTURE_TYPE_SAMPLER_CREATE_INFO}; c.magFilter = c.minFilter = filter ? VK_FILTER_LINEAR : VK_FILTER_NEAREST; c.mipmapMode = filter ? VK_SAMPLER_MIPMAP_MODE_LINEAR : VK_SAMPLER_MIPMAP_MODE_NEAREST; c.addressModeU = c.addressModeV = c.addressModeW = (VkSamplerAddressMode)addr; c.maxLod = 16; if (cmp >= 0) { c.compareEnable = 1; c.compareOp = (VkCompareOp)cmp; } VkSampler s; CK(vkCreateSampler(dev, &c, 0, &s)); return s; };
    for (auto& r : roots) { bool used = false; string kd; for (auto& b : binds) if (b.set == r.set && b.binding == r.binding) { used = true; kd = b.kind; } if (!used) continue; Res& b = find(r.res); VkDescriptorBufferInfo bi{b.buf, 0, VK_WHOLE_SIZE}; VkWriteDescriptorSet w{VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET}; w.dstSet = ds[r.set]; w.dstBinding = r.binding; w.descriptorCount = 1; w.descriptorType = kind(kd); w.pBufferInfo = &bi; vkUpdateDescriptorSets(dev, 1, &w, 0, 0); }
    for (auto& r : rootS) { bool used = false; for (auto& b : binds) used |= b.set == r.set && b.binding == r.binding; if (!used) continue; VkDescriptorImageInfo ii{sampler(r.filter, r.addr, r.cmp)}; VkWriteDescriptorSet w{VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET}; w.dstSet = ds[r.set]; w.dstBinding = r.binding; w.descriptorCount = 1; w.descriptorType = VK_DESCRIPTOR_TYPE_SAMPLER; w.pImageInfo = &ii; vkUpdateDescriptorSets(dev, 1, &w, 0, 0); }
    int heapSet = -1, heapBind = 0, sampSet = -1, sampBind = 0; for (auto& b : binds) { if (b.kind == "heap") { heapSet = b.set; heapBind = b.binding; } if (b.kind == "sampler" && b.count > 1) { sampSet = b.set; sampBind = b.binding; } }
    for (auto& s : heapS) if (sampSet >= 0) { VkDescriptorImageInfo ii{sampler(s.filter, s.addr, s.cmp)}; VkWriteDescriptorSet w{VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET}; w.dstSet = ds[sampSet]; w.dstBinding = sampBind; w.dstArrayElement = s.slot; w.descriptorCount = 1; w.descriptorType = VK_DESCRIPTOR_TYPE_SAMPLER; w.pImageInfo = &ii; vkUpdateDescriptorSets(dev, 1, &w, 0, 0); }
    // view <slot> <res> raw <offset> | typed|rwtyped <format> | srv|uav <dim 2d|2da|3d|cube|cubea> <first mip> [format]
    for (auto& v : views) if (heapSet >= 0) { VkWriteDescriptorSet w{VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET}; w.dstSet = ds[heapSet]; w.dstBinding = heapBind; w.dstArrayElement = v.slot; w.descriptorCount = 1; VkDescriptorBufferInfo bi; VkBufferView bv; VkDescriptorImageInfo ii{};
        if (v.res == "null") { ii.imageLayout = VK_IMAGE_LAYOUT_GENERAL; w.descriptorType = v.kind == "uav" ? VK_DESCRIPTOR_TYPE_STORAGE_IMAGE : v.kind == "raw" ? VK_DESCRIPTOR_TYPE_STORAGE_BUFFER : VK_DESCRIPTOR_TYPE_SAMPLED_IMAGE; bi = {0, 0, VK_WHOLE_SIZE}; w.pBufferInfo = &bi; w.pImageInfo = &ii; vkUpdateDescriptorSets(dev, 1, &w, 0, 0); continue; }
        Res& r = find(v.res);
        if (v.kind == "raw") { bi = {r.buf, v.a.empty() ? 0 : stoull(v.a), VK_WHOLE_SIZE}; w.descriptorType = VK_DESCRIPTOR_TYPE_STORAGE_BUFFER; w.pBufferInfo = &bi; }
        else if (v.kind == "typed" || v.kind == "rwtyped") { VkBufferViewCreateInfo c{VK_STRUCTURE_TYPE_BUFFER_VIEW_CREATE_INFO}; c.buffer = r.buf; c.format = (VkFormat)stoi(v.a); c.range = VK_WHOLE_SIZE; CK(vkCreateBufferView(dev, &c, 0, &bv)); w.descriptorType = v.kind == "typed" ? VK_DESCRIPTOR_TYPE_UNIFORM_TEXEL_BUFFER : VK_DESCRIPTOR_TYPE_STORAGE_TEXEL_BUFFER; w.pTexelBufferView = &bv; }
        else { bool uav = v.kind == "uav"; VkImageViewCreateInfo c{VK_STRUCTURE_TYPE_IMAGE_VIEW_CREATE_INFO}; c.image = r.img; c.format = v.c.empty() ? r.fmt : (VkFormat)stoi(v.c); uint32_t m = v.b.empty() ? 0 : stoul(v.b); c.viewType = v.a == "3d" ? VK_IMAGE_VIEW_TYPE_3D : v.a == "2da" ? VK_IMAGE_VIEW_TYPE_2D_ARRAY : v.a == "cube" ? VK_IMAGE_VIEW_TYPE_CUBE : v.a == "cubea" ? VK_IMAGE_VIEW_TYPE_CUBE_ARRAY : VK_IMAGE_VIEW_TYPE_2D;
            c.subresourceRange = {VK_IMAGE_ASPECT_COLOR_BIT, m, uav ? 1 : r.mips - m, 0, c.viewType == VK_IMAGE_VIEW_TYPE_2D ? 1u : r.layers}; CK(vkCreateImageView(dev, &c, 0, &ii.imageView)); ii.imageLayout = VK_IMAGE_LAYOUT_GENERAL; w.descriptorType = uav ? VK_DESCRIPTOR_TYPE_STORAGE_IMAGE : VK_DESCRIPTOR_TYPE_SAMPLED_IMAGE; w.pImageInfo = &ii; }
        vkUpdateDescriptorSets(dev, 1, &w, 0, 0); }
    VkCommandPoolCreateInfo cp{VK_STRUCTURE_TYPE_COMMAND_POOL_CREATE_INFO}; VkCommandPool cpool; CK(vkCreateCommandPool(dev, &cp, 0, &cpool)); VkCommandBufferAllocateInfo ca{VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO}; ca.commandPool = cpool; ca.commandBufferCount = 1; VkCommandBuffer cb; CK(vkAllocateCommandBuffers(dev, &ca, &cb));
    VkCommandBufferBeginInfo bi{VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO}; CK(vkBeginCommandBuffer(cb, &bi));
    auto barrier = [&] { VkMemoryBarrier m{VK_STRUCTURE_TYPE_MEMORY_BARRIER, 0, VK_ACCESS_MEMORY_WRITE_BIT, VK_ACCESS_MEMORY_READ_BIT | VK_ACCESS_MEMORY_WRITE_BIT}; vkCmdPipelineBarrier(cb, VK_PIPELINE_STAGE_ALL_COMMANDS_BIT, VK_PIPELINE_STAGE_ALL_COMMANDS_BIT, 0, 1, &m, 0, 0, 0, 0); };
    for (auto& [nm, r] : res) if (r.image) { VkImageMemoryBarrier b{VK_STRUCTURE_TYPE_IMAGE_MEMORY_BARRIER}; b.dstAccessMask = VK_ACCESS_MEMORY_WRITE_BIT | VK_ACCESS_MEMORY_READ_BIT; b.newLayout = VK_IMAGE_LAYOUT_GENERAL; b.image = r.img; b.subresourceRange = {VK_IMAGE_ASPECT_COLOR_BIT, 0, r.mips, 0, r.layers}; vkCmdPipelineBarrier(cb, VK_PIPELINE_STAGE_ALL_COMMANDS_BIT, VK_PIPELINE_STAGE_ALL_COMMANDS_BIT, 0, 0, 0, 0, 0, 1, &b); auto c = copies(r); vkCmdCopyBufferToImage(cb, r.staging, r.img, VK_IMAGE_LAYOUT_GENERAL, c.size(), c.data()); }
    barrier(); vkCmdBindPipeline(cb, VK_PIPELINE_BIND_POINT_COMPUTE, pipe); vkCmdBindDescriptorSets(cb, VK_PIPELINE_BIND_POINT_COMPUTE, pl, 0, sets, ds.data(), 0, 0); for (auto& d : disp) { vkCmdDispatch(cb, d[0], d[1], d[2]); barrier(); }
    for (auto& d : dumps) { Res& r = find(d.res); if (r.image) { auto c = copies(r); vkCmdCopyImageToBuffer(cb, r.img, VK_IMAGE_LAYOUT_GENERAL, r.staging, c.size(), c.data()); } }
    barrier(); CK(vkEndCommandBuffer(cb)); VkSubmitInfo si{VK_STRUCTURE_TYPE_SUBMIT_INFO}; si.commandBufferCount = 1; si.pCommandBuffers = &cb; CK(vkQueueSubmit(queue, 1, &si, 0)); CK(vkQueueWaitIdle(queue));
    for (auto& d : dumps) { Res& r = find(d.res); ofstream f(d.path, ios::binary); f.write((char*)(r.image ? r.smap : r.map), r.size); }
    fflush(stdout); _Exit(0);
}
