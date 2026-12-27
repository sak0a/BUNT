// The stencil writer has no color outputs. Its only effect is stencil REPLACE.
// Ordinary fallbacks on private depth keep both stencil faces disabled.
#pragma once
enum class Mode { Late, Cutout, Seed, Tagged };

static VkPipeline makePipeline(Device& ctx, VkFormat format, bool reverse, Mode mode, unsigned key) {
    const bool seed = mode == Mode::Seed;
    const bool test = mode == Mode::Tagged;
    require(test ? (key >= 1 && key <= 5) : key == 0, "PSO key");
    require((!test && !seed) || format == packed, "requires stencil");
    auto stage = info<VkPipelineShaderStageCreateInfo>(VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO);
    stage.pName = "main";
    VkPipelineShaderStageCreateInfo stages[]{stage,stage};
    stages[0].module = shader(ctx.dev, seed ? "cover" : "mesh");
    stages[0].stage = VK_SHADER_STAGE_MESH_BIT_EXT;
    stages[1].module = shader(ctx.dev, seed ? "tag" : test ? "only" :
                                       mode == Mode::Cutout ? "cutlate" : "late");
    stages[1].stage = VK_SHADER_STAGE_FRAGMENT_BIT;
    auto views = info<VkPipelineViewportStateCreateInfo>(VK_STRUCTURE_TYPE_PIPELINE_VIEWPORT_STATE_CREATE_INFO);
    views.viewportCount = views.scissorCount = 1;
    auto rs = info<VkPipelineRasterizationStateCreateInfo>(VK_STRUCTURE_TYPE_PIPELINE_RASTERIZATION_STATE_CREATE_INFO);
    rs.cullMode = VK_CULL_MODE_NONE;
    rs.lineWidth = 1;
    auto samples = info<VkPipelineMultisampleStateCreateInfo>(VK_STRUCTURE_TYPE_PIPELINE_MULTISAMPLE_STATE_CREATE_INFO);
    samples.rasterizationSamples = VK_SAMPLE_COUNT_1_BIT;
    auto ds = info<VkPipelineDepthStencilStateCreateInfo>(VK_STRUCTURE_TYPE_PIPELINE_DEPTH_STENCIL_STATE_CREATE_INFO);
    ds.depthTestEnable = ds.depthWriteEnable = !seed;
    ds.depthCompareOp = reverse ? VK_COMPARE_OP_GREATER : VK_COMPARE_OP_LESS;
    ds.stencilTestEnable = seed || test;
    ds.front = ds.back = {VK_STENCIL_OP_KEEP, seed ? VK_STENCIL_OP_REPLACE : VK_STENCIL_OP_KEEP,
                          VK_STENCIL_OP_KEEP, seed ? VK_COMPARE_OP_ALWAYS :
                          key == 5 ? VK_COMPARE_OP_NOT_EQUAL : VK_COMPARE_OP_EQUAL,
                          readMasks[key], seed ? 255u : 0u, 0};
    VkDynamicState states[]{VK_DYNAMIC_STATE_VIEWPORT,VK_DYNAMIC_STATE_SCISSOR,
                            VK_DYNAMIC_STATE_BLEND_CONSTANTS,VK_DYNAMIC_STATE_STENCIL_REFERENCE};
    auto dynamic = info<VkPipelineDynamicStateCreateInfo>(VK_STRUCTURE_TYPE_PIPELINE_DYNAMIC_STATE_CREATE_INFO);
    dynamic.dynamicStateCount = test ? 4 : 3;
    dynamic.pDynamicStates = states;
    VkPipelineColorBlendAttachmentState color{};
    // Preserve shader RGB. Distinct per-event alpha exposes missing writes
    // even when an earlier triangle has already painted identical RGB.
    color.blendEnable = !seed;
    color.srcColorBlendFactor = VK_BLEND_FACTOR_ONE;
    color.srcAlphaBlendFactor = VK_BLEND_FACTOR_CONSTANT_ALPHA;
    color.colorWriteMask = seed ? 0 : 15;
    auto blend = info<VkPipelineColorBlendStateCreateInfo>(VK_STRUCTURE_TYPE_PIPELINE_COLOR_BLEND_STATE_CREATE_INFO);
    blend.attachmentCount = 1;
    blend.pAttachments = &color;
    auto formats = info<VkPipelineRenderingCreateInfo>(VK_STRUCTURE_TYPE_PIPELINE_RENDERING_CREATE_INFO);
    formats.colorAttachmentCount = 1;
    formats.pColorAttachmentFormats = &rgba;
    formats.depthAttachmentFormat = format;
    if (format == packed) formats.stencilAttachmentFormat = format;
    auto p = info<VkGraphicsPipelineCreateInfo>(VK_STRUCTURE_TYPE_GRAPHICS_PIPELINE_CREATE_INFO);
    p.pNext = &formats;
    p.layout = ctx.layout;
    p.stageCount = 2;
    p.pStages = stages;
    p.pViewportState = &views;
    p.pRasterizationState = &rs;
    p.pMultisampleState = &samples;
    p.pDepthStencilState = &ds;
    p.pColorBlendState = &blend;
    p.pDynamicState = &dynamic;
    VkPipeline result{};
    VK(vkCreateGraphicsPipelines(ctx.dev, VK_NULL_HANDLE, 1, &p, nullptr, &result));
    for (auto& s : stages) vkDestroyShaderModule(ctx.dev, s.module, nullptr);
    return result;
}

struct Pipelines {
    Device& ctx;
    VkPipeline plain[2][2][2]{}, tagged[2][6]{}, seed{};
    explicit Pipelines(Device& c) : ctx(c) {
        seed = makePipeline(c, packed, false, Mode::Seed, 0);
        for (int r = 0; r < 2; ++r) {
            for (int privateDS = 0; privateDS < 2; ++privateDS)
                for (int cut = 0; cut < 2; ++cut)
                    plain[r][privateDS][cut] = makePipeline(c, privateDS ? packed : d32, r,
                                                            cut ? Mode::Cutout : Mode::Late, 0);
            for (unsigned k = 1; k <= 5; ++k)
                tagged[r][k] = makePipeline(c, packed, r, Mode::Tagged, k);
        }
    }
    ~Pipelines() {
        for (auto& family : plain)
            for (auto& format : family)
                for (auto p : format) vkDestroyPipeline(ctx.dev, p, nullptr);
        for (auto& family : tagged)
            for (auto p : family) if (p) vkDestroyPipeline(ctx.dev, p, nullptr);
        vkDestroyPipeline(ctx.dev, seed, nullptr);
    }
};
