// Adapted from BUNT #29 reports/frontier/raster/raster.cpp.
// Rendering only on Mesa llvmpipe. RADV null devices may only compile pipelines.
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
constexpr VkFormat rgba = VK_FORMAT_R8G8B8A8_UNORM;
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
        auto subgroup = info<VkPhysicalDeviceSubgroupProperties>(VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_SUBGROUP_PROPERTIES);
        auto details = info<VkPhysicalDeviceProperties2>(VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_PROPERTIES_2);
        details.pNext = &subgroup;
        vkGetPhysicalDeviceProperties2(gpu, &details);
        const auto& props = details.properties;
        require(props.apiVersion >= VK_API_VERSION_1_3, "requires Vulkan 1.3");
        require(compile ? std::string(props.deviceName).find("Null hardware (RADV ") == 0
                        : props.deviceType == VK_PHYSICAL_DEVICE_TYPE_CPU &&
                          std::string(props.deviceName).find("llvmpipe") == 0, "refuse hardware");
        require((subgroup.supportedStages & VK_SHADER_STAGE_FRAGMENT_BIT) &&
                (subgroup.supportedOperations & VK_SUBGROUP_FEATURE_QUAD_BIT) &&
                subgroup.subgroupSize >= 4, "missing fragment quad operations");
        if (!compile) std::printf("fragment quad ops, subgroup size=%u\n", subgroup.subgroupSize);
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
        bool depth = format == d32;
        auto create = info<VkImageCreateInfo>(VK_STRUCTURE_TYPE_IMAGE_CREATE_INFO);
        create.imageType = VK_IMAGE_TYPE_2D;
        create.format = format;
        create.extent = {side, side, 1};
        create.mipLevels = create.arrayLayers = 1;
        create.samples = VK_SAMPLE_COUNT_1_BIT;
        create.usage = VK_IMAGE_USAGE_TRANSFER_SRC_BIT |
            (depth ? VK_IMAGE_USAGE_DEPTH_STENCIL_ATTACHMENT_BIT : VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT);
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

static VkPipeline pipeline(Device& ctx, const std::string& producer, const std::string& consumer) {
    auto stage = info<VkPipelineShaderStageCreateInfo>(VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO);
    stage.pName = "main";
    VkPipelineShaderStageCreateInfo stages[]{stage, stage};
    stages[0].module = shader(ctx.dev, producer);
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
    depth.depthTestEnable = depth.depthWriteEnable = VK_TRUE;
    depth.depthCompareOp = VK_COMPARE_OP_LESS;
    VkPipelineColorBlendAttachmentState color{};
    color.colorWriteMask = 15;
    auto blend = info<VkPipelineColorBlendStateCreateInfo>(VK_STRUCTURE_TYPE_PIPELINE_COLOR_BLEND_STATE_CREATE_INFO);
    blend.attachmentCount = 1;
    blend.pAttachments = &color;
    auto formats = info<VkPipelineRenderingCreateInfo>(VK_STRUCTURE_TYPE_PIPELINE_RENDERING_CREATE_INFO);
    formats.colorAttachmentCount = 1;
    formats.pColorAttachmentFormats = &rgba;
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

// The rectangle starts and ends on opposite sides of several 2x2 quads.
constexpr VkClearRect occluder{{{9, 7}, {22, 20}}, 0, 1};
constexpr float nearer = 0.125f, fragment_z = 0.375f;

static Result render(Device& ctx, const std::string& consumer, bool occluded) {
    auto name = consumer + (occluded ? "_occluded" : "_open");
    VkDevice dev = ctx.dev;
    Target color(ctx, rgba), depth(ctx, d32);
    auto pso = pipeline(ctx, "mesh", consumer);
    auto buffer = info<VkBufferCreateInfo>(VK_STRUCTURE_TYPE_BUFFER_CREATE_INFO);
    buffer.size = 2 * bytes;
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
    VkImageMemoryBarrier open[]{color.barrier, depth.barrier};
    vkCmdPipelineBarrier(cmd, VK_PIPELINE_STAGE_TOP_OF_PIPE_BIT, attachment_stages,
                         0, 0, nullptr, 0, nullptr, 2, open);
    auto pass = info<VkRenderingInfo>(VK_STRUCTURE_TYPE_RENDERING_INFO);
    pass.renderArea.extent = {side, side};
    pass.layerCount = pass.colorAttachmentCount = 1;
    pass.pColorAttachments = &color.attachment;
    pass.pDepthAttachment = &depth.attachment;
    vkCmdBeginRendering(cmd, &pass);
    if (occluded) {
        VkClearAttachment front{};
        front.aspectMask = VK_IMAGE_ASPECT_DEPTH_BIT;
        front.clearValue.depthStencil.depth = nearer;
        vkCmdClearAttachments(cmd, 1, &front, 1, &occluder);
    }
    vkCmdBindPipeline(cmd, VK_PIPELINE_BIND_POINT_GRAPHICS, pso);
    ctx.draw(cmd, 1, 1, 1);
    vkCmdEndRendering(cmd);
    VkImageMemoryBarrier close[]{color.finish(), depth.finish()};
    vkCmdPipelineBarrier(cmd, attachment_stages, VK_PIPELINE_STAGE_TRANSFER_BIT,
                         0, 0, nullptr, 0, nullptr, 2, close);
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
    Result result;
    void* mapped;
    VK(vkMapMemory(dev, memory, 0, buffer.size, 0, &mapped));
    std::memcpy(result.color.data(), mapped, bytes);
    std::memcpy(result.depth.data(), static_cast<const uint8_t*>(mapped) + bytes, bytes);
    vkUnmapMemory(dev, memory);
    vkFreeCommandBuffers(dev, ctx.pool, 1, &cmd);
    vkDestroyPipeline(dev, pso, nullptr);
    vkDestroyBuffer(dev, readback, nullptr);
    vkFreeMemory(dev, memory, nullptr);
    save(name + ".rgba", result.color);
    save(name + ".d32", result.depth);
    return result;
}

static bool passes(const std::string& test, unsigned x, unsigned y) {
    // Pixel centres inside the triangle with corners at 1 and 63.5.
    if (x < 1 || y < 1 || x + y > 63) return false;
    if (test == "nofade") return true;
    if (test == "low") return (x + 3*y) % 11 != 0;
    if ((x + 3*y) % 5 == 0) return false;
    if (test == "high") return x % 2 == 0 && (x / 8 + y / 8) % 4 == 0;
    require(test == "edge", "unknown test");
    return (x & 1) == (y & 1);
}

static bool in_front(unsigned x, unsigned y) {
    const auto& r = occluder.rect;
    return x - unsigned(r.offset.x) < r.extent.width &&
           y - unsigned(r.offset.y) < r.extent.height;
}

static unsigned verify(const Result& image, const std::string& test, const std::string& variant,
                       bool occluded) {
    unsigned covered = 0;
    for (unsigned y = 0; y < side; ++y) {
        for (unsigned x = 0; x < side; ++x) {
            unsigned off = 4 * (x + side * y);
            bool blocked = occluded && in_front(x, y);
            bool keep = !blocked && passes(test, x, y);
            float z;
            std::memcpy(&z, image.depth.data() + off, sizeof(z));
            const auto* c = image.color.data() + off;
            bool valid = z == (blocked ? nearer : keep ? fragment_z : 1.0f) &&
                         c[3] == (keep ? 255 : 0);
            if (!keep) valid &= !(c[0] | c[1] | c[2]);
            // The negative control deliberately corrupts neighboring inputs.
            if (keep && variant != "bad")
                valid &= std::abs(int(c[0]) - 64) <= 1 && std::abs(int(c[1]) - 128) <= 1;
            if (!valid) {
                std::fprintf(stderr, "%s_%s occluded=%d pixel=(%u,%u) keep=%d rgba=%u,%u,%u,%u z=%g\n",
                             test.c_str(), variant.c_str(), occluded, x, y, keep,
                             c[0], c[1], c[2], c[3], double(z));
                require(false, "pixel oracle mismatch");
            }
            covered += keep;
        }
    }
    require(covered && covered < side * side, "missing coverage or clear");
    return covered;
}

static void compare(Device& ctx) {
    for (std::string test : {"nofade", "low", "high", "edge"}) {
        unsigned open_count = 0;
        for (bool occluded : {false, true}) {
            auto base = render(ctx, test + "_base", occluded);
            auto vote = render(ctx, test + "_vote", occluded);
            auto bad = render(ctx, test + "_bad", occluded);
            unsigned live = verify(base, test, "base", occluded);
            verify(vote, test, "vote", occluded);
            verify(bad, test, "bad", occluded);
            if (occluded) require(live < open_count, "depth control did not occlude live pixels");
            else open_count = live;
            require(base.depth == vote.depth && base.color == vote.color, "quad vote changed output");
            require(base.depth == bad.depth, "bad-gradient control changed depth");
            unsigned changed = 0;
            for (unsigned off = 0; off < bytes; off += 4)
                changed += std::memcmp(base.color.data() + off, bad.color.data() + off, 4) != 0;
            require(changed && changed <= live, "bad-gradient control insensitive");
            std::printf("%s %s live=%u exact=4096 bad_color=%u\n", test.c_str(),
                        occluded ? "occluded" : "open", live, changed);
        }
    }
}

int main(int argc, char** argv) {
    if (argc == 1) {
        Device ctx(false);
        compare(ctx);
    } else {
        require(argc == 4 && std::string(argv[1]) == "--compile-only", "usage: raster [--compile-only mesh fragment]");
        Device ctx(true);
        vkDestroyPipeline(ctx.dev, pipeline(ctx, argv[2], argv[3]), nullptr);
    }
    require(!errors.load(), "Vulkan validation error");
    return 0;
}
