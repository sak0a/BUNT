// Null-hardware compiler only. Adapted from BUNT reports/frontier/raster/raster.cpp at 02edc55f7b4288223b85c4ab58ae2ffcfa7991c3.
#include <vulkan/vulkan.h>
#include <atomic>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <fstream>
#include <string>
#include <vector>

constexpr uint32_t side = 64;
#ifdef METADATA
constexpr VkFormat rgba = VK_FORMAT_R32G32_UINT;
#else
constexpr VkFormat rgba = VK_FORMAT_R8G8B8A8_UNORM;
#endif
constexpr VkFormat d32 = VK_FORMAT_D32_SFLOAT;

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
    VkPipelineLayout layout{};

    explicit Device(bool ssbo) {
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
        require(std::string(props.deviceName).find("Null hardware (RADV ") == 0, "refuse hardware");
        std::printf("%s, %s\n", props.deviceName,
                    "compile only");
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
        auto v12 = info<VkPhysicalDeviceVulkan12Features>(VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VULKAN_1_2_FEATURES);
        core.pNext = &v12;
        v12.pNext = &mesh;
        v12.runtimeDescriptorArray = VK_TRUE;
        v12.vulkanMemoryModel = VK_TRUE;
        v12.shaderUniformTexelBufferArrayDynamicIndexing = VK_TRUE;
        v12.descriptorIndexing = VK_TRUE;
        core.dynamicRendering = VK_TRUE;
        core.maintenance4 = VK_TRUE;
        core.shaderDemoteToHelperInvocation = VK_TRUE;
        auto device = info<VkDeviceCreateInfo>(VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO);
        device.pNext = &core;
        VkPhysicalDeviceFeatures enabled{};
        enabled.shaderSampledImageArrayDynamicIndexing = VK_TRUE;
        enabled.shaderStorageBufferArrayDynamicIndexing = VK_TRUE;
        device.pEnabledFeatures = &enabled;
        device.pQueueCreateInfos = &q;
        device.queueCreateInfoCount = 1;
        const char* ext = VK_EXT_MESH_SHADER_EXTENSION_NAME;
        device.enabledExtensionCount = 1;
        device.ppEnabledExtensionNames = &ext;
        VK(vkCreateDevice(gpu, &device, nullptr, &dev));
        auto root = info<VkPipelineLayoutCreateInfo>(VK_STRUCTURE_TYPE_PIPELINE_LAYOUT_CREATE_INFO);
        constexpr auto texel = VK_DESCRIPTOR_TYPE_UNIFORM_TEXEL_BUFFER;
        auto raw = ssbo ? VK_DESCRIPTOR_TYPE_STORAGE_BUFFER : texel;
        constexpr auto ps = VK_SHADER_STAGE_FRAGMENT_BIT;
        constexpr auto image = VK_DESCRIPTOR_TYPE_SAMPLED_IMAGE;
        constexpr auto sampler = VK_DESCRIPTOR_TYPE_SAMPLER;
        VkDescriptorSetLayoutBinding bindings[] = {
            {0, VK_DESCRIPTOR_TYPE_UNIFORM_BUFFER, 1, ps, nullptr},
            {1, texel, 1024, ps, nullptr},
            {2, raw, 1024, ps, nullptr},
            {3, raw, 1, ps, nullptr},
            {4, raw, 1, ps, nullptr},
            {5, raw, 1, ps, nullptr},
            {6, raw, 1, ps, nullptr},
            {7, sampler, 1, ps, nullptr},
            {8, sampler, 1, ps, nullptr},
            {9, sampler, 1, ps, nullptr},
            {10, image, 1024, ps, nullptr},
            {11, image, 1024, ps, nullptr},
            {12, image, 1024, ps, nullptr},
            {13, image, 1024, ps, nullptr},
            {14, raw, 1, ps, nullptr},
            {15, texel, 1, ps, nullptr},
        };
        auto desc = info<VkDescriptorSetLayoutCreateInfo>(VK_STRUCTURE_TYPE_DESCRIPTOR_SET_LAYOUT_CREATE_INFO);
        desc.bindingCount = 16;
        desc.pBindings = bindings;
        VkDescriptorSetLayout set;
        VK(vkCreateDescriptorSetLayout(dev, &desc, nullptr, &set));
        root.setLayoutCount = 1;
        root.pSetLayouts = &set;
        VK(vkCreatePipelineLayout(dev, &root, nullptr, &layout));
        vkDestroyDescriptorSetLayout(dev, set, nullptr);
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

    ~Device() {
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


int main(int argc, char **argv) {
    if (argc != 3 || !std::getenv("RADV_FORCE_FAMILY")) return 2;
    {
        Device ctx(std::string(argv[2]) == "ssbo");
        vkDestroyPipeline(ctx.dev, pipeline(ctx, argv[1], "control"), nullptr);
    }
    return errors.load() == 0 ? 0 : 3;
}
