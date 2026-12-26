#include "../replay/readout.h"

static VkPipeline compute(Device& ctx, const char* name) {
    auto stage = info<VkPipelineShaderStageCreateInfo>(VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO);
    stage.pName = "main";
    stage.module = shader(ctx.dev,name);
    stage.stage = VK_SHADER_STAGE_COMPUTE_BIT;
    auto create = info<VkComputePipelineCreateInfo>(VK_STRUCTURE_TYPE_COMPUTE_PIPELINE_CREATE_INFO);
    create.stage = stage;
    create.layout = ctx.layout;
    VkPipeline result;
    VK(vkCreateComputePipelines(ctx.dev,VK_NULL_HANDLE,1,&create,nullptr,&result));
    vkDestroyShaderModule(ctx.dev,stage.module,nullptr);
    return result;
}

struct Stages {
    VkPipeline produce, arrange, measure, material;
};

static Result run(Device& ctx, Stages p, Params pc, const std::string& name,
                  bool capture = true, bool slots = false) {
    Buffer records(ctx,72*16), samples(ctx,12*8);
    Frame frame(ctx,pc.reverse,records.size+samples.size,capture);
    auto cmd = frame.cmd;
    VkDescriptorBufferInfo buffers[]{{records.handle,0,records.size},{samples.handle,0,samples.size}};
    for (unsigned i=0; i<2; ++i) {
        auto write = info<VkWriteDescriptorSet>(VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET);
        write.dstSet = ctx.set;
        write.dstBinding = i;
        write.descriptorCount = 1;
        write.descriptorType = VK_DESCRIPTOR_TYPE_STORAGE_BUFFER;
        write.pBufferInfo = &buffers[i];
        vkUpdateDescriptorSets(ctx.dev,1,&write,0,nullptr);
    }
    for (auto bind : {VK_PIPELINE_BIND_POINT_COMPUTE,VK_PIPELINE_BIND_POINT_GRAPHICS})
        vkCmdBindDescriptorSets(cmd,bind,ctx.layout,0,1,&ctx.set,0,nullptr);
    auto dispatch = [&](VkPipeline pipe, uint32_t count) {
        vkCmdPushConstants(cmd,ctx.layout,ctx.pushStages(),0,sizeof(pc),&pc);
        vkCmdBindPipeline(cmd,VK_PIPELINE_BIND_POINT_COMPUTE,pipe);
        vkCmdDispatch(cmd,count,1,1);
    };
    constexpr auto cs = VK_PIPELINE_STAGE_COMPUTE_SHADER_BIT;
    constexpr auto ms = VK_PIPELINE_STAGE_MESH_SHADER_BIT_EXT;
    constexpr auto ps = VK_PIPELINE_STAGE_FRAGMENT_SHADER_BIT;
    constexpr auto writes = VK_ACCESS_SHADER_WRITE_BIT;
    constexpr auto reads = VK_ACCESS_SHADER_READ_BIT;
    dispatch(p.produce,12);
    syncMemory(cmd,cs,writes,cs|ms|ps,writes|reads);
    if (pc.layer == 2) {
        frame.render(p.measure,pc,12,true);
        // Keep all post-transform positions. The next pass clears attachments.
        syncMemory(cmd,ms|ps|Frame::attachmentStages,
                   writes|VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT|VK_ACCESS_DEPTH_STENCIL_ATTACHMENT_WRITE_BIT,
                   cs|Frame::attachmentStages,writes|reads|VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT|
                   VK_ACCESS_DEPTH_STENCIL_ATTACHMENT_READ_BIT|VK_ACCESS_DEPTH_STENCIL_ATTACHMENT_WRITE_BIT);
    }
    if (pc.layer) {
        dispatch(p.arrange,1);
        syncMemory(cmd,cs,writes,ms,reads);
    }
    if (slots) pc.frame |= 4;
    frame.render(p.material,pc,12);
    if (!capture) {
        frame.submitAndWait(); // End of test only, before destroying resources.
        return {};
    }
    // Diagnostic copies only. Never map or wait between producer and consumer.
    syncMemory(cmd,cs|ms|ps,writes,VK_PIPELINE_STAGE_TRANSFER_BIT,VK_ACCESS_TRANSFER_READ_BIT);
    VkDeviceSize offset = 2*bytes;
    for (auto b : {&records,&samples}) {
        VkBufferCopy copy{0,offset,b->size};
        vkCmdCopyBuffer(cmd,b->handle,frame.output.handle,1,&copy);
        offset += b->size;
    }
    return frame.finish(name);
}

int main(int argc, char** argv) {
    bool residentOnly = argc == 2 && std::string(argv[1]) == "--resident-only";
    if (argc != 1 && !residentOnly) {
        require(argc == 3 && std::string(argv[1]) == "--compile-only","expected --compile-only stage");
        Device ctx(true,Layout::Bounds);
        std::string stage = argv[2];
        require(stage == "produce" || stage == "arrange" || stage == "measure" || stage == "material","stage");
        auto p = stage == "produce" || stage == "arrange" ? compute(ctx,argv[2]) :
                 pipeline(ctx,stage,VK_COMPARE_OP_LESS);
        vkDestroyPipeline(ctx.dev,p,nullptr);
        return 0;
    }
    Device ctx(false,Layout::Bounds);
    Stages p{compute(ctx,"produce"),compute(ctx,"arrange"),
             pipeline(ctx,"measure",VK_COMPARE_OP_ALWAYS),VK_NULL_HANDLE};
    if (residentOnly) {
        p.material = pipeline(ctx,"material",VK_COMPARE_OP_LESS);
        run(ctx,p,{1,3,2,0},"",false);
        run(ctx,p,{2,6,0,0},"",false);
        for (auto pipe : {p.produce,p.arrange,p.measure,p.material}) vkDestroyPipeline(ctx.dev,pipe,nullptr);
        require(!errors.load(),"validation error");
        return 0;
    }
    const char* names[]{"ref","vertices","covered","wrong"};
    for (unsigned op=0; op<4; ++op) {
        p.material = pipeline(ctx,"material",comparisons[op]);
        for (unsigned scene=0; scene<9; ++scene)
            for (unsigned frame=0; frame<3; ++frame) {
                std::string tag = std::to_string(op)+"-"+std::to_string(scene)+"-"+std::to_string(frame)+"-";
                Result ref{};
                for (unsigned arm=0; arm<(scene == 2 ? 4u : 3u); ++arm) {
                    auto b = run(ctx,p,{arm,scene,frame,op/2},tag+names[arm]);
                    if (arm == 1 || arm == 2)
                        run(ctx,p,{arm,scene,frame,op/2},tag+names[arm]+"-slots",true,true);
                    if (!arm) ref=b;
                    require(b.depth == ref.depth && ((b.color == ref.color) == (arm != 3)),tag+names[arm]);
                }
            }
        vkDestroyPipeline(ctx.dev,p.material,nullptr);
    }
    for (auto pipe : {p.produce,p.arrange,p.measure}) vkDestroyPipeline(ctx.dev,pipe,nullptr);
    require(!errors.load(),"validation error");
}
