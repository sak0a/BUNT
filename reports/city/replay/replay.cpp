#include "device.h"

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
