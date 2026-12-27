// Combine the #38 mesh and pixel stages with actual D32 import and return.
#define QUAD_SETUP_LIBRARY
#include "setup.cpp"

struct Batch : Trial {
    Target color;
    Buffer rgbaOut;
    VkPipeline paths[6]{};
    std::vector<uint8_t> reference;
    VkQueryPool counts{}, occ{};
    std::ofstream events{"events.csv"};
    std::ofstream pairs{"pairs.csv"};

    Batch(Device& gpu) : Trial(gpu, side, side, 2), color(gpu, rgba), rgbaOut(gpu, bytes, true) {
        auto q = info<VkQueryPoolCreateInfo>(VK_STRUCTURE_TYPE_QUERY_POOL_CREATE_INFO);
        q.queryCount = 16;
        q.queryType = VK_QUERY_TYPE_OCCLUSION;
        VK(vkCreateQueryPool(dev, &q, nullptr, &occ));
        q.queryType = VK_QUERY_TYPE_PIPELINE_STATISTICS;
        q.pipelineStatistics = VK_QUERY_PIPELINE_STATISTIC_FRAGMENT_SHADER_INVOCATIONS_BIT |
                               VK_QUERY_PIPELINE_STATISTIC_MESH_SHADER_INVOCATIONS_BIT_EXT;
        VK(vkCreateQueryPool(dev, &q, nullptr, &counts));
        events << "draws,case,arm,index,mask,ms,ps,samples\n";
        paths[0] = pipeline(ctx, "late", false, false, 0);
        for (unsigned i = 1; i <= 5; ++i) paths[i] = pipeline(ctx, "only", false, true, i);
        pairs << "draws,case,slot,arm,start,depth_in,seed,shaded,depth_out,covered\n";
    }

    ~Batch() {
        for (auto p : paths) vkDestroyPipeline(dev, p, nullptr);
        vkDestroyQueryPool(dev, counts, nullptr);
        vkDestroyQueryPool(dev, occ, nullptr);
        events.close();
        require(bool(events), "missing counters");
        pairs.close();
        require(bool(pairs), "missing paired results");
    }

    // Repeat the same geometry. Later masks encounter equal depth from earlier draws.
    static unsigned mask(unsigned i) {
        constexpr unsigned sequence[]{5,9,2,14,10,6,11,3,7,8,1,12,4,13};
        return sequence[i % 14];
    }

    void record(Image& z, bool useTags, unsigned draws, bool witness) {
        auto load = info<VkRenderingAttachmentInfo>(VK_STRUCTURE_TYPE_RENDERING_ATTACHMENT_INFO);
        load.imageView = z.view;
        load.imageLayout = ready;
        load.loadOp = VK_ATTACHMENT_LOAD_OP_LOAD;
        load.storeOp = VK_ATTACHMENT_STORE_OP_STORE;
        auto r = info<VkRenderingInfo>(VK_STRUCTURE_TYPE_RENDERING_INFO);
        r.renderArea.extent = {w,h};
        r.layerCount = r.colorAttachmentCount = 1;
        r.pColorAttachments = &color.attachment;
        r.pDepthAttachment = &load;
        if (useTags) r.pStencilAttachment = &load;
        vkCmdBeginRendering(cmd, &r);
        unsigned previous = 6;
        for (unsigned i = 0; i < draws; ++i) {
            unsigned bits = mask(i);
            Test t = useTags ? selectTest(bits) : Test{0,0};
            if (previous != t.key)
                vkCmdBindPipeline(cmd, VK_PIPELINE_BIND_POINT_GRAPHICS, paths[t.key]);
            previous = t.key;
            if (useTags)
                vkCmdSetStencilReference(cmd, VK_STENCIL_FACE_FRONT_AND_BACK, t.reference);
            else
                vkCmdPushConstants(cmd, ctx.layout, VK_SHADER_STAGE_FRAGMENT_BIT, 0, 4, &bits);
            if (witness) {
                vkCmdBeginQuery(cmd, counts, i, 0);
                vkCmdBeginQuery(cmd, occ, i, VK_QUERY_CONTROL_PRECISE_BIT);
            }
            ctx.draw(cmd, 1, 1, 1);
            if (witness) {
                vkCmdEndQuery(cmd, occ, i);
                vkCmdEndQuery(cmd, counts, i);
            }
        }
        vkCmdEndRendering(cmd);
    }

    void sample(unsigned draws, Arm arm, unsigned slot, bool changed) {
        const bool useTags = changed && arm.tagged;
        auto& start = (useTags && !arm.bridge) ? tagged : plain;
        for (unsigned i = 0; i < n; ++i) {
            float value = 1;
            std::memcpy(upload.mapped + 4*i, &value, 4);
        }
        std::memset(result.mapped, 0xff, 9*n);
        std::memset(rgbaOut.mapped, 0xff, 4*n);
        begin();
        vkCmdResetQueryPool(cmd, queries, 0, 5);
        bool witness = slot < 2;
        if (witness) {
            vkCmdResetQueryPool(cmd, counts, 0, draws);
            vkCmdResetQueryPool(cmd, occ, 0, draws);
        }
        if (changed && arm.seed) {
            tagged.change(cmd, dest);
            auto clear = tagged.range;
            clear.aspectMask = stencil;
            VkClearDepthStencilValue poison{0.0f, 255};
            vkCmdClearDepthStencilImage(cmd, tagged.image, dest, &poison, 1, &clear);
        }
        start.change(cmd, dest);
        start.transfer(cmd, upload, depth);
        start.change(cmd, ready);
        vkCmdPipelineBarrier(cmd, stages, stages, 0, 0, nullptr, 0, nullptr, 1, &color.barrier);
        stamp(0);
        if (changed && arm.bridge) moveDepth(plain, tagged);
        stamp(1);
        if (changed && arm.seed) seed();
        stamp(2);
        record(useTags ? tagged : plain, useTags, draws, witness);
        stamp(3);
        if (changed && arm.bridge) moveDepth(tagged, plain);
        stamp(4);

        auto close = color.finish();
        vkCmdPipelineBarrier(cmd, stages, stages, 0, 0, nullptr, 0, nullptr, 1, &close);
        color.copy(cmd, rgbaOut.handle, 0, VK_IMAGE_ASPECT_COLOR_BIT);
        start.change(cmd, source);
        start.transfer(cmd, result, depth);
        if (useTags) {
            if (arm.bridge) tagged.change(cmd, source);
            tagged.transfer(cmd, result, stencil, 8*n);
        }
        auto host = info<VkMemoryBarrier>(VK_STRUCTURE_TYPE_MEMORY_BARRIER);
        host.srcAccessMask = VK_ACCESS_TRANSFER_WRITE_BIT;
        host.dstAccessMask = VK_ACCESS_HOST_READ_BIT;
        vkCmdPipelineBarrier(cmd, VK_PIPELINE_STAGE_TRANSFER_BIT, VK_PIPELINE_STAGE_HOST_BIT,
                             0, 1, &host, 0, nullptr, 0, nullptr);
        finish();
        color.barrier.oldLayout = VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL;
        color.barrier.srcAccessMask = VK_ACCESS_TRANSFER_READ_BIT;

        if (witness) {
            uint64_t stats[16][2]{}, samples[16]{};
            auto flags = VK_QUERY_RESULT_64_BIT | VK_QUERY_RESULT_WAIT_BIT;
            VK(vkGetQueryPoolResults(dev, counts, 0, draws, sizeof(stats), stats, 16, flags));
            VK(vkGetQueryPoolResults(dev, occ, 0, draws, sizeof(samples), samples, 8, flags));
            for (unsigned i = 0; i < draws; ++i)
                events << draws << ',' << arm.name << ',' << (changed ? 'B' : 'A') << ','
                       << i << ',' << mask(i) << ',' << stats[i][1] << ',' << stats[i][0]
                       << ',' << samples[i] << '\n';
        }
        unsigned unionBits = 0, count = 0;
        for (unsigned i = 0; i < draws; ++i) unionBits |= mask(i);
        for (unsigned i = 0; i < n; ++i) {
            unsigned x = i%w, y = i/w, lane = (x&1)+2*(y&1);
            bool covered = x && y && x+y <= 63 && (unionBits & (1u << lane));
            count += covered;
            float expected = covered ? .375f : 1.f;
            require(!std::memcmp(result.mapped + 4*i, &expected, 4), "depth mismatch");
            require(rgbaOut.mapped[4*i+3] == (covered ? 255 : 0), "coverage mismatch");
            if (useTags) require(result.mapped[8*n+i] == tags[lane], "tag mismatch");
        }
        if (!slot) reference.assign(rgbaOut.mapped, rgbaOut.mapped+bytes);
        require(!std::memcmp(reference.data(), rgbaOut.mapped, bytes), "color mismatch");
        uint64_t ticks[5];
        VK(vkGetQueryPoolResults(dev, queries, 0, 5, sizeof(ticks), ticks, sizeof(uint64_t),
                                 VK_QUERY_RESULT_64_BIT | VK_QUERY_RESULT_WAIT_BIT));
        pairs << draws << ',' << arm.name << ',' << slot << ',' << (changed ? 'B' : 'A');
        for (auto t : ticks) pairs << ',' << t;
        pairs << ',' << count << '\n';
    }
};

int main() {
    {
        Device gpu;
        Batch test(gpu);
        for (unsigned draws : {1u,4u,16u}) {
            for (auto arm : arms) if (arm.tagged) {
                unsigned i = 0;
                // Retain a warm-up pair, then two ABBA blocks for this case.
                for (char c : std::string("ABABBAABBA")) test.sample(draws, arm, i++, c == 'B');
            }
        }
    }
    require(!errors.load(), "validation error");
}
