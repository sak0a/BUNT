#pragma once
#include "device.h"

// One command buffer per independent test. Observe only after all work ends.
struct Buffer {
    VkDevice dev;
    VkBuffer handle{};
    VkDeviceMemory memory{};
    VkDeviceSize size;
    Buffer(Device& ctx, VkDeviceSize n, bool output = false) : dev(ctx.dev), size(n) {
        if (!size) return;
        auto buffer = info<VkBufferCreateInfo>(VK_STRUCTURE_TYPE_BUFFER_CREATE_INFO);
        buffer.size = size;
        buffer.usage = output ? VK_BUFFER_USAGE_TRANSFER_DST_BIT :
                               VK_BUFFER_USAGE_TRANSFER_SRC_BIT | VK_BUFFER_USAGE_STORAGE_BUFFER_BIT;
        VK(vkCreateBuffer(dev, &buffer, nullptr, &handle));
        VkMemoryRequirements req;
        vkGetBufferMemoryRequirements(dev, handle, &req);
        memory = ctx.allocate(req, output ?
            VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT | VK_MEMORY_PROPERTY_HOST_COHERENT_BIT :
            VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT);
        VK(vkBindBufferMemory(dev, handle, memory, 0));
    }
    Buffer(const Buffer&) = delete;
    ~Buffer() {
        vkDestroyBuffer(dev,handle,nullptr);
        vkFreeMemory(dev,memory,nullptr);
    }
};

inline void syncMemory(VkCommandBuffer cmd, VkPipelineStageFlags src, VkAccessFlags writes,
                       VkPipelineStageFlags dst, VkAccessFlags access) {
    auto barrier = info<VkMemoryBarrier>(VK_STRUCTURE_TYPE_MEMORY_BARRIER);
    barrier.srcAccessMask = writes;
    barrier.dstAccessMask = access;
    vkCmdPipelineBarrier(cmd,src,dst,0,1,&barrier,0,nullptr,0,nullptr);
}

struct Frame {
    Device& ctx;
    Target color, depth;
    Buffer output;
    VkCommandBuffer cmd;
    static constexpr auto attachmentStages = VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT |
        VK_PIPELINE_STAGE_EARLY_FRAGMENT_TESTS_BIT | VK_PIPELINE_STAGE_LATE_FRAGMENT_TESTS_BIT;
    Frame(Device& context, bool reverse, uint32_t extra = 0, bool capture = true)
        : ctx(context), color(ctx,colorFormat), depth(ctx,d32), output(ctx,capture ? 2*bytes+extra : 0,true) {
        depth.attachment.clearValue.depthStencil.depth = reverse ? .125f : .875f;
        color.attachment.clearValue.color.uint32[0] = 0x00554123;
        auto commands = info<VkCommandBufferAllocateInfo>(VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO);
        commands.commandPool = ctx.pool;
        commands.commandBufferCount = 1;
        VK(vkAllocateCommandBuffers(ctx.dev,&commands,&cmd));
        auto begin = info<VkCommandBufferBeginInfo>(VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO);
        VK(vkBeginCommandBuffer(cmd,&begin));
        VkImageMemoryBarrier open[]{color.barrier,depth.barrier};
        vkCmdPipelineBarrier(cmd,VK_PIPELINE_STAGE_TOP_OF_PIPE_BIT,attachmentStages,
                             0,0,nullptr,0,nullptr,2,open);
        if (output.size) vkCmdResetQueryPool(cmd,ctx.queries,0,1);
    }
    void render(VkPipeline pipeline, Params pc, uint32_t slots, bool probe = false) {
        auto pass = info<VkRenderingInfo>(VK_STRUCTURE_TYPE_RENDERING_INFO);
        pass.renderArea.extent = {side,side};
        pass.layerCount = pass.colorAttachmentCount = 1;
        pass.pDepthAttachment = &depth.attachment;
        pass.pColorAttachments = &color.attachment;
        if (output.size && !probe) vkCmdBeginQuery(cmd,ctx.queries,0,0);
        vkCmdBeginRendering(cmd,&pass);
        vkCmdBindPipeline(cmd,VK_PIPELINE_BIND_POINT_GRAPHICS,pipeline);
        for (uint32_t slot = 0; slot < slots; ++slot) {
            if (slots > 1) pc.layer = slot;
            vkCmdPushConstants(cmd,ctx.layout,ctx.pushStages(),0,sizeof(pc),&pc);
            ctx.draw(cmd,1,1,1);
        }
        vkCmdEndRendering(cmd);
        if (output.size && !probe) vkCmdEndQuery(cmd,ctx.queries,0);
    }
    void submitAndWait() {
        VK(vkEndCommandBuffer(cmd));
        require(!errors.load(),"invalid command recording");
        auto submit = info<VkSubmitInfo>(VK_STRUCTURE_TYPE_SUBMIT_INFO);
        submit.commandBufferCount = 1;
        submit.pCommandBuffers = &cmd;
        VK(vkQueueSubmit(ctx.queue,1,&submit,VK_NULL_HANDLE));
        VK(vkQueueWaitIdle(ctx.queue));
    }
    Result finish(const std::string& name) {
        VkImageMemoryBarrier close[]{color.finish(),depth.finish()};
        vkCmdPipelineBarrier(cmd,attachmentStages,VK_PIPELINE_STAGE_TRANSFER_BIT,
                             0,0,nullptr,0,nullptr,2,close);
        color.copy(cmd,output.handle,0);
        depth.copy(cmd,output.handle,bytes);
        syncMemory(cmd,VK_PIPELINE_STAGE_TRANSFER_BIT,VK_ACCESS_TRANSFER_WRITE_BIT,
                   VK_PIPELINE_STAGE_HOST_BIT,VK_ACCESS_HOST_READ_BIT);
        submitAndWait();
        uint64_t count{};
        VK(vkGetQueryPoolResults(ctx.dev,ctx.queries,0,1,sizeof(count),&count,sizeof(count),
                                 VK_QUERY_RESULT_64_BIT | VK_QUERY_RESULT_WAIT_BIT));
        std::printf("%s %llu\n",name.c_str(),static_cast<unsigned long long>(count));
        Result result;
        void* mapped;
        VK(vkMapMemory(ctx.dev,output.memory,0,output.size,0,&mapped));
        std::memcpy(result.color.data(),mapped,bytes);
        std::memcpy(result.depth.data(),static_cast<const char*>(mapped)+bytes,bytes);
        if (output.size > 2*bytes) {
            std::ofstream file(name+".buf",std::ios::binary);
            file.write(static_cast<const char*>(mapped)+2*bytes, output.size-2*bytes);
            file.close();
            require(bool(file),"failed to save diagnostics");
        }
        vkUnmapMemory(ctx.dev,output.memory);
        save(name+".r32",result.color);
        save(name+".d32",result.depth);
        return result;
    }
    ~Frame() {
        vkFreeCommandBuffers(ctx.dev,ctx.pool,1,&cmd);
    }
};

constexpr VkCompareOp comparisons[]{VK_COMPARE_OP_LESS,VK_COMPARE_OP_LESS_OR_EQUAL,
                                    VK_COMPARE_OP_GREATER,VK_COMPARE_OP_GREATER_OR_EQUAL};
