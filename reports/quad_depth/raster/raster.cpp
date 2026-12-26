// Adapted from BUNT's city/raster fixture. Run only on llvmpipe. Compile-only builds require RADV null.
#include <vulkan/vulkan.h>
#include <atomic>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <fstream>
#include <string>
#include <vector>

constexpr uint32_t side = 64;
constexpr uint32_t bytes = side * side * 4;
constexpr VkFormat rgba = VK_FORMAT_R8G8B8A8_UNORM;
constexpr VkFormat d32 = VK_FORMAT_D32_SFLOAT;
constexpr auto packed = VK_FORMAT_D32_SFLOAT_S8_UINT;

static void require(bool pass, const std::string& reason) {
    if (!pass) {
        std::fprintf(stderr, "%s\n", reason.c_str());
        std::exit(1);
    }
}
#define VK(call) require((call) == VK_SUCCESS, #call)
template<class T> static T info(VkStructureType type) {
    T value{};
    value.sType = type;
    return value;
}

static std::atomic<unsigned> errors{0};
static VKAPI_ATTR VkBool32 VKAPI_CALL message(VkDebugUtilsMessageSeverityFlagBitsEXT severity,
        VkDebugUtilsMessageTypeFlagsEXT, const VkDebugUtilsMessengerCallbackDataEXT* data, void*) {
    if (severity & VK_DEBUG_UTILS_MESSAGE_SEVERITY_ERROR_BIT_EXT) ++errors;
    std::fprintf(stderr, "%s\n", data->pMessage);
    return VK_FALSE;
}

struct Device {
    VkInstance instance{};
    VkDebugUtilsMessengerEXT messenger{};
    VkPhysicalDevice gpu{};
    VkDevice dev{};
    VkQueue queue{};
    VkCommandPool pool{};
    VkPipelineLayout layout{};
    PFN_vkCmdDrawMeshTasksEXT draw{};

    Device() {
        auto app = info<VkApplicationInfo>(VK_STRUCTURE_TYPE_APPLICATION_INFO);
        app.apiVersion = VK_API_VERSION_1_3;
        auto sync = VK_VALIDATION_FEATURE_ENABLE_SYNCHRONIZATION_VALIDATION_EXT;
        auto validation = info<VkValidationFeaturesEXT>(VK_STRUCTURE_TYPE_VALIDATION_FEATURES_EXT);
        validation.enabledValidationFeatureCount = 1;
        validation.pEnabledValidationFeatures = &sync;
        const char* layer = "VK_LAYER_KHRONOS_validation";
        const char* extensions[] = {VK_EXT_VALIDATION_FEATURES_EXTENSION_NAME, VK_EXT_DEBUG_UTILS_EXTENSION_NAME};
        auto create = info<VkInstanceCreateInfo>(VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO);
        create.pApplicationInfo = &app;
        create.pNext = &validation;
        create.enabledLayerCount = 1;
        create.ppEnabledLayerNames = &layer;
        create.enabledExtensionCount = 2;
        create.ppEnabledExtensionNames = extensions;
        VK(vkCreateInstance(&create, nullptr, &instance));
        listen();

        uint32_t n = 1;
        VK(vkEnumeratePhysicalDevices(instance, &n, &gpu));
        require(n == 1, "select one test ICD");
        VkPhysicalDeviceProperties props;
        vkGetPhysicalDeviceProperties(gpu, &props);
        require(props.apiVersion >= VK_API_VERSION_1_3, "requires Vulkan 1.3");
#ifdef QUAD_DEPTH_RADV_NULL
        require(std::string(props.deviceName).find("Null hardware (RADV ") == 0,
                "refuse all but RADV null");
#else
        require(props.deviceType == VK_PHYSICAL_DEVICE_TYPE_CPU &&
                std::string(props.deviceName).find("llvmpipe") == 0, "refuse hardware");
#endif
        std::printf("%s, Khronos synchronization validation\n", props.deviceName);
        vkGetPhysicalDeviceQueueFamilyProperties(gpu, &n, nullptr);
        std::vector<VkQueueFamilyProperties> families(n);
        vkGetPhysicalDeviceQueueFamilyProperties(gpu, &n, families.data());
        uint32_t family = 0;
        while (family < n && !(families[family].queueFlags & VK_QUEUE_GRAPHICS_BIT)) ++family;
        require(family < n, "graphics queue missing");
        float priority = 1;
        auto q = info<VkDeviceQueueCreateInfo>(VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO);
        q.queueCount = 1;
        q.queueFamilyIndex = family;
        q.pQueuePriorities = &priority;
        auto mesh = info<VkPhysicalDeviceMeshShaderFeaturesEXT>(VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_MESH_SHADER_FEATURES_EXT);
        auto core = info<VkPhysicalDeviceVulkan13Features>(VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VULKAN_1_3_FEATURES);
        core.pNext = &mesh;
        auto support = info<VkPhysicalDeviceFeatures2>(VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_FEATURES_2);
        support.pNext = &core;
        vkGetPhysicalDeviceFeatures2(gpu, &support);
        require(mesh.meshShader && core.dynamicRendering && core.maintenance4 &&
                core.shaderDemoteToHelperInvocation, "missing mesh, dynamic rendering, maintenance4 or demote");
        mesh = info<VkPhysicalDeviceMeshShaderFeaturesEXT>(VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_MESH_SHADER_FEATURES_EXT);
        mesh.meshShader = VK_TRUE;
        core = info<VkPhysicalDeviceVulkan13Features>(VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VULKAN_1_3_FEATURES);
        core.pNext = &mesh;
        core.dynamicRendering = VK_TRUE;
        core.maintenance4 = VK_TRUE;
        core.shaderDemoteToHelperInvocation = VK_TRUE;
        auto device = info<VkDeviceCreateInfo>(VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO);
        require(support.features.occlusionQueryPrecise && support.features.pipelineStatisticsQuery,
                "requires precise occlusion and pipeline statistics");
        VkPhysicalDeviceFeatures enabled{};
        enabled.occlusionQueryPrecise = enabled.pipelineStatisticsQuery = VK_TRUE;
        device.pEnabledFeatures = &enabled;
        device.pNext = &core;
        device.pQueueCreateInfos = &q;
        device.queueCreateInfoCount = 1;
        const char* ext = VK_EXT_MESH_SHADER_EXTENSION_NAME;
        device.enabledExtensionCount = 1;
        device.ppEnabledExtensionNames = &ext;
        VK(vkCreateDevice(gpu, &device, nullptr, &dev));
        draw = reinterpret_cast<PFN_vkCmdDrawMeshTasksEXT>(vkGetDeviceProcAddr(dev, "vkCmdDrawMeshTasksEXT"));
        require(draw, "no vkCmdDrawMeshTasksEXT");
        vkGetDeviceQueue(dev, family, 0, &queue);
        auto commands = info<VkCommandPoolCreateInfo>(VK_STRUCTURE_TYPE_COMMAND_POOL_CREATE_INFO);
        commands.queueFamilyIndex = family;
        VK(vkCreateCommandPool(dev, &commands, nullptr, &pool));
        auto root = info<VkPipelineLayoutCreateInfo>(VK_STRUCTURE_TYPE_PIPELINE_LAYOUT_CREATE_INFO);
        VkPushConstantRange bits{VK_SHADER_STAGE_FRAGMENT_BIT, 0, 4};
        root.pushConstantRangeCount = 1;
        root.pPushConstantRanges = &bits;
        VK(vkCreatePipelineLayout(dev, &root, nullptr, &layout));
    }

    void listen() {
        auto debug = info<VkDebugUtilsMessengerCreateInfoEXT>(VK_STRUCTURE_TYPE_DEBUG_UTILS_MESSENGER_CREATE_INFO_EXT);
        debug.messageSeverity = VK_DEBUG_UTILS_MESSAGE_SEVERITY_ERROR_BIT_EXT |
                                VK_DEBUG_UTILS_MESSAGE_SEVERITY_WARNING_BIT_EXT;
        debug.messageType = VK_DEBUG_UTILS_MESSAGE_TYPE_GENERAL_BIT_EXT |
                            VK_DEBUG_UTILS_MESSAGE_TYPE_VALIDATION_BIT_EXT |
                            VK_DEBUG_UTILS_MESSAGE_TYPE_PERFORMANCE_BIT_EXT;
        debug.pfnUserCallback = message;
        auto start = reinterpret_cast<PFN_vkCreateDebugUtilsMessengerEXT>(
            vkGetInstanceProcAddr(instance, "vkCreateDebugUtilsMessengerEXT"));
        require(start, "no debug messenger");
        VK(start(instance, &debug, nullptr, &messenger));
    }

    VkDeviceMemory allocate(VkMemoryRequirements req, VkMemoryPropertyFlags flags) {
        VkPhysicalDeviceMemoryProperties memory;
        vkGetPhysicalDeviceMemoryProperties(gpu, &memory);
        auto alloc = info<VkMemoryAllocateInfo>(VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO);
        alloc.allocationSize = req.size;
        auto& index = alloc.memoryTypeIndex;
        for (; index < memory.memoryTypeCount; ++index)
            if ((req.memoryTypeBits & (1u << index)) &&
                (memory.memoryTypes[index].propertyFlags & flags) == flags) break;
        require(index < memory.memoryTypeCount, "incompatible memory type");
        VkDeviceMemory result;
        VK(vkAllocateMemory(dev, &alloc, nullptr, &result));
        return result;
    }

    ~Device() {
        vkDestroyCommandPool(dev, pool, nullptr);
        vkDestroyPipelineLayout(dev, layout, nullptr);
        vkDestroyDevice(dev, nullptr);
        if (messenger) silence();
        vkDestroyInstance(instance, nullptr);
    }
    void silence() {
        auto stop = reinterpret_cast<PFN_vkDestroyDebugUtilsMessengerEXT>(
            vkGetInstanceProcAddr(instance, "vkDestroyDebugUtilsMessengerEXT"));
        require(stop, "missing messenger teardown");
        stop(instance, messenger, nullptr);
    }
};

struct Target {
    VkDevice dev;
    VkImage image;
    VkImageView view;
    VkDeviceMemory memory;
    VkImageMemoryBarrier barrier = info<VkImageMemoryBarrier>(VK_STRUCTURE_TYPE_IMAGE_MEMORY_BARRIER);
    VkRenderingAttachmentInfo attachment = info<VkRenderingAttachmentInfo>(VK_STRUCTURE_TYPE_RENDERING_ATTACHMENT_INFO);

    Target(Device& ctx, VkFormat format) : dev(ctx.dev) {
        bool depth = format != rgba;
        auto create = info<VkImageCreateInfo>(VK_STRUCTURE_TYPE_IMAGE_CREATE_INFO);
        create.imageType = VK_IMAGE_TYPE_2D;
        create.format = format;
        create.extent = {side, side, 1};
        create.mipLevels = create.arrayLayers = 1;
        create.samples = VK_SAMPLE_COUNT_1_BIT;
        create.usage = VK_IMAGE_USAGE_TRANSFER_SRC_BIT |
            (depth ? VK_IMAGE_USAGE_DEPTH_STENCIL_ATTACHMENT_BIT : VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT);
        if (format == packed) create.usage |= VK_IMAGE_USAGE_TRANSFER_DST_BIT;
        VK(vkCreateImage(dev, &create, nullptr, &image));
        VkMemoryRequirements req;
        vkGetImageMemoryRequirements(dev, image, &req);
        memory = ctx.allocate(req, VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT);
        VK(vkBindImageMemory(dev, image, memory, 0));
        auto iv = info<VkImageViewCreateInfo>(VK_STRUCTURE_TYPE_IMAGE_VIEW_CREATE_INFO);
        iv.image = image;
        iv.viewType = VK_IMAGE_VIEW_TYPE_2D;
        iv.format = format;
        iv.subresourceRange = {depth ? VK_IMAGE_ASPECT_DEPTH_BIT : VK_IMAGE_ASPECT_COLOR_BIT, 0, 1, 0, 1};
        if (format == packed) iv.subresourceRange.aspectMask |= VK_IMAGE_ASPECT_STENCIL_BIT;
        VK(vkCreateImageView(dev, &iv, nullptr, &view));
        barrier.image = image;
        barrier.subresourceRange = iv.subresourceRange;
        barrier.srcQueueFamilyIndex = barrier.dstQueueFamilyIndex = VK_QUEUE_FAMILY_IGNORED;
        barrier.newLayout = depth ? VK_IMAGE_LAYOUT_DEPTH_STENCIL_ATTACHMENT_OPTIMAL
                                  : VK_IMAGE_LAYOUT_COLOR_ATTACHMENT_OPTIMAL;
        barrier.dstAccessMask = depth ? VK_ACCESS_DEPTH_STENCIL_ATTACHMENT_WRITE_BIT |
                                        VK_ACCESS_DEPTH_STENCIL_ATTACHMENT_READ_BIT
                                      : VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT;
        attachment.imageView = view;
        attachment.imageLayout = barrier.newLayout;
        attachment.loadOp = VK_ATTACHMENT_LOAD_OP_CLEAR;
        attachment.storeOp = VK_ATTACHMENT_STORE_OP_STORE;
    }

    VkImageMemoryBarrier finish() const {
        auto result = barrier;
        result.srcAccessMask = barrier.dstAccessMask;
        result.dstAccessMask = VK_ACCESS_TRANSFER_READ_BIT;
        result.oldLayout = barrier.newLayout;
        result.newLayout = VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL;
        return result;
    }

    void copy(VkCommandBuffer cmd, VkBuffer to, uint32_t offset, VkImageAspectFlags aspect) {
        VkBufferImageCopy region{};
        region.bufferOffset = offset;
        region.imageSubresource = {aspect, 0, 0, 1};
        region.imageExtent = {side, side, 1};
        vkCmdCopyImageToBuffer(cmd, image, VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL, to, 1, &region);
    }
    ~Target() {
        vkDestroyImageView(dev, view, nullptr);
        vkDestroyImage(dev, image, nullptr);
        vkFreeMemory(dev, memory, nullptr);
    }
};

static VkShaderModule shader(VkDevice dev, const std::string& stem) {
    auto path = stem + ".spv";
    std::ifstream file(path, std::ios::binary | std::ios::ate);
    auto n = file.tellg();
    require(n > 0 && n <= 8 * 1024 * 1024 && n % 4 == 0, path);
    std::vector<uint32_t> words(n / 4);
    file.seekg(0);
    require(bool(file.read(reinterpret_cast<char*>(words.data()), n)), path);
    auto code = info<VkShaderModuleCreateInfo>(VK_STRUCTURE_TYPE_SHADER_MODULE_CREATE_INFO);
    code.codeSize = n;
    code.pCode = words.data();
    VkShaderModule module;
    VK(vkCreateShaderModule(dev, &code, nullptr, &module));
    return module;
}

// The D3D12 PSO fixes the read mask and comparison. Vary only the
// reference between draws for a given key. Index 0 disables stencil.
constexpr uint32_t tags[] = {0, 5, 6, 3};
constexpr uint32_t readMasks[] = {0, 1, 2, 4, 7, 7};
struct Test { unsigned key, reference; };

static Test selectTest(unsigned mask) {
    // Enumerate once per mask, independently of the Rust formula.
    for (unsigned key = 1; key <= 5; ++key) {
        for (unsigned ref = 0; ref <= 7; ++ref) {
            unsigned actual = 0;
            for (unsigned i = 0; i < 4; ++i) {
                bool equal = ((tags[i] ^ ref) & readMasks[key]) == 0;
                if (equal != (key == 5)) actual |= 1u << i;
            }
            if (actual == mask) return {key, ref};
        }
    }
    require(false, "unrepresentable mask");
    return {};
}

static VkPipeline pipeline(Device& ctx, const std::string& consumer, bool reverse,
                           bool write, unsigned key) {
    auto stage = info<VkPipelineShaderStageCreateInfo>(VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO);
    stage.pName = "main";
    VkPipelineShaderStageCreateInfo stages[]{stage, stage};
    stages[0].module = shader(ctx.dev, "mesh");
    stages[0].stage = VK_SHADER_STAGE_MESH_BIT_EXT;
    stages[1].module = shader(ctx.dev, consumer);
    stages[1].stage = VK_SHADER_STAGE_FRAGMENT_BIT;

    VkViewport viewport{0, 0, side, side, 0, 1};
    VkRect2D rect{{0,0}, {side, side}};
    auto views = info<VkPipelineViewportStateCreateInfo>(VK_STRUCTURE_TYPE_PIPELINE_VIEWPORT_STATE_CREATE_INFO);
    views.viewportCount = views.scissorCount = 1;
    views.pViewports = &viewport;
    views.pScissors = &rect;
    auto raster = info<VkPipelineRasterizationStateCreateInfo>(VK_STRUCTURE_TYPE_PIPELINE_RASTERIZATION_STATE_CREATE_INFO);
    raster.cullMode = VK_CULL_MODE_NONE;
    raster.lineWidth = 1;
    auto samples = info<VkPipelineMultisampleStateCreateInfo>(VK_STRUCTURE_TYPE_PIPELINE_MULTISAMPLE_STATE_CREATE_INFO);
    samples.rasterizationSamples = VK_SAMPLE_COUNT_1_BIT;
    auto depth = info<VkPipelineDepthStencilStateCreateInfo>(VK_STRUCTURE_TYPE_PIPELINE_DEPTH_STENCIL_STATE_CREATE_INFO);
    depth.depthTestEnable = VK_TRUE;
    depth.depthWriteEnable = write;
    depth.depthCompareOp = reverse ? VK_COMPARE_OP_GREATER : VK_COMPARE_OP_LESS;
    auto dynamic = info<VkPipelineDynamicStateCreateInfo>(VK_STRUCTURE_TYPE_PIPELINE_DYNAMIC_STATE_CREATE_INFO);
    require(key <= 5, "invalid stencil key");
    const bool tag = key != 0;
    VkDynamicState reference = VK_DYNAMIC_STATE_STENCIL_REFERENCE;
    if (tag) {
        require(write, "stencil is outside the read-only arm");
        depth.stencilTestEnable = VK_TRUE;
        depth.front = depth.back = {VK_STENCIL_OP_KEEP, VK_STENCIL_OP_KEEP, VK_STENCIL_OP_KEEP,
                                    key == 5 ? VK_COMPARE_OP_NOT_EQUAL : VK_COMPARE_OP_EQUAL,
                                    readMasks[key], 0, 0};
        dynamic.dynamicStateCount = 1;
        dynamic.pDynamicStates = &reference;
    }
    VkPipelineColorBlendAttachmentState color{};
    color.colorWriteMask = 15;
    auto blend = info<VkPipelineColorBlendStateCreateInfo>(VK_STRUCTURE_TYPE_PIPELINE_COLOR_BLEND_STATE_CREATE_INFO);
    blend.attachmentCount = 1;
    blend.pAttachments = &color;
    auto formats = info<VkPipelineRenderingCreateInfo>(VK_STRUCTURE_TYPE_PIPELINE_RENDERING_CREATE_INFO);
    formats.colorAttachmentCount = 1;
    formats.pColorAttachmentFormats = &rgba;
    formats.depthAttachmentFormat = write ? packed : d32;
    if (write) formats.stencilAttachmentFormat = packed;
    auto graphics = info<VkGraphicsPipelineCreateInfo>(VK_STRUCTURE_TYPE_GRAPHICS_PIPELINE_CREATE_INFO);
    graphics.pNext = &formats;
    graphics.stageCount = 2;
    graphics.pStages = stages;
    graphics.pViewportState = &views;
    graphics.pRasterizationState = &raster;
    graphics.pMultisampleState = &samples;
    graphics.pDepthStencilState = &depth;
    if (tag) graphics.pDynamicState = &dynamic;
    graphics.pColorBlendState = &blend;
    graphics.layout = ctx.layout;
    VkPipeline result;
    VK(vkCreateGraphicsPipelines(ctx.dev, VK_NULL_HANDLE, 1, &graphics, nullptr, &result));
    for (auto& s : stages) vkDestroyShaderModule(ctx.dev, s.module, nullptr);
    return result;
}

constexpr uint32_t texels = side * side;
constexpr VkDeviceSize size = 2 * bytes + texels;
constexpr auto tests = VK_PIPELINE_STAGE_EARLY_FRAGMENT_TESTS_BIT | VK_PIPELINE_STAGE_LATE_FRAGMENT_TESTS_BIT;
constexpr auto attachments = tests | VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT;

// Four 16-bit fields. Only bit zero of each participates with one sample.
static uint32_t enabled(uint64_t mask) {
    uint32_t bits = 0;
    for (unsigned i = 0; i < 4; ++i) bits |= ((mask >> (16 * i)) & 1u) << i;
    return bits;
}

struct Harness {
    Device& ctx;
    VkDevice dev;
    Target color, plain, tagged;
    VkBuffer buffer{};
    VkDeviceMemory memory{};
    VkQueryPool occ{}, ps{};
    uint8_t* mapped = nullptr;
    std::ofstream log{"queries.csv"};
    std::ofstream planes{"planes.bin", std::ios::binary};

    explicit Harness(Device& d) : ctx(d), dev(d.dev), color(d, rgba), plain(d, d32), tagged(d, packed) {
        log << "op,view,raw,mask,arm,queried,samples,invocations\n";
        auto infoBuffer = info<VkBufferCreateInfo>(VK_STRUCTURE_TYPE_BUFFER_CREATE_INFO);
        infoBuffer.size = size;
        infoBuffer.usage = VK_BUFFER_USAGE_TRANSFER_SRC_BIT | VK_BUFFER_USAGE_TRANSFER_DST_BIT;
        VK(vkCreateBuffer(dev, &infoBuffer, nullptr, &buffer));
        VkMemoryRequirements req;
        vkGetBufferMemoryRequirements(dev, buffer, &req);
        memory = ctx.allocate(req, VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT | VK_MEMORY_PROPERTY_HOST_COHERENT_BIT);
        VK(vkBindBufferMemory(dev, buffer, memory, 0));
        void* data;
        VK(vkMapMemory(dev, memory, 0, size, 0, &data));
        mapped = static_cast<uint8_t*>(data);

        auto pool = info<VkQueryPoolCreateInfo>(VK_STRUCTURE_TYPE_QUERY_POOL_CREATE_INFO);
        pool.queryCount = 1;
        pool.queryType = VK_QUERY_TYPE_OCCLUSION;
        VK(vkCreateQueryPool(dev, &pool, nullptr, &occ));
        pool.queryType = VK_QUERY_TYPE_PIPELINE_STATISTICS;
        pool.pipelineStatistics = VK_QUERY_PIPELINE_STATISTIC_FRAGMENT_SHADER_INVOCATIONS_BIT;
        VK(vkCreateQueryPool(dev, &pool, nullptr, &ps));
        seed();
    }

    VkCommandBuffer begin() {
        auto commands = info<VkCommandBufferAllocateInfo>(VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO);
        commands.commandPool = ctx.pool;
        commands.commandBufferCount = 1;
        VkCommandBuffer cmd;
        VK(vkAllocateCommandBuffers(dev, &commands, &cmd));
        auto start = info<VkCommandBufferBeginInfo>(VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO);
        VK(vkBeginCommandBuffer(cmd, &start));
        return cmd;
    }

    void finish(VkCommandBuffer cmd) {
        VK(vkEndCommandBuffer(cmd));
        require(!errors.load(), "invalid command recording");
        auto submit = info<VkSubmitInfo>(VK_STRUCTURE_TYPE_SUBMIT_INFO);
        submit.commandBufferCount = 1;
        submit.pCommandBuffers = &cmd;
        VK(vkQueueSubmit(ctx.queue, 1, &submit, VK_NULL_HANDLE));
        VK(vkQueueWaitIdle(ctx.queue));
        vkFreeCommandBuffers(dev, ctx.pool, 1, &cmd);
    }

    // One upload into the private stencil plane. Subsequent draws load and
    // store it while clearing depth independently, without rebaking the mask.
    void seed() {
        for (uint32_t y = 0; y < side; ++y)
            for (uint32_t x = 0; x < side; ++x)
                mapped[x + y * side] = tags[(x & 1u) | ((y & 1u) << 1)];
        auto cmd = begin();
        auto barrier = tagged.barrier;
        barrier.newLayout = VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL;
        barrier.dstAccessMask = VK_ACCESS_TRANSFER_WRITE_BIT;
        vkCmdPipelineBarrier(cmd, VK_PIPELINE_STAGE_TOP_OF_PIPE_BIT, VK_PIPELINE_STAGE_TRANSFER_BIT,
                             0, 0, nullptr, 0, nullptr, 1, &barrier);
        VkBufferImageCopy region{};
        region.imageSubresource = {VK_IMAGE_ASPECT_STENCIL_BIT, 0, 0, 1};
        region.imageExtent = {side, side, 1};
        vkCmdCopyBufferToImage(cmd, buffer, tagged.image, barrier.newLayout, 1, &region);
        finish(cmd);
        tagged.barrier.oldLayout = barrier.newLayout;
        tagged.barrier.srcAccessMask = VK_ACCESS_TRANSFER_WRITE_BIT;
    }

    uint64_t query(VkQueryPool pool) {
        uint64_t n;
        VK(vkGetQueryPoolResults(dev, pool, 0, 1, sizeof(n), &n, sizeof(n),
                                 VK_QUERY_RESULT_64_BIT | VK_QUERY_RESULT_WAIT_BIT));
        return n;
    }

    void render(VkPipeline pso, const char* arm, bool reverse, bool write, Test test,
                unsigned view, uint64_t raw, bool queried) {
        const uint32_t bits = enabled(raw);
        Target& depth = write ? tagged : plain;
        const float pass = reverse ? 0.f : 1.f;
        const float fail = reverse ? .75f : .125f;
        depth.attachment.clearValue.depthStencil.depth = view == 2 ? fail : view == 3 ? .375f : pass;
        auto cmd = begin();
        if (queried) {
            vkCmdResetQueryPool(cmd, occ, 0, 1);
            vkCmdResetQueryPool(cmd, ps, 0, 1);
        }
        VkImageMemoryBarrier open[]{color.barrier, depth.barrier};
        vkCmdPipelineBarrier(cmd, VK_PIPELINE_STAGE_TRANSFER_BIT, attachments,
                             0, 0, nullptr, 0, nullptr, 2, open);
        auto rendering = info<VkRenderingInfo>(VK_STRUCTURE_TYPE_RENDERING_INFO);
        rendering.renderArea.extent = {side, side};
        rendering.layerCount = rendering.colorAttachmentCount = 1;
        rendering.pColorAttachments = &color.attachment;
        rendering.pDepthAttachment = &depth.attachment;
        auto stencil = depth.attachment;
        stencil.loadOp = VK_ATTACHMENT_LOAD_OP_LOAD;
        if (write) rendering.pStencilAttachment = &stencil;
        vkCmdBeginRendering(cmd, &rendering);
        if (view == 1) {
            VkClearAttachment front{};
            front.aspectMask = VK_IMAGE_ASPECT_DEPTH_BIT;
            front.clearValue.depthStencil.depth = fail;
            VkClearRect rect{{{9, 7}, {22, 20}}, 0, 1};
            vkCmdClearAttachments(cmd, 1, &front, 1, &rect);
        }
        vkCmdBindPipeline(cmd, VK_PIPELINE_BIND_POINT_GRAPHICS, pso);
        // The stencil-only shader has no mask binding.
        if (std::string(arm) != "only_w")
            vkCmdPushConstants(cmd, ctx.layout, VK_SHADER_STAGE_FRAGMENT_BIT, 0, sizeof(bits), &bits);
        if (test.key)
            vkCmdSetStencilReference(cmd, VK_STENCIL_FACE_FRONT_AND_BACK, test.reference);
        if (queried) {
            vkCmdBeginQuery(cmd, occ, 0, VK_QUERY_CONTROL_PRECISE_BIT);
            vkCmdBeginQuery(cmd, ps, 0, 0);
        }
        ctx.draw(cmd, 1, 1, 1);
        if (queried) {
            vkCmdEndQuery(cmd, ps, 0);
            vkCmdEndQuery(cmd, occ, 0);
        }
        vkCmdEndRendering(cmd);
        VkImageMemoryBarrier close[]{color.finish(), depth.finish()};
        vkCmdPipelineBarrier(cmd, attachments, VK_PIPELINE_STAGE_TRANSFER_BIT,
                             0, 0, nullptr, 0, nullptr, 2, close);
        color.copy(cmd, buffer, 0, VK_IMAGE_ASPECT_COLOR_BIT);
        depth.copy(cmd, buffer, bytes, VK_IMAGE_ASPECT_DEPTH_BIT);
        if (write) depth.copy(cmd, buffer, 2 * bytes, VK_IMAGE_ASPECT_STENCIL_BIT);
        auto barrier = info<VkMemoryBarrier>(VK_STRUCTURE_TYPE_MEMORY_BARRIER);
        barrier.srcAccessMask = VK_ACCESS_TRANSFER_WRITE_BIT;
        barrier.dstAccessMask = VK_ACCESS_HOST_READ_BIT;
        vkCmdPipelineBarrier(cmd, VK_PIPELINE_STAGE_TRANSFER_BIT, VK_PIPELINE_STAGE_HOST_BIT,
                             0, 1, &barrier, 0, nullptr, 0, nullptr);
        finish(cmd);
        if (write) {
            tagged.barrier.oldLayout = VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL;
            tagged.barrier.srcAccessMask = VK_ACCESS_TRANSFER_READ_BIT;
        }
        log << (reverse ? "gt" : "lt") << ',' << view << ',' << raw << ',' << bits << ','
            << arm << ',' << queried << ',';
        if (queried) log << query(occ) << ',' << query(ps);
        else log << ',';
        log << '\n';
        planes.write(reinterpret_cast<const char*>(mapped), write ? size : 2 * bytes);
        require(bool(planes) && bool(log), "readback file write");
    }

    void run() {
        struct Arm { const char* name; const char* shader; bool write, tag; };
        const Arm arms[] = {
            {"late", "late", false, false}, {"early", "early", false, false},
            {"late_w", "late", true, false}, {"early_w", "early", true, false},
            {"tag_w", "early", true, true}, {"only_w", "only", true, true}, {"wrong_w", "early", true, true},
            {"bad", "bad", false, false},
            {"cutlate", "cutlate", false, false}, {"cutearly", "cutearly", false, false},
            {"cutlate_w", "cutlate", true, false}, {"cuttag_w", "cutearly", true, true},
        };
        for (bool reverse : {false, true}) {
            for (auto arm : arms) {
                VkPipeline cache[6]{};
                for (uint32_t mask = 0; mask < 16; ++mask) {
                    // The negative control selects a pattern differing at pixel zero.
                    auto test = arm.tag ? selectTest(mask ^ (std::string(arm.name) == "wrong_w"))
                                        : Test{};
                    auto& pso = cache[test.key];
                    if (!pso) pso = pipeline(ctx, arm.shader, reverse, arm.write, test.key);
                    // Poison all ignored sample bits, including disabled pixels.
                    uint64_t raw = 0xfffefffefffefffeull;
                    for (unsigned i = 0; i < 4; ++i)
                        raw |= uint64_t((mask >> i) & 1u) << (16 * i);
                    for (unsigned view = 0; view < 4; ++view) {
                        render(pso, arm.name, reverse, arm.write, test, view, raw, true);
                        if (std::string(arm.name) != "bad")
                            render(pso, arm.name, reverse, arm.write, test, view, raw, false);
                    }
                }
                for (unsigned i = 0; i <= 5; ++i) {
                    require(bool(cache[i]) == ((i != 0) == arm.tag), "unexpected stencil PSOs");
                    if (cache[i]) vkDestroyPipeline(dev, cache[i], nullptr);
                }
            }
        }
        planes.close();
        log.close();
        require(bool(planes) && bool(log), "failed to close readback files");
    }

    ~Harness() {
        vkDestroyQueryPool(dev, occ, nullptr);
        vkDestroyQueryPool(dev, ps, nullptr);
        vkUnmapMemory(dev, memory);
        vkDestroyBuffer(dev, buffer, nullptr);
        vkFreeMemory(dev, memory, nullptr);
    }
};

#ifdef QUAD_DEPTH_RADV_NULL
// No command buffers recorded or submitted. Compile one pipeline per process.
int main(int argc, char** argv) {
    require(argc == 4, "expected shader, write bit and stencil key");
    {
        Device ctx;
        auto pso = pipeline(ctx, argv[1], false, std::string(argv[2]) == "1",
                            unsigned(std::stoul(argv[3])));
        vkDestroyPipeline(ctx.dev, pso, nullptr);
    }
    require(!errors.load(), "Vulkan validation error");
}
#else
int main() {
    {
        Device ctx;
        Harness(ctx).run();
    }
    require(!errors.load(), "Vulkan validation error");
}
#endif
