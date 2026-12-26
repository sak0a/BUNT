// Device, targets, pipeline and attachment transitions adapted from #32.
#include "../replay/device.h"

constexpr uint32_t maskBytes = (1 + 64) * 16 * sizeof(uint32_t);
constexpr uint32_t argsOffset = maskBytes + 64 * sizeof(uint32_t);
constexpr uint32_t mapBytes = argsOffset + sizeof(VkDrawMeshTasksIndirectCommandEXT);
static_assert(sizeof(VkDrawMeshTasksIndirectCommandEXT) == 12);
enum class Mode { Reference, Batched, Full, Compact, Indirect, Alias, Rank, WrongDraw };

struct Buffer {
    VkDevice dev;
    VkDeviceMemory mem;
    VkBuffer handle;
    Buffer(Device& ctx, bool host) : dev(ctx.dev) {
        auto b = info<VkBufferCreateInfo>(VK_STRUCTURE_TYPE_BUFFER_CREATE_INFO);
        b.size = host ? 3*bytes + mapBytes : mapBytes;
        b.usage = VK_BUFFER_USAGE_TRANSFER_DST_BIT;
        if (!host) b.usage |= VK_BUFFER_USAGE_STORAGE_BUFFER_BIT | VK_BUFFER_USAGE_TRANSFER_SRC_BIT |
                              VK_BUFFER_USAGE_INDIRECT_BUFFER_BIT;
        VK(vkCreateBuffer(dev, &b, nullptr, &handle));
        VkMemoryRequirements req;
        vkGetBufferMemoryRequirements(dev, handle, &req);
        mem = ctx.allocate(req, host ? VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT | VK_MEMORY_PROPERTY_HOST_COHERENT_BIT
                                    : VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT);
        VK(vkBindBufferMemory(dev, handle, mem, 0));
    }
    ~Buffer() {
        vkDestroyBuffer(dev, handle, nullptr);
        vkFreeMemory(dev, mem, nullptr);
    }
};

struct Passes {
    VkDevice dev;
    VkPipeline original, visibility, full, compact, mark, gather;
    PFN_vkCmdDrawMeshTasksIndirectEXT drawIndirect;
    Passes(Device& ctx, VkCompareOp op)
        : dev(ctx.dev), original(pipeline(ctx, "reference", op)), visibility(pipeline(ctx, "visibility", op)),
          full(pipeline(ctx, "resolve", VK_COMPARE_OP_EQUAL)),
          compact(pipeline(ctx, "resolve", VK_COMPARE_OP_EQUAL, true)) {
        auto make = info<VkComputePipelineCreateInfo>(VK_STRUCTURE_TYPE_COMPUTE_PIPELINE_CREATE_INFO);
        make.layout = ctx.layout;
        make.stage.sType = VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO;
        make.stage.stage = VK_SHADER_STAGE_COMPUTE_BIT;
        make.stage.pName = "main";
        auto create = [&](const char* name, VkPipeline& pipeline) {
            make.stage.module = shader(dev, name);
            VK(vkCreateComputePipelines(dev, VK_NULL_HANDLE, 1, &make, nullptr, &pipeline));
            vkDestroyShaderModule(dev, make.stage.module, nullptr);
        };
        create("mark", mark);
        create("gather", gather);
        drawIndirect = reinterpret_cast<PFN_vkCmdDrawMeshTasksIndirectEXT>(
            vkGetDeviceProcAddr(dev, "vkCmdDrawMeshTasksIndirectEXT"));
        require(drawIndirect, "no vkCmdDrawMeshTasksIndirectEXT");
    }
    ~Passes() {
        for (auto p : {original, visibility, full, compact, mark, gather}) vkDestroyPipeline(dev, p, nullptr);
    }
};

static Result render(Device& ctx, const Passes& pipelines, Mode mode, Params pc,
                     const std::string& name, uint32_t diagnostic = 0) {
    const bool replay = mode != Mode::Reference && mode != Mode::Batched;
    const bool indirect = mode == Mode::Indirect || mode == Mode::WrongDraw;
    const bool prune = indirect || mode == Mode::Compact || mode == Mode::Rank;
    const uint32_t evidenceBytes = indirect ? mapBytes : prune ? maskBytes : 0;
    VkDevice dev = ctx.dev;
    Target color(ctx, colorFormat), depth(ctx, d32), token(ctx, colorFormat);
    depth.attachment.clearValue.depthStencil.depth = pc.reverse ? .125f : .875f;
    color.attachment.clearValue.color.uint32[0] = 0x00054123;
    Buffer readback(ctx, true), bits(ctx, false);
    if (replay) {
        VkDescriptorImageInfo image{VK_NULL_HANDLE, token.view, VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL};
        VkDescriptorBufferInfo buffer{bits.handle, 0, mapBytes};
        auto base = info<VkWriteDescriptorSet>(VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET);
        base.dstSet = ctx.set;
        base.descriptorCount = 1;
        VkWriteDescriptorSet update[]{base, base};
        update[0].descriptorType = VK_DESCRIPTOR_TYPE_SAMPLED_IMAGE;
        update[0].pImageInfo = &image;
        update[1].dstBinding = 1;
        update[1].descriptorType = VK_DESCRIPTOR_TYPE_STORAGE_BUFFER;
        update[1].pBufferInfo = &buffer;
        vkUpdateDescriptorSets(dev, 2, update, 0, nullptr);
    }
    auto alloc = info<VkCommandBufferAllocateInfo>(VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO);
    alloc.commandPool = ctx.pool;
    alloc.commandBufferCount = 1;
    VkCommandBuffer cmd;
    VK(vkAllocateCommandBuffers(dev, &alloc, &cmd));
    auto begin = info<VkCommandBufferBeginInfo>(VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO);
    VK(vkBeginCommandBuffer(cmd, &begin));
    constexpr auto attachments = VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT |
        VK_PIPELINE_STAGE_EARLY_FRAGMENT_TESTS_BIT | VK_PIPELINE_STAGE_LATE_FRAGMENT_TESTS_BIT;
    constexpr auto cs = VK_PIPELINE_STAGE_COMPUTE_SHADER_BIT;
    constexpr auto fs = VK_PIPELINE_STAGE_FRAGMENT_SHADER_BIT;
    constexpr auto transfer = VK_PIPELINE_STAGE_TRANSFER_BIT;
    auto sync = [&](VkPipelineStageFlags src, VkAccessFlags before, VkPipelineStageFlags dst, VkAccessFlags after) {
        auto dep = info<VkMemoryBarrier>(VK_STRUCTURE_TYPE_MEMORY_BARRIER);
        dep.srcAccessMask = before;
        dep.dstAccessMask = after;
        vkCmdPipelineBarrier(cmd, src, dst, 0, 1, &dep, 0, nullptr, 0, nullptr);
    };
    VkImageMemoryBarrier open[]{color.barrier, depth.barrier, token.barrier};
    vkCmdPipelineBarrier(cmd, VK_PIPELINE_STAGE_TOP_OF_PIPE_BIT, attachments,
                         0, 0, nullptr, 0, nullptr, replay ? 3 : 2, open);
    vkCmdResetQueryPool(cmd, ctx.queries, 0, 2);
    auto draw = [&](Target& target, VkPipeline pipeline, uint32_t query) {
        auto pass = info<VkRenderingInfo>(VK_STRUCTURE_TYPE_RENDERING_INFO);
        pass.renderArea.extent = {side, side};
        pass.layerCount = pass.colorAttachmentCount = 1;
        pass.pColorAttachments = &target.attachment;
        pass.pDepthAttachment = &depth.attachment;
        vkCmdBeginQuery(cmd, ctx.queries, query, 0);
        vkCmdBeginRendering(cmd, &pass);
        if (pc.scene == 4) {
            // A nonuniform incoming surface. Never clear visibility to a nonzero token.
            VkClearRect rect{{{0,0}, {side/2,side}}, 0, 1};
            VkClearAttachment prior{};
            if (query == 0) {
                prior.aspectMask = VK_IMAGE_ASPECT_DEPTH_BIT;
                prior.clearValue.depthStencil = {pc.reverse ? .625f : .375f, 0};
                vkCmdClearAttachments(cmd, 1, &prior, 1, &rect);
            }
            if (&target == &color) {
                prior.aspectMask = VK_IMAGE_ASPECT_COLOR_BIT;
                prior.clearValue.color.uint32[0] = 0x00011111;
                vkCmdClearAttachments(cmd, 1, &prior, 1, &rect);
            }
        }
        vkCmdBindPipeline(cmd, VK_PIPELINE_BIND_POINT_GRAPHICS, pipeline);
        if (query && indirect) {
            Params args{0, pc.scene, pc.frame, pc.reverse | diagnostic | 32u};
            if (mode == Mode::WrongDraw) args.reverse |= 64;
            vkCmdPushConstants(cmd, ctx.layout, stagesMask, 0, sizeof(args), &args);
            pipelines.drawIndirect(cmd, bits.handle, argsOffset, 1, sizeof(VkDrawMeshTasksIndirectCommandEXT));
        } else if (mode == Mode::Reference) {
            for (unsigned i = 0; i < 64; ++i) {
                Params args{i, pc.scene, pc.frame, pc.reverse | diagnostic};
                vkCmdPushConstants(cmd, ctx.layout, stagesMask, 0, sizeof(args), &args);
                ctx.draw(cmd, 1, 1, 1);
            }
        } else {
            // Give each control the same opportunity to batch identical state.
            Params args{0, pc.scene, pc.frame, pc.reverse | diagnostic | 128u};
            if (query && mode == Mode::Alias) args.reverse |= 4;
            if (query && mode == Mode::Rank) args.reverse |= 2;
            vkCmdPushConstants(cmd, ctx.layout, stagesMask, 0, sizeof(args), &args);
            ctx.draw(cmd, 64, 1, 1);
        }
        vkCmdEndRendering(cmd);
        vkCmdEndQuery(cmd, ctx.queries, query);
    };
    if (!replay) draw(color, pipelines.original, 0);
    else {
        draw(token, pipelines.visibility, 0);
        auto ready = token.barrier;
        ready.oldLayout = ready.newLayout;
        ready.newLayout = VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL;
        ready.srcAccessMask = VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT;
        ready.dstAccessMask = VK_ACCESS_SHADER_READ_BIT;
        auto keep = depth.barrier;
        keep.oldLayout = keep.newLayout;
        keep.srcAccessMask = keep.dstAccessMask;
        VkImageMemoryBarrier transition[]{ready, keep};
        vkCmdPipelineBarrier(cmd, attachments, attachments | fs | cs, 0, 0, nullptr, 0, nullptr, 2, transition);
        if (prune) {
            vkCmdFillBuffer(cmd, bits.handle, 0, mapBytes, 0);
            sync(transfer, VK_ACCESS_TRANSFER_WRITE_BIT, cs, VK_ACCESS_SHADER_READ_BIT | VK_ACCESS_SHADER_WRITE_BIT);
            vkCmdBindDescriptorSets(cmd, VK_PIPELINE_BIND_POINT_COMPUTE, ctx.layout, 0, 1, &ctx.set, 0, nullptr);
            vkCmdBindPipeline(cmd, VK_PIPELINE_BIND_POINT_COMPUTE, pipelines.mark);
            vkCmdDispatch(cmd, 8, 8, 1);
            if (indirect) {
                sync(cs, VK_ACCESS_SHADER_WRITE_BIT, cs, VK_ACCESS_SHADER_READ_BIT | VK_ACCESS_SHADER_WRITE_BIT);
                vkCmdBindPipeline(cmd, VK_PIPELINE_BIND_POINT_COMPUTE, pipelines.gather);
                vkCmdDispatch(cmd, 1, 1, 1);
            }
            // Zero words left untouched by the atomics come from the fill.
            sync(cs | transfer, VK_ACCESS_SHADER_WRITE_BIT | VK_ACCESS_TRANSFER_WRITE_BIT,
                 VK_PIPELINE_STAGE_MESH_SHADER_BIT_EXT | VK_PIPELINE_STAGE_DRAW_INDIRECT_BIT,
                 VK_ACCESS_SHADER_READ_BIT | VK_ACCESS_INDIRECT_COMMAND_READ_BIT);
        }
        depth.attachment.loadOp = VK_ATTACHMENT_LOAD_OP_LOAD;
        vkCmdBindDescriptorSets(cmd, VK_PIPELINE_BIND_POINT_GRAPHICS, ctx.layout, 0, 1, &ctx.set, 0, nullptr);
        draw(color, prune ? pipelines.compact : pipelines.full, 1);
    }
    VkImageMemoryBarrier close[]{color.finish(), depth.finish()};
    vkCmdPipelineBarrier(cmd, attachments, transfer, 0, 0, nullptr, 0, nullptr, 2, close);
    if (replay) {
        auto after = token.finish();
        after.oldLayout = VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL;
        after.srcAccessMask = VK_ACCESS_SHADER_READ_BIT | VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT;
        vkCmdPipelineBarrier(cmd, fs | cs | VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT,
                             transfer, 0, 0, nullptr, 0, nullptr, 1, &after);
        token.copy(cmd, readback.handle, 2*bytes);
    }
    if (prune) {
        sync(cs | transfer, VK_ACCESS_SHADER_WRITE_BIT | VK_ACCESS_TRANSFER_WRITE_BIT, transfer, VK_ACCESS_TRANSFER_READ_BIT);
        VkBufferCopy region{0, 3*bytes, evidenceBytes};
        vkCmdCopyBuffer(cmd, bits.handle, readback.handle, 1, &region);
    }
    color.copy(cmd, readback.handle, 0);
    depth.copy(cmd, readback.handle, bytes);
    sync(transfer, VK_ACCESS_TRANSFER_WRITE_BIT, VK_PIPELINE_STAGE_HOST_BIT, VK_ACCESS_HOST_READ_BIT);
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
    std::printf("%s %llu %llu\n", name.c_str(), static_cast<unsigned long long>(counts[0]),
                static_cast<unsigned long long>(counts[1]));
    Result result;
    void* mapped;
    VK(vkMapMemory(dev, readback.mem, 0, VK_WHOLE_SIZE, 0, &mapped));
    std::memcpy(result.color.data(), mapped, bytes);
    std::memcpy(result.depth.data(), static_cast<const uint8_t*>(mapped) + bytes, bytes);
    if (replay) {
        std::ofstream output(name + ".map", std::ios::binary);
        output.write(static_cast<const char*>(mapped) + 2*bytes, bytes + evidenceBytes);
        output.close();
        require(bool(output), "map readback");
    }
    vkUnmapMemory(dev, readback.mem);
    vkFreeCommandBuffers(dev, ctx.pool, 1, &cmd);
    save(name + ".r32", result.color);
    save(name + ".d32", result.depth);
    return result;
}

int main() {
    Device ctx(false,Layout::Tiles);
    for (unsigned op = 0; op < 4; ++op) {
        const VkCompareOp compare[] = {VK_COMPARE_OP_LESS, VK_COMPARE_OP_LESS_OR_EQUAL,
                                      VK_COMPARE_OP_GREATER, VK_COMPARE_OP_GREATER_OR_EQUAL};
        Passes pso(ctx, compare[op]);
        for (unsigned scene = 0; scene < 7; ++scene)
            for (unsigned frame = 0; frame < 3; ++frame) {
                Params pc{0, scene, frame, op/2};
                auto id = std::to_string(op) + "-" + std::to_string(scene) + "-" + std::to_string(frame);
                auto ref = render(ctx, pso, Mode::Reference, pc, id + "-ref");
                auto test = [&](Mode mode, const char* label, bool fault) {
                    auto result = render(ctx, pso, mode, pc, id + label);
                    require(ref.depth == result.depth, id + label + " depth");
                    require((ref.color != result.color) == fault, id + label + " color");
                };
                test(Mode::Batched, "-batch", false);
                test(Mode::Full, "-full", false);
                test(Mode::Compact, "-compact", false);
                test(Mode::Indirect, "-indirect", false);
                if (scene == 1 || scene == 6) test(Mode::WrongDraw, "-wrongdraw", true);
                if (scene == 2 && !(op & 1)) test(Mode::Alias, "-alias", true);
                if (scene == 5) test(Mode::Rank, "-rank", true);
                if (scene == 3 || scene == 5) {
                    for (uint32_t flag : {8u, 16u}) {
                        auto name = id + (flag == 8 ? "-dx" : "-dy");
                        auto raw = render(ctx, pso, Mode::Reference, pc, name + "-ref", flag);
                        auto check = render(ctx, pso, Mode::Compact, pc, name + "-compact", flag);
                        auto gpu = render(ctx, pso, Mode::Indirect, pc, name + "-indirect", flag);
                        require(raw.depth == ref.depth && check.depth == ref.depth && gpu.depth == ref.depth &&
                                raw.color == check.color && raw.color == gpu.color, name + " raw gradient mismatch");
                    }
                }
            }
    }
    require(!errors.load(), "validation error");
}
