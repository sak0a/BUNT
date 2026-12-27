// Vulkan harness for this directory. Two uses, both offline:
//   vk compile dir a.spv ...        RADV null hardware. Compiles, never executes. "@@ path" on stderr before each
//                                   shader. dir/N.cache holds the driver's binary, for the branch targets that
//                                   its LLVM listing leaves out
//   vk run shader.spv case.txt ...  a CPU ICD (lavapipe). Executes each case and writes its images
// The layout serves loop.hlsl and the public class 4 file as dxc -fvk-bind-resource-heap 0 2 -fvk-s-shift 10 0 binds
// them: push constants for b0, storage buffers at set 1 bindings 252/253, samplers at set 0 bindings 10-16, and one
// array of mutable descriptors at set 2 for ResourceDescriptorHeap.
#include <sys/mman.h>
#include <unistd.h>
#include <vulkan/vulkan.h>

#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <fstream>
#include <sstream>
#include <string>
#include <vector>

[[noreturn]] static void fail(const std::string& why) {
    std::fprintf(stderr, "vk: %s\n", why.c_str());
    std::exit(1);
}
static void require(bool ok, const std::string& why) {
    if (!ok) fail(why);
}
#define VK(call) require((call) == VK_SUCCESS, #call)

constexpr uint32_t HEAP = 1024;  // descriptors in the run layout. Cases stay below it
using Bytes = std::vector<char>;

static Bytes read_file(const std::string& path) {
    std::ifstream in(path, std::ios::binary | std::ios::ate);
    require(bool(in), "cannot read " + path);
    Bytes data(static_cast<size_t>(in.tellg()));
    in.seekg(0);
    in.read(data.data(), static_cast<std::streamsize>(data.size()));
    return data;
}

static VkPhysicalDevice gpu;
static VkDevice dev;
static uint32_t family;
static VkDescriptorSetLayout sets[3];
static VkPipelineLayout layout;

static uint32_t memory_type(uint32_t bits, VkMemoryPropertyFlags want) {
    VkPhysicalDeviceMemoryProperties mem;
    vkGetPhysicalDeviceMemoryProperties(gpu, &mem);
    for (uint32_t i = 0; i < mem.memoryTypeCount; ++i)
        if ((bits >> i & 1) && (mem.memoryTypes[i].propertyFlags & want) == want) return i;
    fail("no memory type");
}

struct Buffer {
    VkBuffer buffer;
    VkDeviceMemory memory;
    char* cpu;
    VkDeviceSize size;
};

// With `window` the descriptor covers window bytes, but the pages after the data are not readable, so any
// read there kills the process even if nothing uses the value.
static Buffer make_buffer(const Bytes& data, VkDeviceSize window = 0) {
    Buffer b{};
    const VkDeviceSize page = static_cast<VkDeviceSize>(sysconf(_SC_PAGESIZE));
    b.size = window ? window : data.size();
    require(b.size > 0, "empty buffer");
    VkExternalMemoryBufferCreateInfo external{VK_STRUCTURE_TYPE_EXTERNAL_MEMORY_BUFFER_CREATE_INFO};
    external.handleTypes = VK_EXTERNAL_MEMORY_HANDLE_TYPE_HOST_ALLOCATION_BIT_EXT;
    VkBufferCreateInfo info{VK_STRUCTURE_TYPE_BUFFER_CREATE_INFO};
    if (window) info.pNext = &external;
    info.size = b.size;
    info.usage = VK_BUFFER_USAGE_STORAGE_BUFFER_BIT | VK_BUFFER_USAGE_UNIFORM_TEXEL_BUFFER_BIT |
                 VK_BUFFER_USAGE_TRANSFER_SRC_BIT | VK_BUFFER_USAGE_TRANSFER_DST_BIT;
    VK(vkCreateBuffer(dev, &info, nullptr, &b.buffer));
    VkMemoryRequirements req;
    vkGetBufferMemoryRequirements(dev, b.buffer, &req);
    VkMemoryAllocateInfo alloc{VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO};
    alloc.allocationSize = req.size;
    VkImportMemoryHostPointerInfoEXT import{VK_STRUCTURE_TYPE_IMPORT_MEMORY_HOST_POINTER_INFO_EXT};
    if (window) {
        const VkDeviceSize valid = (data.size() + page - 1) / page * page;
        const VkDeviceSize total = (req.size + page - 1) / page * page;
        require(valid < total, "guard window too small");
        void* base = mmap(nullptr, total, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
        require(base != MAP_FAILED, "mmap");
        std::memcpy(base, data.data(), data.size());
        import.handleType = VK_EXTERNAL_MEMORY_HANDLE_TYPE_HOST_ALLOCATION_BIT_EXT;
        import.pHostPointer = base;
        alloc.allocationSize = total;
        alloc.pNext = &import;
        auto query = reinterpret_cast<PFN_vkGetMemoryHostPointerPropertiesEXT>(
            vkGetDeviceProcAddr(dev, "vkGetMemoryHostPointerPropertiesEXT"));
        VkMemoryHostPointerPropertiesEXT host{VK_STRUCTURE_TYPE_MEMORY_HOST_POINTER_PROPERTIES_EXT};
        VK(query(dev, import.handleType, base, &host));
        alloc.memoryTypeIndex = memory_type(req.memoryTypeBits & host.memoryTypeBits, 0);
        VK(vkAllocateMemory(dev, &alloc, nullptr, &b.memory));
        VK(vkBindBufferMemory(dev, b.buffer, b.memory, 0));
        require(mprotect(static_cast<char*>(base) + valid, total - valid, PROT_NONE) == 0, "mprotect");
        b.cpu = static_cast<char*>(base);
        return b;
    }
    alloc.memoryTypeIndex = memory_type(req.memoryTypeBits, VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT |
                                                                VK_MEMORY_PROPERTY_HOST_COHERENT_BIT);
    VK(vkAllocateMemory(dev, &alloc, nullptr, &b.memory));
    VK(vkBindBufferMemory(dev, b.buffer, b.memory, 0));
    VK(vkMapMemory(dev, b.memory, 0, VK_WHOLE_SIZE, 0, reinterpret_cast<void**>(&b.cpu)));
    std::memcpy(b.cpu, data.data(), data.size());
    return b;
}

struct Image {
    VkImage image;
    VkImageView view;
    Buffer staging;
    VkExtent3D size;
    std::string out;  // written back here after the dispatch if not empty
};

static VkFormat format_of(const std::string& name) {
    if (name == "rgba32f") return VK_FORMAT_R32G32B32A32_SFLOAT;
    if (name == "rg32ui") return VK_FORMAT_R32G32_UINT;
    if (name == "r32ui") return VK_FORMAT_R32_UINT;
    if (name == "r32f") return VK_FORMAT_R32_SFLOAT;
    if (name == "d32f") return VK_FORMAT_D32_SFLOAT;
    fail("unknown format " + name);
}

static VkCommandPool pool;
static VkQueue queue;

template <typename F>
static void submit(F record) {
    VkCommandBufferAllocateInfo info{VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO};
    info.commandPool = pool;
    info.commandBufferCount = 1;
    VkCommandBuffer cmd;
    VK(vkAllocateCommandBuffers(dev, &info, &cmd));
    VkCommandBufferBeginInfo begin{VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO};
    VK(vkBeginCommandBuffer(cmd, &begin));
    record(cmd);
    VK(vkEndCommandBuffer(cmd));
    VkSubmitInfo send{VK_STRUCTURE_TYPE_SUBMIT_INFO};
    send.commandBufferCount = 1;
    send.pCommandBuffers = &cmd;
    VK(vkQueueSubmit(queue, 1, &send, VK_NULL_HANDLE));
    VK(vkQueueWaitIdle(queue));
    vkFreeCommandBuffers(dev, pool, 1, &cmd);
}

static void whole_barrier(VkCommandBuffer cmd) {
    VkMemoryBarrier all{VK_STRUCTURE_TYPE_MEMORY_BARRIER};
    all.srcAccessMask = all.dstAccessMask = VK_ACCESS_MEMORY_READ_BIT | VK_ACCESS_MEMORY_WRITE_BIT;
    vkCmdPipelineBarrier(cmd, VK_PIPELINE_STAGE_ALL_COMMANDS_BIT, VK_PIPELINE_STAGE_ALL_COMMANDS_BIT, 0, 1, &all, 0,
                         nullptr, 0, nullptr);
}

static Image make_image(const std::string& kind, const std::string& format, VkExtent3D size, uint32_t layers,
                        const Bytes& data) {
    Image im{};
    im.size = size;
    const bool volume = kind == "3d", line = kind == "1d", write = kind == "2d" || volume;
    VkImageCreateInfo info{VK_STRUCTURE_TYPE_IMAGE_CREATE_INFO};
    info.imageType = volume ? VK_IMAGE_TYPE_3D : line ? VK_IMAGE_TYPE_1D : VK_IMAGE_TYPE_2D;
    info.format = format_of(format);
    info.extent = size;
    info.mipLevels = 1;
    info.arrayLayers = layers;
    info.samples = VK_SAMPLE_COUNT_1_BIT;
    const bool depth = info.format == VK_FORMAT_D32_SFLOAT;
    info.usage = VK_IMAGE_USAGE_SAMPLED_BIT | VK_IMAGE_USAGE_TRANSFER_SRC_BIT | VK_IMAGE_USAGE_TRANSFER_DST_BIT |
                 (write && !depth ? VK_IMAGE_USAGE_STORAGE_BIT : 0);
    VK(vkCreateImage(dev, &info, nullptr, &im.image));
    VkMemoryRequirements req;
    vkGetImageMemoryRequirements(dev, im.image, &req);
    VkMemoryAllocateInfo alloc{VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO};
    alloc.allocationSize = req.size;
    alloc.memoryTypeIndex = memory_type(req.memoryTypeBits, 0);
    VkDeviceMemory memory;
    VK(vkAllocateMemory(dev, &alloc, nullptr, &memory));
    VK(vkBindImageMemory(dev, im.image, memory, 0));
    const VkImageAspectFlags aspect = depth ? VK_IMAGE_ASPECT_DEPTH_BIT : VK_IMAGE_ASPECT_COLOR_BIT;
    VkImageViewCreateInfo view{VK_STRUCTURE_TYPE_IMAGE_VIEW_CREATE_INFO};
    view.image = im.image;
    view.viewType = volume ? VK_IMAGE_VIEW_TYPE_3D : line ? VK_IMAGE_VIEW_TYPE_1D
                    : kind == "2darr"              ? VK_IMAGE_VIEW_TYPE_2D_ARRAY : VK_IMAGE_VIEW_TYPE_2D;
    view.format = info.format;
    view.subresourceRange = {aspect, 0, 1, 0, layers};
    VK(vkCreateImageView(dev, &view, nullptr, &im.view));
    im.staging = make_buffer(data);
    submit([&](VkCommandBuffer cmd) {
        VkImageMemoryBarrier to{VK_STRUCTURE_TYPE_IMAGE_MEMORY_BARRIER};
        to.dstAccessMask = VK_ACCESS_MEMORY_READ_BIT | VK_ACCESS_MEMORY_WRITE_BIT;
        to.newLayout = VK_IMAGE_LAYOUT_GENERAL;
        to.image = im.image;
        to.subresourceRange = view.subresourceRange;
        vkCmdPipelineBarrier(cmd, VK_PIPELINE_STAGE_ALL_COMMANDS_BIT, VK_PIPELINE_STAGE_ALL_COMMANDS_BIT, 0, 0,
                             nullptr, 0, nullptr, 1, &to);
        VkBufferImageCopy copy{};
        copy.imageSubresource = {aspect, 0, 0, layers};
        copy.imageExtent = size;
        vkCmdCopyBufferToImage(cmd, im.staging.buffer, im.image, VK_IMAGE_LAYOUT_GENERAL, 1, &copy);
        whole_barrier(cmd);
    });
    return im;
}

static void start(bool run) {
    VkApplicationInfo app{VK_STRUCTURE_TYPE_APPLICATION_INFO};
    app.apiVersion = VK_API_VERSION_1_3;
    VkInstanceCreateInfo create{VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO};
    create.pApplicationInfo = &app;
    VkInstance instance;
    VK(vkCreateInstance(&create, nullptr, &instance));
    uint32_t count = 1;
    VK(vkEnumeratePhysicalDevices(instance, &count, &gpu));
    require(count == 1, "select one ICD");
    VkPhysicalDeviceProperties props;
    vkGetPhysicalDeviceProperties(gpu, &props);
    // Refuse anything that is not the null device or the CPU device: this kit never runs on a GPU.
    require(run ? props.deviceType == VK_PHYSICAL_DEVICE_TYPE_CPU
                : std::strstr(props.deviceName, "Null hardware (RADV ") != nullptr,
            std::string("wrong device ") + props.deviceName);
    std::fprintf(stderr, "@device %s\n", props.deviceName);
    vkGetPhysicalDeviceQueueFamilyProperties(gpu, &count, nullptr);
    std::vector<VkQueueFamilyProperties> families(count);
    vkGetPhysicalDeviceQueueFamilyProperties(gpu, &count, families.data());
    while (family < count && !(families[family].queueFlags & VK_QUEUE_COMPUTE_BIT)) ++family;
    require(family < count, "no compute queue");

    float priority = 1;
    VkDeviceQueueCreateInfo q{VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO};
    q.queueFamilyIndex = family;
    q.queueCount = 1;
    q.pQueuePriorities = &priority;
    VkPhysicalDeviceMutableDescriptorTypeFeaturesEXT mutable_{
        VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_MUTABLE_DESCRIPTOR_TYPE_FEATURES_EXT};
    VkPhysicalDeviceVulkan13Features v13{VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VULKAN_1_3_FEATURES};
    v13.pNext = &mutable_;
    VkPhysicalDeviceVulkan12Features v12{VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VULKAN_1_2_FEATURES};
    v12.pNext = &v13;
    VkPhysicalDeviceFeatures2 all{VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_FEATURES_2};
    all.pNext = &v12;
    vkGetPhysicalDeviceFeatures2(gpu, &all);
    require(mutable_.mutableDescriptorType && v12.runtimeDescriptorArray && v13.subgroupSizeControl, "features");
    std::vector<const char*> ext{VK_EXT_MUTABLE_DESCRIPTOR_TYPE_EXTENSION_NAME};
    if (run) ext.push_back(VK_EXT_EXTERNAL_MEMORY_HOST_EXTENSION_NAME);
    VkDeviceCreateInfo d{VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO};
    d.pNext = &all;
    d.queueCreateInfoCount = 1;
    d.pQueueCreateInfos = &q;
    d.enabledExtensionCount = static_cast<uint32_t>(ext.size());
    d.ppEnabledExtensionNames = ext.data();
    VK(vkCreateDevice(gpu, &d, nullptr, &dev));
    vkGetDeviceQueue(dev, family, 0, &queue);
    VkCommandPoolCreateInfo p{VK_STRUCTURE_TYPE_COMMAND_POOL_CREATE_INFO};
    p.queueFamilyIndex = family;
    VK(vkCreateCommandPool(dev, &p, nullptr, &pool));

    std::vector<VkDescriptorSetLayoutBinding> bind;
    for (uint32_t i = 10; i < 17; ++i)
        bind.push_back({i, VK_DESCRIPTOR_TYPE_SAMPLER, 1, VK_SHADER_STAGE_COMPUTE_BIT, nullptr});
    VkDescriptorSetLayoutCreateInfo set{VK_STRUCTURE_TYPE_DESCRIPTOR_SET_LAYOUT_CREATE_INFO};
    set.bindingCount = static_cast<uint32_t>(bind.size());
    set.pBindings = bind.data();
    VK(vkCreateDescriptorSetLayout(dev, &set, nullptr, &sets[0]));
    bind = {{252, VK_DESCRIPTOR_TYPE_STORAGE_BUFFER, 1, VK_SHADER_STAGE_COMPUTE_BIT, nullptr},
            {253, VK_DESCRIPTOR_TYPE_STORAGE_BUFFER, 1, VK_SHADER_STAGE_COMPUTE_BIT, nullptr}};
    set.bindingCount = 2;
    set.pBindings = bind.data();
    VK(vkCreateDescriptorSetLayout(dev, &set, nullptr, &sets[1]));
    const VkDescriptorType kinds[] = {VK_DESCRIPTOR_TYPE_SAMPLED_IMAGE, VK_DESCRIPTOR_TYPE_STORAGE_IMAGE,
                                      VK_DESCRIPTOR_TYPE_UNIFORM_TEXEL_BUFFER, VK_DESCRIPTOR_TYPE_STORAGE_BUFFER};
    VkMutableDescriptorTypeListEXT list{4, kinds};
    VkMutableDescriptorTypeCreateInfoEXT lists{VK_STRUCTURE_TYPE_MUTABLE_DESCRIPTOR_TYPE_CREATE_INFO_EXT};
    lists.mutableDescriptorTypeListCount = 1;
    lists.pMutableDescriptorTypeLists = &list;
    const VkDescriptorBindingFlags flag = VK_DESCRIPTOR_BINDING_PARTIALLY_BOUND_BIT;
    VkDescriptorSetLayoutBindingFlagsCreateInfo flags{
        VK_STRUCTURE_TYPE_DESCRIPTOR_SET_LAYOUT_BINDING_FLAGS_CREATE_INFO};
    flags.pNext = &lists;
    flags.bindingCount = 1;
    flags.pBindingFlags = &flag;
    bind = {{0, VK_DESCRIPTOR_TYPE_MUTABLE_EXT, HEAP, VK_SHADER_STAGE_COMPUTE_BIT, nullptr}};
    set.pNext = &flags;
    set.bindingCount = 1;
    set.pBindings = bind.data();
    VK(vkCreateDescriptorSetLayout(dev, &set, nullptr, &sets[2]));
    VkPushConstantRange push{VK_SHADER_STAGE_COMPUTE_BIT, 0, 32};
    VkPipelineLayoutCreateInfo l{VK_STRUCTURE_TYPE_PIPELINE_LAYOUT_CREATE_INFO};
    l.setLayoutCount = 3;
    l.pSetLayouts = sets;
    l.pushConstantRangeCount = 1;
    l.pPushConstantRanges = &push;
    VK(vkCreatePipelineLayout(dev, &l, nullptr, &layout));
}

static VkPipeline make_pipeline(const std::string& path, bool wave32, VkPipelineCache cache) {
    const Bytes code = read_file(path);
    VkShaderModuleCreateInfo m{VK_STRUCTURE_TYPE_SHADER_MODULE_CREATE_INFO};
    m.codeSize = code.size();
    m.pCode = reinterpret_cast<const uint32_t*>(code.data());
    VkShaderModule module;
    VK(vkCreateShaderModule(dev, &m, nullptr, &module));
    // The translator declares WaveSize(32) for a 32 lane group on AMD. The compile path asks for the same.
    VkPipelineShaderStageRequiredSubgroupSizeCreateInfo wave{
        VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_REQUIRED_SUBGROUP_SIZE_CREATE_INFO};
    wave.requiredSubgroupSize = 32;
    VkComputePipelineCreateInfo c{VK_STRUCTURE_TYPE_COMPUTE_PIPELINE_CREATE_INFO};
    c.layout = layout;
    c.stage.sType = VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO;
    c.stage.pNext = wave32 ? &wave : nullptr;
    c.stage.stage = VK_SHADER_STAGE_COMPUTE_BIT;
    c.stage.module = module;
    c.stage.pName = "main";
    VkPipeline p;
    VK(vkCreateComputePipelines(dev, cache, 1, &c, nullptr, &p));
    vkDestroyShaderModule(dev, module, nullptr);
    return p;
}

// Case file, one record a line:
//   push w0 .. w7                                       root constants
//   list 252|253 file                                   root buffer
//   raw slot file [window]                              raw buffer view, window: see make_buffer
//   texel slot format file                              typed buffer view
//   sampled|storage slot 1d|2d|2darr|3d format w h d layers file [out]
//   dispatch x y z
static void run_case(VkPipeline pipeline, const std::string& path) {
    VkDescriptorPoolSize sizes[] = {{VK_DESCRIPTOR_TYPE_SAMPLER, 7},
                                    {VK_DESCRIPTOR_TYPE_STORAGE_BUFFER, 2},
                                    {VK_DESCRIPTOR_TYPE_MUTABLE_EXT, HEAP}};
    VkDescriptorPoolCreateInfo info{VK_STRUCTURE_TYPE_DESCRIPTOR_POOL_CREATE_INFO};
    info.maxSets = 3;
    info.poolSizeCount = 3;
    info.pPoolSizes = sizes;
    VkDescriptorPool descriptors;
    VK(vkCreateDescriptorPool(dev, &info, nullptr, &descriptors));
    VkDescriptorSetAllocateInfo alloc{VK_STRUCTURE_TYPE_DESCRIPTOR_SET_ALLOCATE_INFO};
    alloc.descriptorPool = descriptors;
    alloc.descriptorSetCount = 3;
    alloc.pSetLayouts = sets;
    VkDescriptorSet set[3];
    VK(vkAllocateDescriptorSets(dev, &alloc, set));
    auto write = [&](uint32_t s, uint32_t binding, uint32_t element, VkDescriptorType type,
                     const VkDescriptorBufferInfo* b, const VkDescriptorImageInfo* i, const VkBufferView* v) {
        VkWriteDescriptorSet w{VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET};
        w.dstSet = set[s];
        w.dstBinding = binding;
        w.dstArrayElement = element;
        w.descriptorCount = 1;
        w.descriptorType = type;
        w.pBufferInfo = b;
        w.pImageInfo = i;
        w.pTexelBufferView = v;
        vkUpdateDescriptorSets(dev, 1, &w, 0, nullptr);
    };
    for (uint32_t i = 0; i < 7; ++i) {
        VkSamplerCreateInfo s{VK_STRUCTURE_TYPE_SAMPLER_CREATE_INFO};
        s.magFilter = s.minFilter = i & 1 ? VK_FILTER_LINEAR : VK_FILTER_NEAREST;
        s.addressModeU = s.addressModeV = s.addressModeW =
            i & 2 ? VK_SAMPLER_ADDRESS_MODE_REPEAT : VK_SAMPLER_ADDRESS_MODE_CLAMP_TO_EDGE;
        s.compareEnable = i == 6;
        s.compareOp = VK_COMPARE_OP_LESS_OR_EQUAL;
        VkDescriptorImageInfo d{};
        VK(vkCreateSampler(dev, &s, nullptr, &d.sampler));
        write(0, 10 + i, 0, VK_DESCRIPTOR_TYPE_SAMPLER, nullptr, &d, nullptr);
    }
    uint32_t push[8]{}, groups[3]{};
    std::vector<Image> images;
    std::ifstream in(path);
    require(bool(in), "cannot read " + path);
    const std::string dir = path.substr(0, path.rfind('/') + 1);
    for (std::string line; std::getline(in, line);) {
        std::istringstream words(line);
        std::string op, file, format, kind, out;
        words >> op;
        uint32_t slot = 0;
        if (op.empty()) continue;
        if (op == "push") {
            for (uint32_t& v : push) words >> v;
        } else if (op == "dispatch") {
            words >> groups[0] >> groups[1] >> groups[2];
        } else if (op == "list" || op == "raw") {
            VkDeviceSize window = 0;
            words >> slot >> file;
            require(bool(words), line);
            words >> window;
            require(op == "list" || slot < HEAP, line);
            const Buffer b = make_buffer(read_file(dir + file), window);
            const VkDescriptorBufferInfo d{b.buffer, 0, b.size};
            if (op == "list") write(1, slot, 0, VK_DESCRIPTOR_TYPE_STORAGE_BUFFER, &d, nullptr, nullptr);
            else write(2, 0, slot, VK_DESCRIPTOR_TYPE_STORAGE_BUFFER, &d, nullptr, nullptr);
            continue;
        } else if (op == "texel") {
            words >> slot >> format >> file;
            const Buffer b = make_buffer(read_file(dir + file));
            VkBufferViewCreateInfo v{VK_STRUCTURE_TYPE_BUFFER_VIEW_CREATE_INFO};
            v.buffer = b.buffer;
            v.format = format_of(format);
            v.range = VK_WHOLE_SIZE;
            VkBufferView view;
            VK(vkCreateBufferView(dev, &v, nullptr, &view));
            write(2, 0, slot, VK_DESCRIPTOR_TYPE_UNIFORM_TEXEL_BUFFER, nullptr, nullptr, &view);
        } else if (op == "sampled" || op == "storage") {
            VkExtent3D size;
            uint32_t layers;
            words >> slot >> kind >> format >> size.width >> size.height >> size.depth >> layers >> file;
            require(bool(words), line);
            words >> out;
            images.push_back(make_image(kind, format, size, layers, read_file(dir + file)));
            images.back().out = out.empty() ? "" : dir + out;
            const VkDescriptorImageInfo d{VK_NULL_HANDLE, images.back().view, VK_IMAGE_LAYOUT_GENERAL};
            write(2, 0, slot, op == "sampled" ? VK_DESCRIPTOR_TYPE_SAMPLED_IMAGE : VK_DESCRIPTOR_TYPE_STORAGE_IMAGE,
                  nullptr, &d, nullptr);
            continue;
        } else {
            fail("bad record " + line);
        }
        require(bool(words), line);
    }
    submit([&](VkCommandBuffer cmd) {
        whole_barrier(cmd);
        vkCmdBindPipeline(cmd, VK_PIPELINE_BIND_POINT_COMPUTE, pipeline);
        vkCmdBindDescriptorSets(cmd, VK_PIPELINE_BIND_POINT_COMPUTE, layout, 0, 3, set, 0, nullptr);
        vkCmdPushConstants(cmd, layout, VK_SHADER_STAGE_COMPUTE_BIT, 0, 32, push);
        vkCmdDispatch(cmd, groups[0], groups[1], groups[2]);
        whole_barrier(cmd);
        for (const Image& im : images) {
            if (im.out.empty()) continue;
            VkBufferImageCopy copy{};
            copy.imageSubresource = {VK_IMAGE_ASPECT_COLOR_BIT, 0, 0, 1};
            copy.imageExtent = im.size;
            vkCmdCopyImageToBuffer(cmd, im.image, VK_IMAGE_LAYOUT_GENERAL, im.staging.buffer, 1, &copy);
        }
        whole_barrier(cmd);
    });
    for (const Image& im : images) {
        if (im.out.empty()) continue;
        std::ofstream file(im.out, std::ios::binary);
        file.write(im.staging.cpu, static_cast<std::streamsize>(im.staging.size));
        require(bool(file), "cannot write " + im.out);
    }
}

int main(int argc, char** argv) {
    const bool run = argc > 3 && std::strcmp(argv[1], "run") == 0;
    require(run || (argc > 3 && std::strcmp(argv[1], "compile") == 0),
            "compile dir a.spv ... | run a.spv case ...");
    start(run);
    if (run) {
        const VkPipeline p = make_pipeline(argv[2], false, VK_NULL_HANDLE);
        for (int i = 3; i < argc; ++i) run_case(p, argv[i]);
    } else {
        for (int i = 3; i < argc; ++i) {
            std::fprintf(stderr, "\n@@ %s\n", argv[i]);
            VkPipelineCacheCreateInfo info{VK_STRUCTURE_TYPE_PIPELINE_CACHE_CREATE_INFO};
            VkPipelineCache cache;
            VK(vkCreatePipelineCache(dev, &info, nullptr, &cache));
            make_pipeline(argv[i], true, cache);
            size_t size = 0;
            VK(vkGetPipelineCacheData(dev, cache, &size, nullptr));
            Bytes data(size);
            VK(vkGetPipelineCacheData(dev, cache, &size, data.data()));
            std::ofstream file(std::string(argv[2]) + "/" + std::to_string(i - 3) + ".cache", std::ios::binary);
            file.write(data.data(), static_cast<std::streamsize>(size));
            require(bool(file), "cannot write the cache");
        }
    }
    std::fflush(nullptr);
    _exit(0);  // objects live until the process ends
}
