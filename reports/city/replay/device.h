#pragma once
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

enum class Layout { Token, Bounds, Tiles };

struct Device {
    Layout variant;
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

    explicit Device(bool compile, Layout mode = Layout::Token) : variant(mode) {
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
        VkQueueFlags need = VK_QUEUE_GRAPHICS_BIT;
        if (variant != Layout::Token) need |= VK_QUEUE_COMPUTE_BIT;
        while (family < n && (families[family].queueFlags & need) != need) ++family;
        require(family < n, "graphics queue missing");
        float priority = 1;
        auto q = info<VkDeviceQueueCreateInfo>(VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO);
        q.queueCount = 1;
        q.queueFamilyIndex = family;
        q.pQueuePriorities = &priority;
        auto mesh = info<VkPhysicalDeviceMeshShaderFeaturesEXT>(VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_MESH_SHADER_FEATURES_EXT);
        mesh.meshShader = VK_TRUE;
        mesh.meshShaderQueries = variant == Layout::Tiles;
        auto core = info<VkPhysicalDeviceVulkan13Features>(VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VULKAN_1_3_FEATURES);
        core.pNext = &mesh;
        core.dynamicRendering = VK_TRUE;
        core.maintenance4 = VK_TRUE;
        core.shaderDemoteToHelperInvocation = VK_TRUE;
        auto device = info<VkDeviceCreateInfo>(VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO);
        VkPhysicalDeviceFeatures enabled{};
        enabled.pipelineStatisticsQuery = variant != Layout::Tiles;
        enabled.fragmentStoresAndAtomics = variant == Layout::Bounds;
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
        constexpr auto cs = VK_SHADER_STAGE_COMPUTE_BIT;
        constexpr auto ms = VK_SHADER_STAGE_MESH_BIT_EXT;
        constexpr auto ps = VK_SHADER_STAGE_FRAGMENT_BIT;
        constexpr auto storage = VK_DESCRIPTOR_TYPE_STORAGE_BUFFER;
        constexpr auto image = VK_DESCRIPTOR_TYPE_SAMPLED_IMAGE;
        VkDescriptorSetLayoutBinding bindings[]{{0,image,1,ps,nullptr},{1,storage,1,ms|cs,nullptr}};
        VkDescriptorPoolSize sizes[]{{image,1},{storage,1}};
        if (variant == Layout::Bounds) {
            bindings[0] = {0,storage,1,cs|ms,nullptr};
            bindings[1] = {1,storage,1,cs|ps,nullptr};
            sizes[0] = {storage,2};
        } else if (variant == Layout::Tiles) {
            bindings[0].stageFlags |= cs;
        }
        auto desc = info<VkDescriptorSetLayoutCreateInfo>(VK_STRUCTURE_TYPE_DESCRIPTOR_SET_LAYOUT_CREATE_INFO);
        desc.bindingCount = variant == Layout::Token ? 1 : 2;
        desc.pBindings = bindings;
        VK(vkCreateDescriptorSetLayout(dev, &desc, nullptr, &textures));
        VkPushConstantRange range{pushStages(), 0, sizeof(Params)};
        root.setLayoutCount = root.pushConstantRangeCount = 1;
        root.pSetLayouts = &textures;
        root.pPushConstantRanges = &range;
        VK(vkCreatePipelineLayout(dev, &root, nullptr, &layout));
        auto pool = info<VkDescriptorPoolCreateInfo>(VK_STRUCTURE_TYPE_DESCRIPTOR_POOL_CREATE_INFO);
        pool.maxSets = 1;
        pool.poolSizeCount = variant == Layout::Tiles ? 2 : 1;
        pool.pPoolSizes = sizes;
        VK(vkCreateDescriptorPool(dev, &pool, nullptr, &descriptors));
        auto alloc = info<VkDescriptorSetAllocateInfo>(VK_STRUCTURE_TYPE_DESCRIPTOR_SET_ALLOCATE_INFO);
        alloc.descriptorPool = descriptors;
        alloc.pSetLayouts = &textures;
        alloc.descriptorSetCount = 1;
        VK(vkAllocateDescriptorSets(dev, &alloc, &set));
        auto query = info<VkQueryPoolCreateInfo>(VK_STRUCTURE_TYPE_QUERY_POOL_CREATE_INFO);
        query.queryType = VK_QUERY_TYPE_PIPELINE_STATISTICS;
        query.pipelineStatistics = VK_QUERY_PIPELINE_STATISTIC_FRAGMENT_SHADER_INVOCATIONS_BIT;
        if (variant == Layout::Tiles) {
            query.queryType = VK_QUERY_TYPE_MESH_PRIMITIVES_GENERATED_EXT;
            query.pipelineStatistics = 0;
        }
        query.queryCount = 2;
        VK(vkCreateQueryPool(dev, &query, nullptr, &queries));
    }

    VkShaderStageFlags pushStages() const {
        return variant == Layout::Bounds ? stagesMask | VK_SHADER_STAGE_COMPUTE_BIT : stagesMask;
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
        if (format == ownerFormat || (ctx.variant == Layout::Tiles && !depth)) create.usage |= VK_IMAGE_USAGE_SAMPLED_BIT;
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

static VkPipeline pipeline(Device& ctx, const std::string& consumer, VkCompareOp op, bool prune = false) {
    auto stage = info<VkPipelineShaderStageCreateInfo>(VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO);
    stage.pName = "main";
    VkPipelineShaderStageCreateInfo stages[]{stage, stage};
    stages[0].module = shader(ctx.dev, prune ? "compact" : "geometry");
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
    depth.depthTestEnable = consumer != "measure";
    depth.depthWriteEnable = depth.depthTestEnable && op != VK_COMPARE_OP_EQUAL;
    depth.depthCompareOp = op;
    VkPipelineColorBlendAttachmentState color{};
    color.colorWriteMask = 15;
    auto blend = info<VkPipelineColorBlendStateCreateInfo>(VK_STRUCTURE_TYPE_PIPELINE_COLOR_BLEND_STATE_CREATE_INFO);
    blend.attachmentCount = 1;
    blend.pAttachments = &color;
    auto formats = info<VkPipelineRenderingCreateInfo>(VK_STRUCTURE_TYPE_PIPELINE_RENDERING_CREATE_INFO);
    formats.colorAttachmentCount = 1;
    formats.pColorAttachmentFormats = consumer == "visibility" && ctx.variant == Layout::Token ? &ownerFormat : &colorFormat;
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
