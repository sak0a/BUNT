// CPU Vulkan coverage and depth experiment. Device setup and readback
// adapted from the BUNT linked-material test at 02edc55.
#include "order.h"
#include <vulkan/vulkan.h>
#include <array>
#include <atomic>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <fstream>
#include <string>
#include <vector>

constexpr uint32_t side = 64;
constexpr uint32_t bytes = side * side * 4;
constexpr VkFormat colorFormat = VK_FORMAT_R32_UINT;
constexpr VkFormat ownerFormat = VK_FORMAT_R8_UINT;
constexpr auto stagesMask = VK_SHADER_STAGE_MESH_BIT_EXT | VK_SHADER_STAGE_FRAGMENT_BIT;
struct Params { uint32_t layer, scene, frame, reverse; };
constexpr VkFormat d32 = VK_FORMAT_D32_SFLOAT;
using Plane = std::array<uint8_t, bytes>;
struct Result { Plane color, depth; };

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

    VkDescriptorSetLayout textures{};
    VkDescriptorPool descriptors{};
    VkDescriptorSet set{};
    VkQueryPool queries{};

    explicit Device(bool compile) {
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
        create.pNext = compile ? nullptr : &validation;
        create.enabledLayerCount = compile ? 0 : 1;
        create.ppEnabledLayerNames = &layer;
        create.enabledExtensionCount = compile ? 0 : 2;
        create.ppEnabledExtensionNames = extensions;
        VK(vkCreateInstance(&create, nullptr, &instance));
        if (!compile) listen();

        uint32_t n = 1;
        VK(vkEnumeratePhysicalDevices(instance, &n, &gpu));
        require(n == 1, "select one test ICD");
        VkPhysicalDeviceProperties props;
        vkGetPhysicalDeviceProperties(gpu, &props);
        require(props.apiVersion >= VK_API_VERSION_1_3, "requires Vulkan 1.3");
        require(compile ? std::string(props.deviceName).find("Null hardware (RADV ") == 0
                        : props.deviceType == VK_PHYSICAL_DEVICE_TYPE_CPU, "refuse hardware");
        std::printf("%s, %s\n", props.deviceName,
                    compile ? "compile only" : "Khronos synchronization validation");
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
        mesh.meshShader = VK_TRUE;
        auto core = info<VkPhysicalDeviceVulkan13Features>(VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VULKAN_1_3_FEATURES);
        core.pNext = &mesh;
        core.dynamicRendering = VK_TRUE;
        core.maintenance4 = VK_TRUE;
        core.shaderDemoteToHelperInvocation = VK_TRUE;
        auto device = info<VkDeviceCreateInfo>(VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO);
        VkPhysicalDeviceFeatures enabled{};
        enabled.pipelineStatisticsQuery = VK_TRUE;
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
        VkDescriptorSetLayoutBinding texture{0, VK_DESCRIPTOR_TYPE_SAMPLED_IMAGE, 1, VK_SHADER_STAGE_FRAGMENT_BIT, nullptr};
        auto desc = info<VkDescriptorSetLayoutCreateInfo>(VK_STRUCTURE_TYPE_DESCRIPTOR_SET_LAYOUT_CREATE_INFO);
        desc.bindingCount = 1;
        desc.pBindings = &texture;
        VK(vkCreateDescriptorSetLayout(dev, &desc, nullptr, &textures));
        VkPushConstantRange range{stagesMask, 0, sizeof(Params)};
        root.setLayoutCount = root.pushConstantRangeCount = 1;
        root.pSetLayouts = &textures;
        root.pPushConstantRanges = &range;
        VK(vkCreatePipelineLayout(dev, &root, nullptr, &layout));
        VkDescriptorPoolSize size{VK_DESCRIPTOR_TYPE_SAMPLED_IMAGE, 1};
        auto pool = info<VkDescriptorPoolCreateInfo>(VK_STRUCTURE_TYPE_DESCRIPTOR_POOL_CREATE_INFO);
        pool.maxSets = pool.poolSizeCount = 1;
        pool.pPoolSizes = &size;
        VK(vkCreateDescriptorPool(dev, &pool, nullptr, &descriptors));
        auto alloc = info<VkDescriptorSetAllocateInfo>(VK_STRUCTURE_TYPE_DESCRIPTOR_SET_ALLOCATE_INFO);
        alloc.descriptorPool = descriptors;
        alloc.pSetLayouts = &textures;
        alloc.descriptorSetCount = 1;
        VK(vkAllocateDescriptorSets(dev, &alloc, &set));
        auto query = info<VkQueryPoolCreateInfo>(VK_STRUCTURE_TYPE_QUERY_POOL_CREATE_INFO);
        query.queryType = VK_QUERY_TYPE_PIPELINE_STATISTICS;
        query.pipelineStatistics = VK_QUERY_PIPELINE_STATISTIC_FRAGMENT_SHADER_INVOCATIONS_BIT;
        query.queryCount = 2;
        VK(vkCreateQueryPool(dev, &query, nullptr, &queries));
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
        vkDestroyQueryPool(dev, queries, nullptr);
        vkDestroyDescriptorPool(dev, descriptors, nullptr);
        vkDestroyDescriptorSetLayout(dev, textures, nullptr);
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
        bool depth = format == d32;
        auto create = info<VkImageCreateInfo>(VK_STRUCTURE_TYPE_IMAGE_CREATE_INFO);
        create.imageType = VK_IMAGE_TYPE_2D;
        create.format = format;
        create.extent = {side, side, 1};
        create.mipLevels = create.arrayLayers = 1;
        create.samples = VK_SAMPLE_COUNT_1_BIT;
        create.usage = VK_IMAGE_USAGE_TRANSFER_SRC_BIT |
            (depth ? VK_IMAGE_USAGE_DEPTH_STENCIL_ATTACHMENT_BIT : VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT);
        if (format == ownerFormat) create.usage |= VK_IMAGE_USAGE_SAMPLED_BIT;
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
        if (depth) attachment.clearValue.depthStencil = {1, 0};
    }

    VkImageMemoryBarrier finish() const {
        auto result = barrier;
        result.srcAccessMask = barrier.dstAccessMask;
        result.dstAccessMask = VK_ACCESS_TRANSFER_READ_BIT;
        result.oldLayout = barrier.newLayout;
        result.newLayout = VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL;
        return result;
    }

    void copy(VkCommandBuffer cmd, VkBuffer to, uint32_t offset) {
        VkBufferImageCopy region{};
        region.bufferOffset = offset;
        region.imageSubresource = {barrier.subresourceRange.aspectMask, 0, 0, 1};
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

static VkPipeline pipeline(Device& ctx, const std::string& consumer, VkCompareOp op) {
    auto stage = info<VkPipelineShaderStageCreateInfo>(VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO);
    stage.pName = "main";
    VkPipelineShaderStageCreateInfo stages[]{stage, stage};
    stages[0].module = shader(ctx.dev, "geometry");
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
    depth.depthWriteEnable = op != VK_COMPARE_OP_EQUAL;
    depth.depthCompareOp = op;
    VkPipelineColorBlendAttachmentState color{};
    color.colorWriteMask = 15;
    auto blend = info<VkPipelineColorBlendStateCreateInfo>(VK_STRUCTURE_TYPE_PIPELINE_COLOR_BLEND_STATE_CREATE_INFO);
    blend.attachmentCount = 1;
    blend.pAttachments = &color;
    auto formats = info<VkPipelineRenderingCreateInfo>(VK_STRUCTURE_TYPE_PIPELINE_RENDERING_CREATE_INFO);
    formats.colorAttachmentCount = 1;
    formats.pColorAttachmentFormats = consumer == "visibility" ? &ownerFormat : &colorFormat;
    formats.depthAttachmentFormat = d32;
    auto graphics = info<VkGraphicsPipelineCreateInfo>(VK_STRUCTURE_TYPE_GRAPHICS_PIPELINE_CREATE_INFO);
    graphics.pNext = &formats;
    graphics.stageCount = 2;
    graphics.pStages = stages;
    graphics.pViewportState = &views;
    graphics.pRasterizationState = &raster;
    graphics.pMultisampleState = &samples;
    graphics.pDepthStencilState = &depth;
    graphics.pColorBlendState = &blend;
    graphics.layout = ctx.layout;
    VkPipeline result;
    VK(vkCreateGraphicsPipelines(ctx.dev, VK_NULL_HANDLE, 1, &graphics, nullptr, &result));
    for (auto& s : stages) vkDestroyShaderModule(ctx.dev, s.module, nullptr);
    return result;
}

static void save(const std::string& name, const Plane& data) {
    std::ofstream output(name, std::ios::binary);
    output.write(reinterpret_cast<const char*>(data.data()), bytes);
    output.close();
    require(bool(output), "cannot save " + name);
}

struct Passes {
    VkPipeline reference, visibility, resolve, wrong;
    Passes(Device& ctx, VkCompareOp op)
        : reference(pipeline(ctx, "reference", op)), visibility(pipeline(ctx, "visibility", op)),
          resolve(pipeline(ctx, "resolve", VK_COMPARE_OP_EQUAL)), wrong(pipeline(ctx, "wrong", VK_COMPARE_OP_EQUAL)) {}
    void release(VkDevice dev) {
        for (auto p : {reference, visibility, resolve, wrong}) vkDestroyPipeline(dev, p, nullptr);
    }
};

enum class Mode { Reference, Owner, Wrong, Ordered, Unstable };

// Synthetic scene metadata is available before recording. Game bounds would
// need a separate proof. No readback of a previous frame is safe here.
static std::vector<unsigned> layerOrder(Params pc, unsigned layers, Mode mode) {
    std::vector<Bounds> bounds(layers);
    if (mode == Mode::Ordered) {
        for (unsigned k = 0; k < layers; ++k) {
            unsigned step = 13 - k;
            if (pc.scene == 2) step = k ? 8 : 14;
            if (pc.scene == 3) step = k + 2;
            if (pc.scene == 4) step = 14;
            float z = float(pc.reverse ? 16 - step : step) / 16;
            // Deliberately imprecise proof on moving geometry. Touching
            // intervals are left in submission order even when keys differ.
            float radius = pc.scene == 5 && k % 3 == 2 ? 1.f / 16 : 0;
            bounds[k] = {z - radius, z + radius};
        }
    }
    auto ids = schedule(bounds, pc.reverse);
    if (mode == Mode::Unstable) std::reverse(ids.begin(), ids.end());
    return ids;
}

static Result render(Device& ctx, const Passes& pso, Mode mode, Params pc,
                     unsigned layers, const std::string& name) {
    VkDevice dev = ctx.dev;
    Target color(ctx, colorFormat), depth(ctx, d32), token(ctx, ownerFormat);
    depth.attachment.clearValue.depthStencil.depth = pc.reverse ? .125f : .875f;
    color.attachment.clearValue.color.uint32[0] = 0x00554123;
    const bool replay = mode == Mode::Owner || mode == Mode::Wrong;
    const auto ids = layerOrder(pc, layers, mode);
    require(layers && layers <= 12, "owner overflow");
    if (mode == Mode::Ordered && pc.scene == 1) {
        for (unsigned i = 0; i < layers; ++i)
            require(ids[i] == layers - 1 - i, "far-first order unchanged");
    }
    auto buffer = info<VkBufferCreateInfo>(VK_STRUCTURE_TYPE_BUFFER_CREATE_INFO);
    buffer.size = 2 * bytes + side * side;
    buffer.usage = VK_BUFFER_USAGE_TRANSFER_DST_BIT;
    VkBuffer readback;
    VK(vkCreateBuffer(dev, &buffer, nullptr, &readback));
    VkMemoryRequirements req;
    vkGetBufferMemoryRequirements(dev, readback, &req);
    auto memory = ctx.allocate(req, VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT | VK_MEMORY_PROPERTY_HOST_COHERENT_BIT);
    VK(vkBindBufferMemory(dev, readback, memory, 0));

    auto commands = info<VkCommandBufferAllocateInfo>(VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO);
    commands.commandPool = ctx.pool;
    commands.commandBufferCount = 1;
    VkCommandBuffer cmd;
    VK(vkAllocateCommandBuffers(dev, &commands, &cmd));
    auto begin = info<VkCommandBufferBeginInfo>(VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO);
    VK(vkBeginCommandBuffer(cmd, &begin));
    constexpr auto attachment_stages = VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT |
        VK_PIPELINE_STAGE_EARLY_FRAGMENT_TESTS_BIT | VK_PIPELINE_STAGE_LATE_FRAGMENT_TESTS_BIT;
    VkImageMemoryBarrier open[]{color.barrier, depth.barrier, token.barrier};
    vkCmdPipelineBarrier(cmd, VK_PIPELINE_STAGE_TOP_OF_PIPE_BIT, attachment_stages,
                         0, 0, nullptr, 0, nullptr, replay ? 3 : 2, open);
    auto pass = info<VkRenderingInfo>(VK_STRUCTURE_TYPE_RENDERING_INFO);
    pass.renderArea.extent = {side, side};
    pass.layerCount = pass.colorAttachmentCount = 1;
    pass.pDepthAttachment = &depth.attachment;
    vkCmdResetQueryPool(cmd, ctx.queries, 0, 2);
    std::string submitted;
    auto draw = [&](Target& target, VkPipeline pipeline, uint32_t query) {
        pass.pColorAttachments = &target.attachment;
        vkCmdBeginQuery(cmd, ctx.queries, query, 0);
        vkCmdBeginRendering(cmd, &pass);
        vkCmdBindPipeline(cmd, VK_PIPELINE_BIND_POINT_GRAPHICS, pipeline);
        for (auto layer : ids) {
            pc.layer = layer;
            vkCmdPushConstants(cmd, ctx.layout, stagesMask, 0, sizeof(pc), &pc);
            ctx.draw(cmd, 1, 1, 1);
            if (query == 0) submitted += "0123456789ab"[pc.layer];
        }
        vkCmdEndRendering(cmd);
        vkCmdEndQuery(cmd, ctx.queries, query);
    };
    if (replay) {
        draw(token, pso.visibility, 0);
        auto ready = token.barrier;
        ready.oldLayout = ready.newLayout;
        ready.newLayout = VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL;
        ready.srcAccessMask = VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT;
        ready.dstAccessMask = VK_ACCESS_SHADER_READ_BIT;
        auto keep = depth.barrier;
        keep.oldLayout = keep.newLayout;
        keep.srcAccessMask = keep.dstAccessMask;
        VkImageMemoryBarrier transition[]{ready, keep};
        vkCmdPipelineBarrier(cmd, attachment_stages, attachment_stages | VK_PIPELINE_STAGE_FRAGMENT_SHADER_BIT,
                             0, 0, nullptr, 0, nullptr, 2, transition);
        depth.attachment.loadOp = VK_ATTACHMENT_LOAD_OP_LOAD;
        VkDescriptorImageInfo image{VK_NULL_HANDLE, token.view, ready.newLayout};
        auto write = info<VkWriteDescriptorSet>(VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET);
        write.dstSet = ctx.set;
        write.descriptorCount = 1;
        write.descriptorType = VK_DESCRIPTOR_TYPE_SAMPLED_IMAGE;
        write.pImageInfo = &image;
        vkUpdateDescriptorSets(dev, 1, &write, 0, nullptr);
        vkCmdBindDescriptorSets(cmd, VK_PIPELINE_BIND_POINT_GRAPHICS, ctx.layout, 0, 1, &ctx.set, 0, nullptr);
        draw(color, mode == Mode::Owner ? pso.resolve : pso.wrong, 1);
    } else {
        draw(color, pso.reference, 0);
    }
    VkImageMemoryBarrier close[]{color.finish(), depth.finish()};
    vkCmdPipelineBarrier(cmd, attachment_stages, VK_PIPELINE_STAGE_TRANSFER_BIT,
                         0, 0, nullptr, 0, nullptr, 2, close);
    if (replay) {
        auto after = token.finish();
        after.oldLayout = VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL;
        after.srcAccessMask = VK_ACCESS_SHADER_READ_BIT | VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT;
        vkCmdPipelineBarrier(cmd, VK_PIPELINE_STAGE_FRAGMENT_SHADER_BIT |
                             VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT, VK_PIPELINE_STAGE_TRANSFER_BIT,
                             0, 0, nullptr, 0, nullptr, 1, &after);
        token.copy(cmd, readback, 2 * bytes);
    }
    color.copy(cmd, readback, 0);
    depth.copy(cmd, readback, bytes);
    auto barrier = info<VkMemoryBarrier>(VK_STRUCTURE_TYPE_MEMORY_BARRIER);
    barrier.srcAccessMask = VK_ACCESS_TRANSFER_WRITE_BIT;
    barrier.dstAccessMask = VK_ACCESS_HOST_READ_BIT;
    vkCmdPipelineBarrier(cmd, VK_PIPELINE_STAGE_TRANSFER_BIT, VK_PIPELINE_STAGE_HOST_BIT,
                         0, 1, &barrier, 0, nullptr, 0, nullptr);
    VK(vkEndCommandBuffer(cmd));
    require(!errors.load(), "invalid command recording");
    auto submit = info<VkSubmitInfo>(VK_STRUCTURE_TYPE_SUBMIT_INFO);
    submit.commandBufferCount = 1;
    submit.pCommandBuffers = &cmd;
    VK(vkQueueSubmit(ctx.queue, 1, &submit, VK_NULL_HANDLE));
    VK(vkQueueWaitIdle(ctx.queue));
    uint64_t counts[2]{};
    VK(vkGetQueryPoolResults(dev, ctx.queries, 0, replay ? 2 : 1, sizeof(counts), counts,
                             sizeof(uint64_t), VK_QUERY_RESULT_64_BIT | VK_QUERY_RESULT_WAIT_BIT));
    // Fully depth-rejected scenes may report zero. Do not equate this counter with executed ALU.
    std::printf("%s %s %llu %llu\n", name.c_str(), submitted.c_str(), static_cast<unsigned long long>(counts[0]),
                static_cast<unsigned long long>(counts[1]));
    Result result;
    void* mapped;
    VK(vkMapMemory(dev, memory, 0, buffer.size, 0, &mapped));
    std::memcpy(result.color.data(), mapped, bytes);
    std::memcpy(result.depth.data(), static_cast<const uint8_t*>(mapped) + bytes, bytes);
    if (replay) {
        std::ofstream output(name + ".r8", std::ios::binary);
        output.write(static_cast<const char*>(mapped) + 2 * bytes, side * side);
        output.close();
        require(bool(output), "owner readback");
    }
    vkUnmapMemory(dev, memory);
    vkFreeCommandBuffers(dev, ctx.pool, 1, &cmd);
    vkDestroyBuffer(dev, readback, nullptr);
    vkFreeMemory(dev, memory, nullptr);
    save(name + ".r32", result.color);
    save(name + ".d32", result.depth);
    return result;
}

int main(int argc, char** argv) {
    if (argc != 1) {
        require(argc == 3 && std::string(argv[1]) == "--compile-only", "expected --compile-only stage");
        Device ctx(true);
        std::string stage = argv[2];
        require(stage == "resolve" || stage == "visibility" || stage == "reference", "unexpected stage");
        auto p = pipeline(ctx, stage, stage == "resolve" ? VK_COMPARE_OP_EQUAL : VK_COMPARE_OP_LESS);
        vkDestroyPipeline(ctx.dev, p, nullptr);
        return 0;
    }
    Device ctx(false);
    for (unsigned op = 0; op < 4; ++op) {
        const VkCompareOp compare[] = {VK_COMPARE_OP_LESS, VK_COMPARE_OP_LESS_OR_EQUAL,
                                      VK_COMPARE_OP_GREATER, VK_COMPARE_OP_GREATER_OR_EQUAL};
        Passes pso(ctx, compare[op]);
        for (unsigned scene = 0; scene < 6; ++scene)
            for (unsigned frame = 0; frame < 3; ++frame) {
                Params pc{0, scene, frame, op / 2};
                unsigned layers = scene == 0 ? 1 : 12;
                std::string id = std::to_string(op) + "-" + std::to_string(scene) + "-" + std::to_string(frame);
                auto a = render(ctx, pso, Mode::Reference, pc, layers, id + "-ref");
                auto b = render(ctx, pso, Mode::Owner, pc, layers, id + "-owner");
                require(a.depth == b.depth && a.color == b.color, id + " winner mismatch");
                auto c = render(ctx, pso, Mode::Ordered, pc, layers, id + "-order");
                require(a.depth == c.depth && a.color == c.color, id + " reordered mismatch");
                if (scene == 2) {
                    auto broken = render(ctx, pso, Mode::Unstable, pc, layers, id + "-unstable");
                    require(a.depth == broken.depth && a.color != broken.color, id + " insensitive reorder");
                }
                if ((op % 2 == 0) && (scene == 2 || scene == 4)) {
                    auto wrong = render(ctx, pso, Mode::Wrong, pc, layers, id + "-wrong");
                    require(a.depth == wrong.depth && a.color != wrong.color, id + " insensitive control");
                }
            }
        pso.release(ctx.dev);
    }
    require(!errors.load(), "validation error");
}
